//! Wire-compatible domain model shared by the Axum server and Bevy client.
pub mod appearance;
pub mod farm;
pub mod market;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub type EntityId = String;
pub type SimulationId = String;
pub type UserId = String;
pub type UserSecret = String;
pub type ClientId = String;

#[derive(Debug, Default, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Self) -> f32 {
        ((self.x - other.x).powi(2) + (self.y - other.y).powi(2)).sqrt()
    }

    pub fn clamped(self, bounds: Self) -> Self {
        Self::new(self.x.clamp(0.0, bounds.x), self.y.clamp(0.0, bounds.y))
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyFrame {
    pub time: f64,
    pub value: Vec2,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vec2Animation {
    pub key_frames: Vec<KeyFrame>,
}

impl Vec2Animation {
    pub fn stationary(value: Vec2, time: f64) -> Self {
        Self {
            key_frames: vec![KeyFrame { time, value }],
        }
    }

    pub fn resolve(&self, time: f64) -> Vec2 {
        let Some(first) = self.key_frames.first() else {
            return Vec2::ZERO;
        };
        if time <= first.time {
            return first.value;
        }
        for pair in self.key_frames.windows(2) {
            if time <= pair[1].time {
                let span = (pair[1].time - pair[0].time).max(f64::EPSILON);
                let t = ((time - pair[0].time) / span) as f32;
                return Vec2::new(
                    pair[0].value.x + (pair[1].value.x - pair[0].value.x) * t,
                    pair[0].value.y + (pair[1].value.y - pair[0].value.y) * t,
                );
            }
        }
        self.key_frames.last().expect("checked above").value
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PositionComponentData {
    pub position_animation: Vec2Animation,
    #[serde(default = "default_movement_id")]
    pub movement_id: String,
}

fn default_movement_id() -> String {
    "default".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemComponentData {
    pub item_config_key: String,
    #[serde(default = "one_u32")]
    pub amount: u32,
}

fn one_u32() -> u32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DamageableComponentData {
    pub hp: i32,
    pub killed_at_time: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveGrowth {
    pub start_time: f64,
    pub item_config_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowerComponentData {
    pub active_growth: Option<ActiveGrowth>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemStack {
    pub item_config_key: String,
    pub amount: u32,
    #[serde(default)]
    pub is_equipped: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Inventory {
    pub item_stacks: Vec<ItemStack>,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct InventoryComponentData {
    pub inventory: Inventory,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpokenMessage {
    pub message_id: String,
    pub message: String,
    pub sent_simulation_time: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterBodySelections {
    #[serde(default)]
    pub wardrobe: appearance::Wardrobe,
    pub skin_color: String,
    pub body_type: String,
    pub head: Option<String>,
    pub body: Option<String>,
    pub nose: Option<String>,
    pub wrinkles: Option<String>,
    pub hair: Option<CompositeAnimationSelection>,
    pub eyes: Option<CompositeAnimationSelection>,
}

impl Default for CharacterBodySelections {
    fn default() -> Self {
        Self {
            wardrobe: Default::default(),
            skin_color: "light".into(),
            body_type: "male".into(),
            head: Some("heads_human_male".into()),
            body: Some("body".into()),
            nose: Some("head_nose_straight".into()),
            wrinkles: None,
            hair: Some(CompositeAnimationSelection {
                key: "hair_spiked".into(),
                variant: "black".into(),
            }),
            eyes: Some(CompositeAnimationSelection {
                key: "eyes".into(),
                variant: "brown".into(),
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompositeAnimationSelection {
    pub key: String,
    pub variant: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformedAction {
    pub performed_at_location: Vec2,
    pub started_at_simulation_time: f64,
    pub action_index: u64,
    pub action_type: ActionType,
    pub target_entity_id: Option<EntityId>,
    pub duration: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UseEquippedToolItemRequest {
    pub expected_item_config_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterComponentData {
    pub name: String,
    #[serde(default = "default_age")]
    pub age: u32,
    #[serde(default)]
    pub recent_spoken_messages: Vec<SpokenMessage>,
    pub facial_expression_emoji: Option<String>,
    pub pending_interaction_target_entity_id: Option<EntityId>,
    pub pending_interaction_action_type: Option<ActionType>,
    pub pending_use_equipped_tool_item_request: Option<UseEquippedToolItemRequest>,
    #[serde(default)]
    pub body_selections: CharacterBodySelections,
    pub performed_action: Option<PerformedAction>,
    #[serde(default = "default_observation_radius")]
    pub observation_radius: f32,
}

fn default_age() -> u32 {
    30
}
fn default_observation_radius() -> f32 {
    750.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserControlledComponentData {
    pub user_id: UserId,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentControlledComponentData {
    pub core_personality: String,
    pub observation_distance: f32,
    pub agent_id: String,
    pub agent_status: Option<String>,
    pub last_agent_response_unix_time: Option<f64>,
    pub agent_integration_status: Option<String>,
    #[serde(default)]
    pub agent_remote_debug_info: String,
    pub current_action_timeline: Option<String>,
    pub executing_script: Option<String>,
    pub executing_script_id: Option<String>,
    #[serde(default)]
    pub total_input_tokens: u64,
    #[serde(default)]
    pub total_output_tokens: u64,
    #[serde(default)]
    pub total_prompts: u64,
    #[serde(default)]
    pub total_remote_agent_requests: u64,
    pub agent_type: String,
    #[serde(default)]
    pub cost_dollars: f64,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameClientStateComponentData {
    pub perspective_entity_id_override: Option<EntityId>,
    pub should_spectate_by_default: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FogOfWarComponentData {
    pub is_stale: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityStreamEntry {
    pub time: f64,
    pub title: Option<String>,
    pub message: Option<String>,
    pub long_message: Option<String>,
    #[serde(default = "true_value")]
    pub should_report_to_ai: bool,
    pub action_type: Option<ActionType>,
    pub action_result_type: Option<ActionResultType>,
    pub source_entity_id: Option<EntityId>,
    pub source_location: Option<Vec2>,
    pub target_entity_id: Option<EntityId>,
    pub target_item_config_key: Option<String>,
    #[serde(default)]
    pub only_show_for_perspective_entity: bool,
    pub observed_by_entity_ids: Option<Vec<EntityId>>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

fn true_value() -> bool {
    true
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityStreamComponentData {
    pub activity_stream: Vec<ActivityStreamEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum Component {
    Farmstead(farm::Farmstead),
    VillageMarket(market::VillageMarket),
    Freight(farm::Freight),
    PositionComponentData(PositionComponentData),
    ItemComponentData(ItemComponentData),
    DamageableComponentData(DamageableComponentData),
    GrowerComponentData(GrowerComponentData),
    InventoryComponentData(InventoryComponentData),
    CharacterComponentData(CharacterComponentData),
    UserControlledComponentData(UserControlledComponentData),
    AgentControlledComponentData(AgentControlledComponentData),
    GameClientStateComponentData(GameClientStateComponentData),
    FogOfWarComponentData(FogOfWarComponentData),
    ActivityStreamComponentData(ActivityStreamComponentData),
    #[serde(other)]
    Unknown,
}

impl Component {
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::Farmstead(_) => "Farmstead",
            Self::VillageMarket(_) => "VillageMarket",
            Self::Freight(_) => "Freight",
            Self::PositionComponentData(_) => "PositionComponentData",
            Self::ItemComponentData(_) => "ItemComponentData",
            Self::DamageableComponentData(_) => "DamageableComponentData",
            Self::GrowerComponentData(_) => "GrowerComponentData",
            Self::InventoryComponentData(_) => "InventoryComponentData",
            Self::CharacterComponentData(_) => "CharacterComponentData",
            Self::UserControlledComponentData(_) => "UserControlledComponentData",
            Self::AgentControlledComponentData(_) => "AgentControlledComponentData",
            Self::GameClientStateComponentData(_) => "GameClientStateComponentData",
            Self::FogOfWarComponentData(_) => "FogOfWarComponentData",
            Self::ActivityStreamComponentData(_) => "ActivityStreamComponentData",
            Self::Unknown => "Unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityData {
    pub entity_id: EntityId,
    pub components: Vec<Component>,
}

impl EntityData {
    pub fn position(&self, time: f64) -> Option<Vec2> {
        self.components
            .iter()
            .find_map(|component| match component {
                Component::PositionComponentData(value) => {
                    Some(value.position_animation.resolve(time))
                }
                _ => None,
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionType {
    UseToolToDamageEntity,
    UseToolToKillEntity,
    PlaceGrowableInGrower,
    DropItem,
    PickUpItem,
    UseEquippedTool,
    EquipItem,
    UnequipItem,
    Speak,
    Thought,
    Craft,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionResultType {
    Success,
    Failed,
    NoValidAction,
    TargetNotAnItem,
    UnexpectedItemInStack,
    UnexpectedEquippedItem,
    ItemCannotBeEquipped,
    StillTooFarAfterMoving,
    FailedToMoveForAction,
    TargetNoLongerExists,
    InvalidTargetEntityId,
    TargetAlreadyDead,
    NoToolItemEquipped,
    Busy,
    Obstructed,
    NoActionForEquippedTool,
    ItemNotInInventory,
    UnexpectedAutoAction,
    CannotAfford,
    ItemCannotBeCrafted,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollisionConfig {
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub collision_offset: Vec2,
    #[serde(default)]
    pub flags: Vec<String>,
    #[serde(default)]
    pub overlap_height: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorableConfig {
    pub can_be_dropped: bool,
    pub max_stack_size: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquippableConfig {
    pub equipment_slot: String,
    pub equipped_composite_animation: Option<CompositeAnimationSelection>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DamageableConfig {
    pub max_hp: i32,
    pub damageable_by_equipped_tool_item_config_key: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemCollectionEntry {
    pub item_config_key: String,
    pub amount: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemCollection {
    pub entries: Vec<ItemCollectionEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CraftableConfig {
    pub crafting_cost: ItemCollection,
    pub crafting_amount: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowerConfig {
    pub can_receive_growable_item_config_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GrowableConfig {
    pub time_to_grow: f64,
    pub grows_into_item_config_key: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnItemConfig {
    pub spawn_item_config_key: String,
    #[serde(default)]
    pub random_distance_scale: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemConfig {
    pub key: String,
    pub name: String,
    pub description: String,
    pub sprite_config_key: String,
    pub icon_url: String,
    pub use_custom_animation_base_name: Option<String>,
    pub collision_config: Option<CollisionConfig>,
    pub equippable_config: Option<EquippableConfig>,
    pub storable_config: Option<StorableConfig>,
    pub damageable_config: Option<DamageableConfig>,
    pub craftable_config: Option<CraftableConfig>,
    pub spawn_item_on_kill_config: Option<SpawnItemConfig>,
    pub grower_config: Option<GrowerConfig>,
    pub growable_config: Option<GrowableConfig>,
    pub spawn_item_on_use_config: Option<SpawnItemConfig>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpriteConfig {
    pub key: String,
    pub texture_url: String,
    #[serde(default = "vec2_one")]
    pub base_scale: Vec2,
    #[serde(default)]
    pub base_offset: Vec2,
    #[serde(default)]
    pub depth_offset: f32,
}
fn vec2_one() -> Vec2 {
    Vec2::new(1.0, 1.0)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSimulationConfig {
    pub key: String,
    pub world_bounds: Vec2,
    pub cell_width: f32,
    pub cell_height: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
#[allow(clippy::large_enum_variant)]
pub enum Config {
    GameSimulationConfig(GameSimulationConfig),
    SpriteConfig(SpriteConfig),
    ItemConfig(ItemConfig),
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScenarioInfo {
    pub identifier: String,
    pub game_identifier: String,
    pub name: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimulationInfo {
    pub simulation_id: SimulationId,
    pub scenario_info: ScenarioInfo,
    pub is_terminated: bool,
    pub started_at_unix_time: f64,
    pub belongs_to_user: bool,
    pub was_created_by_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientSimulationData {
    pub simulation_id: SimulationId,
    pub configs: Vec<Config>,
    pub entities: Vec<EntityData>,
    pub simulation_time: f64,
    #[serde(default)]
    pub replay_data: Option<ReplayData>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaySentMessage {
    pub message: Value,
    pub simulation_time: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayData {
    pub compatibility_version: u32,
    pub simulation_started_at_unix_time: f64,
    pub replay_generated_at_simulation_time: f64,
    pub scenario_info: ScenarioInfo,
    pub configs: Vec<Config>,
    pub simulation_id: SimulationId,
    pub sent_messages: Vec<ReplaySentMessage>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum ServerMessage {
    SimulationSnapshotWebSocketMessage {
        #[serde(rename = "simulationData")]
        simulation_data: ClientSimulationData,
    },
    EntityCreatedWebSocketMessage {
        #[serde(rename = "entityData")]
        entity_data: EntityData,
        #[serde(rename = "simulationTime")]
        simulation_time: f64,
    },
    EntityComponentWebSocketMessage {
        #[serde(rename = "entityId")]
        entity_id: EntityId,
        #[serde(rename = "componentTypeName")]
        component_type_name: String,
        diff: Value,
        #[serde(rename = "simulationTime")]
        simulation_time: f64,
    },
    EntityDestroyedWebSocketMessage {
        #[serde(rename = "entityId")]
        entity_id: EntityId,
        #[serde(rename = "simulationTime")]
        simulation_time: f64,
    },
    AlertWebSocketMessage {
        message: String,
        mode: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientMessage {
    #[serde(rename = "type")]
    pub message_type: String,
    #[serde(default)]
    pub data: Value,
    #[serde(default)]
    pub admin_request: Option<AdminRequest>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminRequest {
    pub server_admin_secret: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthConfigResponse {
    pub authentication_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestLoginCodeRequest {
    pub email: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptedResponse {
    pub accepted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyLoginCodeRequest {
    pub email: String,
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthSessionResponse {
    pub user_id: UserId,
    pub user_secret: UserSecret,
    pub email: String,
    pub expires_at_unix_time: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogoutRequest {
    pub user_secret: UserSecret,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionRequest {
    pub simulation_id: SimulationId,
    pub client_id: ClientId,
    pub user_id: UserId,
    pub user_secret: UserSecret,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSimulationsRequest {
    pub user_secret: UserSecret,
    #[serde(default)]
    pub admin_request: Option<AdminRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSimulationsResult {
    pub server_has_admin_secret: bool,
    pub simulations: Vec<SimulationInfo>,
    pub terminated_simulations: Vec<SimulationInfo>,
    pub scenarios: Vec<ScenarioInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSimulationRequest {
    pub scenario_identifier: String,
    pub scenario_game_identifier: String,
    pub user_secret: UserSecret,
    #[serde(default)]
    pub admin_request: Option<AdminRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSimulationResponse {
    pub simulation_info: SimulationInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetSimulationInfoRequest {
    pub simulation_id: SimulationId,
    pub user_secret: UserSecret,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GetSimulationInfoResponse {
    pub simulation_info: Option<SimulationInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminateSimulationRequest {
    pub simulation_id: SimulationId,
    pub user_secret: UserSecret,
    #[serde(default)]
    pub admin_request: Option<AdminRequest>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TerminateSimulationResult {
    pub success: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_wire_shape_keeps_kotlin_discriminator() {
        let value = serde_json::to_value(Component::ItemComponentData(ItemComponentData {
            item_config_key: "wood".into(),
            amount: 3,
        }))
        .unwrap();
        assert_eq!(value["type"], "ItemComponentData");
        assert_eq!(value["itemConfigKey"], "wood");
    }

    #[test]
    fn vector_animation_interpolates_and_clamps() {
        let animation = Vec2Animation {
            key_frames: vec![
                KeyFrame {
                    time: 1.0,
                    value: Vec2::ZERO,
                },
                KeyFrame {
                    time: 3.0,
                    value: Vec2::new(10.0, 20.0),
                },
            ],
        };
        assert_eq!(animation.resolve(0.0), Vec2::ZERO);
        assert_eq!(animation.resolve(2.0), Vec2::new(5.0, 10.0));
        assert_eq!(animation.resolve(5.0), Vec2::new(10.0, 20.0));
    }

    #[test]
    fn admin_request_keeps_legacy_field_name() {
        let value = serde_json::to_value(AdminRequest {
            server_admin_secret: Some("secret".into()),
        })
        .unwrap();
        assert_eq!(value["serverAdminSecret"], "secret");
    }
}
