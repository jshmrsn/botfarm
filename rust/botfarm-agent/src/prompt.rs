use crate::types::{ModelAction, ModelActionKind};
use serde_json::Value;
use std::collections::{HashSet, VecDeque};
use std::time::Instant;

const MEMORY_LIMIT: usize = 16;

#[derive(Debug, Default)]
pub struct AgentMemory {
    pub last_prompt_at: Option<Instant>,
    thoughts: VecDeque<String>,
    recent_decisions: VecDeque<String>,
}

impl AgentMemory {
    pub fn from_input(input: &Value) -> Self {
        let mut memory = Self::default();
        if let Some(initial) = input
            .pointer("/selfInfo/initialMemories")
            .and_then(Value::as_array)
        {
            for thought in initial.iter().filter_map(Value::as_str) {
                memory.remember(thought);
            }
        }
        memory
    }

    pub fn remember(&mut self, thought: &str) {
        push_bounded(&mut self.thoughts, clean_text(thought, 500));
    }

    pub fn note_decision(&mut self, decision: String) {
        push_bounded(&mut self.recent_decisions, clean_text(&decision, 300));
    }
}

pub fn build_prompt(input: &Value, memory: &AgentMemory) -> String {
    let mut snapshot = input.clone();
    remove_transport_noise(&mut snapshot);
    add_inventory_indices(&mut snapshot);
    let snapshot = serde_json::to_string_pretty(&snapshot)
        .unwrap_or_else(|_| "<world snapshot could not be serialized>".into());
    let thoughts = list_or_none(&memory.thoughts);
    let recent = list_or_none(&memory.recent_decisions);

    format!(
        "## CURRENT CHARACTER AND WORLD SNAPSHOT\n{snapshot}\n\n\
         ## REMEMBERED THOUGHTS\n{thoughts}\n\n\
         ## RECENT DECISIONS\n{recent}\n\n\
         Choose the next useful actions for this character now."
    )
}

pub fn validate_actions(
    input: &Value,
    actions: Vec<ModelAction>,
) -> (Vec<ModelAction>, Vec<String>) {
    let rules = WorldRules::from_input(input);
    let mut valid = Vec::new();
    let mut rejected = Vec::new();

    for (index, mut action) in actions.into_iter().take(4).enumerate() {
        clean_action_text(&mut action);
        let problem = match action.kind {
            ModelActionKind::Wait => None,
            ModelActionKind::Speak | ModelActionKind::RecordThought => action
                .message
                .as_deref()
                .filter(|message| !message.is_empty())
                .is_none()
                .then_some("message is missing"),
            ModelActionKind::Walk => validate_walk(&rules, &action),
            ModelActionKind::PickUp => validate_target(&rules.pickup_entities, &action),
            ModelActionKind::Harvest => validate_target(&rules.observed_entities, &action),
            ModelActionKind::UseEquippedTool => {
                (!rules.has_equipped_item).then_some("no tool or item is equipped")
            }
            ModelActionKind::EquipItem => validate_inventory_action(&rules, &action, true),
            ModelActionKind::DropItem => validate_inventory_action(&rules, &action, false),
            ModelActionKind::CraftItem => action
                .item_config_key
                .as_ref()
                .filter(|key| rules.affordable_recipes.contains(*key))
                .is_none()
                .then_some("item is not an affordable recipe in the snapshot"),
        };

        if let Some(problem) = problem {
            rejected.push(format!("action {} rejected: {problem}", index + 1));
        } else {
            valid.push(action);
        }
    }

    (valid, rejected)
}

pub fn decision_summary(action: &ModelAction) -> String {
    let subject = action
        .message
        .as_deref()
        .or(action.target_entity_id.as_deref())
        .or(action.item_config_key.as_deref())
        .unwrap_or("");
    let reason = action.reason.as_deref().unwrap_or("");
    format!("{:?}: {subject} {reason}", action.kind)
}

#[derive(Debug, Default)]
struct WorldRules {
    world_max_x: Option<f64>,
    world_max_y: Option<f64>,
    observed_entities: HashSet<String>,
    pickup_entities: HashSet<String>,
    inventory: Vec<InventoryRule>,
    affordable_recipes: HashSet<String>,
    has_equipped_item: bool,
}

#[derive(Debug)]
struct InventoryRule {
    key: String,
    can_equip: bool,
    can_drop: bool,
    amount: u64,
}

impl WorldRules {
    fn from_input(input: &Value) -> Self {
        let mut rules = Self {
            world_max_x: input
                .pointer("/gameSimulationInfo/worldBounds/x")
                .and_then(Value::as_f64),
            world_max_y: input
                .pointer("/gameSimulationInfo/worldBounds/y")
                .and_then(Value::as_f64),
            has_equipped_item: input
                .pointer("/selfInfo/equippedItemConfigKey")
                .and_then(Value::as_str)
                .is_some(),
            ..Default::default()
        };

        if let Some(events) = input
            .pointer("/newObservations/entityObservationEvents")
            .and_then(Value::as_array)
        {
            for event in events {
                let entity = ["newEntity", "entityChanged"].into_iter().find_map(|kind| {
                    event.pointer(&format!("/{kind}/entityInfoWrapper/entityInfo"))
                });
                let Some(entity) = entity else { continue };
                let Some(id) = entity.get("entityId").and_then(Value::as_str) else {
                    continue;
                };
                if entity.get("isVisible").and_then(Value::as_bool) == Some(false) {
                    continue;
                }
                rules.observed_entities.insert(id.to_owned());
                if entity
                    .pointer("/itemInfo/canBePickedUp")
                    .and_then(Value::as_bool)
                    == Some(true)
                {
                    rules.pickup_entities.insert(id.to_owned());
                }
            }
        }
        if let Some(self_id) = input
            .pointer("/selfInfo/entityInfoWrapper/entityInfo/entityId")
            .and_then(Value::as_str)
        {
            rules.observed_entities.remove(self_id);
            rules.pickup_entities.remove(self_id);
        }

        if let Some(stacks) = input
            .pointer("/selfInfo/inventoryInfo/itemStacks")
            .and_then(Value::as_array)
        {
            for wrapper in stacks {
                let Some(stack) = wrapper.get("itemStackInfo") else {
                    continue;
                };
                let Some(key) = stack.get("itemConfigKey").and_then(Value::as_str) else {
                    continue;
                };
                rules.inventory.push(InventoryRule {
                    key: key.to_owned(),
                    can_equip: stack
                        .get("canBeEquipped")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    can_drop: stack
                        .get("canBeDropped")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    amount: stack.get("amount").and_then(Value::as_u64).unwrap_or(0),
                });
            }
        }

        if let Some(recipes) = input
            .pointer("/gameSimulationInfo/craftingRecipeInfoWrappers")
            .and_then(Value::as_array)
        {
            for wrapper in recipes {
                let Some(recipe) = wrapper.get("craftingRecipeInfo") else {
                    continue;
                };
                if recipe.get("canCurrentlyAfford").and_then(Value::as_bool) != Some(true) {
                    continue;
                }
                if let Some(key) = recipe.get("itemConfigKey").and_then(Value::as_str) {
                    rules.affordable_recipes.insert(key.to_owned());
                }
            }
        }

        rules
    }
}

fn validate_walk(rules: &WorldRules, action: &ModelAction) -> Option<&'static str> {
    let (Some(x), Some(y), Some(max_x), Some(max_y)) =
        (action.x, action.y, rules.world_max_x, rules.world_max_y)
    else {
        return Some("coordinates or world bounds are missing");
    };
    if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 || x > max_x || y > max_y {
        Some("coordinates are outside worldBounds")
    } else {
        None
    }
}

fn validate_target(allowed: &HashSet<String>, action: &ModelAction) -> Option<&'static str> {
    action
        .target_entity_id
        .as_ref()
        .filter(|id| allowed.contains(*id))
        .is_none()
        .then_some("targetEntityId is not a valid visible target")
}

fn validate_inventory_action(
    rules: &WorldRules,
    action: &ModelAction,
    equipping: bool,
) -> Option<&'static str> {
    let Some(key) = action.item_config_key.as_deref() else {
        return Some("itemConfigKey is missing");
    };
    let stack = if let Some(index) = action.stack_index {
        rules
            .inventory
            .get(index as usize)
            .filter(|stack| stack.key == key)
    } else {
        rules.inventory.iter().find(|stack| stack.key == key)
    };
    let Some(stack) = stack else {
        return Some("itemConfigKey or stackIndex is not in the inventory");
    };
    if equipping && !stack.can_equip {
        return Some("inventory item cannot be equipped");
    }
    if !equipping && !stack.can_drop {
        return Some("inventory item cannot be dropped");
    }
    if !equipping
        && action
            .amount
            .is_some_and(|amount| amount == 0 || amount > stack.amount)
    {
        return Some("drop amount is outside the available stack amount");
    }
    None
}

fn clean_action_text(action: &mut ModelAction) {
    action.reason = action.reason.take().map(|text| clean_text(&text, 300));
    action.message = action.message.take().map(|text| clean_text(&text, 500));
    action.facial_expression_emoji = action
        .facial_expression_emoji
        .take()
        .map(|text| clean_text(&text, 16));
}

fn clean_text(text: &str, max_chars: usize) -> String {
    text.trim().chars().take(max_chars).collect()
}

fn push_bounded(values: &mut VecDeque<String>, value: String) {
    if value.is_empty() {
        return;
    }
    values.push_back(value);
    while values.len() > MEMORY_LIMIT {
        values.pop_front();
    }
}

fn list_or_none(values: &VecDeque<String>) -> String {
    if values.is_empty() {
        "<none>".into()
    } else {
        values
            .iter()
            .map(|value| format!("- {value}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn remove_transport_noise(value: &mut Value) {
    match value {
        Value::Object(object) => {
            for key in [
                "serializedAsJavaScript",
                "javaScriptVariableName",
                "agentTypeScriptInterfaceString",
            ] {
                object.remove(key);
            }
            for child in object.values_mut() {
                remove_transport_noise(child);
            }
        }
        Value::Array(array) => {
            for child in array {
                remove_transport_noise(child);
            }
        }
        _ => {}
    }
}

fn add_inventory_indices(input: &mut Value) {
    let Some(stacks) = input
        .pointer_mut("/selfInfo/inventoryInfo/itemStacks")
        .and_then(Value::as_array_mut)
    else {
        return;
    };
    for (index, wrapper) in stacks.iter_mut().enumerate() {
        if let Some(stack) = wrapper
            .get_mut("itemStackInfo")
            .and_then(Value::as_object_mut)
        {
            stack.insert("stackIndex".into(), Value::from(index));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ModelActionKind;
    use serde_json::json;

    fn input() -> Value {
        json!({
            "selfInfo": {
                "initialMemories": ["Find food"],
                "equippedItemConfigKey": "axe",
                "inventoryInfo": { "itemStacks": [{ "itemStackInfo": {
                    "amount": 2, "itemConfigKey": "wood", "canBeEquipped": false,
                    "canBeDropped": true
                }}]}
            },
            "newObservations": { "entityObservationEvents": [{ "newEntity": {
                "entityInfoWrapper": { "entityInfo": {
                    "entityId": "berry-1", "isVisible": true,
                    "itemInfo": { "canBePickedUp": true }
                }}
            }}]},
            "gameSimulationInfo": {
                "worldBounds": { "x": 100.0, "y": 100.0 },
                "craftingRecipeInfoWrappers": []
            }
        })
    }

    fn action(kind: ModelActionKind) -> ModelAction {
        ModelAction {
            kind,
            reason: None,
            message: None,
            x: None,
            y: None,
            target_entity_id: None,
            item_config_key: None,
            stack_index: None,
            amount: None,
            facial_expression_emoji: None,
        }
    }

    #[test]
    fn validates_targets_and_bounds() {
        let mut pickup = action(ModelActionKind::PickUp);
        pickup.target_entity_id = Some("berry-1".into());
        let mut bad_walk = action(ModelActionKind::Walk);
        bad_walk.x = Some(200.0);
        bad_walk.y = Some(50.0);
        let (valid, rejected) = validate_actions(&input(), vec![pickup, bad_walk]);
        assert_eq!(valid.len(), 1);
        assert_eq!(rejected.len(), 1);
    }

    #[test]
    fn prompt_removes_legacy_javascript_and_adds_stack_index() {
        let mut input = input();
        input["agentTypeScriptInterfaceString"] = Value::String("secret noise".into());
        let prompt = build_prompt(&input, &AgentMemory::from_input(&input));
        assert!(!prompt.contains("secret noise"));
        assert!(prompt.contains("\"stackIndex\": 0"));
        assert!(prompt.contains("Find food"));
    }
}
