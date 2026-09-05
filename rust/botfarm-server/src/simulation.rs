use crate::catalog;
use botfarm_protocol::*;
use rand::Rng;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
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
        let mut rng = rand::rng();
        for (key, count, radius) in [
            ("tree", 200, 2800.0),
            ("boulder", 60, 2800.0),
            ("tomato-seeds", 3, 400.0),
            ("axe", 5, 700.0),
        ] {
            for _ in 0..count {
                let position = Vec2::new(
                    3000.0 + rng.random_range(-radius..radius),
                    3000.0 + rng.random_range(-radius..radius),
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
        let entity_id = self.next_id("agent");
        let entity = EntityData {
            entity_id: entity_id.clone(),
            components: vec![
                position_component(position, self.simulation_time),
                Component::CharacterComponentData(character(name)),
                Component::InventoryComponentData(InventoryComponentData::default()),
                Component::AgentControlledComponentData(AgentControlledComponentData {
                    core_personality: "Friendly and curious".into(),
                    observation_distance: 550.0,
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
        self.entities.insert(entity_id, entity);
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
            "SpawnRequest" => self.spawn_player_for(&user_id),
            "DespawnRequest" => {
                if let Some(id) = self.player_id(&user_id) {
                    self.destroy_entity(&id);
                }
            }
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
        for entity in self.entities.values() {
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
        let entity = EntityData {
            entity_id: entity_id.clone(),
            components: vec![
                position_component(
                    Vec2::new(3000.0 + player_number as f32 * 35.0, 3000.0),
                    self.simulation_time,
                ),
                Component::CharacterComponentData(character(&format!("Player {player_number}"))),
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
        let bounds = Vec2::new(6000.0, 6000.0);
        let target = point.clamped(bounds);
        let entity = self.entities.get_mut(id).expect("id came from map");
        let start = entity.position(self.simulation_time).unwrap_or(Vec2::ZERO);
        let duration = (start.distance(target) as f64 / MOVE_SPEED).max(0.01);
        for component in &mut entity.components {
            if let Component::PositionComponentData(position) = component {
                position.movement_id = short_id("move");
                position.position_animation = Vec2Animation {
                    key_frames: vec![
                        KeyFrame {
                            time: self.simulation_time,
                            value: start,
                        },
                        KeyFrame {
                            time: self.simulation_time + duration,
                            value: target,
                        },
                    ],
                };
            }
        }
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(self.simulation_time + duration)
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

    fn set_equipped(
        &mut self,
        user_id: &str,
        key: &str,
        requested: Option<usize>,
        equipped: bool,
    ) -> Result<(), String> {
        let config = catalog::item_config(&self.configs, key).ok_or("unknown item")?;
        if config.equippable_config.is_none() {
            return Err("item cannot be equipped".into());
        }
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        let entity = self.entities.get_mut(&id).unwrap();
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
        let entity = entity.clone();
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: entity,
            simulation_time: self.simulation_time,
        });
        Ok(())
    }

    fn craft(&mut self, user_id: &str, key: &str) -> Result<(), String> {
        let config = catalog::item_config(&self.configs, key)
            .ok_or("unknown item")?
            .clone();
        let craft = config
            .craftable_config
            .as_ref()
            .ok_or("item cannot be crafted")?;
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        let position = self
            .entities
            .get(&id)
            .and_then(|e| e.position(self.simulation_time))
            .unwrap_or(Vec2::ZERO);
        let inventory = inventory_mut(self.entities.get_mut(&id).unwrap())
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
            let entity = self.entities.get(&id).unwrap().clone();
            self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
                entity_data: entity,
                simulation_time: self.simulation_time,
            });
        } else {
            self.spawn_item(key, craft.crafting_amount, position, true);
        }
        self.add_activity(
            Some(id),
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
        let position = self
            .entities
            .get(&id)
            .and_then(|e| e.position(self.simulation_time))
            .unwrap_or(Vec2::ZERO);
        let inventory = inventory_mut(self.entities.get_mut(&id).unwrap())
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
        let entity = self.entities.get(&id).unwrap().clone();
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
        Ok(())
    }

    fn use_equipped(&mut self, user_id: &str) -> Result<(), String> {
        let id = self.player_id(user_id).ok_or("no controlled character")?;
        let position = self
            .entities
            .get(&id)
            .and_then(|e| e.position(self.simulation_time))
            .unwrap_or(Vec2::ZERO);
        let key = inventory(self.entities.get(&id).unwrap())
            .and_then(|i| i.item_stacks.iter().find(|s| s.is_equipped))
            .map(|s| s.item_config_key.clone())
            .ok_or("no tool equipped")?;
        if key == "hoe" {
            self.spawn_item("farm-plot", 1, position, true);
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
            let inventory = inventory_mut(self.entities.get_mut(player_id).unwrap()).unwrap();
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
        let entry = ActivityStreamEntry {
            time: self.simulation_time,
            title: None,
            message,
            long_message: None,
            should_report_to_ai: true,
            action_type: action,
            action_result_type: Some(ActionResultType::Success),
            source_entity_id: source,
            source_location: None,
            target_entity_id: None,
            target_item_config_key: item,
            only_show_for_perspective_entity: false,
            observed_by_entity_ids: None,
            extra: BTreeMap::new(),
        };
        let entity = self.entities.get_mut("activity-stream").unwrap();
        if let Some(stream) = entity.components.iter_mut().find_map(|c| match c {
            Component::ActivityStreamComponentData(v) => Some(v),
            _ => None,
        }) {
            stream.activity_stream.push(entry);
            if stream.activity_stream.len() > 300 {
                stream.activity_stream.remove(0);
            }
        }
        let entity = entity.clone();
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
            if let Some(request) = self.build_agent_sync_request(&id) {
                self.agent_sync_in_flight.insert(id.clone());
                requests.push((id, request));
            }
        }
        requests
    }

    fn build_agent_sync_request(&self, agent_id: &str) -> Option<Value> {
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
                    "movementRecords": [], "activityStreamEntries": [],
                    "actionResults": [], "startedActionUniqueIds": []
                },
                "gameConstants": { "distanceUnit": "centimeters", "peopleSize": 40.0 },
                "gameSimulationInfo": {
                    "worldBounds": { "x": 6000.0, "y": 6000.0 },
                    "craftingRecipeInfoWrappers": recipes
                },
                "agentTypeScriptInterfaceString": "",
                "mostRecentCompletedScriptId": null
            }
        }))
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
        if let Some(outputs) = response.get("outputs").and_then(Value::as_array) {
            for output in outputs {
                if let Some(status) = output.get("agentStatus").and_then(Value::as_str) {
                    self.update_agent_status(agent_id, status, None);
                }
                if let Some(error) = output.get("error").and_then(Value::as_str) {
                    self.update_agent_status(agent_id, "Error", Some(error));
                }
                if let Some(actions) = output.get("actions").and_then(Value::as_array) {
                    for action in actions {
                        if let Some(message) = action.get("speak").and_then(Value::as_str) {
                            let _ = self.speak_entity(agent_id, message);
                        }
                        if let Some(location) = action
                            .get("walk")
                            .and_then(|value| value.get("location"))
                            .and_then(|value| serde_json::from_value::<Vec2>(value.clone()).ok())
                        {
                            let _ = self.move_entity(agent_id, location);
                        }
                        for key in ["pickUpEntity", "useEquippedToolItemOnEntity"] {
                            if let Some(target) = action
                                .get(key)
                                .and_then(|value| value.get("targetEntityId"))
                                .and_then(Value::as_str)
                            {
                                let _ = self.interact_entities(agent_id, target);
                            }
                        }
                    }
                }
            }
        }
        self.update_agent_status(agent_id, "Idle", None);
    }

    pub fn agent_sync_error(&mut self, agent_id: &str, error: &str) {
        self.agent_sync_in_flight.remove(agent_id);
        self.update_agent_status(agent_id, "Error", Some(error));
    }

    fn update_agent_status(&mut self, id: &str, status: &str, error: Option<&str>) {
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
                if let Some(error) = error {
                    agent.agent_remote_debug_info = error.into();
                }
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

fn wrap_entity_info(info: Value, id: &str) -> Value {
    json!({
        "entityInfo": info,
        "serializedAsJavaScript": info.to_string(),
        "javaScriptVariableName": format!("entity_{}", id.replace('-', "_"))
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
        observation_radius: 550.0,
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
                    "actions": [{ "actionUniqueId": "a1", "speak": "Hello from Rust" }]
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
    }
}
