use botfarm_protocol::*;
use crossbeam_channel::{Receiver, Sender, unbounded};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    CloseEvent, ErrorEvent, Event, MessageEvent, Request, RequestInit, Response, WebSocket,
};

#[derive(Debug, Clone)]
pub enum NetworkEvent {
    AuthConfig(AuthConfigResponse),
    LoginCodeRequested,
    Authenticated(AuthSessionResponse),
    LoggedOut,
    AuthRequired,
    Simulations(ListSimulationsResult),
    Created(CreateSimulationResponse),
    Server(ServerMessage),
    Connected,
    Disconnected(String),
    Error(String),
}

struct WebSocketConnection {
    id: u64,
    socket: WebSocket,
    _on_open: Closure<dyn FnMut(Event)>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_error: Closure<dyn FnMut(ErrorEvent)>,
    _on_close: Closure<dyn FnMut(CloseEvent)>,
}

thread_local! {
    static ACTIVE_SOCKET: RefCell<Option<WebSocketConnection>> = const { RefCell::new(None) };
}

#[derive(Clone)]
pub struct NetworkClient {
    server_url: String,
    admin_request: Option<AdminRequest>,
    incoming: Receiver<NetworkEvent>,
    event_sender: Sender<NetworkEvent>,
    connection_generation: Arc<AtomicU64>,
}

impl NetworkClient {
    pub fn new(server_url: String) -> Self {
        let (event_sender, incoming) = unbounded();
        let admin_request = std::env::var("BOTFARM_ADMIN_SECRET")
            .ok()
            .map(|secret| AdminRequest {
                server_admin_secret: Some(secret),
            });
        Self {
            server_url,
            admin_request,
            incoming,
            event_sender,
            connection_generation: Default::default(),
        }
    }

    pub fn events(&self) -> &Receiver<NetworkEvent> {
        &self.incoming
    }

    pub fn load_auth_config(&self) {
        let url = self.endpoint("/api/auth/config");
        let sender = self.event_sender.clone();
        get_json(url, move |result| match result {
            Ok(value) => match serde_json::from_str::<AuthConfigResponse>(&value) {
                Ok(value) => {
                    let _ = sender.send(NetworkEvent::AuthConfig(value));
                }
                Err(error) => {
                    let _ = sender.send(NetworkEvent::Error(error.to_string()));
                }
            },
            Err(error) => send_failure(&sender, error),
        });
    }

    pub fn request_login_code(&self, email: String) {
        let url = self.endpoint("/api/auth/request-code");
        let sender = self.event_sender.clone();
        post_json(
            url,
            RequestLoginCodeRequest { email },
            move |result| match result {
                Ok(_) => {
                    let _ = sender.send(NetworkEvent::LoginCodeRequested);
                }
                Err(error) => send_failure(&sender, error),
            },
        );
    }

    pub fn verify_login_code(&self, email: String, code: String) {
        let url = self.endpoint("/api/auth/verify-code");
        let sender = self.event_sender.clone();
        post_json(
            url,
            VerifyLoginCodeRequest { email, code },
            move |result| match result {
                Ok(value) => match serde_json::from_str::<AuthSessionResponse>(&value) {
                    Ok(value) => {
                        let _ = sender.send(NetworkEvent::Authenticated(value));
                    }
                    Err(error) => {
                        let _ = sender.send(NetworkEvent::Error(error.to_string()));
                    }
                },
                Err(error) => send_failure(&sender, error),
            },
        );
    }

    pub fn logout(&self, user_secret: String) {
        self.disconnect();
        let url = self.endpoint("/api/auth/logout");
        let sender = self.event_sender.clone();
        post_json(
            url,
            LogoutRequest { user_secret },
            move |result| match result {
                Ok(_) | Err(RequestFailure::AuthenticationRequired) => {
                    let _ = sender.send(NetworkEvent::LoggedOut);
                }
                Err(error) => send_failure(&sender, error),
            },
        );
    }

    pub fn refresh(&self, user_secret: String) {
        let request = ListSimulationsRequest {
            user_secret,
            admin_request: self.admin_request.clone(),
        };
        let url = self.endpoint("/api/list-simulations");
        let sender = self.event_sender.clone();
        post_json(url, request, move |result| match result {
            Ok(value) => match serde_json::from_str::<ListSimulationsResult>(&value) {
                Ok(value) => {
                    let _ = sender.send(NetworkEvent::Simulations(value));
                }
                Err(error) => {
                    let _ = sender.send(NetworkEvent::Error(error.to_string()));
                }
            },
            Err(error) => send_failure(&sender, error),
        });
    }

    pub fn create(&self, scenario: &ScenarioInfo, user_secret: String) {
        let request = CreateSimulationRequest {
            scenario_identifier: scenario.identifier.clone(),
            scenario_game_identifier: scenario.game_identifier.clone(),
            user_secret,
            admin_request: self.admin_request.clone(),
        };
        let url = self.endpoint("/api/create-simulation");
        let sender = self.event_sender.clone();
        post_json(url, request, move |result| match result {
            Ok(value) => match serde_json::from_str::<CreateSimulationResponse>(&value) {
                Ok(value) => {
                    let _ = sender.send(NetworkEvent::Created(value));
                }
                Err(error) => {
                    let _ = sender.send(NetworkEvent::Error(error.to_string()));
                }
            },
            Err(error) => send_failure(&sender, error),
        });
    }

    pub fn connect(
        &self,
        simulation_id: String,
        client_id: String,
        user_id: String,
        user_secret: String,
    ) {
        let connection_id = self.connection_generation.fetch_add(1, Ordering::SeqCst) + 1;
        close_active_socket();
        let ws_url = self
            .server_url
            .replacen("http://", "ws://", 1)
            .replacen("https://", "wss://", 1)
            .trim_end_matches('/')
            .to_owned()
            + "/ws";
        let socket = match WebSocket::new(&ws_url) {
            Ok(socket) => socket,
            Err(error) => {
                let _ = self
                    .event_sender
                    .send(NetworkEvent::Disconnected(js_error(error)));
                return;
            }
        };
        let connection = ConnectionRequest {
            simulation_id,
            client_id,
            user_id,
            user_secret,
        };
        let envelope = json!({ "type": "ConnectionRequest", "data": connection }).to_string();

        let open_socket = socket.clone();
        let open_sender = self.event_sender.clone();
        let open_generation = self.connection_generation.clone();
        let on_open = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            if open_generation.load(Ordering::SeqCst) != connection_id {
                return;
            }
            match open_socket.send_with_str(&envelope) {
                Ok(()) => {
                    let _ = open_sender.send(NetworkEvent::Connected);
                }
                Err(error) => {
                    let _ = open_sender.send(NetworkEvent::Disconnected(js_error(error)));
                }
            }
        });

        let message_sender = self.event_sender.clone();
        let message_generation = self.connection_generation.clone();
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            if message_generation.load(Ordering::SeqCst) != connection_id {
                return;
            }
            let Some(text) = event.data().as_string() else {
                let _ = message_sender.send(NetworkEvent::Error(
                    "received a non-text WebSocket message".into(),
                ));
                return;
            };
            match serde_json::from_str::<ServerMessage>(&text) {
                Ok(message) => {
                    let _ = message_sender.send(NetworkEvent::Server(message));
                }
                Err(error) => {
                    let _ = message_sender.send(NetworkEvent::Error(format!(
                        "invalid server message: {error}"
                    )));
                }
            }
        });

        let error_sender = self.event_sender.clone();
        let error_generation = self.connection_generation.clone();
        let on_error = Closure::<dyn FnMut(ErrorEvent)>::new(move |event: ErrorEvent| {
            if error_generation.load(Ordering::SeqCst) == connection_id {
                let detail = if event.message().is_empty() {
                    "WebSocket connection error".into()
                } else {
                    event.message()
                };
                let _ = error_sender.send(NetworkEvent::Error(detail));
            }
        });

        let close_sender = self.event_sender.clone();
        let close_generation = self.connection_generation.clone();
        let on_close = Closure::<dyn FnMut(CloseEvent)>::new(move |event: CloseEvent| {
            if close_generation.load(Ordering::SeqCst) == connection_id {
                let reason = if event.reason().is_empty() {
                    "server closed the connection".into()
                } else {
                    event.reason()
                };
                let _ = close_sender.send(NetworkEvent::Disconnected(reason));
            }
        });

        socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        socket.set_onerror(Some(on_error.as_ref().unchecked_ref()));
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        ACTIVE_SOCKET.with(|active| {
            *active.borrow_mut() = Some(WebSocketConnection {
                id: connection_id,
                socket,
                _on_open: on_open,
                _on_message: on_message,
                _on_error: on_error,
                _on_close: on_close,
            });
        });
    }

    pub fn disconnect(&self) {
        self.connection_generation.fetch_add(1, Ordering::SeqCst);
        close_active_socket();
    }

    pub fn send(&self, message_type: &str, data: Value) {
        let message = ClientMessage {
            message_type: message_type.into(),
            data,
            admin_request: self.admin_request.clone(),
        };
        let Ok(text) = serde_json::to_string(&message) else {
            return;
        };
        let sender = self.event_sender.clone();
        let generation = self.connection_generation.load(Ordering::SeqCst);
        ACTIVE_SOCKET.with(|active| {
            let active = active.borrow();
            let Some(connection) = active.as_ref().filter(|socket| socket.id == generation) else {
                return;
            };
            if let Err(error) = connection.socket.send_with_str(&text) {
                let _ = sender.send(NetworkEvent::Error(js_error(error)));
            }
        });
    }

    fn endpoint(&self, path: &str) -> String {
        format!("{}{}", self.server_url.trim_end_matches('/'), path)
    }
}

fn close_active_socket() {
    ACTIVE_SOCKET.with(|active| {
        if let Some(connection) = active.borrow_mut().take() {
            connection.socket.set_onopen(None);
            connection.socket.set_onmessage(None);
            connection.socket.set_onerror(None);
            connection.socket.set_onclose(None);
            let _ = connection.socket.close();
        }
    });
}

enum RequestFailure {
    AuthenticationRequired,
    Other(String),
}

fn get_json(url: String, callback: impl FnOnce(Result<String, RequestFailure>) + 'static) {
    fetch_json(url, "GET", None, callback);
}

fn post_json<T>(
    url: String,
    body: T,
    callback: impl FnOnce(Result<String, RequestFailure>) + 'static,
) where
    T: serde::Serialize + 'static,
{
    let body = match serde_json::to_string(&body) {
        Ok(body) => body,
        Err(error) => {
            callback(Err(RequestFailure::Other(error.to_string())));
            return;
        }
    };
    fetch_json(url, "POST", Some(body), callback);
}

fn fetch_json(
    url: String,
    method: &'static str,
    body: Option<String>,
    callback: impl FnOnce(Result<String, RequestFailure>) + 'static,
) {
    spawn_local(async move {
        let result = async {
            let options = RequestInit::new();
            options.set_method(method);
            if let Some(body) = &body {
                options.set_body(&JsValue::from_str(body));
            }
            let request = Request::new_with_str_and_init(&url, &options)
                .map_err(|error| RequestFailure::Other(js_error(error)))?;
            if body.is_some() {
                request
                    .headers()
                    .set("Content-Type", "application/json")
                    .map_err(|error| RequestFailure::Other(js_error(error)))?;
            }
            let window = web_sys::window()
                .ok_or_else(|| RequestFailure::Other("browser window unavailable".to_owned()))?;
            let response = JsFuture::from(window.fetch_with_request(&request))
                .await
                .map_err(|error| RequestFailure::Other(js_error(error)))?
                .dyn_into::<Response>()
                .map_err(|error| RequestFailure::Other(js_error(error)))?;
            let status = response.status();
            let status_text = response.status_text();
            let body = JsFuture::from(
                response
                    .text()
                    .map_err(|error| RequestFailure::Other(js_error(error)))?,
            )
            .await
            .map_err(|error| RequestFailure::Other(js_error(error)))?
            .as_string()
            .ok_or_else(|| {
                RequestFailure::Other("server returned a non-text response".to_owned())
            })?;
            if status == 401 {
                return Err(RequestFailure::AuthenticationRequired);
            }
            if !(200..300).contains(&status) {
                let message = serde_json::from_str::<Value>(&body)
                    .ok()
                    .and_then(|value| value.get("error")?.as_str().map(str::to_owned))
                    .unwrap_or_else(|| {
                        format!("request failed with status {status} {status_text}")
                    });
                return Err(RequestFailure::Other(message));
            }
            Ok(body)
        }
        .await;
        callback(result);
    });
}

fn send_failure(sender: &Sender<NetworkEvent>, error: RequestFailure) {
    let event = match error {
        RequestFailure::AuthenticationRequired => NetworkEvent::AuthRequired,
        RequestFailure::Other(message) => NetworkEvent::Error(message),
    };
    let _ = sender.send(event);
}

fn js_error(error: JsValue) -> String {
    error
        .as_string()
        .unwrap_or_else(|| format!("browser API error: {error:?}"))
}
