pub mod auth;
pub mod catalog;
pub mod config;
pub mod mail;
pub mod simulation;
pub mod storage;

use axum::{
    Json, Router,
    extract::{
        ConnectInfo, FromRequestParts, Path, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use botfarm_protocol::*;
use config::{MailMode, ServerConfig};
use futures_util::StreamExt;
use mail::{DevelopmentMailDelivery, MailDelivery, ResendMailDelivery};
use rand::Rng;
use simulation::Simulation;
use std::{
    collections::HashMap, convert::Infallible, net::SocketAddr, path::PathBuf, sync::Arc,
    time::Duration,
};
use storage::Database;
use tokio::sync::{Mutex, RwLock};
use tower_http::{cors::CorsLayer, services::ServeDir, trace::TraceLayer};

pub type SharedSimulation = Arc<Mutex<Simulation>>;

#[derive(Clone)]
pub struct AppState {
    pub simulations: Arc<RwLock<HashMap<SimulationId, SharedSimulation>>>,
    pub admin_secret: Option<String>,
    pub auth: auth::AuthService,
    pub database: Database,
    pub authentication_required: bool,
    pub trust_proxy_headers: bool,
}

impl AppState {
    pub async fn from_config(config: ServerConfig) -> anyhow::Result<Self> {
        let mail: Arc<dyn MailDelivery> = match config.mail_mode {
            MailMode::Development => Arc::new(DevelopmentMailDelivery),
            MailMode::Resend => Arc::new(ResendMailDelivery::new(&config)?),
        };
        Self::new(config, mail).await
    }

    pub async fn new(config: ServerConfig, mail: Arc<dyn MailDelivery>) -> anyhow::Result<Self> {
        let database = Database::connect(&config.database_url).await?;
        database.migrate().await?;
        let authentication_required = config.authentication_required;
        let trust_proxy_headers = config.trust_proxy_headers;
        let config = Arc::new(config);
        let auth = auth::AuthService::new(database.clone(), config, mail);
        Ok(Self {
            simulations: Default::default(),
            admin_secret: std::env::var("BOTFARM_ADMIN_SECRET").ok(),
            auth,
            database,
            authentication_required,
            trust_proxy_headers,
        })
    }

    fn is_admin(&self, request: Option<&AdminRequest>) -> bool {
        match &self.admin_secret {
            None => !self.authentication_required,
            Some(expected) => {
                request.and_then(|v| v.server_admin_secret.as_ref()) == Some(expected)
            }
        }
    }

    async fn resolve_identity(
        &self,
        user_secret: &str,
        anonymous_user_id: Option<&str>,
    ) -> Result<ResolvedIdentity, ApiError> {
        match self.auth.authenticate(user_secret).await {
            Ok(principal) => Ok(ResolvedIdentity {
                owner_key: principal.user_id.clone(),
                user_id: principal.user_id,
                session_token: Some(user_secret.to_owned()),
            }),
            Err(error) if self.authentication_required => Err(error.into()),
            Err(_) => Ok(ResolvedIdentity {
                owner_key: user_secret.to_owned(),
                user_id: anonymous_user_id.unwrap_or(user_secret).to_owned(),
                session_token: None,
            }),
        }
    }
}

struct ResolvedIdentity {
    owner_key: String,
    user_id: String,
    session_token: Option<String>,
}

struct SourceAddress(String);

impl FromRequestParts<AppState> for SourceAddress {
    type Rejection = Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let forwarded = state.trust_proxy_headers.then(|| {
            parts
                .headers
                .get("x-forwarded-for")?
                .to_str()
                .ok()?
                .split(',')
                .next()?
                .trim()
                .parse::<std::net::IpAddr>()
                .ok()
                .map(|address| address.to_string())
        });
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|address| address.0.ip().to_string());
        Ok(Self(
            forwarded
                .flatten()
                .or(peer)
                .unwrap_or_else(|| "unknown".into()),
        ))
    }
}

#[derive(Debug)]
pub struct ApiError(pub StatusCode, pub String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let code = match self.0 {
            StatusCode::UNAUTHORIZED => "authentication_required",
            StatusCode::TOO_MANY_REQUESTS => "rate_limited",
            StatusCode::BAD_REQUEST => "invalid_request",
            StatusCode::FORBIDDEN => "permission_denied",
            StatusCode::NOT_FOUND => "not_found",
            _ => "request_failed",
        };
        (
            self.0,
            Json(serde_json::json!({ "code": code, "error": self.1 })),
        )
            .into_response()
    }
}

impl From<auth::AuthError> for ApiError {
    fn from(error: auth::AuthError) -> Self {
        match error {
            auth::AuthError::AuthenticationRequired | auth::AuthError::InvalidSession => {
                Self(StatusCode::UNAUTHORIZED, error.to_string())
            }
            auth::AuthError::InvalidRequest(_) => Self(StatusCode::BAD_REQUEST, error.to_string()),
            auth::AuthError::RateLimited => Self(StatusCode::TOO_MANY_REQUESTS, error.to_string()),
            auth::AuthError::Internal(source) => {
                tracing::error!(error = ?source, "authentication request failed internally");
                Self(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "the service could not complete the request".into(),
                )
            }
        }
    }
}

pub fn app(state: AppState, public_dir: PathBuf) -> Router {
    let assets = ServeDir::new(public_dir.join("assets"));
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/health/live", get(|| async { "ok" }))
        .route("/health/ready", get(readiness))
        .route("/api/auth/config", get(auth_config))
        .route("/api/auth/request-code", post(request_login_code))
        .route("/api/auth/verify-code", post(verify_login_code))
        .route("/api/auth/logout", post(logout))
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

async fn readiness(State(state): State<AppState>) -> Result<&'static str, StatusCode> {
    state
        .database
        .health()
        .await
        .map(|()| "ok")
        .map_err(|error| {
            tracing::error!(?error, "database readiness check failed");
            StatusCode::SERVICE_UNAVAILABLE
        })
}

async fn auth_config(State(state): State<AppState>) -> Json<AuthConfigResponse> {
    Json(AuthConfigResponse {
        authentication_required: state.authentication_required,
    })
}

async fn request_login_code(
    State(state): State<AppState>,
    SourceAddress(source): SourceAddress,
    Json(request): Json<RequestLoginCodeRequest>,
) -> Result<Json<AcceptedResponse>, ApiError> {
    state.auth.request_code(&request.email, &source).await?;
    Ok(Json(AcceptedResponse { accepted: true }))
}

async fn verify_login_code(
    State(state): State<AppState>,
    Json(request): Json<VerifyLoginCodeRequest>,
) -> Result<Json<AuthSessionResponse>, ApiError> {
    let session = state
        .auth
        .verify_code(&request.email, &request.code)
        .await?;
    Ok(Json(AuthSessionResponse {
        user_id: session.principal.user_id,
        user_secret: session.token,
        email: session.principal.email,
        expires_at_unix_time: session.expires_at_millis as f64 / 1_000.0,
    }))
}

async fn logout(
    State(state): State<AppState>,
    Json(request): Json<LogoutRequest>,
) -> Result<Json<AcceptedResponse>, ApiError> {
    state.auth.logout(&request.user_secret).await?;
    Ok(Json(AcceptedResponse { accepted: true }))
}

async fn authorize_headers_if_required(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<(), ApiError> {
    if !state.authentication_required {
        return Ok(());
    }
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .filter(|value| !value.is_empty())
        .ok_or_else(|| auth::AuthError::AuthenticationRequired)?;
    state.auth.authenticate(token).await?;
    Ok(())
}

async fn list_simulations(
    State(state): State<AppState>,
    Json(request): Json<ListSimulationsRequest>,
) -> Result<Json<ListSimulationsResult>, ApiError> {
    let identity = state.resolve_identity(&request.user_secret, None).await?;
    let admin = state.is_admin(request.admin_request.as_ref());
    let simulations: Vec<_> = state.simulations.read().await.values().cloned().collect();
    let mut active = Vec::new();
    let mut terminated = Vec::new();
    for simulation in simulations {
        let simulation = simulation.lock().await;
        if simulation.created_by == identity.owner_key || admin {
            let info = simulation.info(&identity.owner_key);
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
    Ok(Json(ListSimulationsResult {
        server_has_admin_secret: state.admin_secret.is_some(),
        simulations: active,
        terminated_simulations: terminated,
        scenarios,
    }))
}

async fn create_simulation(
    State(state): State<AppState>,
    Json(request): Json<CreateSimulationRequest>,
) -> Result<Json<CreateSimulationResponse>, ApiError> {
    let identity = state.resolve_identity(&request.user_secret, None).await?;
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
        identity.owner_key.clone(),
        admin,
    )));
    let info = simulation.lock().await.info(&identity.owner_key);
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
) -> Result<Json<GetSimulationInfoResponse>, ApiError> {
    let identity = state.resolve_identity(&request.user_secret, None).await?;
    let simulation = state
        .simulations
        .read()
        .await
        .get(&request.simulation_id)
        .cloned();
    let simulation_info = match simulation {
        Some(v) => Some(v.lock().await.info(&identity.owner_key)),
        None => None,
    };
    Ok(Json(GetSimulationInfoResponse { simulation_info }))
}

async fn terminate_simulation(
    State(state): State<AppState>,
    Json(request): Json<TerminateSimulationRequest>,
) -> Result<Json<TerminateSimulationResult>, ApiError> {
    let identity = state.resolve_identity(&request.user_secret, None).await?;
    let simulation = state
        .simulations
        .read()
        .await
        .get(&request.simulation_id)
        .cloned()
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "simulation not found".into()))?;
    let mut simulation = simulation.lock().await;
    if simulation.created_by != identity.owner_key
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
    headers: HeaderMap,
) -> Result<Json<ReplayData>, ApiError> {
    authorize_headers_if_required(&state, &headers).await?;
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
    headers: HeaderMap,
) -> Result<Json<ReplayData>, ApiError> {
    let id = file_name
        .strip_prefix("replay-")
        .and_then(|value| value.strip_suffix(".json"))
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "replay not found".into()))?;
    get_replay(State(state), Path(id.to_owned()), headers).await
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
    let Ok(identity) = state
        .resolve_identity(&connection.user_secret, Some(&connection.user_id))
        .await
    else {
        let _ = socket.send(Message::Close(None)).await;
        return;
    };
    let connection = ConnectionRequest {
        user_id: identity.user_id,
        user_secret: identity.owner_key,
        ..connection
    };
    let session_token = identity.session_token;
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
        if simulation.clients.contains_key(&client_id) {
            return;
        }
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
            simulation.disconnect(&client_id);
            return;
        }
        simulation.events.subscribe()
    };
    let mut auth_check = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(60),
        Duration::from_secs(60),
    );
    loop {
        tokio::select! {
            incoming = socket.next() => match incoming {
                Some(Ok(Message::Text(text))) => if let Ok(message) = serde_json::from_str::<ClientMessage>(&text) {
                    let result = simulation.lock().await.handle_message(&client_id, message);
                    if let Err(message) = result {
                        let alert = ServerMessage::AlertWebSocketMessage { message, mode: "Alert".into() };
                        if socket.send(Message::Text(serde_json::to_string(&alert).unwrap().into())).await.is_err() { break; }
                    }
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
            },
            _ = auth_check.tick(), if session_token.is_some() => {
                if state.auth.authenticate(session_token.as_deref().unwrap_or_default()).await.is_err() {
                    break;
                }
            },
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

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt as _;
    use mail::RecordingMailDelivery;
    use tower::ServiceExt as _;

    async fn authenticated_app() -> (Router, AppState, RecordingMailDelivery) {
        let config = ServerConfig::for_test("sqlite::memory:".into(), [11; 32]);
        let mail = RecordingMailDelivery::default();
        let state = AppState::new(config, Arc::new(mail.clone())).await.unwrap();
        (
            app(state.clone(), PathBuf::from("client/public")),
            state,
            mail,
        )
    }

    #[tokio::test]
    async fn protected_simulation_routes_require_a_valid_login_session() {
        let (application, _, _) = authenticated_app().await;
        let response = application
            .oneshot(
                Request::post("/api/list-simulations")
                    .header("content-type", "application/json")
                    .body(Body::from(r#"{"userSecret":""}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap()["code"],
            "authentication_required"
        );
    }

    #[tokio::test]
    async fn verified_session_can_create_and_list_its_simulation() {
        let (application, state, mail) = authenticated_app().await;
        state
            .auth
            .request_code("player@example.com", "test")
            .await
            .unwrap();
        let code = mail.messages().pop().unwrap().code;
        let session = state
            .auth
            .verify_code("player@example.com", &code)
            .await
            .unwrap();
        let resolved = state
            .resolve_identity(&session.token, Some("spoofed-user"))
            .await
            .unwrap();
        assert_eq!(resolved.user_id, session.principal.user_id);

        let create = CreateSimulationRequest {
            scenario_identifier: "default-no-agent".into(),
            scenario_game_identifier: "game".into(),
            user_secret: session.token.clone(),
            admin_request: None,
        };
        let response = application
            .clone()
            .oneshot(
                Request::post("/api/create-simulation")
                    .header("content-type", "application/json")
                    .body(Body::from(serde_json::to_vec(&create).unwrap()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let response = application
            .oneshot(
                Request::post("/api/list-simulations")
                    .header("content-type", "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&ListSimulationsRequest {
                            user_secret: session.token,
                            admin_request: None,
                        })
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let result: ListSimulationsResult = serde_json::from_slice(&body).unwrap();
        assert_eq!(result.simulations.len(), 1);
        assert!(result.simulations[0].belongs_to_user);
        assert_eq!(result.scenarios.len(), 1);
        assert_eq!(result.scenarios[0].identifier, "default-no-agent");
    }
}
