mod openai;
mod prompt;
mod types;

use anyhow::{Context, bail};
use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use openai::create_decision;
use prompt::{AgentMemory, build_prompt, decision_summary, validate_actions};
use rand::{Rng, distr::Alphanumeric};
use serde_json::{Map, Value};
use std::{collections::HashMap, net::SocketAddr, sync::Arc, time::Duration};
use tokio::sync::Mutex;
use tower_http::{cors::CorsLayer, trace::TraceLayer};
use tracing::warn;
use types::{
    AgentStatus, AgentSyncOutput, AgentSyncRequest, AgentSyncResponse, ModelActionKind,
    PromptResultInfo, PromptUsageInfo, RunningPromptInfo, legacy_action,
};

const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
const DEFAULT_MODEL: &str = "gpt-5.6-luna";

#[derive(Clone)]
pub struct AgentConfig {
    pub bind: SocketAddr,
    pub model: String,
    api_key: Option<String>,
    responses_endpoint: String,
    reasoning_effort: String,
    cooldown: Duration,
    request_timeout: Duration,
    max_output_tokens: u64,
    input_cost_per_million: f64,
    output_cost_per_million: f64,
}

impl AgentConfig {
    pub fn from_env() -> anyhow::Result<Self> {
        let bind = match std::env::var("BOTFARM_AGENT_BIND") {
            Ok(bind) => bind,
            Err(_) => format!(
                "127.0.0.1:{}",
                std::env::var("BOTFARM_AGENT_SERVER_PORT").unwrap_or_else(|_| "5002".into())
            ),
        }
        .parse()
        .context("invalid BOTFARM_AGENT_BIND or BOTFARM_AGENT_SERVER_PORT")?;
        let base_url = std::env::var("BOTFARM_OPENAI_BASE_URL")
            .unwrap_or_else(|_| DEFAULT_OPENAI_BASE_URL.into());
        let reasoning_effort =
            std::env::var("BOTFARM_OPENAI_REASONING_EFFORT").unwrap_or_else(|_| "low".into());
        if !["none", "low", "medium", "high", "xhigh", "max"].contains(&reasoning_effort.as_str()) {
            bail!("BOTFARM_OPENAI_REASONING_EFFORT must be none, low, medium, high, xhigh, or max");
        }

        let model = std::env::var("BOTFARM_OPENAI_MODEL").unwrap_or_else(|_| DEFAULT_MODEL.into());
        let (default_input_cost, default_output_cost) = if model == DEFAULT_MODEL {
            (0.20, 1.20)
        } else {
            (0.0, 0.0)
        };

        Ok(Self {
            bind,
            model,
            api_key: non_empty_env("BOTFARM_OPENAI_API_KEY"),
            responses_endpoint: responses_endpoint(&base_url),
            reasoning_effort,
            cooldown: Duration::from_secs_f64(number_env("BOTFARM_AGENT_COOLDOWN_SECONDS", 5.0)?),
            request_timeout: Duration::from_secs_f64(number_env(
                "BOTFARM_OPENAI_TIMEOUT_SECONDS",
                120.0,
            )?),
            max_output_tokens: integer_env("BOTFARM_OPENAI_MAX_OUTPUT_TOKENS", 1_200)?,
            input_cost_per_million: number_env(
                "BOTFARM_OPENAI_INPUT_COST_PER_MILLION",
                default_input_cost,
            )?,
            output_cost_per_million: number_env(
                "BOTFARM_OPENAI_OUTPUT_COST_PER_MILLION",
                default_output_cost,
            )?,
        })
    }
}

#[derive(Clone)]
pub struct AppState {
    config: AgentConfig,
    client: reqwest::Client,
    agents: Arc<Mutex<HashMap<String, Arc<Mutex<AgentMemory>>>>>,
}

impl AppState {
    pub fn new(config: AgentConfig) -> anyhow::Result<Self> {
        let client = reqwest::Client::builder()
            .timeout(config.request_timeout)
            .user_agent(concat!("botfarm-agent/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("failed to construct OpenAI HTTP client")?;
        Ok(Self {
            config,
            client,
            agents: Default::default(),
        })
    }
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/", get(|| async { "Botfarm Rust Agent Server" }))
        .route("/health", get(|| async { "ok" }))
        .route("/api/sync", post(sync))
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn sync(
    State(state): State<AppState>,
    Json(request): Json<AgentSyncRequest>,
) -> Json<AgentSyncResponse> {
    Json(run_sync(&state, request).await)
}

async fn run_sync(state: &AppState, request: AgentSyncRequest) -> AgentSyncResponse {
    let Some(api_key) = state.config.api_key.as_deref() else {
        return AgentSyncResponse::error(
            AgentStatus::Error,
            "BOTFARM_OPENAI_API_KEY is not configured for the Rust agent server",
        );
    };
    let input = &request.input;
    let Some(agent_key) = agent_key(input) else {
        return AgentSyncResponse::error(
            AgentStatus::Error,
            "agent sync input is missing simulationId, agentId, or agentType",
        );
    };
    let memory = {
        let mut agents = state.agents.lock().await;
        agents
            .entry(agent_key)
            .or_insert_with(|| Arc::new(Mutex::new(AgentMemory::from_input(input))))
            .clone()
    };
    let prompt = {
        let mut memory = memory.lock().await;
        if memory
            .last_prompt_at
            .is_some_and(|last| last.elapsed() < state.config.cooldown)
        {
            return AgentSyncResponse::empty();
        }
        memory.last_prompt_at = Some(std::time::Instant::now());
        build_prompt(input, &memory)
    };
    let prompt_id = short_id("prompt");

    let completion = match create_decision(
        &state.client,
        &state.config.responses_endpoint,
        api_key,
        &state.config.model,
        &state.config.reasoning_effort,
        &prompt,
        state.config.max_output_tokens,
    )
    .await
    {
        Ok(completion) => completion,
        Err(error) => {
            warn!(error = %error, "agent decision request failed");
            return AgentSyncResponse::error(
                if error.rate_limited {
                    AgentStatus::RateLimited
                } else {
                    AgentStatus::Error
                },
                error.message,
            );
        }
    };

    let (actions, rejected) = validate_actions(input, completion.decision.actions);
    {
        let mut memory = memory.lock().await;
        for action in &actions {
            if matches!(action.kind, ModelActionKind::RecordThought)
                && let Some(thought) = action.message.as_deref()
            {
                memory.remember(thought);
            }
            memory.note_decision(decision_summary(action));
        }
    }
    let actions = actions
        .iter()
        .map(|action| legacy_action(action, short_id("action")))
        .collect();
    let mut debug_info = Map::new();
    debug_info.insert("Model".into(), Value::String(state.config.model.clone()));
    if !rejected.is_empty() {
        debug_info.insert(
            "Rejected Actions".into(),
            Value::String(rejected.join("\n")),
        );
    }
    let usage = completion.usage;

    AgentSyncResponse {
        outputs: vec![AgentSyncOutput {
            agent_status: Some(AgentStatus::Idle),
            debug_info_by_key: Some(debug_info),
            started_running_prompt: Some(RunningPromptInfo {
                prompt,
                prompt_id: prompt_id.clone(),
                description: "Rust agent logic".into(),
                input_tokens: usage.input,
            }),
            prompt_result: Some(PromptResultInfo {
                response: completion.raw_text,
                prompt_id,
                description: "Rust agent logic".into(),
                completion_tokens: usage.output,
            }),
            actions: Some(actions),
            prompt_usages: vec![PromptUsageInfo::new(
                state.config.model.clone(),
                usage,
                state.config.input_cost_per_million,
                state.config.output_cost_per_million,
            )],
            error: None,
        }],
    }
}

fn agent_key(input: &Value) -> Option<String> {
    let simulation = input.get("simulationId")?.as_str()?;
    let agent = input.get("agentId")?.as_str()?;
    let agent_type = input.get("agentType")?.as_str()?;
    Some(format!("{simulation}\u{1f}{agent}\u{1f}{agent_type}"))
}

fn responses_endpoint(base_url: &str) -> String {
    let base_url = base_url.trim_end_matches('/');
    if base_url.ends_with("/responses") {
        base_url.into()
    } else {
        format!("{base_url}/responses")
    }
}

fn non_empty_env(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn number_env(key: &str, default: f64) -> anyhow::Result<f64> {
    let value = match std::env::var(key) {
        Ok(value) => value.parse().with_context(|| format!("invalid {key}"))?,
        Err(_) => default,
    };
    if !value.is_finite() || value < 0.0 {
        bail!("{key} must be a finite non-negative number");
    }
    Ok(value)
}

fn integer_env(key: &str, default: u64) -> anyhow::Result<u64> {
    match std::env::var(key) {
        Ok(value) => value.parse().with_context(|| format!("invalid {key}")),
        Err(_) => Ok(default),
    }
}

fn short_id(prefix: &str) -> String {
    let suffix: String = rand::rng()
        .sample_iter(&Alphanumeric)
        .take(12)
        .map(char::from)
        .collect();
    format!("{prefix}-{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::{Request, StatusCode},
    };
    use serde_json::json;
    use tower::ServiceExt;

    fn test_config(api_key: Option<&str>, endpoint: String) -> AgentConfig {
        AgentConfig {
            bind: "127.0.0.1:0".parse().unwrap(),
            model: "test-model".into(),
            api_key: api_key.map(str::to_owned),
            responses_endpoint: endpoint,
            reasoning_effort: "low".into(),
            cooldown: Duration::ZERO,
            request_timeout: Duration::from_secs(5),
            max_output_tokens: 500,
            input_cost_per_million: 0.0,
            output_cost_per_million: 0.0,
        }
    }

    fn sync_input() -> Value {
        json!({
            "agentType": "json",
            "syncId": "sync-1",
            "agentId": "agent-1",
            "simulationId": "simulation-1",
            "simulationTime": 12.0,
            "selfInfo": {
                "initialMemories": [],
                "corePersonality": "Helpful and curious",
                "equippedItemConfigKey": null,
                "inventoryInfo": { "itemStacks": [] }
            },
            "newObservations": { "entityObservationEvents": [{ "newEntity": {
                "entityInfoWrapper": { "entityInfo": {
                    "entityId": "apple-1", "isVisible": true,
                    "itemInfo": { "canBePickedUp": true }
                }}
            }}]},
            "gameSimulationInfo": {
                "worldBounds": { "x": 100.0, "y": 100.0 },
                "craftingRecipeInfoWrappers": []
            }
        })
    }

    async fn send_sync(router: Router) -> (StatusCode, Value) {
        let response = router
            .oneshot(
                Request::post("/api/sync")
                    .header("content-type", "application/json")
                    .body(Body::from(json!({ "input": sync_input() }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    #[tokio::test]
    async fn missing_key_is_reported_without_failing_the_sync_transport() {
        let state = AppState::new(test_config(None, "http://unused/responses".into())).unwrap();
        let (status, body) = send_sync(app(state)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["outputs"][0]["agentStatus"], "Error");
        assert!(
            body["outputs"][0]["error"]
                .as_str()
                .unwrap()
                .contains("not configured")
        );
    }

    #[test]
    fn structured_model_action_uses_the_legacy_wire_contract() {
        let response = json!({
            "id": "response-1",
            "status": "completed",
            "output_text": serde_json::to_string(&json!({ "actions": [{
                "kind": "pick_up", "reason": "It is useful", "message": null,
                "x": null, "y": null, "targetEntityId": "apple-1",
                "itemConfigKey": null, "stackIndex": null, "amount": null,
                "facialExpressionEmoji": "🙂"
            }] })).unwrap(),
            "usage": { "input_tokens": 100, "output_tokens": 20, "total_tokens": 120 }
        });
        let completion = openai::parse_response(StatusCode::OK, &response.to_string()).unwrap();
        let (actions, rejected) = validate_actions(&sync_input(), completion.decision.actions);
        assert!(rejected.is_empty());
        let body = legacy_action(&actions[0], "action-1".into());
        assert_eq!(body["pickUpEntity"]["targetEntityId"], "apple-1");
        assert_eq!(completion.usage.total, 120);
    }
}
