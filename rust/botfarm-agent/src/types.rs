use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Debug, Deserialize)]
pub struct AgentSyncRequest {
    pub input: Value,
}

#[derive(Debug, Serialize)]
pub struct AgentSyncResponse {
    pub outputs: Vec<AgentSyncOutput>,
}

impl AgentSyncResponse {
    pub fn empty() -> Self {
        Self { outputs: vec![] }
    }

    pub fn error(status: AgentStatus, message: impl Into<String>) -> Self {
        Self {
            outputs: vec![AgentSyncOutput {
                agent_status: Some(status),
                error: Some(message.into()),
                ..Default::default()
            }],
        }
    }
}

#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSyncOutput {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_status: Option<AgentStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debug_info_by_key: Option<Map<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_running_prompt: Option<RunningPromptInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompt_result: Option<PromptResultInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub prompt_usages: Vec<PromptUsageInfo>,
}

#[derive(Debug, Serialize)]
pub enum AgentStatus {
    Idle,
    Error,
    RateLimited,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningPromptInfo {
    pub prompt: String,
    pub prompt_id: String,
    pub description: String,
    pub input_tokens: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptResultInfo {
    pub response: String,
    pub prompt_id: String,
    pub description: String,
    pub completion_tokens: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptUsageInfo {
    pub usage: PromptUsage,
    pub model_usage_pricing: ModelUsagePricing,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptUsage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_tokens: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelUsagePricing {
    pub model_id: String,
    pub cost_per1k_input: f64,
    pub cost_per1k_output: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDecision {
    #[serde(default)]
    pub actions: Vec<ModelAction>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelActionKind {
    Wait,
    Speak,
    Walk,
    PickUp,
    Harvest,
    UseEquippedTool,
    EquipItem,
    DropItem,
    CraftItem,
    RecordThought,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAction {
    pub kind: ModelActionKind,
    pub reason: Option<String>,
    pub message: Option<String>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub target_entity_id: Option<String>,
    pub item_config_key: Option<String>,
    pub stack_index: Option<u64>,
    pub amount: Option<u64>,
    pub facial_expression_emoji: Option<String>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TokenUsage {
    pub input: u64,
    pub output: u64,
    pub total: u64,
}

impl PromptUsageInfo {
    pub fn new(
        model: String,
        usage: TokenUsage,
        input_cost_per_million: f64,
        output_cost_per_million: f64,
    ) -> Self {
        Self {
            usage: PromptUsage {
                prompt_tokens: usage.input,
                completion_tokens: usage.output,
                total_tokens: usage.total,
            },
            model_usage_pricing: ModelUsagePricing {
                model_id: model,
                cost_per1k_input: input_cost_per_million / 1_000.0,
                cost_per1k_output: output_cost_per_million / 1_000.0,
            },
        }
    }
}

pub fn legacy_action(action: &ModelAction, action_id: String) -> Value {
    let mut value = Map::new();
    value.insert("actionUniqueId".into(), Value::String(action_id));
    insert_optional_string(&mut value, "reason", action.reason.as_deref());
    insert_optional_string(
        &mut value,
        "facialExpressionEmoji",
        action.facial_expression_emoji.as_deref(),
    );

    match action.kind {
        ModelActionKind::Wait => {}
        ModelActionKind::Speak => {
            insert_optional_string(&mut value, "speak", action.message.as_deref());
        }
        ModelActionKind::Walk => {
            if let (Some(x), Some(y)) = (action.x, action.y) {
                value.insert("walk".into(), json!({ "location": { "x": x, "y": y } }));
            }
        }
        ModelActionKind::PickUp => {
            insert_entity_action(
                &mut value,
                "pickUpEntity",
                action.target_entity_id.as_deref(),
            );
        }
        ModelActionKind::Harvest => {
            insert_entity_action(
                &mut value,
                "useEquippedToolItemOnEntity",
                action.target_entity_id.as_deref(),
            );
        }
        ModelActionKind::UseEquippedTool => {
            value.insert("useEquippedToolItem".into(), json!({}));
        }
        ModelActionKind::EquipItem => {
            if let Some(item) = action.item_config_key.as_deref() {
                value.insert(
                    "equipInventoryItem".into(),
                    json!({ "itemConfigKey": item, "stackIndex": action.stack_index }),
                );
            }
        }
        ModelActionKind::DropItem => {
            if let Some(item) = action.item_config_key.as_deref() {
                value.insert(
                    "dropInventoryItem".into(),
                    json!({
                        "itemConfigKey": item,
                        "stackIndex": action.stack_index,
                        "amount": action.amount
                    }),
                );
            }
        }
        ModelActionKind::CraftItem => {
            if let Some(item) = action.item_config_key.as_deref() {
                value.insert("craftItem".into(), json!({ "itemConfigKey": item }));
            }
        }
        ModelActionKind::RecordThought => {
            insert_optional_string(&mut value, "recordThought", action.message.as_deref());
        }
    }

    Value::Object(value)
}

fn insert_entity_action(value: &mut Map<String, Value>, key: &str, target: Option<&str>) {
    if let Some(target) = target {
        value.insert(key.into(), json!({ "targetEntityId": target }));
    }
}

fn insert_optional_string(value: &mut Map<String, Value>, key: &str, text: Option<&str>) {
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        value.insert(key.into(), Value::String(text.to_owned()));
    }
}
