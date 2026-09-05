mod network;

use bevy::{asset::AssetPlugin, prelude::*, window::PrimaryWindow};
use bevy_egui::{EguiContexts, EguiPlugin, egui};
use botfarm_protocol::{self as protocol, *};
use network::{NetworkClient, NetworkEvent};
use rand::Rng;
use serde_json::json;
use std::collections::{HashMap, HashSet};

fn main() {
    let server_url =
        std::env::var("BOTFARM_SERVER_URL").unwrap_or_else(|_| "http://127.0.0.1:5001".into());
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.16, 0.28, 0.16)))
        .insert_resource(AppModel::new(NetworkClient::new(server_url)))
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: "client/public/assets".into(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Botfarm — Rust/Bevy".into(),
                        resolution: (1280, 800).into(),
                        resizable: true,
                        ..default()
                    }),
                    ..default()
                }),
        )
        .add_plugins(EguiPlugin::default())
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                advance_time,
                receive_network,
                sync_world.after(receive_network),
                animate_world.after(sync_world),
                game_input,
                camera_controls,
                ui,
            ),
        )
        .run();
}

#[derive(Resource)]
struct AppModel {
    network: NetworkClient,
    identity: Identity,
    connection_status: String,
    simulations: Vec<SimulationInfo>,
    scenarios: Vec<ScenarioInfo>,
    snapshot: Option<ClientSimulationData>,
    entities: HashMap<EntityId, EntityData>,
    dirty_entities: HashSet<EntityId>,
    deleted_entities: Vec<EntityId>,
    selected_entity: Option<EntityId>,
    show_activity: bool,
    show_inventory: bool,
    show_crafting: bool,
    chat: String,
    last_error: Option<String>,
}

#[derive(Clone)]
struct Identity {
    client_id: String,
    user_id: String,
    user_secret: String,
}

impl AppModel {
    fn new(network: NetworkClient) -> Self {
        let identity = Identity {
            client_id: id("client"),
            user_id: id("user"),
            user_secret: id("secret"),
        };
        network.refresh(identity.user_secret.clone());
        Self {
            network,
            identity,
            connection_status: "Finding simulations…".into(),
            simulations: Vec::new(),
            scenarios: Vec::new(),
            snapshot: None,
            entities: HashMap::new(),
            dirty_entities: HashSet::new(),
            deleted_entities: Vec::new(),
            selected_entity: None,
            show_activity: true,
            show_inventory: true,
            show_crafting: false,
            chat: String::new(),
            last_error: None,
        }
    }

    fn simulation_time(&self) -> f64 {
        self.snapshot
            .as_ref()
            .map(|v| v.simulation_time)
            .unwrap_or(0.0)
    }

    fn controlled_entity(&self) -> Option<&EntityData> {
        self.entities.values().find(|entity| entity.components.iter().any(|component| matches!(component, protocol::Component::UserControlledComponentData(value) if value.user_id == self.identity.user_id)))
    }

    fn item_config(&self, key: &str) -> Option<&ItemConfig> {
        self.snapshot
            .as_ref()?
            .configs
            .iter()
            .find_map(|config| match config {
                Config::ItemConfig(item) if item.key == key => Some(item),
                _ => None,
            })
    }
}

#[derive(Component)]
struct NetworkEntity {
    id: EntityId,
}

#[derive(Component)]
struct WorldCamera;

fn setup(mut commands: Commands) {
    commands.spawn((
        Camera2d,
        Transform::from_xyz(3000.0, -3000.0, 1000.0).with_scale(Vec3::splat(1.5)),
        WorldCamera,
    ));
}

fn receive_network(mut model: ResMut<AppModel>) {
    let events: Vec<_> = model.network.events().try_iter().collect();
    for event in events {
        match event {
            NetworkEvent::Simulations(result) => {
                model.simulations = result.simulations;
                model.scenarios = result.scenarios;
                model.connection_status = "Choose a simulation".into();
            }
            NetworkEvent::Created(response) => {
                let id = response.simulation_info.simulation_id;
                model.connection_status = format!("Connecting to {id}…");
                model.network.connect(
                    id,
                    model.identity.client_id.clone(),
                    model.identity.user_id.clone(),
                    model.identity.user_secret.clone(),
                );
            }
            NetworkEvent::Connected => {
                model.connection_status = "Connected; waiting for world…".into()
            }
            NetworkEvent::Disconnected(reason) => {
                model.connection_status = "Disconnected".into();
                model.last_error = Some(reason);
            }
            NetworkEvent::Error(error) => model.last_error = Some(error),
            NetworkEvent::Server(ServerMessage::SimulationSnapshotWebSocketMessage {
                simulation_data,
            }) => {
                let previous_ids: Vec<_> = model.entities.keys().cloned().collect();
                model.deleted_entities.extend(previous_ids);
                model.entities = simulation_data
                    .entities
                    .iter()
                    .map(|v| (v.entity_id.clone(), v.clone()))
                    .collect();
                let new_ids: Vec<_> = model.entities.keys().cloned().collect();
                model.dirty_entities.extend(new_ids);
                model.connection_status = format!("Connected to {}", simulation_data.simulation_id);
                model.snapshot = Some(simulation_data);
            }
            NetworkEvent::Server(ServerMessage::EntityCreatedWebSocketMessage {
                entity_data,
                simulation_time,
            }) => {
                let id = entity_data.entity_id.clone();
                model.entities.insert(id.clone(), entity_data);
                model.dirty_entities.insert(id);
                if let Some(snapshot) = &mut model.snapshot {
                    snapshot.simulation_time = simulation_time;
                }
            }
            NetworkEvent::Server(ServerMessage::EntityDestroyedWebSocketMessage {
                entity_id,
                simulation_time,
            }) => {
                model.entities.remove(&entity_id);
                model.deleted_entities.push(entity_id.clone());
                if model.selected_entity.as_ref() == Some(&entity_id) {
                    model.selected_entity = None;
                }
                if let Some(snapshot) = &mut model.snapshot {
                    snapshot.simulation_time = simulation_time;
                }
            }
            NetworkEvent::Server(ServerMessage::EntityComponentWebSocketMessage {
                entity_id,
                component_type_name,
                diff,
                simulation_time,
            }) => {
                if let Ok(component) = serde_json::from_value::<protocol::Component>(diff)
                    && let Some(entity) = model.entities.get_mut(&entity_id)
                {
                    if let Some(existing) = entity
                        .components
                        .iter_mut()
                        .find(|v| v.type_name() == component_type_name)
                    {
                        *existing = component;
                    }
                    model.dirty_entities.insert(entity_id);
                }
                if let Some(snapshot) = &mut model.snapshot {
                    snapshot.simulation_time = simulation_time;
                }
            }
            NetworkEvent::Server(ServerMessage::AlertWebSocketMessage { message, .. }) => {
                model.last_error = Some(message)
            }
        }
    }
}

fn advance_time(time: Res<Time>, mut model: ResMut<AppModel>) {
    if let Some(snapshot) = &mut model.snapshot {
        snapshot.simulation_time += time.delta_secs_f64();
    }
}

fn animate_world(
    model: Res<AppModel>,
    mut entities: Query<(&NetworkEntity, &mut Transform, &mut Visibility)>,
) {
    let simulation_time = model.simulation_time();
    let client_state = model
        .entities
        .get(&format!("game-client-state:{}", model.identity.client_id))
        .and_then(|entity| {
            entity
                .components
                .iter()
                .find_map(|component| match component {
                    protocol::Component::GameClientStateComponentData(value) => Some(value),
                    _ => None,
                })
        });
    let perspective_id = client_state
        .and_then(|state| state.perspective_entity_id_override.clone())
        .or_else(|| {
            model
                .controlled_entity()
                .map(|entity| entity.entity_id.clone())
        });
    let spectating = client_state.is_some_and(|state| {
        state.should_spectate_by_default && state.perspective_entity_id_override.is_none()
    });
    let perspective = perspective_id
        .as_ref()
        .and_then(|id| model.entities.get(id))
        .and_then(|entity| {
            let radius = component_character(entity)
                .map(|character| character.observation_radius)
                .unwrap_or(550.0);
            entity
                .position(simulation_time)
                .map(|position| (position, radius))
        });
    for (network, mut transform, mut visibility) in &mut entities {
        let Some(data) = model.entities.get(&network.id) else {
            continue;
        };
        let Some(position) = data.position(simulation_time) else {
            continue;
        };
        let offset = component_item(data)
            .and_then(|item| model.item_config(&item.item_config_key))
            .and_then(|item| {
                model
                    .snapshot
                    .as_ref()?
                    .configs
                    .iter()
                    .find_map(|config| match config {
                        Config::SpriteConfig(sprite) if sprite.key == item.sprite_config_key => {
                            Some(sprite.base_offset)
                        }
                        _ => None,
                    })
            })
            .unwrap_or(protocol::Vec2::ZERO);
        transform.translation.x = position.x + offset.x;
        transform.translation.y = -position.y - offset.y;
        *visibility = if spectating
            || perspective.is_none_or(|(center, radius)| center.distance(position) <= radius)
        {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
}

fn sync_world(
    mut commands: Commands,
    mut model: ResMut<AppModel>,
    existing: Query<(Entity, &NetworkEntity)>,
    assets: Res<AssetServer>,
) {
    let by_id: HashMap<_, _> = existing
        .iter()
        .map(|(entity, network)| (network.id.clone(), entity))
        .collect();
    for id in std::mem::take(&mut model.deleted_entities) {
        if let Some(entity) = by_id.get(&id) {
            commands.entity(*entity).despawn();
        }
    }
    let dirty: Vec<_> = model.dirty_entities.drain().collect();
    for id in dirty {
        if let Some(entity) = by_id.get(&id) {
            commands.entity(*entity).despawn();
        }
        let Some(data) = model.entities.get(&id) else {
            continue;
        };
        let Some(position) = data.position(model.simulation_time()) else {
            continue;
        };
        if let Some(item) = component_item(data) {
            let Some(config) = model.item_config(&item.item_config_key) else {
                continue;
            };
            let sprite_config = model.snapshot.as_ref().and_then(|snapshot| {
                snapshot.configs.iter().find_map(|value| match value {
                    Config::SpriteConfig(sprite) if sprite.key == config.sprite_config_key => {
                        Some(sprite)
                    }
                    _ => None,
                })
            });
            let path = sprite_config
                .map(|v| v.texture_url.trim_start_matches("/assets/"))
                .unwrap_or("misc/circle.png");
            let scale = sprite_config.map(|v| v.base_scale.x).unwrap_or(0.25);
            let offset = sprite_config
                .map(|v| v.base_offset)
                .unwrap_or(protocol::Vec2::ZERO);
            let depth = (position.y / 6000.0)
                + sprite_config
                    .map(|v| v.depth_offset / 10_000.0)
                    .unwrap_or(0.0);
            commands.spawn((
                Sprite::from_image(assets.load(path.to_string())),
                Transform::from_xyz(position.x + offset.x, -position.y - offset.y, depth)
                    .with_scale(Vec3::splat(scale)),
                NetworkEntity { id: id.clone() },
            ));
        } else if let Some(character) = component_character(data) {
            let color = if data
                .components
                .iter()
                .any(|v| matches!(v, protocol::Component::AgentControlledComponentData(_)))
            {
                Color::srgb(0.42, 0.83, 0.68)
            } else {
                Color::srgb(0.95, 0.80, 0.35)
            };
            commands.spawn((
                Sprite::from_color(color, bevy::math::Vec2::new(28.0, 42.0)),
                Transform::from_xyz(position.x, -position.y, position.y / 6000.0 + 0.5),
                NetworkEntity { id: id.clone() },
                children![(
                    Text2d::new(character.name.clone()),
                    TextFont {
                        font_size: 15.0,
                        ..default()
                    },
                    TextColor(Color::WHITE),
                    Transform::from_xyz(0.0, -38.0, 0.1)
                )],
            ));
        }
    }
}

fn game_input(
    buttons: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    cameras: Query<(&Camera, &GlobalTransform), With<WorldCamera>>,
    mut contexts: EguiContexts,
    mut model: ResMut<AppModel>,
) {
    if !buttons.just_pressed(MouseButton::Left)
        || contexts
            .ctx_mut()
            .is_ok_and(|ctx| ctx.wants_pointer_input())
        || model.snapshot.is_none()
    {
        return;
    }
    let Ok(window) = windows.single() else { return };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let Ok((camera, transform)) = cameras.single() else {
        return;
    };
    let Ok(world) = camera.viewport_to_world_2d(transform, cursor) else {
        return;
    };
    let point = protocol::Vec2::new(world.x, -world.y);
    let nearest = model
        .entities
        .values()
        .filter_map(|entity| {
            entity
                .position(model.simulation_time())
                .map(|position| (entity.entity_id.clone(), position.distance(point)))
        })
        .filter(|(_, distance)| *distance < 55.0)
        .min_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((id, _)) = nearest {
        model.selected_entity = Some(id);
    } else {
        model.selected_entity = None;
        model
            .network
            .send("MoveToPointRequest", json!({ "point": point }));
    }
}

fn camera_controls(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    mut camera: Query<&mut Transform, With<WorldCamera>>,
) {
    let Ok(mut transform) = camera.single_mut() else {
        return;
    };
    let mut direction = bevy::math::Vec2::ZERO;
    if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
        direction.x -= 1.0;
    }
    if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
        direction.x += 1.0;
    }
    if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
        direction.y += 1.0;
    }
    if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
        direction.y -= 1.0;
    }
    let camera_scale = transform.scale.x;
    transform.translation +=
        (direction.normalize_or_zero() * 600.0 * time.delta_secs() * camera_scale).extend(0.0);
    for event in wheel.read() {
        let factor = (1.0 - event.y * 0.12).clamp(0.6, 1.4);
        transform.scale = (transform.scale * factor).clamp(Vec3::splat(0.35), Vec3::splat(4.0));
    }
}

fn ui(mut contexts: EguiContexts, mut model: ResMut<AppModel>) {
    let Ok(ctx) = contexts.ctx_mut() else { return };
    top_bar(ctx, &mut model);
    if model.snapshot.is_none() {
        simulation_picker(ctx, &mut model);
        return;
    }
    side_panels(ctx, &mut model);
    bottom_bar(ctx, &mut model);
    if let Some(error) = model.last_error.clone() {
        egui::Window::new("Message")
            .collapsible(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(error);
                if ui.button("Dismiss").clicked() {
                    model.last_error = None;
                }
            });
    }
}

fn top_bar(ctx: &egui::Context, model: &mut AppModel) {
    egui::TopBottomPanel::top("top").show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.heading("BOTFARM");
            ui.separator();
            ui.label(&model.connection_status);
            if let Some(selected) = &model.selected_entity {
                ui.separator();
                ui.label(format!(
                    "Selected: {}",
                    entity_name(model.entities.get(selected))
                ));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Crafting").clicked() {
                    model.show_crafting = !model.show_crafting;
                }
                if ui.button("Inventory").clicked() {
                    model.show_inventory = !model.show_inventory;
                }
                if ui.button("Activity").clicked() {
                    model.show_activity = !model.show_activity;
                }
            });
        });
    });
}

fn simulation_picker(ctx: &egui::Context, model: &mut AppModel) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(80.0);
            ui.heading("Multiplayer Game Platform for Generative Agents");
            ui.label("Rust edition — Bevy, egui, and Axum");
            ui.add_space(24.0);
            if ui.button("Refresh simulations").clicked() {
                model.network.refresh(model.identity.user_secret.clone());
            }
            ui.add_space(12.0);
            let simulations = model.simulations.clone();
            for simulation in simulations {
                if ui
                    .button(format!(
                        "Join {} · {}",
                        simulation
                            .scenario_info
                            .name
                            .as_deref()
                            .unwrap_or("Simulation"),
                        simulation.simulation_id
                    ))
                    .clicked()
                {
                    model.network.connect(
                        simulation.simulation_id,
                        model.identity.client_id.clone(),
                        model.identity.user_id.clone(),
                        model.identity.user_secret.clone(),
                    );
                }
            }
            ui.add_space(18.0);
            ui.strong("Create a simulation");
            let scenarios = model.scenarios.clone();
            for scenario in scenarios {
                if ui
                    .button(scenario.name.as_deref().unwrap_or(&scenario.identifier))
                    .clicked()
                {
                    model.connection_status = "Creating…".into();
                    model
                        .network
                        .create(&scenario, model.identity.user_secret.clone());
                }
            }
        });
    });
}

fn side_panels(ctx: &egui::Context, model: &mut AppModel) {
    if model.show_activity {
        egui::SidePanel::left("activity")
            .default_width(260.0)
            .show(ctx, |ui| {
                ui.heading("Activity");
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for entry in activity_entries(model).iter().rev().take(100).rev() {
                            ui.group(|ui| {
                                ui.small(format!("{:.1}s", entry.time));
                                if let Some(title) = &entry.title {
                                    ui.strong(title);
                                }
                                if let Some(message) = &entry.message {
                                    ui.label(message);
                                }
                            });
                        }
                    });
            });
    }
    if model.show_inventory || model.show_crafting {
        egui::SidePanel::right("inventory")
            .default_width(275.0)
            .show(ctx, |ui| {
                if model.show_inventory {
                    inventory_ui(ui, model);
                }
                if model.show_crafting {
                    ui.separator();
                    crafting_ui(ui, model);
                }
                if let Some(id) = model.selected_entity.clone() {
                    ui.separator();
                    ui.heading("Inspection");
                    if let Some(entity) = model.entities.get(&id) {
                        let name = entity_name(Some(entity));
                        let item = component_item(entity)
                            .map(|item| format!("{} ×{}", item.item_config_key, item.amount));
                        let point = entity
                            .position(model.simulation_time())
                            .unwrap_or(protocol::Vec2::ZERO);
                        ui.label(name);
                        ui.monospace(&entity.entity_id);
                        if let Some(item) = item {
                            ui.label(item);
                        }
                        if ui.button("Interact").clicked() {
                            model.network.send(
                                "MoveToPointRequest",
                                json!({ "point": point, "pendingInteractionEntityId": id }),
                            );
                        }
                    }
                }
            });
    }
}

fn inventory_ui(ui: &mut egui::Ui, model: &mut AppModel) {
    ui.heading("Inventory");
    let stacks = model
        .controlled_entity()
        .and_then(component_inventory)
        .map(|v| v.item_stacks.clone())
        .unwrap_or_default();
    if stacks.is_empty() {
        ui.label("Nothing carried yet. Pick up nearby resources.");
    }
    for (index, stack) in stacks.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(format!(
                "{} ×{}{}",
                item_name(model, &stack.item_config_key),
                stack.amount,
                if stack.is_equipped { " (equipped)" } else { "" }
            ));
            let equippable = model
                .item_config(&stack.item_config_key)
                .is_some_and(|v| v.equippable_config.is_some());
            if equippable
                && ui
                    .small_button(if stack.is_equipped {
                        "Unequip"
                    } else {
                        "Equip"
                    })
                    .clicked()
            {
                model.network.send(
                    if stack.is_equipped {
                        "UnequipItemRequest"
                    } else {
                        "EquipItemRequest"
                    },
                    json!({ "expectedItemConfigKey": stack.item_config_key, "stackIndex": index }),
                );
            }
            if ui.small_button("Drop").clicked() {
                model.network.send(
                    "DropItemRequest",
                    json!({ "itemConfigKey": stack.item_config_key, "stackIndex": index }),
                );
            }
        });
    }
    if let Some(equipped) = stacks.iter().find(|v| v.is_equipped)
        && ui
            .button(format!(
                "Use {}",
                item_name(model, &equipped.item_config_key)
            ))
            .clicked()
    {
        model.network.send(
            "UseEquippedToolItemRequest",
            json!({ "expectedItemConfigKey": equipped.item_config_key }),
        );
    }
}

fn crafting_ui(ui: &mut egui::Ui, model: &mut AppModel) {
    ui.heading("Crafting");
    let recipes: Vec<_> = model
        .snapshot
        .as_ref()
        .into_iter()
        .flat_map(|v| &v.configs)
        .filter_map(|v| match v {
            Config::ItemConfig(item) if item.craftable_config.is_some() => Some(item.clone()),
            _ => None,
        })
        .collect();
    for recipe in recipes {
        let craft = recipe.craftable_config.as_ref().unwrap();
        ui.group(|ui| {
            ui.strong(&recipe.name);
            let cost = craft
                .crafting_cost
                .entries
                .iter()
                .map(|v| format!("{} {}", v.amount, item_name(model, &v.item_config_key)))
                .collect::<Vec<_>>()
                .join(", ");
            ui.label(format!("Cost: {cost}"));
            if ui.button("Craft").clicked() {
                model
                    .network
                    .send("CraftItemRequest", json!({ "itemConfigKey": recipe.key }));
            }
        });
    }
}

fn bottom_bar(ctx: &egui::Context, model: &mut AppModel) {
    egui::TopBottomPanel::bottom("bottom").show(ctx, |ui| {
        ui.horizontal(|ui| {
            let response = ui.add_sized(
                [ui.available_width() - 90.0, 28.0],
                egui::TextEdit::singleline(&mut model.chat)
                    .hint_text("Chat, or enter /name and /give-item commands…"),
            );
            let send = ui.button("Send").clicked()
                || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
            if send && !model.chat.trim().is_empty() {
                let message = std::mem::take(&mut model.chat);
                model
                    .network
                    .send("AddCharacterMessageRequest", json!({ "message": message }));
                response.request_focus();
            }
        });
        ui.small(
            "Click ground to move · click an object to inspect · WASD/arrows pan · scroll zoom",
        );
    });
}

fn component_item(entity: &EntityData) -> Option<&ItemComponentData> {
    entity.components.iter().find_map(|v| match v {
        protocol::Component::ItemComponentData(value) => Some(value),
        _ => None,
    })
}
fn component_character(entity: &EntityData) -> Option<&CharacterComponentData> {
    entity.components.iter().find_map(|v| match v {
        protocol::Component::CharacterComponentData(value) => Some(value),
        _ => None,
    })
}
fn component_inventory(entity: &EntityData) -> Option<&Inventory> {
    entity.components.iter().find_map(|v| match v {
        protocol::Component::InventoryComponentData(value) => Some(&value.inventory),
        _ => None,
    })
}
fn activity_entries(model: &AppModel) -> Vec<ActivityStreamEntry> {
    model
        .entities
        .get("activity-stream")
        .and_then(|entity| {
            entity.components.iter().find_map(|v| match v {
                protocol::Component::ActivityStreamComponentData(value) => {
                    Some(value.activity_stream.clone())
                }
                _ => None,
            })
        })
        .unwrap_or_default()
}
fn entity_name(entity: Option<&EntityData>) -> String {
    entity
        .and_then(component_character)
        .map(|v| v.name.clone())
        .or_else(|| {
            entity
                .and_then(component_item)
                .map(|v| v.item_config_key.clone())
        })
        .unwrap_or_else(|| "Entity".into())
}
fn item_name(model: &AppModel, key: &str) -> String {
    model
        .item_config(key)
        .map(|v| v.name.clone())
        .unwrap_or_else(|| key.into())
}
fn id(prefix: &str) -> String {
    format!("{prefix}-{:016x}", rand::rng().random::<u64>())
}
