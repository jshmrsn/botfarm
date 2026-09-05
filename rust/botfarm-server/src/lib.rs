pub mod catalog;
pub mod simulation;

use axum::{
    Json, Router,
    extract::{
        Path, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use botfarm_protocol::*;
use futures_util::StreamExt;
use rand::Rng;
use simulation::Simulation;
use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{Mutex, RwLock};
use tower_http::{cors::CorsLayer, services::ServeDir, trace::TraceLayer};

pub type SharedSimulation = Arc<Mutex<Simulation>>;

#[derive(Clone)]
pub struct AppState {
    pub simulations: Arc<RwLock<HashMap<SimulationId, SharedSimulation>>>,
    pub admin_secret: Option<String>,
}

impl AppState {
    pub fn from_env() -> Self {
        Self {
            simulations: Default::default(),
            admin_secret: std::env::var("BOTFARM_ADMIN_SECRET").ok(),
        }
    }

    fn is_admin(&self, request: Option<&AdminRequest>) -> bool {
        match &self.admin_secret {
            None => true,
            Some(expected) => {
                request.and_then(|v| v.server_admin_secret.as_ref()) == Some(expected)
            }
        }
    }
}

#[derive(Debug)]
pub struct ApiError(pub StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

pub fn app(state: AppState, public_dir: PathBuf) -> Router {
    let assets = ServeDir::new(public_dir.join("assets"));
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/api/list-simulations", post(list_simulations))
        .route("/api/create-simulation", post(create_simulation))
        .route("/api/get-simulation-info", post(get_simulation_info))
        .route("/api/terminate-simulation", post(terminate_simulation))
        .route("/api/replay/{simulation_id}", get(get_replay))
        .route("/replay-data/{file_name}", get(get_legacy_replay))
        .route("/ws", get(ws_handler))
        .nest_service("/assets", assets)
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn list_simulations(
    State(state): State<AppState>,
    Json(request): Json<ListSimulationsRequest>,
) -> Json<ListSimulationsResult> {
    let admin = state.is_admin(request.admin_request.as_ref());
    let simulations: Vec<_> = state.simulations.read().await.values().cloned().collect();
    let mut active = Vec::new();
    let mut terminated = Vec::new();
    for simulation in simulations {
        let simulation = simulation.lock().await;
        if simulation.created_by == request.user_secret || admin {
            let info = simulation.info(&request.user_secret);
            if info.is_terminated {
                terminated.push(info);
            } else {
                active.push(info);
            }
        }
    }
    let scenarios = catalog::scenarios()
        .into_iter()
        .filter(|scenario| admin || scenario.identifier == "default-no-agent")
        .collect();
    Json(ListSimulationsResult {
        server_has_admin_secret: state.admin_secret.is_some(),
        simulations: active,
        terminated_simulations: terminated,
        scenarios,
    })
}

async fn create_simulation(
    State(state): State<AppState>,
    Json(request): Json<CreateSimulationRequest>,
) -> Result<Json<CreateSimulationResponse>, ApiError> {
    let scenario = catalog::scenarios()
        .into_iter()
        .find(|v| {
            v.identifier == request.scenario_identifier
                && v.game_identifier == request.scenario_game_identifier
        })
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "scenario not found".into()))?;
    let admin = state.is_admin(request.admin_request.as_ref());
    if scenario.identifier != "default-no-agent" && !admin {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "scenario requires admin access".into(),
        ));
    }
    let id = random_id();
    let simulation = Arc::new(Mutex::new(Simulation::new(
        id.clone(),
        scenario,
        request.user_secret.clone(),
        admin,
    )));
    let info = simulation.lock().await.info(&request.user_secret);
    state
        .simulations
        .write()
        .await
        .insert(id, simulation.clone());
    spawn_ticker(simulation);
    Ok(Json(CreateSimulationResponse {
        simulation_info: info,
    }))
}

async fn get_simulation_info(
    State(state): State<AppState>,
    Json(request): Json<GetSimulationInfoRequest>,
) -> Json<GetSimulationInfoResponse> {
    let simulation = state
        .simulations
        .read()
        .await
        .get(&request.simulation_id)
        .cloned();
    let simulation_info = match simulation {
        Some(v) => Some(v.lock().await.info(&request.user_secret)),
        None => None,
    };
    Json(GetSimulationInfoResponse { simulation_info })
}

async fn terminate_simulation(
    State(state): State<AppState>,
    Json(request): Json<TerminateSimulationRequest>,
) -> Result<Json<TerminateSimulationResult>, ApiError> {
    let simulation = state
        .simulations
        .read()
        .await
        .get(&request.simulation_id)
        .cloned()
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "simulation not found".into()))?;
    let mut simulation = simulation.lock().await;
    if simulation.created_by != request.user_secret
        && !state.is_admin(request.admin_request.as_ref())
    {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "only the owner or admin can terminate this simulation".into(),
        ));
    }
    simulation.is_terminated = true;
    Ok(Json(TerminateSimulationResult { success: true }))
}

async fn get_replay(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ReplayData>, ApiError> {
    let simulation = state
        .simulations
        .read()
        .await
        .get(&id)
        .cloned()
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "simulation not found".into()))?;
    let replay = simulation.lock().await.replay();
    Ok(Json(replay))
}

async fn get_legacy_replay(
    State(state): State<AppState>,
    Path(file_name): Path<String>,
) -> Result<Json<ReplayData>, ApiError> {
    let id = file_name
        .strip_prefix("replay-")
        .and_then(|value| value.strip_suffix(".json"))
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "replay not found".into()))?;
    get_replay(State(state), Path(id.to_owned())).await
}

async fn ws_handler(State(state): State<AppState>, ws: WebSocketUpgrade) -> impl IntoResponse {
    ws.max_message_size(8 * 1024 * 1024)
        .on_upgrade(move |socket| handle_socket(state, socket))
}

async fn handle_socket(state: AppState, mut socket: WebSocket) {
    let Some(Ok(Message::Text(text))) = socket.next().await else {
        return;
    };
    let Ok(message) = serde_json::from_str::<ClientMessage>(&text) else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    if message.message_type != "ConnectionRequest" {
        let _ = socket.send(Message::Close(None)).await;
        return;
    }
    let Ok(connection) = serde_json::from_value::<ConnectionRequest>(message.data) else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    let Some(simulation) = state
        .simulations
        .read()
        .await
        .get(&connection.simulation_id)
        .cloned()
    else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    let client_id = connection.client_id.clone();
    let mut receiver = {
        let mut simulation = simulation.lock().await;
        simulation.connect(connection);
        let snapshot = ServerMessage::SimulationSnapshotWebSocketMessage {
            simulation_data: simulation.snapshot(),
        };
        if socket
            .send(Message::Text(
                serde_json::to_string(&snapshot).unwrap().into(),
            ))
            .await
            .is_err()
        {
            return;
        }
        simulation.events.subscribe()
    };
    loop {
        tokio::select! {
            incoming = socket.next() => match incoming {
                Some(Ok(Message::Text(text))) => if let Ok(message) = serde_json::from_str::<ClientMessage>(&text) {
                    let mut simulation = simulation.lock().await;
                    if let Err(error) = simulation.handle_message(&client_id, message) { simulation.alert(error); }
                },
                Some(Ok(Message::Ping(value))) => { if socket.send(Message::Pong(value)).await.is_err() { break; } },
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
            outgoing = receiver.recv() => match outgoing {
                Ok(text) => if socket.send(Message::Text(text.into())).await.is_err() { break; },
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let snapshot = { let simulation = simulation.lock().await; ServerMessage::SimulationSnapshotWebSocketMessage { simulation_data: simulation.snapshot() } };
                    if socket.send(Message::Text(serde_json::to_string(&snapshot).unwrap().into())).await.is_err() { break; }
                },
                Err(_) => break,
            }
        }
    }
    simulation.lock().await.disconnect(&client_id);
}

fn spawn_ticker(simulation: SharedSimulation) {
    let endpoint = std::env::var("BOTFARM_AGENT_SERVER_ENDPOINT")
        .unwrap_or_else(|_| "http://127.0.0.1:5002".into());
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("valid HTTP client configuration");
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(100));
        let mut previous = tokio::time::Instant::now();
        let mut agent_tick = 0_u8;
        loop {
            interval.tick().await;
            let now = tokio::time::Instant::now();
            let delta = (now - previous).as_secs_f64();
            previous = now;
            let mut simulation_guard = simulation.lock().await;
            if simulation_guard.is_terminated {
                break;
            }
            simulation_guard.tick(delta.min(0.5));
            agent_tick = agent_tick.wrapping_add(1);
            let agent_requests = if agent_tick.is_multiple_of(10) {
                simulation_guard.take_agent_sync_requests()
            } else {
                Vec::new()
            };
            drop(simulation_guard);
            for (agent_id, request) in agent_requests {
                let simulation = simulation.clone();
                let client = client.clone();
                let url = format!("{endpoint}/api/sync");
                tokio::spawn(async move {
                    let result = async {
                        client
                            .post(url)
                            .json(&request)
                            .send()
                            .await?
                            .error_for_status()?
                            .json::<serde_json::Value>()
                            .await
                    }
                    .await;
                    let mut simulation = simulation.lock().await;
                    match result {
                        Ok(response) => simulation.apply_agent_sync_response(&agent_id, response),
                        Err(error) => simulation.agent_sync_error(&agent_id, &error.to_string()),
                    }
                });
            }
        }
    });
}

fn random_id() -> String {
    format!("{:08X}", rand::rng().random::<u32>())
}
