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
                .and_then(|v| v.error_for_status())
                .and_then(|v| v.json::<ListSimulationsResult>());
            match result {
                Ok(value) => {
                    let _ = sender.send(NetworkEvent::Simulations(value));
                }
                Err(error) => {
                    let _ = sender.send(NetworkEvent::Error(error.to_string()));
                }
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
                .and_then(|v| v.error_for_status())
                .and_then(|v| v.json::<CreateSimulationResponse>());
            match result {
                Ok(value) => {
                    let _ = sender.send(NetworkEvent::Created(value));
                }
                Err(error) => {
                    let _ = sender.send(NetworkEvent::Error(error.to_string()));
                }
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

fn set_read_timeout(stream: &mut MaybeTlsStream<TcpStream>, timeout: Option<Duration>) {
    if let MaybeTlsStream::Plain(stream) = stream {
        let _ = stream.set_read_timeout(timeout);
    }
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
