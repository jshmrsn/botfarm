use botfarm_protocol::*;
use crossbeam_channel::{Receiver, Sender, unbounded};
use serde_json::{Value, json};
use std::{
    net::TcpStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::Duration,
};
use tungstenite::{Message, stream::MaybeTlsStream};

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

enum SocketCommand {
    Send(String),
    Disconnect,
}

struct SocketConnection {
    id: u64,
    sender: Sender<SocketCommand>,
}

#[derive(Clone)]
pub struct NetworkClient {
    server_url: String,
    admin_request: Option<AdminRequest>,
    incoming: Receiver<NetworkEvent>,
    event_sender: Sender<NetworkEvent>,
    socket_connection: Arc<Mutex<Option<SocketConnection>>>,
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
            socket_connection: Default::default(),
            connection_generation: Default::default(),
        }
    }

    pub fn events(&self) -> &Receiver<NetworkEvent> {
        &self.incoming
    }

    pub fn load_auth_config(&self) {
        let url = format!("{}/api/auth/config", self.server_url);
        let sender = self.event_sender.clone();
        thread::spawn(move || {
            match reqwest::blocking::get(url)
                .map_err(|error| RequestFailure::Other(error.to_string()))
                .and_then(decode_response::<AuthConfigResponse>)
            {
                Ok(value) => {
                    let _ = sender.send(NetworkEvent::AuthConfig(value));
                }
                Err(error) => send_failure(&sender, error),
            }
        });
    }

    pub fn request_login_code(&self, email: String) {
        let url = format!("{}/api/auth/request-code", self.server_url);
        let sender = self.event_sender.clone();
        thread::spawn(move || {
            let result = reqwest::blocking::Client::new()
                .post(url)
                .json(&RequestLoginCodeRequest { email })
                .send()
                .map_err(|error| RequestFailure::Other(error.to_string()))
                .and_then(decode_response::<AcceptedResponse>);
            match result {
                Ok(_) => {
                    let _ = sender.send(NetworkEvent::LoginCodeRequested);
                }
                Err(error) => send_failure(&sender, error),
            }
        });
    }

    pub fn verify_login_code(&self, email: String, code: String) {
        let url = format!("{}/api/auth/verify-code", self.server_url);
        let sender = self.event_sender.clone();
        thread::spawn(move || {
            let result = reqwest::blocking::Client::new()
                .post(url)
                .json(&VerifyLoginCodeRequest { email, code })
                .send()
                .map_err(|error| RequestFailure::Other(error.to_string()))
                .and_then(decode_response::<AuthSessionResponse>);
            match result {
                Ok(session) => {
                    let _ = sender.send(NetworkEvent::Authenticated(session));
                }
                Err(error) => send_failure(&sender, error),
            }
        });
    }

    pub fn logout(&self, user_secret: String) {
        self.disconnect();
        let url = format!("{}/api/auth/logout", self.server_url);
        let sender = self.event_sender.clone();
        thread::spawn(move || {
            let result = reqwest::blocking::Client::new()
                .post(url)
                .json(&LogoutRequest { user_secret })
                .send()
                .map_err(|error| RequestFailure::Other(error.to_string()))
                .and_then(decode_response::<AcceptedResponse>);
            match result {
                Ok(_) | Err(RequestFailure::AuthenticationRequired) => {
                    let _ = sender.send(NetworkEvent::LoggedOut);
                }
                Err(error) => send_failure(&sender, error),
            }
        });
    }

    pub fn refresh(&self, user_secret: String) {
        let url = format!("{}/api/list-simulations", self.server_url);
        let sender = self.event_sender.clone();
        let admin_request = self.admin_request.clone();
        thread::spawn(move || {
            let result = reqwest::blocking::Client::new()
                .post(url)
                .json(&ListSimulationsRequest {
                    user_secret,
                    admin_request,
                })
                .send()
                .map_err(|error| RequestFailure::Other(error.to_string()))
                .and_then(decode_response::<ListSimulationsResult>);
            match result {
                Ok(value) => {
                    let _ = sender.send(NetworkEvent::Simulations(value));
                }
                Err(error) => send_failure(&sender, error),
            }
        });
    }

    pub fn create(&self, scenario: &ScenarioInfo, user_secret: String) {
        let url = format!("{}/api/create-simulation", self.server_url);
        let request = CreateSimulationRequest {
            scenario_identifier: scenario.identifier.clone(),
            scenario_game_identifier: scenario.game_identifier.clone(),
            user_secret,
            admin_request: self.admin_request.clone(),
        };
        let sender = self.event_sender.clone();
        thread::spawn(move || {
            let result = reqwest::blocking::Client::new()
                .post(url)
                .json(&request)
                .send()
                .map_err(|error| RequestFailure::Other(error.to_string()))
                .and_then(decode_response::<CreateSimulationResponse>);
            match result {
                Ok(value) => {
                    let _ = sender.send(NetworkEvent::Created(value));
                }
                Err(error) => send_failure(&sender, error),
            }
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
        if let Some(connection) = self
            .socket_connection
            .lock()
            .expect("socket connection mutex poisoned")
            .take()
        {
            let _ = connection.sender.send(SocketCommand::Disconnect);
        }
        let ws_url = self
            .server_url
            .replacen("http://", "ws://", 1)
            .replacen("https://", "wss://", 1)
            + "/ws";
        let events = self.event_sender.clone();
        let socket_slot = self.socket_connection.clone();
        let connection_generation = self.connection_generation.clone();
        thread::spawn(move || {
            let (mut socket, _) = match tungstenite::connect(&ws_url) {
                Ok(value) => value,
                Err(error) => {
                    let _ = events.send(NetworkEvent::Disconnected(error.to_string()));
                    return;
                }
            };
            if connection_generation.load(Ordering::SeqCst) != connection_id {
                let _ = socket.close(None);
                return;
            }
            set_read_timeout(socket.get_mut(), Some(Duration::from_millis(25)));
            let connection = ConnectionRequest {
                simulation_id,
                client_id,
                user_id,
                user_secret,
            };
            let envelope = json!({ "type": "ConnectionRequest", "data": connection });
            if let Err(error) = socket.send(Message::Text(envelope.to_string().into())) {
                let _ = events.send(NetworkEvent::Disconnected(error.to_string()));
                return;
            }
            let (outgoing, outgoing_receiver) = unbounded();
            let mut slot = socket_slot
                .lock()
                .expect("socket connection mutex poisoned");
            if connection_generation.load(Ordering::SeqCst) != connection_id {
                drop(slot);
                let _ = socket.close(None);
                return;
            }
            *slot = Some(SocketConnection {
                id: connection_id,
                sender: outgoing,
            });
            drop(slot);
            let _ = events.send(NetworkEvent::Connected);
            'connection: loop {
                while let Ok(command) = outgoing_receiver.try_recv() {
                    match command {
                        SocketCommand::Send(text) => {
                            if let Err(error) = socket.send(Message::Text(text.into())) {
                                let _ = events.send(NetworkEvent::Disconnected(error.to_string()));
                                break 'connection;
                            }
                        }
                        SocketCommand::Disconnect => {
                            let _ = socket.close(None);
                            break 'connection;
                        }
                    }
                }
                match socket.read() {
                    Ok(Message::Text(text)) => match serde_json::from_str::<ServerMessage>(&text) {
                        Ok(message) => {
                            let _ = events.send(NetworkEvent::Server(message));
                        }
                        Err(error) => {
                            let _ = events.send(NetworkEvent::Error(format!(
                                "invalid server message: {error}"
                            )));
                        }
                    },
                    Ok(Message::Ping(value)) => {
                        let _ = socket.send(Message::Pong(value));
                    }
                    Ok(Message::Close(_)) => {
                        let _ = events.send(NetworkEvent::Disconnected(
                            "server closed the connection".into(),
                        ));
                        break;
                    }
                    Err(tungstenite::Error::Io(error))
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(error) => {
                        let _ = events.send(NetworkEvent::Disconnected(error.to_string()));
                        break;
                    }
                    _ => {}
                }
            }
            let mut slot = socket_slot
                .lock()
                .expect("socket connection mutex poisoned");
            if slot
                .as_ref()
                .is_some_and(|connection| connection.id == connection_id)
            {
                *slot = None;
            }
        });
    }

    pub fn disconnect(&self) {
        self.connection_generation.fetch_add(1, Ordering::SeqCst);
        if let Some(connection) = self
            .socket_connection
            .lock()
            .expect("socket connection mutex poisoned")
            .take()
        {
            let _ = connection.sender.send(SocketCommand::Disconnect);
        }
    }

    pub fn send(&self, message_type: &str, data: Value) {
        let message = ClientMessage {
            message_type: message_type.into(),
            data,
            admin_request: self.admin_request.clone(),
        };
        if let Ok(text) = serde_json::to_string(&message)
            && let Some(connection) = self
                .socket_connection
                .lock()
                .expect("socket connection mutex poisoned")
                .as_ref()
        {
            let _ = connection.sender.send(SocketCommand::Send(text));
        }
    }
}

enum RequestFailure {
    AuthenticationRequired,
    Other(String),
}

fn decode_response<T: serde::de::DeserializeOwned>(
    response: reqwest::blocking::Response,
) -> Result<T, RequestFailure> {
    let status = response.status();
    let body = response
        .text()
        .map_err(|error| RequestFailure::Other(error.to_string()))?;
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(RequestFailure::AuthenticationRequired);
    }
    if !status.is_success() {
        let message = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|value| value.get("error")?.as_str().map(str::to_owned))
            .unwrap_or_else(|| format!("request failed with status {status}"));
        return Err(RequestFailure::Other(message));
    }
    serde_json::from_str(&body).map_err(|error| RequestFailure::Other(error.to_string()))
}

fn send_failure(sender: &Sender<NetworkEvent>, error: RequestFailure) {
    let event = match error {
        RequestFailure::AuthenticationRequired => NetworkEvent::AuthRequired,
        RequestFailure::Other(message) => NetworkEvent::Error(message),
    };
    let _ = sender.send(event);
}

fn set_read_timeout(stream: &mut MaybeTlsStream<TcpStream>, timeout: Option<Duration>) {
    let tcp = match stream {
        MaybeTlsStream::Plain(tcp) => tcp,
        MaybeTlsStream::Rustls(tls) => &mut tls.sock,
        _ => return,
    };
    let _ = tcp.set_read_timeout(timeout);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disconnect_invalidates_and_closes_the_active_connection() {
        let client = NetworkClient::new("http://127.0.0.1:5001".into());
        let (sender, receiver) = unbounded();
        *client
            .socket_connection
            .lock()
            .expect("socket connection mutex poisoned") = Some(SocketConnection { id: 1, sender });

        client.disconnect();

        assert!(matches!(receiver.try_recv(), Ok(SocketCommand::Disconnect)));
        assert!(
            client
                .socket_connection
                .lock()
                .expect("socket connection mutex poisoned")
                .is_none()
        );
        assert_eq!(client.connection_generation.load(Ordering::SeqCst), 1);
    }
}
