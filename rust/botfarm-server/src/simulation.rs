use crate::catalog;
mod farms;
use botfarm_protocol::*;
use rand::Rng;
use serde_json::{Value, json};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BinaryHeap, HashMap, HashSet},
};
use tokio::sync::broadcast;

const MOVE_SPEED: f64 = 180.0;

#[derive(Debug, Clone)]
pub struct ClientSession {
    pub client_id: ClientId,
    pub user_id: UserId,
    pub user_secret: UserSecret,
}

struct PendingInteraction {
    user_id: UserId,
    target_id: EntityId,
    execute_at: f64,
}

pub struct Simulation {
    pub id: SimulationId,
    pub scenario: ScenarioInfo,
    pub created_by: UserSecret,
    pub was_created_by_admin: bool,
    pub started_at_unix_time: f64,
    pub simulation_time: f64,
    pub is_terminated: bool,
    pub configs: Vec<Config>,
    pub entities: HashMap<EntityId, EntityData>,
    pub clients: HashMap<ClientId, ClientSession>,
    pub replay_messages: Vec<ReplaySentMessage>,
    pub events: broadcast::Sender<String>,
    pending_interactions: Vec<PendingInteraction>,
    agent_sync_in_flight: HashSet<EntityId>,
    agent_last_activity_index: HashMap<EntityId, usize>,
    agent_debug_info: HashMap<EntityId, BTreeMap<String, String>>,
    next_entity_number: u64,
}

impl Simulation {
    pub fn new(
        id: SimulationId,
        scenario: ScenarioInfo,
        created_by: UserSecret,
        admin: bool,
    ) -> Self {
        let (events, _) = broadcast::channel(2048);
        let mut simulation = Self {
            id,
            scenario,
            created_by,
            was_created_by_admin: admin,
            started_at_unix_time: chrono::Utc::now().timestamp_millis() as f64 / 1000.0,
            simulation_time: 0.0,
            is_terminated: false,
            configs: catalog::configs(),
            entities: HashMap::new(),
            clients: HashMap::new(),
            replay_messages: Vec::new(),
            events,
            pending_interactions: Vec::new(),
            agent_sync_in_flight: HashSet::new(),
            agent_last_activity_index: HashMap::new(),
            agent_debug_info: HashMap::new(),
            next_entity_number: 0,
        };
        simulation.spawn_initial_world();
        simulation
    }

    fn next_id(&mut self, prefix: &str) -> String {
        self.next_entity_number += 1;
        format!("{prefix}-{}", self.next_entity_number)
    }

    fn spawn_initial_world(&mut self) {
        self.entities.insert(
            "activity-stream".into(),
            EntityData {
                entity_id: "activity-stream".into(),
                components: vec![Component::ActivityStreamComponentData(
                    ActivityStreamComponentData::default(),
                )],
            },
        );
        self.spawn_market();
        let mut rng = rand::rng();
        for (key, count, radius) in [
            ("tree", 200, 2048.0),
            ("boulder", 60, 2048.0),
            ("tomato-seeds", 3, 400.0),
            ("axe", 5, 700.0),
        ] {
            for _ in 0..count {
                let position = Vec2::new(
                    2048.0 + rng.random_range(-radius..radius),
                    2048.0 + rng.random_range(-radius..radius),
                );
                self.spawn_item(key, 1, position, false);
            }
        }
        if self.scenario.identifier != "default-no-agent" {
            self.spawn_agent("Joe", Vec2::new(3000.0, 3000.0));
        }
        if self.scenario.identifier == "spectate-agents" {
            self.spawn_agent("Linda", Vec2::new(3200.0, 3100.0));
        }
    }

    fn spawn_agent(&mut self, name: &str, position: Vec2) {
        let position = self.nearest_open_walking_point(position);
        let entity_id = self.next_id("agent");
        let entity = EntityData {
            entity_id: entity_id.clone(),
            components: vec![
                position_component(position, self.simulation_time),
                Component::CharacterComponentData(character(name)),
                Component::InventoryComponentData(InventoryComponentData::default()),
                Component::AgentControlledComponentData(AgentControlledComponentData {
                    core_personality: "Friendly and curious".into(),
                    observation_distance: 750.0,
                    agent_id: entity_id.clone(),
                    agent_status: Some("Idle".into()),
                    last_agent_response_unix_time: None,
                    agent_integration_status: Some("waiting_for_agent".into()),
                    agent_remote_debug_info: String::new(),
                    current_action_timeline: None,
                    executing_script: None,
                    executing_script_id: None,
                    total_input_tokens: 0,
                    total_output_tokens: 0,
                    total_prompts: 0,
                    total_remote_agent_requests: 0,
                    agent_type: "json".into(),
                    cost_dollars: 0.0,
                }),
                Component::FogOfWarComponentData(FogOfWarComponentData::default()),
            ],
        };
        self.entities.insert(entity_id, entity.clone());
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
    }

    pub fn snapshot(&self) -> ClientSimulationData {
        let mut entities: Vec<_> = self.entities.values().cloned().collect();
        entities.sort_by(|a, b| a.entity_id.cmp(&b.entity_id));
        ClientSimulationData {
            simulation_id: self.id.clone(),
            configs: self.configs.clone(),
            entities,
            simulation_time: self.simulation_time,
            replay_data: None,
        }
    }

    pub fn info(&self, user_secret: &str) -> SimulationInfo {
        SimulationInfo {
            simulation_id: self.id.clone(),
            scenario_info: self.scenario.clone(),
            is_terminated: self.is_terminated,
            started_at_unix_time: self.started_at_unix_time,
            belongs_to_user: self.created_by == user_secret,
            was_created_by_admin: self.was_created_by_admin,
        }
    }

    pub fn connect(&mut self, request: ConnectionRequest) {
        let session = ClientSession {
            client_id: request.client_id.clone(),
            user_id: request.user_id.clone(),
            user_secret: request.user_secret,
        };
        self.clients.insert(request.client_id.clone(), session);
        let state_id = format!("game-client-state:{}", request.client_id);
        self.entities.insert(
            state_id.clone(),
            EntityData {
                entity_id: state_id,
                components: vec![Component::GameClientStateComponentData(
                    GameClientStateComponentData::default(),
                )],
            },
        );
        if self.scenario.identifier != "spectate-agents" {
            self.spawn_player_for(&request.user_id);
        }
    }

    pub fn disconnect(&mut self, client_id: &str) {
        self.clients.remove(client_id);
        self.entities
            .remove(&format!("game-client-state:{client_id}"));
    }

    pub fn handle_message(
        &mut self,
        client_id: &str,
        message: ClientMessage,
    ) -> Result<(), String> {
        let user_id = self
            .clients
            .get(client_id)
            .ok_or("client is not connected")?
            .user_id
            .clone();
        match message.message_type.as_str() {
            "FarmRequest" => self.farm_action(
                &user_id,
                serde_json::from_value(message.data).map_err(|_| "Invalid farm order")?,
            )?,
            "SpawnRequest" => self.spawn_player_for(&user_id),
            "DespawnRequest" => {
                if let Some(id) = self.player_id(&user_id) {
                    self.destroy_entity(&id);
                }
            }
            "CustomizeAppearanceRequest" => {
                let look: appearance::FarmerLook = serde_json::from_value(message.data)
                    .map_err(|_| "Unknown wardrobe selection")?;
                let id = self.player_id(&user_id).ok_or("no controlled character")?;
                let entity = self.entities.get_mut(&id).unwrap();
                let character =
                    component_character_data_mut(entity).ok_or("entity is not a character")?;
                look.apply(&mut character.body_selections);
                let entity_data = entity.clone();
                self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
                    entity_data,
                    simulation_time: self.simulation_time,
                });
            }
            "ReRollRequest" => self.reroll(&user_id, None, None, None)?,
            "MoveToPointRequest" => {
                let point: Vec2 = serde_json::from_value(
                    message
                        .data
                        .get("point")
                        .cloned()
                        .ok_or("point is required")?,
                )
                .map_err(|e| e.to_string())?;
                let arrival_time = self.move_player(&user_id, point)?;
                if let Some(target) = message
                    .data
                    .get("pendingInteractionEntityId")
                    .and_then(Value::as_str)
                {
                    self.pending_interactions.push(PendingInteraction {
                        user_id,
                        target_id: target.to_owned(),
                        execute_at: arrival_time,
                    });
                }
            }
            "AddCharacterMessageRequest" => {
                let text = message
                    .data
                    .get("message")
                    .and_then(Value::as_str)
                    .ok_or("message is required")?;
                self.speak(&user_id, text)?;
            }
            "EquipItemRequest" => {
                let key = required_str(&message.data, "expectedItemConfigKey")?;
                let stack = message
                    .data
                    .get("stackIndex")
                    .and_then(Value::as_u64)
                    .map(|v| v as usize);
                self.set_equipped(&user_id, key, stack, true)?;
            }
            "UnequipItemRequest" => {
                let key = required_str(&message.data, "expectedItemConfigKey")?;
                let stack = message
                    .data
                    .get("stackIndex")
                    .and_then(Value::as_u64)
                    .map(|v| v as usize);
                self.set_equipped(&user_id, key, stack, false)?;
            }
            "CraftItemRequest" => {
                self.craft(&user_id, required_str(&message.data, "itemConfigKey")?)?
            }
            "DropItemRequest" => {
                let key = required_str(&message.data, "itemConfigKey")?;
                let stack = message
                    .data
                    .get("stackIndex")
                    .and_then(Value::as_u64)
                    .unwrap_or(0) as usize;
                let amount = message
                    .data
                    .get("amountFromStack")
                    .and_then(Value::as_u64)
                    .map(|v| v as u32);
                self.drop_item(&user_id, key, stack, amount)?;
            }
            "UseEquippedToolItemRequest" => self.use_equipped(&user_id)?,
            "SetShouldSpectateByDefaultRequest" => {
                let value = message
                    .data
                    .get("shouldSpectateByDefault")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                self.update_client_state(client_id, |state| {
                    state.should_spectate_by_default = value
                })?;
            }
            "SetPerspectiveEntityIdOverrideRequest" => {
                let value = message
                    .data
                    .get("perspectiveEntityIdOverride")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                self.update_client_state(client_id, |state| {
                    state.perspective_entity_id_override = value
                })?;
            }
            "NotifyClientActive" | "ClearPendingInteractionTargetRequest" => {}
            other => return Err(format!("unsupported client message: {other}")),
        }
        Ok(())
    }

    pub fn tick(&mut self, delta: f64) {
        self.simulation_time += delta;
        let mut completed = Vec::new();
        let mut due_farms = Vec::new();
        let mut arrivals = Vec::new();
        for entity in self.entities.values() {
            if entity
                .farm()
                .and_then(|farm| farm.batch.as_ref())
                .is_some_and(|b| b.ready <= self.simulation_time)
            {
                due_farms.push(entity.entity_id.clone());
            }
            if entity
                .freight()
                .is_some_and(|load| load.arrival <= self.simulation_time)
            {
                arrivals.push(entity.entity_id.clone());
            }
            let growth = entity.components.iter().find_map(|c| match c {
                Component::GrowerComponentData(v) => v.active_growth.as_ref(),
                _ => None,
            });
            if let Some(growth) = growth {
                let duration = catalog::item_config(&self.configs, &growth.item_config_key)
                    .and_then(|v| v.growable_config.as_ref())
                    .map(|v| v.time_to_grow)
                    .unwrap_or(10.0);
                if self.simulation_time - growth.start_time >= duration {
                    completed.push(entity.entity_id.clone());
                }
            }
        }
        for id in completed {
            self.complete_growth(&id);
        }
        for id in due_farms {
            self.finish_batch(&id);
        }
        for id in arrivals {
            self.deliver_freight(&id);
        }
        let interactions = std::mem::take(&mut self.pending_interactions);
        for pending in interactions {
            if self.simulation_time >= pending.execute_at {
                if let Err(error) = self.interact(&pending.user_id, &pending.target_id) {
                    self.alert(error);
                }
            } else {
                self.pending_interactions.push(pending);
            }
        }
    }

    fn complete_growth(&mut self, entity_id: &str) {
        let Some(entity) = self.entities.get_mut(entity_id) else {
            return;
        };
        let mut harvested = None;
        for component in &mut entity.components {
            if let Component::GrowerComponentData(grower) = component {
                harvested = grower.active_growth.take().map(|_| "tomato".to_string());
            }
        }
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        if let Some(key) = harvested {
            let position = self
                .entities
                .get(entity_id)
                .and_then(|e| e.position(self.simulation_time))
                .unwrap_or(Vec2::ZERO);
            self.spawn_item(&key, 2, Vec2::new(position.x + 20.0, position.y), true);
        }
    }

    fn player_id(&self, user_id: &str) -> Option<String> {
        self.entities.values().find(|entity| entity.components.iter().any(|component| matches!(component, Component::UserControlledComponentData(v) if v.user_id == user_id))).map(|entity| entity.entity_id.clone())
    }

    fn spawn_player_for(&mut self, user_id: &str) {
        if self.player_id(user_id).is_some() {
            return;
        }
        let entity_id = self.next_id("player");
        let player_number = self
            .entities
            .values()
            .filter(|e| {
                e.components
                    .iter()
                    .any(|c| matches!(c, Component::UserControlledComponentData(_)))
            })
            .count()
            + 1;
        let player_name = if player_number == 1 {
            "Player".to_owned()
        } else {
            format!("Player {player_number}")
        };
        let spawn_position = self.nearest_open_walking_point(Vec2::new(
            2500.0 + (player_number % 8) as f32 * 50.0,
            2500.0,
        ));
        let entity = EntityData {
            entity_id: entity_id.clone(),
            components: vec![
                position_component(spawn_position, self.simulation_time),
                Component::CharacterComponentData(player_character(&player_name)),
                Component::InventoryComponentData(InventoryComponentData::default()),
                Component::UserControlledComponentData(UserControlledComponentData {
                    user_id: user_id.into(),
                }),
                Component::FogOfWarComponentData(FogOfWarComponentData::default()),
            ],
        };
        self.entities.insert(entity_id, entity.clone());
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
    }

    fn move_player(&mut self, user_id: &str, point: Vec2) -> Result<f64, String> {
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        self.move_entity(&id, point)
    }

    fn move_entity(&mut self, id: &str, point: Vec2) -> Result<f64, String> {
        let bounds = Vec2::new(4096.0, 4096.0);
        let target = point.clamped(bounds);
        let start = self
            .entities
            .get(id)
            .expect("id came from map")
            .position(self.simulation_time)
            .unwrap_or(Vec2::ZERO);
        let path = self.find_walking_path(start, target);
        let mut key_frames = vec![KeyFrame {
            time: self.simulation_time,
            value: start,
        }];
        let mut cursor = start;
        let mut arrival_time = self.simulation_time;
        for point in path {
            arrival_time += (cursor.distance(point) as f64 / MOVE_SPEED).max(0.001);
            key_frames.push(KeyFrame {
                time: arrival_time,
                value: point,
            });
            cursor = point;
        }
        if key_frames.len() == 1 {
            arrival_time += 0.01;
            key_frames.push(KeyFrame {
                time: arrival_time,
                value: start,
            });
        }
        let entity = self.entities.get_mut(id).expect("id came from map");
        for component in &mut entity.components {
            if let Component::PositionComponentData(position) = component {
                position.movement_id = short_id("move");
                position.position_animation = Vec2Animation {
                    key_frames: key_frames.clone(),
                };
            }
        }
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(arrival_time)
    }

    fn find_walking_path(&self, start: Vec2, target: Vec2) -> Vec<Vec2> {
        const CELL: f32 = 32.0;
        const GRID: i32 = 128;
        let to_cell = |point: Vec2| {
            (
                (point.y / CELL).floor().clamp(0.0, (GRID - 1) as f32) as i32,
                (point.x / CELL).floor().clamp(0.0, (GRID - 1) as f32) as i32,
            )
        };
        let start_cell = to_cell(start);
        let desired_goal = to_cell(target);
        let mut blocked = HashSet::new();
        for entity in self.entities.values() {
            let Some(item) = component_item(entity) else {
                continue;
            };
            let Some(config) = catalog::item_config(&self.configs, &item.item_config_key) else {
                continue;
            };
            let Some(collision) = config.collision_config.as_ref() else {
                continue;
            };
            if !collision.flags.iter().any(|flag| flag == "Walking") {
                continue;
            }
            let Some(position) = entity.position(self.simulation_time) else {
                continue;
            };
            let center = to_cell(Vec2::new(
                position.x - collision.collision_offset.x,
                position.y - collision.collision_offset.y,
            ));
            let first_row = center.0 - collision.height as i32 / 2;
            let first_col = center.1 - collision.width as i32 / 2;
            for row in first_row..first_row + collision.height as i32 {
                for col in first_col..first_col + collision.width as i32 {
                    if (0..GRID).contains(&row) && (0..GRID).contains(&col) {
                        blocked.insert((row, col));
                    }
                }
            }
        }
        blocked.remove(&start_cell);
        let goal = if !blocked.contains(&desired_goal) {
            desired_goal
        } else {
            (1..GRID)
                .find_map(|radius| {
                    (-radius..=radius).find_map(|row_delta| {
                        [-radius, radius].into_iter().find_map(|col_delta| {
                            let candidate =
                                (desired_goal.0 + row_delta, desired_goal.1 + col_delta);
                            ((0..GRID).contains(&candidate.0)
                                && (0..GRID).contains(&candidate.1)
                                && !blocked.contains(&candidate))
                            .then_some(candidate)
                        })
                    })
                })
                .unwrap_or(start_cell)
        };
        if goal == start_cell {
            return Vec::new();
        }
        let heuristic = |cell: (i32, i32)| (cell.0 - goal.0).abs() + (cell.1 - goal.1).abs();
        let mut open = BinaryHeap::new();
        let mut cost = HashMap::new();
        let mut came_from = HashMap::new();
        cost.insert(start_cell, 0_i32);
        open.push(Reverse((heuristic(start_cell), start_cell.0, start_cell.1)));
        while let Some(Reverse((_, row, col))) = open.pop() {
            let current = (row, col);
            if current == goal {
                break;
            }
            let current_cost = cost[&current];
            for next in [
                (row - 1, col),
                (row + 1, col),
                (row, col - 1),
                (row, col + 1),
            ] {
                if !(0..GRID).contains(&next.0)
                    || !(0..GRID).contains(&next.1)
                    || blocked.contains(&next)
                {
                    continue;
                }
                let next_cost = current_cost + 1;
                if cost.get(&next).is_none_or(|known| next_cost < *known) {
                    cost.insert(next, next_cost);
                    came_from.insert(next, current);
                    open.push(Reverse((next_cost + heuristic(next), next.0, next.1)));
                }
            }
        }
        if !came_from.contains_key(&goal) {
            return vec![target];
        }
        let mut cells = vec![goal];
        let mut cursor = goal;
        while cursor != start_cell {
            cursor = came_from[&cursor];
            cells.push(cursor);
        }
        cells.reverse();
        let mut turns = Vec::new();
        let mut previous_direction = None;
        for pair in cells.windows(2) {
            let direction = (pair[1].0 - pair[0].0, pair[1].1 - pair[0].1);
            if previous_direction.is_some_and(|previous| previous != direction) {
                let cell = pair[0];
                turns.push(Vec2::new(
                    (cell.1 as f32 + 0.5) * CELL,
                    (cell.0 as f32 + 0.5) * CELL,
                ));
            }
            previous_direction = Some(direction);
        }
        let final_point = if goal == desired_goal {
            target
        } else {
            Vec2::new((goal.1 as f32 + 0.5) * CELL, (goal.0 as f32 + 0.5) * CELL)
        };
        turns.push(final_point);
        turns
    }

    fn nearest_open_walking_point(&self, desired: Vec2) -> Vec2 {
        const CELL: f32 = 32.0;
        const GRID: i32 = 128;
        let desired_cell = (
            (desired.y / CELL).floor().clamp(0.0, (GRID - 1) as f32) as i32,
            (desired.x / CELL).floor().clamp(0.0, (GRID - 1) as f32) as i32,
        );
        let blocked = |candidate: (i32, i32)| {
            self.entities.values().any(|entity| {
                let Some(item) = component_item(entity) else {
                    return false;
                };
                let Some(config) = catalog::item_config(&self.configs, &item.item_config_key)
                else {
                    return false;
                };
                let Some(collision) = config.collision_config.as_ref() else {
                    return false;
                };
                if !collision.flags.iter().any(|flag| flag == "Walking") {
                    return false;
                }
                let Some(position) = entity.position(self.simulation_time) else {
                    return false;
                };
                let center_row =
                    ((position.y - collision.collision_offset.y) / CELL).floor() as i32;
                let center_col =
                    ((position.x - collision.collision_offset.x) / CELL).floor() as i32;
                let first_row = center_row - collision.height as i32 / 2;
                let first_col = center_col - collision.width as i32 / 2;
                candidate.0 >= first_row
                    && candidate.0 < first_row + collision.height as i32
                    && candidate.1 >= first_col
                    && candidate.1 < first_col + collision.width as i32
            })
        };
        let open = (0..GRID)
            .find_map(|radius| {
                (-radius..=radius).find_map(|row_delta| {
                    (-radius..=radius).find_map(|col_delta| {
                        if radius > 0 && row_delta.abs() != radius && col_delta.abs() != radius {
                            return None;
                        }
                        let candidate = (desired_cell.0 + row_delta, desired_cell.1 + col_delta);
                        ((0..GRID).contains(&candidate.0)
                            && (0..GRID).contains(&candidate.1)
                            && !blocked(candidate))
                        .then_some(candidate)
                    })
                })
            })
            .unwrap_or(desired_cell);
        Vec2::new((open.1 as f32 + 0.5) * CELL, (open.0 as f32 + 0.5) * CELL)
    }

    fn nearest_open_item_point(&self, key: &str, desired: Vec2) -> Vec2 {
        const CELL: f32 = 32.0;
        const GRID: i32 = 128;
        let Some(config) = catalog::item_config(&self.configs, key) else {
            return desired;
        };
        let Some(collision) = config.collision_config.as_ref() else {
            return desired;
        };
        if !collision.flags.iter().any(|flag| flag == "Placement") {
            return desired;
        }
        let desired_center = Vec2::new(
            desired.x - collision.collision_offset.x,
            desired.y - collision.collision_offset.y,
        );
        let desired_cell = (
            (desired_center.y / CELL)
                .floor()
                .clamp(0.0, (GRID - 1) as f32) as i32,
            (desired_center.x / CELL)
                .floor()
                .clamp(0.0, (GRID - 1) as f32) as i32,
        );
        let occupied = |row: i32, col: i32| {
            self.entities.values().any(|entity| {
                let Some(item) = component_item(entity) else {
                    return false;
                };
                let Some(config) = catalog::item_config(&self.configs, &item.item_config_key)
                else {
                    return false;
                };
                let Some(other) = config.collision_config.as_ref() else {
                    return false;
                };
                if !other.flags.iter().any(|flag| flag == "Placement") {
                    return false;
                }
                let Some(position) = entity.position(self.simulation_time) else {
                    return false;
                };
                let center_row = ((position.y - other.collision_offset.y) / CELL).floor() as i32;
                let center_col = ((position.x - other.collision_offset.x) / CELL).floor() as i32;
                let first_row = center_row - other.height as i32 / 2;
                let first_col = center_col - other.width as i32 / 2;
                row >= first_row
                    && row < first_row + other.height as i32
                    && col >= first_col
                    && col < first_col + other.width as i32
            })
        };
        let fits = |center: (i32, i32)| {
            let first_row = center.0 - collision.height as i32 / 2;
            let first_col = center.1 - collision.width as i32 / 2;
            (first_row..first_row + collision.height as i32).all(|row| {
                (first_col..first_col + collision.width as i32).all(|col| {
                    (0..GRID).contains(&row) && (0..GRID).contains(&col) && !occupied(row, col)
                })
            })
        };
        let open = (0..GRID)
            .find_map(|radius| {
                (-radius..=radius).find_map(|row_delta| {
                    (-radius..=radius).find_map(|col_delta| {
                        if radius > 0 && row_delta.abs() != radius && col_delta.abs() != radius {
                            return None;
                        }
                        let candidate = (desired_cell.0 + row_delta, desired_cell.1 + col_delta);
                        fits(candidate).then_some(candidate)
                    })
                })
            })
            .unwrap_or(desired_cell);
        Vec2::new(
            (open.1 as f32 + 0.5) * CELL + collision.collision_offset.x,
            (open.0 as f32 + 0.5) * CELL + collision.collision_offset.y,
        )
    }

    fn speak(&mut self, user_id: &str, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() || text.len() > 500 {
            return Err("message must contain 1-500 characters".into());
        }
        if let Some(name) = text.strip_prefix("/name ") {
            return self.rename(user_id, name);
        }
        if let Some(rest) = text.strip_prefix("/give-item ") {
            let mut parts = rest.split_whitespace();
            let key = parts.next().ok_or("item key is required")?;
            let amount = parts
                .next()
                .unwrap_or("1")
                .parse::<u32>()
                .map_err(|_| "invalid amount")?;
            return self.give_item(user_id, key, amount);
        }
        if let Some(rest) = text.strip_prefix("/take-item ") {
            let mut parts = rest.split_whitespace();
            let key = parts.next().ok_or("item key is required")?;
            let amount = parts
                .next()
                .unwrap_or("1")
                .parse::<u32>()
                .map_err(|_| "invalid amount")?;
            return self.take_item(user_id, key, amount);
        }
        if let Some(rest) = text.strip_prefix("/spawn-item ") {
            let mut parts = rest.split_whitespace();
            let key = parts.next().ok_or("item key is required")?;
            let amount = parts
                .next()
                .unwrap_or("1")
                .parse::<u32>()
                .map_err(|_| "invalid amount")?;
            let id = self.player_id(user_id).ok_or("no controlled character")?;
            let position = self
                .entities
                .get(&id)
                .and_then(|entity| entity.position(self.simulation_time))
                .unwrap_or(Vec2::ZERO);
            if catalog::item_config(&self.configs, key).is_none() {
                return Err("unknown item".into());
            }
            self.spawn_item(key, amount, Vec2::new(position.x + 50.0, position.y), true);
            return Ok(());
        }
        if let Some(rest) = text.strip_prefix("/give-item-near ") {
            let mut parts = rest.split_whitespace();
            let key = parts.next().ok_or("item key is required")?;
            let amount = parts
                .next()
                .unwrap_or("1")
                .parse::<u32>()
                .map_err(|_| "invalid amount")?;
            return self.give_item_to_nearest(user_id, key, amount);
        }
        if let Some(rest) = text.strip_prefix("/spawn-agent") {
            let mut parts = rest.split_whitespace();
            let _agent_type = parts.next().unwrap_or("json");
            let name = parts.collect::<Vec<_>>().join(" ");
            let player = self.player_id(user_id).ok_or("no controlled character")?;
            let position = self
                .entities
                .get(&player)
                .and_then(|entity| entity.position(self.simulation_time))
                .unwrap_or(Vec2::new(2048.0, 2048.0));
            self.spawn_agent(
                if name.is_empty() { "Agent" } else { &name },
                Vec2::new(position.x + 80.0, position.y + 30.0),
            );
            return Ok(());
        }
        if let Some(rest) = text.strip_prefix("/reroll") {
            let mut parts = rest.split_whitespace();
            return self.reroll(user_id, parts.next(), parts.next(), parts.next());
        }
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        self.speak_entity(&id, text)
    }

    fn speak_entity(&mut self, id: &str, text: &str) -> Result<(), String> {
        let message = SpokenMessage {
            message_id: short_id("message"),
            message: text.into(),
            sent_simulation_time: self.simulation_time,
        };
        let entity = self.entities.get_mut(id).expect("id came from map");
        for component in &mut entity.components {
            if let Component::CharacterComponentData(character) = component {
                character
                    .recent_spoken_messages
                    .retain(|v| self.simulation_time - v.sent_simulation_time < 30.0);
                character.recent_spoken_messages.push(message.clone());
            }
        }
        let entity = entity.clone();
        self.add_activity(
            Some(id.into()),
            Some(text.into()),
            Some(ActionType::Speak),
            None,
        );
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(())
    }

    fn rename(&mut self, user_id: &str, name: &str) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 40 {
            return Err("name must contain 1-40 characters".into());
        }
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        let entity = self.entities.get_mut(&id).unwrap();
        for component in &mut entity.components {
            if let Component::CharacterComponentData(character) = component {
                character.name = name.into();
            }
        }
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(())
    }

    fn give_item(&mut self, user_id: &str, key: &str, amount: u32) -> Result<(), String> {
        let config = catalog::item_config(&self.configs, key).ok_or("unknown item")?;
        if config.storable_config.is_none() {
            return Err("item cannot be stored".into());
        }
        let max = config
            .storable_config
            .as_ref()
            .and_then(|v| v.max_stack_size)
            .unwrap_or(u32::MAX);
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        let entity = self.entities.get_mut(&id).unwrap();
        let inventory = inventory_mut(entity).ok_or("character has no inventory")?;
        add_stack(inventory, key, amount, max);
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(())
    }

    fn take_item(&mut self, user_id: &str, key: &str, amount: u32) -> Result<(), String> {
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        let entity = self.entities.get_mut(&id).unwrap();
        let inventory = inventory_mut(entity).ok_or("character has no inventory")?;
        let available: u32 = inventory
            .item_stacks
            .iter()
            .filter(|stack| stack.item_config_key == key)
            .map(|stack| stack.amount)
            .sum();
        if available < amount {
            return Err("not enough items in inventory".into());
        }
        take_amount(inventory, key, amount);
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(())
    }

    fn give_item_to_nearest(
        &mut self,
        user_id: &str,
        key: &str,
        amount: u32,
    ) -> Result<(), String> {
        let source_id = self.player_id(user_id).ok_or("no controlled character")?;
        let source = self
            .entities
            .get(&source_id)
            .and_then(|entity| entity.position(self.simulation_time))
            .ok_or("character has no position")?;
        let target_id = self
            .entities
            .values()
            .filter(|entity| {
                entity.entity_id != source_id && component_character_data(entity).is_some()
            })
            .filter_map(|entity| {
                Some((
                    entity.entity_id.clone(),
                    entity.position(self.simulation_time)?.distance(source),
                ))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|value| value.0)
            .ok_or("no nearby character")?;
        let config = catalog::item_config(&self.configs, key).ok_or("unknown item")?;
        let max = config
            .storable_config
            .as_ref()
            .ok_or("item cannot be stored")?
            .max_stack_size
            .unwrap_or(u32::MAX);
        let entity = self.entities.get_mut(&target_id).unwrap();
        let inventory = inventory_mut(entity).ok_or("character has no inventory")?;
        add_stack(inventory, key, amount, max);
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(())
    }

    fn reroll(
        &mut self,
        user_id: &str,
        body_type: Option<&str>,
        skin_color: Option<&str>,
        hair_color: Option<&str>,
    ) -> Result<(), String> {
        let mut rng = rand::rng();
        let body_type = body_type
            .map(str::to_owned)
            .unwrap_or_else(|| ["male", "female"][rng.random_range(0..2)].to_owned());
        if !["male", "female"].contains(&body_type.as_str()) {
            return Err("gender must be male or female".into());
        }
        let skin_colors = ["light", "amber", "olive", "bronze", "brown", "black"];
        let skin_color = skin_color
            .map(str::to_owned)
            .unwrap_or_else(|| skin_colors[rng.random_range(0..skin_colors.len())].to_owned());
        if !skin_colors.contains(&skin_color.as_str()) {
            return Err("invalid skin color".into());
        }
        let hair_colors = ["blonde", "ash", "sandy", "black", "gray", "white", "rose"];
        let hair_color = hair_color
            .map(str::to_owned)
            .unwrap_or_else(|| hair_colors[rng.random_range(0..hair_colors.len())].to_owned());
        if !hair_colors.contains(&hair_color.as_str()) {
            return Err("invalid hair color".into());
        }
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        let entity = self.entities.get_mut(&id).unwrap();
        let character = component_character_data_mut(entity).ok_or("entity is not a character")?;
        character.body_selections = CharacterBodySelections {
            wardrobe: character.body_selections.wardrobe,
            skin_color,
            body_type: body_type.clone(),
            head: Some(
                if body_type == "female" {
                    "heads_human_female"
                } else {
                    "heads_human_male"
                }
                .into(),
            ),
            body: Some("body".into()),
            nose: Some("head_nose_straight".into()),
            wrinkles: None,
            hair: Some(CompositeAnimationSelection {
                key: if body_type == "female" {
                    "hair_swoop"
                } else {
                    "hair_spiked"
                }
                .into(),
                variant: hair_color,
            }),
            eyes: Some(CompositeAnimationSelection {
                key: "eyes".into(),
                variant: "brown".into(),
            }),
        };
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(())
    }

    fn set_equipped(
        &mut self,
        user_id: &str,
        key: &str,
        requested: Option<usize>,
        equipped: bool,
    ) -> Result<(), String> {
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        self.set_equipped_entity(&id, key, requested, equipped)
    }

    fn set_equipped_entity(
        &mut self,
        id: &str,
        key: &str,
        requested: Option<usize>,
        equipped: bool,
    ) -> Result<(), String> {
        let config = catalog::item_config(&self.configs, key).ok_or("unknown item")?;
        if config.equippable_config.is_none() {
            return Err("item cannot be equipped".into());
        }
        let entity = self
            .entities
            .get_mut(id)
            .ok_or("character does not exist")?;
        let inventory = inventory_mut(entity).ok_or("character has no inventory")?;
        let index = requested
            .or_else(|| {
                inventory
                    .item_stacks
                    .iter()
                    .position(|v| v.item_config_key == key)
            })
            .ok_or("item not in inventory")?;
        if inventory
            .item_stacks
            .get(index)
            .is_none_or(|v| v.item_config_key != key)
        {
            return Err("unexpected item in stack".into());
        }
        if equipped {
            for stack in &mut inventory.item_stacks {
                stack.is_equipped = false;
            }
        }
        inventory.item_stacks[index].is_equipped = equipped;
        apply_action_state(
            entity,
            self.simulation_time,
            if equipped {
                ActionType::EquipItem
            } else {
                ActionType::UnequipItem
            },
            None,
            0.35,
        );
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        self.add_activity(
            Some(id.into()),
            None,
            Some(if equipped {
                ActionType::EquipItem
            } else {
                ActionType::UnequipItem
            }),
            Some(key.into()),
        );
        Ok(())
    }

    fn craft(&mut self, user_id: &str, key: &str) -> Result<(), String> {
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        self.craft_for_entity(&id, key)
    }

    fn craft_for_entity(&mut self, id: &str, key: &str) -> Result<(), String> {
        let config = catalog::item_config(&self.configs, key)
            .ok_or("unknown item")?
            .clone();
        let craft = config
            .craftable_config
            .as_ref()
            .ok_or("item cannot be crafted")?;
        let position = self
            .entities
            .get(id)
            .and_then(|e| e.position(self.simulation_time))
            .unwrap_or(Vec2::ZERO);
        {
            let inventory = inventory_mut(
                self.entities
                    .get_mut(id)
                    .ok_or("character does not exist")?,
            )
            .ok_or("character has no inventory")?;
            for cost in &craft.crafting_cost.entries {
                let total: u32 = inventory
                    .item_stacks
                    .iter()
                    .filter(|v| v.item_config_key == cost.item_config_key)
                    .map(|v| v.amount)
                    .sum();
                if total < cost.amount {
                    return Err("cannot afford recipe".into());
                }
            }
            for cost in &craft.crafting_cost.entries {
                take_amount(inventory, &cost.item_config_key, cost.amount);
            }
            if let Some(storable) = &config.storable_config {
                add_stack(
                    inventory,
                    key,
                    craft.crafting_amount,
                    storable.max_stack_size.unwrap_or(u32::MAX),
                );
            }
        }
        apply_action_state(
            self.entities.get_mut(id).expect("character exists"),
            self.simulation_time,
            ActionType::Craft,
            None,
            0.45,
        );
        if config.storable_config.is_none() {
            self.spawn_item(key, craft.crafting_amount, position, true);
        }
        let entity = self.entities.get(id).unwrap().clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        self.add_activity(
            Some(id.into()),
            Some(format!("Crafted {}", config.name)),
            Some(ActionType::Craft),
            Some(key.into()),
        );
        Ok(())
    }

    fn drop_item(
        &mut self,
        user_id: &str,
        key: &str,
        index: usize,
        requested: Option<u32>,
    ) -> Result<(), String> {
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        self.drop_item_for_entity(&id, key, index, requested)
    }

    fn drop_item_for_entity(
        &mut self,
        id: &str,
        key: &str,
        index: usize,
        requested: Option<u32>,
    ) -> Result<(), String> {
        let position = self
            .entities
            .get(id)
            .and_then(|e| e.position(self.simulation_time))
            .unwrap_or(Vec2::ZERO);
        let inventory = inventory_mut(
            self.entities
                .get_mut(id)
                .ok_or("character does not exist")?,
        )
        .ok_or("character has no inventory")?;
        let stack = inventory
            .item_stacks
            .get(index)
            .ok_or("stack does not exist")?;
        if stack.item_config_key != key {
            return Err("unexpected item in stack".into());
        }
        let amount = requested.unwrap_or(stack.amount).min(stack.amount);
        inventory.item_stacks[index].amount -= amount;
        if inventory.item_stacks[index].amount == 0 {
            inventory.item_stacks.remove(index);
        }
        apply_action_state(
            self.entities.get_mut(id).expect("character exists"),
            self.simulation_time,
            ActionType::DropItem,
            None,
            0.45,
        );
        let entity = self.entities.get(id).unwrap().clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        self.spawn_item(
            key,
            amount,
            Vec2::new(position.x + 25.0, position.y + 10.0),
            true,
        );
        self.add_activity(
            Some(id.into()),
            None,
            Some(ActionType::DropItem),
            Some(key.into()),
        );
        Ok(())
    }

    fn use_equipped(&mut self, user_id: &str) -> Result<(), String> {
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        self.use_equipped_for_entity(&id)
    }

    fn use_equipped_for_entity(&mut self, id: &str) -> Result<(), String> {
        let position = self
            .entities
            .get(id)
            .and_then(|e| e.position(self.simulation_time))
            .unwrap_or(Vec2::ZERO);
        let key = inventory(self.entities.get(id).ok_or("character does not exist")?)
            .and_then(|i| i.item_stacks.iter().find(|s| s.is_equipped))
            .map(|s| s.item_config_key.clone())
            .ok_or("no tool equipped")?;
        if key == "hoe" {
            apply_action_state(
                self.entities.get_mut(id).expect("character exists"),
                self.simulation_time,
                ActionType::UseEquippedTool,
                None,
                0.8,
            );
            self.spawn_item("farm-plot", 1, position, true);
            let entity = self.entities.get(id).expect("character exists").clone();
            self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
                entity_data: entity,
                simulation_time: self.simulation_time,
            });
            self.add_activity(
                Some(id.into()),
                None,
                Some(ActionType::UseEquippedTool),
                Some("hoe".into()),
            );
            return Ok(());
        }
        Err("equipped item has no standalone action".into())
    }

    fn interact(&mut self, user_id: &str, target_id: &str) -> Result<(), String> {
        let player_id = self.player_id(user_id).ok_or("no controlled character")?;
        self.interact_entities(&player_id, target_id)
    }

    fn interact_entities(&mut self, player_id: &str, target_id: &str) -> Result<(), String> {
        let player_position = self
            .entities
            .get(player_id)
            .and_then(|e| e.position(self.simulation_time))
            .unwrap_or(Vec2::ZERO);
        let target = self
            .entities
            .get(target_id)
            .ok_or("target no longer exists")?;
        let target_position = target
            .position(self.simulation_time)
            .ok_or("target has no position")?;
        if player_position.distance(target_position) > 110.0 {
            return Err("target is too far away".into());
        }
        let target_key = target
            .components
            .iter()
            .find_map(|c| match c {
                Component::ItemComponentData(v) => Some((v.item_config_key.clone(), v.amount)),
                _ => None,
            })
            .ok_or("target is not an item")?;
        let target_config = catalog::item_config(&self.configs, &target_key.0)
            .ok_or("unknown target item")?
            .clone();
        if let Some(storable) = target_config.storable_config {
            let player = self.entities.get_mut(player_id).unwrap();
            apply_action_state(
                player,
                self.simulation_time,
                ActionType::PickUpItem,
                Some(target_id.into()),
                0.45,
            );
            let inventory = inventory_mut(player).unwrap();
            add_stack(
                inventory,
                &target_key.0,
                target_key.1,
                storable.max_stack_size.unwrap_or(u32::MAX),
            );
            self.destroy_entity(target_id);
            let player = self.entities.get(player_id).unwrap().clone();
            self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
                entity_data: player,
                simulation_time: self.simulation_time,
            });
            self.add_activity(
                Some(player_id.into()),
                Some(format!("Picked up {}", target_config.name)),
                Some(ActionType::PickUpItem),
                Some(target_key.0),
            );
            return Ok(());
        }
        if target_config.damageable_config.is_some() {
            let equipped = inventory(self.entities.get(player_id).unwrap())
                .and_then(|i| i.item_stacks.iter().find(|s| s.is_equipped))
                .map(|s| s.item_config_key.clone());
            let required = target_config
                .damageable_config
                .as_ref()
                .and_then(|v| v.damageable_by_equipped_tool_item_config_key.as_ref());
            if equipped.as_ref() != required {
                return Err(format!(
                    "requires equipped {}",
                    required.map(String::as_str).unwrap_or("tool")
                ));
            }
            apply_action_state(
                self.entities.get_mut(player_id).unwrap(),
                self.simulation_time,
                ActionType::UseToolToDamageEntity,
                Some(target_id.into()),
                1.0,
            );
            let drops = target_config
                .spawn_item_on_kill_config
                .as_ref()
                .map(|v| v.spawn_item_config_key.clone());
            self.destroy_entity(target_id);
            if let Some(drop) = drops {
                let amount = if drop == "wood" { 20 } else { 10 };
                self.spawn_item(&drop, amount, target_position, true);
            }
            self.add_activity(
                Some(player_id.into()),
                Some(format!("Harvested {}", target_config.name)),
                Some(ActionType::UseToolToKillEntity),
                Some(target_key.0),
            );
            return Ok(());
        }
        if target_config.grower_config.is_some() {
            let equipped = inventory(self.entities.get(player_id).unwrap())
                .and_then(|i| {
                    i.item_stacks
                        .iter()
                        .position(|s| s.is_equipped && s.item_config_key == "tomato-seeds")
                })
                .ok_or("equip tomato seeds first")?;
            let inventory = inventory_mut(self.entities.get_mut(player_id).unwrap()).unwrap();
            inventory.item_stacks[equipped].amount -= 1;
            if inventory.item_stacks[equipped].amount == 0 {
                inventory.item_stacks.remove(equipped);
            }
            apply_action_state(
                self.entities.get_mut(player_id).unwrap(),
                self.simulation_time,
                ActionType::PlaceGrowableInGrower,
                Some(target_id.into()),
                0.6,
            );
            let target = self.entities.get_mut(target_id).unwrap();
            let grower = target
                .components
                .iter_mut()
                .find_map(|c| match c {
                    Component::GrowerComponentData(v) => Some(v),
                    _ => None,
                })
                .ok_or("grower state is missing")?;
            if grower.active_growth.is_some() {
                return Err("farm plot is already growing".into());
            }
            grower.active_growth = Some(ActiveGrowth {
                start_time: self.simulation_time,
                item_config_key: "tomato-seeds".into(),
            });
            let target = target.clone();
            self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
                entity_data: target,
                simulation_time: self.simulation_time,
            });
            let player = self.entities.get(player_id).unwrap().clone();
            self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
                entity_data: player,
                simulation_time: self.simulation_time,
            });
            self.add_activity(
                Some(player_id.into()),
                None,
                Some(ActionType::PlaceGrowableInGrower),
                Some(target_key.0),
            );
            return Ok(());
        }
        Err("no interaction is available".into())
    }

    fn update_client_state(
        &mut self,
        client_id: &str,
        update: impl FnOnce(&mut GameClientStateComponentData),
    ) -> Result<(), String> {
        let id = format!("game-client-state:{client_id}");
        let entity = self.entities.get_mut(&id).ok_or("client state not found")?;
        let state = entity
            .components
            .iter_mut()
            .find_map(|v| match v {
                Component::GameClientStateComponentData(state) => Some(state),
                _ => None,
            })
            .ok_or("client state component not found")?;
        update(state);
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(())
    }

    fn spawn_item(&mut self, key: &str, amount: u32, position: Vec2, notify: bool) -> EntityId {
        let position = self.nearest_open_item_point(key, position);
        let id = self.next_id("item");
        let config = catalog::item_config(&self.configs, key).cloned();
        let mut components = vec![
            position_component(position, self.simulation_time),
            Component::ItemComponentData(ItemComponentData {
                item_config_key: key.into(),
                amount,
            }),
            Component::FogOfWarComponentData(FogOfWarComponentData::default()),
        ];
        if let Some(config) = config {
            if let Some(damageable) = config.damageable_config {
                components.push(Component::DamageableComponentData(
                    DamageableComponentData {
                        hp: damageable.max_hp,
                        killed_at_time: None,
                    },
                ));
            }
            if config.grower_config.is_some() {
                components.push(Component::GrowerComponentData(GrowerComponentData {
                    active_growth: None,
                }));
            }
        }
        let entity = EntityData {
            entity_id: id.clone(),
            components,
        };
        self.entities.insert(id.clone(), entity.clone());
        if notify {
            self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
                entity_data: entity,
                simulation_time: self.simulation_time,
            });
        }
        id
    }

    fn destroy_entity(&mut self, id: &str) {
        if self.entities.remove(id).is_some() {
            self.agent_debug_info.remove(id);
            self.agent_sync_in_flight.remove(id);
            self.agent_last_activity_index.remove(id);
            self.broadcast(ServerMessage::EntityDestroyedWebSocketMessage {
                entity_id: id.into(),
                simulation_time: self.simulation_time,
            });
        }
    }

    fn add_activity(
        &mut self,
        source: Option<EntityId>,
        message: Option<String>,
        action: Option<ActionType>,
        item: Option<String>,
    ) {
        let source_location = source
            .as_deref()
            .and_then(|id| self.entities.get(id))
            .and_then(|entity| entity.position(self.simulation_time));
        let entry = ActivityStreamEntry {
            time: self.simulation_time,
            title: None,
            message,
            long_message: None,
            should_report_to_ai: true,
            action_type: action,
            action_result_type: Some(ActionResultType::Success),
            source_entity_id: source,
            source_location,
            target_entity_id: None,
            target_item_config_key: item,
            only_show_for_perspective_entity: false,
            observed_by_entity_ids: None,
            extra: BTreeMap::new(),
        };
        self.push_activity_entry(entry);
    }

    fn add_agent_debug_activity(
        &mut self,
        source: &str,
        title: String,
        message: Option<String>,
        long_message: Option<String>,
    ) {
        let source_location = self
            .entities
            .get(source)
            .and_then(|entity| entity.position(self.simulation_time));
        self.push_activity_entry(ActivityStreamEntry {
            time: self.simulation_time,
            title: Some(title),
            message,
            long_message,
            should_report_to_ai: false,
            action_type: None,
            action_result_type: None,
            source_entity_id: Some(source.to_owned()),
            source_location,
            target_entity_id: None,
            target_item_config_key: None,
            only_show_for_perspective_entity: true,
            observed_by_entity_ids: None,
            extra: BTreeMap::new(),
        });
    }

    fn push_activity_entry(&mut self, entry: ActivityStreamEntry) {
        let (entity, removed_oldest) = {
            let entity = self.entities.get_mut("activity-stream").unwrap();
            let mut removed_oldest = false;
            if let Some(stream) = entity.components.iter_mut().find_map(|c| match c {
                Component::ActivityStreamComponentData(v) => Some(v),
                _ => None,
            }) {
                stream.activity_stream.push(entry);
                if stream.activity_stream.len() > 300 {
                    stream.activity_stream.remove(0);
                    removed_oldest = true;
                }
            }
            (entity.clone(), removed_oldest)
        };
        if removed_oldest {
            for cursor in self.agent_last_activity_index.values_mut() {
                *cursor = cursor.saturating_sub(1);
            }
        }
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
    }

    fn broadcast(&mut self, message: ServerMessage) {
        if let Ok(value) = serde_json::to_value(&message) {
            self.replay_messages.push(ReplaySentMessage {
                message: value.clone(),
                simulation_time: self.simulation_time,
            });
            if self.replay_messages.len() > 20_000 {
                self.replay_messages.remove(0);
            }
            let _ = self.events.send(value.to_string());
        }
    }

    pub fn alert(&self, message: impl Into<String>) {
        let message = ServerMessage::AlertWebSocketMessage {
            message: message.into(),
            mode: "Alert".into(),
        };
        if let Ok(text) = serde_json::to_string(&message) {
            let _ = self.events.send(text);
        }
    }

    pub fn replay(&self) -> ReplayData {
        ReplayData {
            compatibility_version: 1,
            simulation_started_at_unix_time: self.started_at_unix_time,
            replay_generated_at_simulation_time: self.simulation_time,
            scenario_info: self.scenario.clone(),
            configs: self.configs.clone(),
            simulation_id: self.id.clone(),
            sent_messages: self.replay_messages.clone(),
        }
    }

    /// Build one backwards-compatible `/api/sync` request per idle agent.
    pub fn take_agent_sync_requests(&mut self) -> Vec<(EntityId, Value)> {
        let agent_ids: Vec<_> = self
            .entities
            .values()
            .filter(|entity| {
                entity.components.iter().any(|component| {
                    matches!(component, Component::AgentControlledComponentData(_))
                })
            })
            .map(|entity| entity.entity_id.clone())
            .filter(|id| !self.agent_sync_in_flight.contains(id))
            .collect();
        let mut requests = Vec::new();
        for id in agent_ids {
            let activity_start = self
                .agent_last_activity_index
                .get(&id)
                .copied()
                .unwrap_or(0);
            if let Some(request) = self.build_agent_sync_request(&id, activity_start) {
                self.agent_sync_in_flight.insert(id.clone());
                self.agent_last_activity_index
                    .insert(id.clone(), self.activity_stream_len());
                requests.push((id, request));
            }
        }
        requests
    }

    fn build_agent_sync_request(&self, agent_id: &str, activity_start: usize) -> Option<Value> {
        let entity = self.entities.get(agent_id)?;
        let character = entity
            .components
            .iter()
            .find_map(|component| match component {
                Component::CharacterComponentData(value) => Some(value),
                _ => None,
            })?;
        let agent = entity
            .components
            .iter()
            .find_map(|component| match component {
                Component::AgentControlledComponentData(value) => Some(value),
                _ => None,
            })?;
        let center = entity.position(self.simulation_time)?;
        let inventory = inventory(entity).cloned().unwrap_or_default();
        let nearby = self
            .entities
            .values()
            .filter(|other| {
                other
                    .position(self.simulation_time)
                    .is_some_and(|position| position.distance(center) <= agent.observation_distance)
            })
            .map(|other| {
                let info = self.entity_info_value(other);
                json!({
                    "newEntity": { "entityInfoWrapper": wrap_entity_info(info, &other.entity_id) },
                    "entityChanged": null,
                    "entityDestroyed": null
                })
            })
            .collect::<Vec<_>>();
        let recent_activity = self
            .activity_stream()
            .into_iter()
            .flat_map(|stream| stream.activity_stream.iter().skip(activity_start))
            .filter(|entry| {
                if !entry.should_report_to_ai {
                    return false;
                }
                if let Some(observers) = &entry.observed_by_entity_ids {
                    return observers.iter().any(|observer| observer == agent_id);
                }
                entry
                    .source_location
                    .is_none_or(|location| location.distance(center) <= agent.observation_distance)
            })
            .map(agent_activity_value)
            .collect::<Vec<_>>();
        let stacks = inventory
            .item_stacks
            .iter()
            .enumerate()
            .map(|(index, stack)| {
                let item = catalog::item_config(&self.configs, &stack.item_config_key);
                let info = json!({
                    "amount": stack.amount,
                    "itemConfigKey": stack.item_config_key,
                    "itemName": item.map(|value| value.name.as_str()).unwrap_or(&stack.item_config_key),
                    "itemDescription": item.map(|value| value.description.as_str()).unwrap_or(""),
                    "canBeEquipped": item.is_some_and(|value| value.equippable_config.is_some()),
                    "canBeDropped": item.and_then(|value| value.storable_config.as_ref()).is_some_and(|value| value.can_be_dropped),
                    "isEquipped": stack.is_equipped,
                    "spawnItemOnUseConfigKey": item.and_then(|value| value.spawn_item_on_use_config.as_ref()).map(|value| value.spawn_item_config_key.as_str())
                });
                json!({
                    "itemStackInfo": info,
                    "serializedAsJavaScript": info.to_string(),
                    "javaScriptVariableName": format!("inventoryItem{index}")
                })
            })
            .collect::<Vec<_>>();
        let recipes = self
            .configs
            .iter()
            .filter_map(|config| match config {
                Config::ItemConfig(item) => {
                    item.craftable_config.as_ref().map(|craft| (item, craft))
                }
                _ => None,
            })
            .enumerate()
            .map(|(index, (item, craft))| {
                let can_afford = craft.crafting_cost.entries.iter().all(|cost| {
                    inventory
                        .item_stacks
                        .iter()
                        .filter(|stack| stack.item_config_key == cost.item_config_key)
                        .map(|stack| stack.amount)
                        .sum::<u32>()
                        >= cost.amount
                });
                let info = json!({
                    "itemConfigKey": item.key, "itemName": item.name,
                    "description": item.description, "cost": craft.crafting_cost,
                    "amount": craft.crafting_amount, "canCurrentlyAfford": can_afford
                });
                json!({
                    "craftingRecipeInfo": info,
                    "serializedAsJavaScript": info.to_string(),
                    "javaScriptVariableName": format!("recipe{index}")
                })
            })
            .collect::<Vec<_>>();
        let self_info = self.entity_info_value(entity);
        Some(json!({
            "input": {
                "agentType": agent.agent_type,
                "syncId": short_id("sync"),
                "agentId": agent.agent_id,
                "simulationId": self.id,
                "simulationTime": self.simulation_time,
                "selfInfo": {
                    "entityInfoWrapper": wrap_entity_info(self_info, agent_id),
                    "corePersonality": agent.core_personality,
                    "initialMemories": [],
                    "observationRadius": character.observation_radius,
                    "inventoryInfo": { "itemStacks": stacks },
                    "equippedItemConfigKey": inventory.item_stacks.iter().find(|stack| stack.is_equipped).map(|stack| stack.item_config_key.as_str())
                },
                "newObservations": {
                    "entityObservationEvents": nearby, "scriptExecutionErrors": [],
                    "movementRecords": [], "activityStreamEntries": recent_activity,
                    "actionResults": [], "startedActionUniqueIds": []
                },
                "gameConstants": { "distanceUnit": "centimeters", "peopleSize": 40.0 },
                "gameSimulationInfo": {
                    "worldBounds": { "x": 4096.0, "y": 4096.0 },
                    "craftingRecipeInfoWrappers": recipes
                },
                "agentTypeScriptInterfaceString": "",
                "mostRecentCompletedScriptId": null
            }
        }))
    }

    fn activity_stream(&self) -> Option<&ActivityStreamComponentData> {
        self.entities
            .get("activity-stream")?
            .components
            .iter()
            .find_map(|component| match component {
                Component::ActivityStreamComponentData(stream) => Some(stream),
                _ => None,
            })
    }

    fn activity_stream_len(&self) -> usize {
        self.activity_stream()
            .map(|stream| stream.activity_stream.len())
            .unwrap_or(0)
    }

    fn entity_info_value(&self, entity: &EntityData) -> Value {
        let position = entity.position(self.simulation_time).unwrap_or(Vec2::ZERO);
        let item = component_item(entity);
        let character = entity
            .components
            .iter()
            .find_map(|component| match component {
                Component::CharacterComponentData(value) => Some(value),
                _ => None,
            });
        let damageable = entity
            .components
            .iter()
            .find_map(|component| match component {
                Component::DamageableComponentData(value) => Some(value),
                _ => None,
            });
        let item_config =
            item.and_then(|value| catalog::item_config(&self.configs, &value.item_config_key));
        json!({
            "observedAtSimulationTime": self.simulation_time,
            "entityId": entity.entity_id, "location": position,
            "isVisible": true, "isStale": false,
            "itemInfo": item.map(|value| json!({
                "itemConfigKey": value.item_config_key,
                "itemName": item_config.map(|config| config.name.as_str()).unwrap_or(&value.item_config_key),
                "description": item_config.map(|config| config.description.as_str()).unwrap_or(""),
                "canBePickedUp": item_config.is_some_and(|config| config.storable_config.is_some()),
                "amount": value.amount
            })),
            "damageableInfo": damageable.map(|value| json!({
                "damageableByEquippedToolItemConfigKey": item_config.and_then(|config| config.damageable_config.as_ref()).and_then(|config| config.damageable_by_equipped_tool_item_config_key.as_ref()),
                "hp": value.hp
            })),
            "characterInfo": character.map(|value| json!({
                "name": value.name, "gender": value.body_selections.body_type,
                "skinColor": value.body_selections.skin_color, "age": value.age,
                "description": "", "equippedItemInfo": null,
                "hairColor": value.body_selections.hair.as_ref().map(|hair| hair.variant.as_str()),
                "hairStyle": value.body_selections.hair.as_ref().map(|hair| hair.key.as_str())
            })),
            "growerInfo": null
        })
    }

    pub fn apply_agent_sync_response(&mut self, agent_id: &str, response: Value) {
        self.agent_sync_in_flight.remove(agent_id);
        let mut final_status = "Idle".to_owned();
        let mut final_error = None;
        let mut action_errors = Vec::new();
        if let Some(outputs) = response.get("outputs").and_then(Value::as_array) {
            for output in outputs {
                self.record_agent_output_metadata(agent_id, output);
                if let Some(status) = output.get("agentStatus").and_then(Value::as_str) {
                    final_status = status.to_owned();
                }
                if let Some(error) = output.get("error").and_then(Value::as_str) {
                    final_status = "Error".into();
                    final_error = Some(error.to_owned());
                }
                if let Some(actions) = output.get("actions").and_then(Value::as_array) {
                    for action in actions {
                        if let Err(error) = self.apply_agent_action(agent_id, action) {
                            let action_id = action
                                .get("actionUniqueId")
                                .and_then(Value::as_str)
                                .unwrap_or("unknown");
                            action_errors.push(format!("{action_id}: {error}"));
                        }
                    }
                }
            }
        }
        if !action_errors.is_empty() {
            final_status = "Error".into();
            let action_error = action_errors.join("\n");
            final_error = Some(match final_error {
                Some(error) => format!("{error}\n{action_error}"),
                None => action_error,
            });
        }
        self.update_agent_status(agent_id, &final_status, final_error.as_deref());
    }

    fn record_agent_output_metadata(&mut self, agent_id: &str, output: &Value) {
        if let Some(debug_info) = output.get("debugInfoByKey").and_then(Value::as_object) {
            let stored = self
                .agent_debug_info
                .entry(agent_id.to_owned())
                .or_default();
            for (key, value) in debug_info {
                stored.insert(key.clone(), debug_value_text(value));
            }
        }
        let formatted_debug = self
            .agent_debug_info
            .get(agent_id)
            .map(format_agent_debug_info)
            .unwrap_or_default();
        let action_timeline = output
            .get("actions")
            .and_then(Value::as_array)
            .filter(|actions| !actions.is_empty())
            .map(|actions| {
                actions
                    .iter()
                    .map(|action| {
                        format!(
                            "{}\n(done)",
                            serde_json::to_string_pretty(action)
                                .unwrap_or_else(|_| action.to_string())
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n")
            });
        let script = output.get("scriptToRun");
        let Some(agent) = self.entities.get_mut(agent_id).and_then(|entity| {
            entity
                .components
                .iter_mut()
                .find_map(|component| match component {
                    Component::AgentControlledComponentData(agent) => Some(agent),
                    _ => None,
                })
        }) else {
            return;
        };
        agent.agent_remote_debug_info = formatted_debug;
        agent.current_action_timeline = action_timeline;
        if let Some(script) = script {
            agent.executing_script_id = script
                .get("scriptId")
                .and_then(Value::as_str)
                .map(str::to_owned);
            agent.executing_script = script
                .get("script")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        if let Some(usages) = output.get("promptUsages").and_then(Value::as_array) {
            for prompt_usage in usages {
                let usage = prompt_usage.get("usage").unwrap_or(&Value::Null);
                let pricing = prompt_usage
                    .get("modelUsagePricing")
                    .unwrap_or(&Value::Null);
                let input = usage
                    .get("promptTokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let output = usage
                    .get("completionTokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let input_price = pricing
                    .get("costPer1kInput")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let output_price = pricing
                    .get("costPer1kOutput")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                agent.total_input_tokens = agent.total_input_tokens.saturating_add(input);
                agent.total_output_tokens = agent.total_output_tokens.saturating_add(output);
                agent.total_prompts = agent.total_prompts.saturating_add(1);
                agent.cost_dollars +=
                    input as f64 / 1_000.0 * input_price + output as f64 / 1_000.0 * output_price;
            }
        }
        if let Some(prompt) = output.get("startedRunningPrompt") {
            let description = prompt
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("Agent prompt");
            let prompt_id = prompt
                .get("promptId")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let input_tokens = prompt
                .get("inputTokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            self.add_agent_debug_activity(
                agent_id,
                format!("Running prompt: {description} ({prompt_id})"),
                Some(format!("Input Tokens: {input_tokens}")),
                prompt
                    .get("prompt")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            );
        }
        if let Some(result) = output.get("promptResult") {
            let description = result
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("Agent prompt");
            let prompt_id = result
                .get("promptId")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let output_tokens = result
                .get("completionTokens")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            self.add_agent_debug_activity(
                agent_id,
                format!("Prompt result: {description} ({prompt_id})"),
                Some(format!("Output Tokens: {output_tokens}")),
                result
                    .get("response")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            );
        }
        if let Some(error) = output.get("error").and_then(Value::as_str) {
            self.add_agent_debug_activity(
                agent_id,
                "Agent error".into(),
                None,
                Some(error.to_owned()),
            );
        }
    }

    fn apply_agent_action(&mut self, agent_id: &str, action: &Value) -> Result<(), String> {
        if let Some(expression) = action.get("facialExpressionEmoji").and_then(Value::as_str) {
            self.set_facial_expression(agent_id, expression)?;
        }
        if let Some(message) = action.get("speak").and_then(Value::as_str) {
            self.speak_entity(agent_id, message)?;
        }
        if let Some(location) = action
            .get("walk")
            .and_then(|value| value.get("location"))
            .map(|value| serde_json::from_value::<Vec2>(value.clone()))
            .transpose()
            .map_err(|error| format!("invalid walk location: {error}"))?
        {
            self.move_entity(agent_id, location)?;
        }
        for key in ["pickUpEntity", "useEquippedToolItemOnEntity"] {
            if let Some(target) = action
                .get(key)
                .and_then(|value| value.get("targetEntityId"))
                .and_then(Value::as_str)
            {
                self.interact_entities(agent_id, target)?;
            }
        }
        if action.get("useEquippedToolItem").is_some() {
            self.use_equipped_for_entity(agent_id)?;
        }
        if let Some(equip) = action.get("equipInventoryItem") {
            let key = required_str(equip, "itemConfigKey")?;
            let stack = equip
                .get("stackIndex")
                .and_then(Value::as_u64)
                .map(|value| value as usize);
            self.set_equipped_entity(agent_id, key, stack, true)?;
        }
        if let Some(drop) = action.get("dropInventoryItem") {
            let key = required_str(drop, "itemConfigKey")?;
            let stack = drop
                .get("stackIndex")
                .and_then(Value::as_u64)
                .map(|value| value as usize)
                .or_else(|| {
                    self.entities
                        .get(agent_id)
                        .and_then(inventory)
                        .and_then(|inventory| {
                            inventory
                                .item_stacks
                                .iter()
                                .position(|stack| stack.item_config_key == key)
                        })
                })
                .ok_or("item not in inventory")?;
            let amount = drop
                .get("amount")
                .and_then(Value::as_u64)
                .map(|value| u32::try_from(value).unwrap_or(u32::MAX));
            self.drop_item_for_entity(agent_id, key, stack, amount)?;
        }
        if let Some(craft) = action.get("craftItem") {
            self.craft_for_entity(agent_id, required_str(craft, "itemConfigKey")?)?;
        }
        // recordThought is consumed by the agent service's private memory. It
        // intentionally has no public simulation-side effect.
        Ok(())
    }

    fn set_facial_expression(&mut self, agent_id: &str, expression: &str) -> Result<(), String> {
        let expression = expression.trim();
        if expression.chars().count() > 16 {
            return Err("facial expression is too long".into());
        }
        let entity = self
            .entities
            .get_mut(agent_id)
            .ok_or("character does not exist")?;
        let character = entity
            .components
            .iter_mut()
            .find_map(|component| match component {
                Component::CharacterComponentData(character) => Some(character),
                _ => None,
            })
            .ok_or("entity is not a character")?;
        character.facial_expression_emoji = if expression.is_empty() {
            None
        } else {
            Some(expression.into())
        };
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(())
    }

    pub fn agent_sync_error(&mut self, agent_id: &str, error: &str) {
        self.agent_sync_in_flight.remove(agent_id);
        self.update_agent_status(agent_id, "Error", Some(error));
        self.add_agent_debug_activity(
            agent_id,
            "Agent connection error".into(),
            None,
            Some(error.to_owned()),
        );
    }

    fn update_agent_status(&mut self, id: &str, status: &str, error: Option<&str>) {
        if let Some(error) = error {
            self.agent_debug_info
                .entry(id.to_owned())
                .or_default()
                .insert("Error".into(), error.into());
        }
        let formatted_debug = self
            .agent_debug_info
            .get(id)
            .map(format_agent_debug_info)
            .unwrap_or_default();
        let Some(entity) = self.entities.get_mut(id) else {
            return;
        };
        for component in &mut entity.components {
            if let Component::AgentControlledComponentData(agent) = component {
                agent.agent_status = Some(status.into());
                agent.agent_integration_status = Some(
                    if error.is_some() {
                        "agent-connection-error"
                    } else {
                        "connected"
                    }
                    .into(),
                );
                agent.last_agent_response_unix_time =
                    Some(chrono::Utc::now().timestamp_millis() as f64 / 1000.0);
                agent.agent_remote_debug_info = formatted_debug.clone();
                agent.total_remote_agent_requests += 1;
            }
        }
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
    }
}

fn debug_value_text(value: &Value) -> String {
    value.as_str().map(str::to_owned).unwrap_or_else(|| {
        serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
    })
}

fn format_agent_debug_info(entries: &BTreeMap<String, String>) -> String {
    entries
        .iter()
        .map(|(key, value)| format!("# ====== {key} ======\n{value}"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn wrap_entity_info(info: Value, id: &str) -> Value {
    json!({
        "entityInfo": info,
        "serializedAsJavaScript": info.to_string(),
        "javaScriptVariableName": format!("entity_{}", id.replace('-', "_"))
    })
}

fn agent_activity_value(entry: &ActivityStreamEntry) -> Value {
    json!({
        "time": entry.time,
        "title": entry.title,
        "message": entry.message,
        "longMessage": entry.long_message,
        "shouldReportToAi": entry.should_report_to_ai,
        "agentReason": null,
        "agentUniqueActionId": null,
        "actionType": entry.action_type,
        "actionResultType": entry.action_result_type,
        "actionItemConfigKey": null,
        "sourceItemConfigKey": null,
        "sourceLocation": entry.source_location,
        "sourceEntityId": entry.source_entity_id,
        "targetEntityId": entry.target_entity_id,
        "targetItemConfigKey": entry.target_item_config_key,
        "resultItemConfigKey": null,
        "resultEntityId": null,
        "onlyShowForPerspectiveEntity": entry.only_show_for_perspective_entity,
        "observedByEntityIds": entry.observed_by_entity_ids,
        "spawnedItems": null
    })
}

fn component_item(entity: &EntityData) -> Option<&ItemComponentData> {
    entity
        .components
        .iter()
        .find_map(|component| match component {
            Component::ItemComponentData(value) => Some(value),
            _ => None,
        })
}

fn component_character_data(entity: &EntityData) -> Option<&CharacterComponentData> {
    entity
        .components
        .iter()
        .find_map(|component| match component {
            Component::CharacterComponentData(value) => Some(value),
            _ => None,
        })
}

fn component_character_data_mut(entity: &mut EntityData) -> Option<&mut CharacterComponentData> {
    entity
        .components
        .iter_mut()
        .find_map(|component| match component {
            Component::CharacterComponentData(value) => Some(value),
            _ => None,
        })
}

fn required_str<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{key} is required"))
}

fn short_id(prefix: &str) -> String {
    let value: u64 = rand::rng().random();
    format!("{prefix}-{value:016x}")
}

fn character(name: &str) -> CharacterComponentData {
    CharacterComponentData {
        name: name.into(),
        age: 30,
        recent_spoken_messages: Vec::new(),
        facial_expression_emoji: None,
        pending_interaction_target_entity_id: None,
        pending_interaction_action_type: None,
        pending_use_equipped_tool_item_request: None,
        body_selections: CharacterBodySelections::default(),
        performed_action: None,
        observation_radius: 750.0,
    }
}

fn player_character(name: &str) -> CharacterComponentData {
    let mut value = character(name);
    value.body_selections = CharacterBodySelections {
        wardrobe: Default::default(),
        skin_color: "bronze".into(),
        body_type: "female".into(),
        head: Some("heads_human_female".into()),
        body: Some("body".into()),
        nose: Some("head_nose_straight".into()),
        wrinkles: None,
        hair: Some(CompositeAnimationSelection {
            key: "hair_swoop".into(),
            variant: "rose".into(),
        }),
        eyes: Some(CompositeAnimationSelection {
            key: "eyes".into(),
            variant: "brown".into(),
        }),
    };
    value
}

fn apply_action_state(
    entity: &mut EntityData,
    simulation_time: f64,
    action_type: ActionType,
    target_entity_id: Option<EntityId>,
    duration: f64,
) {
    let performed_at_location = entity.position(simulation_time).unwrap_or(Vec2::ZERO);
    if let Some(character) = entity
        .components
        .iter_mut()
        .find_map(|component| match component {
            Component::CharacterComponentData(character) => Some(character),
            _ => None,
        })
    {
        let action_index = character
            .performed_action
            .as_ref()
            .map_or(1, |action| action.action_index.saturating_add(1));
        character.performed_action = Some(PerformedAction {
            performed_at_location,
            started_at_simulation_time: simulation_time,
            action_index,
            action_type,
            target_entity_id,
            duration,
        });
    }
}

fn position_component(position: Vec2, time: f64) -> Component {
    Component::PositionComponentData(PositionComponentData {
        position_animation: Vec2Animation::stationary(position, time),
        movement_id: "default".into(),
    })
}

fn inventory(entity: &EntityData) -> Option<&Inventory> {
    entity.components.iter().find_map(|c| match c {
        Component::InventoryComponentData(v) => Some(&v.inventory),
        _ => None,
    })
}

fn inventory_mut(entity: &mut EntityData) -> Option<&mut Inventory> {
    entity.components.iter_mut().find_map(|c| match c {
        Component::InventoryComponentData(v) => Some(&mut v.inventory),
        _ => None,
    })
}

fn add_stack(inventory: &mut Inventory, key: &str, mut amount: u32, max: u32) {
    for stack in inventory
        .item_stacks
        .iter_mut()
        .filter(|v| v.item_config_key == key && v.amount < max)
    {
        let add = amount.min(max - stack.amount);
        stack.amount += add;
        amount -= add;
        if amount == 0 {
            return;
        }
    }
    while amount > 0 {
        let add = amount.min(max);
        inventory.item_stacks.push(ItemStack {
            item_config_key: key.into(),
            amount: add,
            is_equipped: false,
        });
        amount -= add;
    }
}

fn take_amount(inventory: &mut Inventory, key: &str, mut amount: u32) {
    let mut index = 0;
    while amount > 0 && index < inventory.item_stacks.len() {
        if inventory.item_stacks[index].item_config_key == key {
            let take = amount.min(inventory.item_stacks[index].amount);
            inventory.item_stacks[index].amount -= take;
            amount -= take;
            if inventory.item_stacks[index].amount == 0 {
                inventory.item_stacks.remove(index);
                continue;
            }
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn simulation() -> Simulation {
        Simulation::new(
            "test".into(),
            catalog::scenarios()[0].clone(),
            "secret".into(),
            false,
        )
    }

    #[test]
    fn tailoring_updates_only_the_connected_wearer_and_survives_reconnect() {
        use appearance::{FarmerLook, Hair, Headwear, Outfit};
        let mut sim = simulation();
        let login = |user: &str| ConnectionRequest {
            simulation_id: "test".into(),
            client_id: user.into(),
            user_id: user.into(),
            user_secret: "test".into(),
        };
        sim.connect(login("alice"));
        sim.connect(login("bob"));
        let read = |s: &Simulation, user: &str| {
            let actor = &s.entities[&s.player_id(user).unwrap()];
            FarmerLook::from_body(&component_character_data(actor).unwrap().body_selections)
        };
        let original = read(&sim, "bob");
        let mut look = original;
        look.hair = Hair::Curls;
        look.wardrobe.headwear = Headwear::Straw;
        look.wardrobe.outfit = Outfit::Apron;
        let msg = |data| ClientMessage {
            message_type: "CustomizeAppearanceRequest".into(),
            data,
            admin_request: None,
        };
        sim.handle_message("alice", msg(serde_json::to_value(look).unwrap()))
            .unwrap();
        assert_eq!(read(&sim, "bob"), original);
        let mut invalid = serde_json::to_value(look).unwrap();
        invalid["wardrobe"]["outfit"] = serde_json::json!("unlisted");
        assert!(sim.handle_message("alice", msg(invalid)).is_err());
        sim.disconnect("alice");
        sim.connect(login("alice"));
        assert_eq!(read(&sim, "alice"), look);
    }

    #[test]
    fn two_farms_ship_and_process_stock_once_across_reconnect() {
        use farm::{FarmAction::*, Produce::*, Specialty::*, UPGRADE_COST};
        let mut sim = simulation();
        let login = |user: &str| ConnectionRequest {
            simulation_id: "test".into(),
            client_id: user.into(),
            user_id: user.into(),
            user_secret: "test".into(),
        };
        let act = |s: &mut Simulation, user, action| {
            s.handle_message(
                user,
                ClientMessage {
                    message_type: "FarmRequest".into(),
                    data: serde_json::to_value(action).unwrap(),
                    admin_request: None,
                },
            )
        };
        for (user, specialty) in [("garden", MarketGarden), ("kitchen", HerbKitchen)] {
            sim.connect(login(user));
            act(
                &mut sim,
                user,
                Found {
                    name: user.into(),
                    specialty,
                },
            )
            .unwrap();
            act(&mut sim, user, Grow).unwrap();
            assert!(act(&mut sim, user, Grow).is_err());
        }
        let kitchen = sim
            .entities
            .values()
            .find(|e| e.farm().is_some_and(|f| f.owner == "kitchen"))
            .unwrap()
            .entity_id
            .clone();
        sim.tick(20.0);
        assert!(act(&mut sim, "kitchen", Cook).is_err());
        let ship = |units| Dispatch {
            destination: kitchen.clone(),
            product: Tomatoes,
            units,
        };
        assert!(act(&mut sim, "garden", ship(5)).is_err());
        act(&mut sim, "garden", ship(3)).unwrap();
        assert!(act(&mut sim, "garden", ship(3)).is_err());
        assert_eq!(sim.entities[&kitchen].farm().unwrap().count(Tomatoes), 0);
        sim.disconnect("kitchen");
        sim.tick(1000.0);
        sim.tick(1.0);
        sim.connect(login("kitchen"));
        assert_eq!(sim.entities[&kitchen].farm().unwrap().count(Tomatoes), 3);
        assert!(act(&mut sim, "garden", Cook).is_err());
        act(&mut sim, "kitchen", Cook).unwrap();
        sim.tick(15.0);
        act(
            &mut sim,
            "kitchen",
            Sell {
                product: Preserves,
                units: 3,
            },
        )
        .unwrap();
        act(&mut sim, "kitchen", UpgradeWagon).unwrap();
        let farm = sim.entities[&kitchen].farm().unwrap();
        assert_eq!(
            (
                farm.count(Tomatoes),
                farm.count(Basil),
                farm.count(Preserves)
            ),
            (0, 3, 0)
        );
        assert_eq!(farm.capacity(), 8);
        assert_eq!(farm.coins, 15 - UPGRADE_COST);
    }

    #[test]
    fn connecting_spawns_exactly_one_player() {
        let mut sim = simulation();
        let request = ConnectionRequest {
            simulation_id: "test".into(),
            client_id: "c".into(),
            user_id: "u".into(),
            user_secret: "secret".into(),
        };
        sim.connect(request.clone());
        sim.connect(request);
        assert_eq!(
            sim.entities
                .values()
                .filter(|e| e
                    .components
                    .iter()
                    .any(|c| matches!(c, Component::UserControlledComponentData(_))))
                .count(),
            1
        );
    }

    #[test]
    fn inventory_stacks_and_crafting_is_transactional() {
        let mut sim = simulation();
        sim.connect(ConnectionRequest {
            simulation_id: "test".into(),
            client_id: "c".into(),
            user_id: "u".into(),
            user_secret: "secret".into(),
        });
        sim.give_item("u", "wood", 75).unwrap();
        sim.craft("u", "axe").unwrap();
        let player = sim.entities.get(&sim.player_id("u").unwrap()).unwrap();
        let inv = inventory(player).unwrap();
        assert_eq!(
            inv.item_stacks
                .iter()
                .filter(|v| v.item_config_key == "wood")
                .map(|v| v.amount)
                .sum::<u32>(),
            50
        );
        assert_eq!(
            inv.item_stacks
                .iter()
                .filter(|v| v.item_config_key == "axe")
                .map(|v| v.amount)
                .sum::<u32>(),
            1
        );
    }

    #[test]
    fn walking_path_routes_around_blocking_scenery() {
        let mut sim = simulation();
        sim.entities.retain(|id, _| id == "activity-stream");
        sim.spawn_item("tree", 1, Vec2::new(100.0, 100.0), false);
        let path = sim.find_walking_path(Vec2::new(48.0, 112.0), Vec2::new(176.0, 112.0));
        assert!(path.len() > 1, "path should contain a turn around the tree");
        assert!(path.iter().any(|point| (point.y - 112.0).abs() > 32.0));
        assert_eq!(path.last(), Some(&Vec2::new(176.0, 112.0)));
    }

    #[test]
    fn agent_sync_contract_and_json_actions_round_trip() {
        let mut sim = Simulation::new(
            "test".into(),
            catalog::scenarios()[1].clone(),
            "secret".into(),
            false,
        );
        let requests = sim.take_agent_sync_requests();
        assert_eq!(requests.len(), 1);
        let (agent_id, request) = &requests[0];
        assert_eq!(request["input"]["simulationId"], "test");
        assert!(request["input"]["selfInfo"]["entityInfoWrapper"].is_object());
        assert!(request["input"]["newObservations"]["entityObservationEvents"].is_array());

        sim.apply_agent_sync_response(
            agent_id,
            json!({
                "outputs": [{
                    "agentStatus": "Running",
                    "debugInfoByKey": {
                        "Model": "test-model",
                        "Planner": "Gather nearby resources"
                    },
                    "startedRunningPrompt": {
                        "prompt": "Inspect the world and choose an action.",
                        "promptId": "prompt-1",
                        "description": "Agent logic",
                        "inputTokens": 100
                    },
                    "promptResult": {
                        "response": "I will greet the player.",
                        "promptId": "prompt-1",
                        "description": "Agent logic",
                        "completionTokens": 20
                    },
                    "actions": [{ "actionUniqueId": "a1", "speak": "Hello from Rust" }],
                    "promptUsages": [{
                        "usage": {
                            "promptTokens": 100,
                            "completionTokens": 20,
                            "totalTokens": 120
                        },
                        "modelUsagePricing": {
                            "modelId": "test-model",
                            "costPer1kInput": 0.001,
                            "costPer1kOutput": 0.002
                        }
                    }]
                }]
            }),
        );
        let agent = sim.entities.get(agent_id).unwrap();
        let character = agent
            .components
            .iter()
            .find_map(|component| match component {
                Component::CharacterComponentData(value) => Some(value),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            character.recent_spoken_messages.last().unwrap().message,
            "Hello from Rust"
        );

        let (_, next_request) = sim.take_agent_sync_requests().pop().unwrap();
        let activity = &next_request["input"]["newObservations"]["activityStreamEntries"][0];
        assert_eq!(activity["message"], "Hello from Rust");
        assert!(activity.get("agentReason").is_some());
        assert!(activity.get("spawnedItems").is_some());
        let agent_state = sim
            .entities
            .get(agent_id)
            .unwrap()
            .components
            .iter()
            .find_map(|component| match component {
                Component::AgentControlledComponentData(value) => Some(value),
                _ => None,
            })
            .unwrap();
        assert_eq!(agent_state.total_input_tokens, 100);
        assert_eq!(agent_state.total_output_tokens, 20);
        assert_eq!(agent_state.total_prompts, 1);
        assert!((agent_state.cost_dollars - 0.00014).abs() < f64::EPSILON);
        assert!(agent_state.agent_remote_debug_info.contains("test-model"));
        assert!(agent_state.agent_remote_debug_info.contains("Planner"));
        assert!(
            agent_state
                .current_action_timeline
                .as_deref()
                .is_some_and(|timeline| timeline.contains("Hello from Rust"))
        );
        let debug_entries = sim.activity_stream().unwrap();
        assert!(debug_entries.activity_stream.iter().any(|entry| {
            entry.only_show_for_perspective_entity
                && entry
                    .title
                    .as_deref()
                    .is_some_and(|title| title.starts_with("Running prompt:"))
                && entry.long_message.as_deref() == Some("Inspect the world and choose an action.")
        }));
        assert!(debug_entries.activity_stream.iter().any(|entry| {
            entry.only_show_for_perspective_entity
                && entry
                    .title
                    .as_deref()
                    .is_some_and(|title| title.starts_with("Prompt result:"))
                && entry.long_message.as_deref() == Some("I will greet the player.")
        }));
    }

    #[test]
    fn inspector_player_controls_reroll_and_despawn() {
        let mut sim = simulation();
        sim.connect(ConnectionRequest {
            simulation_id: "test".into(),
            client_id: "c".into(),
            user_id: "u".into(),
            user_secret: "secret".into(),
        });
        sim.handle_message(
            "c",
            ClientMessage {
                message_type: "ReRollRequest".into(),
                data: json!({}),
                admin_request: None,
            },
        )
        .unwrap();
        let player_id = sim.player_id("u").unwrap();
        let character = component_character_data(sim.entities.get(&player_id).unwrap()).unwrap();
        assert!(["male", "female"].contains(&character.body_selections.body_type.as_str()));

        sim.handle_message(
            "c",
            ClientMessage {
                message_type: "DespawnRequest".into(),
                data: json!({}),
                admin_request: None,
            },
        )
        .unwrap();
        assert!(sim.player_id("u").is_none());
    }

    #[test]
    fn agent_inventory_and_expression_actions_round_trip() {
        let mut sim = Simulation::new(
            "test".into(),
            catalog::scenarios()[1].clone(),
            "secret".into(),
            false,
        );
        let (agent_id, _) = sim.take_agent_sync_requests().pop().unwrap();
        let agent_inventory = inventory_mut(sim.entities.get_mut(&agent_id).unwrap()).unwrap();
        add_stack(agent_inventory, "wood", 25, 50);

        sim.apply_agent_sync_response(
            &agent_id,
            json!({
                "outputs": [{
                    "agentStatus": "Idle",
                    "actions": [
                        { "actionUniqueId": "craft", "craftItem": { "itemConfigKey": "axe" } },
                        {
                            "actionUniqueId": "equip",
                            "equipInventoryItem": { "itemConfigKey": "axe", "stackIndex": null },
                            "facialExpressionEmoji": "🙂"
                        }
                    ]
                }]
            }),
        );

        let agent = sim.entities.get(&agent_id).unwrap();
        assert!(
            inventory(agent)
                .unwrap()
                .item_stacks
                .iter()
                .any(|stack| stack.item_config_key == "axe" && stack.is_equipped)
        );
        let character = agent
            .components
            .iter()
            .find_map(|component| match component {
                Component::CharacterComponentData(value) => Some(value),
                _ => None,
            })
            .unwrap();
        assert_eq!(character.facial_expression_emoji.as_deref(), Some("🙂"));
    }
}
