mod exchange;
#[cfg(not(target_arch = "wasm32"))]
mod network;
#[cfg(target_arch = "wasm32")]
#[path = "network_web.rs"]
mod network;

use bevy::{
    asset::AssetPlugin,
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
    sprite::{Anchor, SpriteImageMode},
    window::PrimaryWindow,
};
use bevy_egui::{
    EguiContexts, EguiPlugin, EguiPrimaryContextPass, EguiTextureHandle, egui,
    input::{egui_wants_any_keyboard_input, egui_wants_any_pointer_input},
};
use botfarm_protocol::{self as protocol, *};
use network::{NetworkClient, NetworkEvent};
use rand::Rng;
use serde_json::json;
use std::collections::{HashMap, HashSet};

fn main() {
    let server_url = server_url();
    let asset_path = asset_path(&server_url);
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.72, 0.82, 0.28)))
        .insert_resource(AppModel::new(NetworkClient::new(server_url)))
        .init_resource::<PointerGesture>()
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: asset_path,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(primary_window()),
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
                animate_character_layers.after(animate_world),
                update_world_decorations.after(animate_world),
                update_fog.after(animate_world),
                game_input.run_if(not(egui_wants_any_pointer_input)),
                action_keyboard_input.run_if(not(egui_wants_any_keyboard_input)),
                camera_controls
                    .run_if(not(egui_wants_any_pointer_input))
                    .run_if(not(egui_wants_any_keyboard_input)),
                capture_qa_screenshot,
            ),
        )
        .add_systems(EguiPrimaryContextPass, ui)
        .run();
}

fn server_url() -> String {
    #[cfg(target_arch = "wasm32")]
    {
        option_env!("BOTFARM_SERVER_URL")
            .map(str::to_owned)
            .unwrap_or_else(|| {
                web_sys::window()
                    .and_then(|window| window.location().origin().ok())
                    .filter(|origin| origin != "null")
                    .unwrap_or_else(|| "http://127.0.0.1:5001".into())
            })
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        std::env::var("BOTFARM_SERVER_URL").unwrap_or_else(|_| "http://127.0.0.1:5001".into())
    }
}

fn asset_path(server_url: &str) -> String {
    #[cfg(target_arch = "wasm32")]
    {
        format!("{}/assets", server_url.trim_end_matches('/'))
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        let _ = server_url;
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../client/public/assets").into()
    }
}

#[cfg(target_arch = "wasm32")]
const AUTH_STORAGE_KEY: &str = "botfarm.auth-session.v1";

fn stored_auth_session() -> Option<AuthSessionResponse> {
    #[cfg(target_arch = "wasm32")]
    {
        let storage = web_sys::window()?.local_storage().ok()??;
        let value = storage.get_item(AUTH_STORAGE_KEY).ok()??;
        let session = serde_json::from_str::<AuthSessionResponse>(&value).ok()?;
        if session.expires_at_unix_time <= unix_time() {
            let _ = storage.remove_item(AUTH_STORAGE_KEY);
            return None;
        }
        Some(session)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        None
    }
}

fn save_auth_session(session: &AuthSessionResponse) {
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) = web_sys::window()
        .and_then(|window| window.local_storage().ok())
        .flatten()
        && let Ok(value) = serde_json::to_string(session)
    {
        let _ = storage.set_item(AUTH_STORAGE_KEY, &value);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let _ = session;
}

fn clear_stored_auth_session() {
    #[cfg(target_arch = "wasm32")]
    if let Some(storage) = web_sys::window()
        .and_then(|window| window.local_storage().ok())
        .flatten()
    {
        let _ = storage.remove_item(AUTH_STORAGE_KEY);
    }
}

#[cfg(target_arch = "wasm32")]
fn unix_time() -> f64 {
    js_sys::Date::now() / 1_000.0
}

fn primary_window() -> Window {
    Window {
        title: "Botfarm".into(),
        resolution: (1280, 800).into(),
        resizable: true,
        #[cfg(target_arch = "wasm32")]
        canvas: Some("#botfarm-canvas".into()),
        #[cfg(target_arch = "wasm32")]
        fit_canvas_to_parent: true,
        #[cfg(target_arch = "wasm32")]
        prevent_default_event_handling: true,
        ..default()
    }
}

#[derive(Resource)]
struct AppModel {
    network: NetworkClient,
    exchange: exchange::ExchangeUi,
    join_code: String,
    identity: Identity,
    authentication_required: Option<bool>,
    has_login_session: bool,
    authenticated_email: Option<String>,
    login_email: String,
    login_code: String,
    login_code_requested: bool,
    login_pending: bool,
    pending_auto_simulation: Option<String>,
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
    inspector_debug: bool,
    show_help: bool,
    show_menu: bool,
    chat: String,
    viewing_long_message: Option<LongMessage>,
    pending_camera_center: Option<protocol::Vec2>,
    last_error: Option<String>,
    last_centered_simulation: Option<String>,
    session_active: bool,
}

#[derive(Clone)]
struct Identity {
    client_id: String,
    user_id: String,
    user_secret: String,
}

#[derive(Clone)]
struct LongMessage {
    title: String,
    message: String,
}

impl AppModel {
    fn new(network: NetworkClient) -> Self {
        let stored_session = stored_auth_session();
        let configured_secret = std::env::var("BOTFARM_USER_SECRET").ok();
        let identity = stored_session
            .as_ref()
            .map(|session| Identity {
                client_id: id("client"),
                user_id: session.user_id.clone(),
                user_secret: session.user_secret.clone(),
            })
            .unwrap_or_else(guest_identity);
        network.load_auth_config();
        Self {
            network,
            exchange: Default::default(),
            join_code: String::new(),
            identity,
            authentication_required: None,
            has_login_session: stored_session.is_some() || configured_secret.is_some(),
            authenticated_email: stored_session.map(|session| session.email),
            login_email: String::new(),
            login_code: String::new(),
            login_code_requested: false,
            login_pending: false,
            pending_auto_simulation: std::env::var("BOTFARM_AUTO_SIMULATION").ok(),
            connection_status: "Contacting server…".into(),
            simulations: Vec::new(),
            scenarios: Vec::new(),
            snapshot: None,
            entities: HashMap::new(),
            dirty_entities: HashSet::new(),
            deleted_entities: Vec::new(),
            selected_entity: None,
            show_activity: true,
            show_inventory: false,
            show_crafting: false,
            inspector_debug: std::env::var("BOTFARM_INSPECTOR_DEBUG")
                .is_ok_and(|value| value != "0" && !value.eq_ignore_ascii_case("false")),
            show_help: false,
            show_menu: false,
            chat: String::new(),
            viewing_long_message: None,
            pending_camera_center: None,
            last_error: None,
            last_centered_simulation: None,
            session_active: false,
        }
    }

    fn load_initial_destination(&mut self) {
        if let Some(simulation_id) = self.pending_auto_simulation.take() {
            self.connect_to_simulation(simulation_id);
        } else {
            self.connection_status = "Finding simulations…".into();
            self.network.refresh(self.identity.user_secret.clone());
        }
    }

    fn apply_auth_session(&mut self, session: AuthSessionResponse) {
        save_auth_session(&session);
        self.identity.client_id = id("client");
        self.identity.user_id = session.user_id;
        self.identity.user_secret = session.user_secret;
        self.authenticated_email = Some(session.email);
        self.has_login_session = true;
        self.login_code.clear();
        self.login_code_requested = false;
        self.login_pending = false;
        self.last_error = None;
        self.load_initial_destination();
    }

    fn clear_login(&mut self) {
        clear_stored_auth_session();
        self.network.disconnect();
        self.clear_simulation_state();
        self.identity = guest_identity();
        self.authenticated_email = None;
        self.has_login_session = false;
        self.login_code.clear();
        self.login_code_requested = false;
        self.login_pending = false;
        self.connection_status = "Sign in to continue".into();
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

    fn active_controlled_entity(&self) -> Option<&EntityData> {
        let controlled = self.controlled_entity()?;
        self.perspective_entity()
            .filter(|perspective| perspective.entity_id == controlled.entity_id)
            .map(|_| controlled)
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

    fn sprite_config(&self, key: &str) -> Option<&SpriteConfig> {
        self.snapshot
            .as_ref()?
            .configs
            .iter()
            .find_map(|config| match config {
                Config::SpriteConfig(sprite) if sprite.key == key => Some(sprite),
                _ => None,
            })
    }

    fn perspective_entity(&self) -> Option<&EntityData> {
        let state = self.client_state();
        if state.is_some_and(|state| {
            state.should_spectate_by_default && state.perspective_entity_id_override.is_none()
        }) {
            return None;
        }
        state
            .and_then(|state| state.perspective_entity_id_override.as_ref())
            .and_then(|id| self.entities.get(id))
            .or_else(|| self.controlled_entity())
    }

    fn client_state(&self) -> Option<&GameClientStateComponentData> {
        self.entities
            .get(&format!("game-client-state:{}", self.identity.client_id))
            .and_then(|entity| {
                entity
                    .components
                    .iter()
                    .find_map(|component| match component {
                        protocol::Component::GameClientStateComponentData(value) => Some(value),
                        _ => None,
                    })
            })
    }

    fn total_agent_cost(&self) -> f64 {
        self.entities
            .values()
            .flat_map(|entity| &entity.components)
            .filter_map(|component| match component {
                protocol::Component::AgentControlledComponentData(value) => {
                    Some(value.cost_dollars)
                }
                _ => None,
            })
            .sum()
    }

    fn connect_to_simulation(&mut self, simulation_id: String) {
        self.session_active = true;
        self.last_error = None;
        self.connection_status = format!("Connecting to {simulation_id}…");
        self.network.connect(
            simulation_id,
            self.identity.client_id.clone(),
            self.identity.user_id.clone(),
            self.identity.user_secret.clone(),
        );
    }

    fn clear_simulation_state(&mut self) {
        self.exchange = Default::default();
        self.deleted_entities.extend(self.entities.keys().cloned());
        self.snapshot = None;
        self.entities.clear();
        self.dirty_entities.clear();
        self.selected_entity = None;
        self.inspector_debug = false;
        self.show_activity = true;
        self.show_inventory = false;
        self.show_crafting = false;
        self.show_menu = false;
        self.chat.clear();
        self.viewing_long_message = None;
        self.pending_camera_center = None;
        self.last_centered_simulation = None;
        self.session_active = false;
    }

    fn return_to_main_menu(&mut self) {
        self.network.disconnect();
        self.clear_simulation_state();
        self.identity.client_id = id("client");
        self.connection_status = "Finding simulations…".into();
        self.last_error = None;
        self.network.refresh(self.identity.user_secret.clone());
    }
}

#[derive(Component)]
struct NetworkEntity {
    id: EntityId,
}

#[derive(Component)]
struct WorldCamera;

#[derive(Resource)]
struct QaScreenshot {
    path: String,
    timer: Timer,
}

const POINTER_DRAG_THRESHOLD: f32 = 6.0;
const MIN_CAMERA_SCALE: f32 = 0.35;
const MAX_CAMERA_SCALE: f32 = 4.0;

#[derive(Resource, Default)]
struct PointerGesture {
    press_position: Option<bevy::math::Vec2>,
    last_position: Option<bevy::math::Vec2>,
    dragging: bool,
}

impl PointerGesture {
    fn press(&mut self, position: bevy::math::Vec2) {
        self.press_position = Some(position);
        self.last_position = Some(position);
        self.dragging = false;
    }

    fn update(&mut self, position: bevy::math::Vec2) -> Option<bevy::math::Vec2> {
        let press_position = self.press_position?;
        let last_position = self.last_position.replace(position)?;
        if !self.dragging && position.distance(press_position) >= POINTER_DRAG_THRESHOLD {
            self.dragging = true;
            return Some(position - press_position);
        }
        self.dragging.then_some(position - last_position)
    }

    fn release(&mut self, position: bevy::math::Vec2) -> bool {
        let is_click = self.press_position.is_some_and(|press_position| {
            !self.dragging && position.distance(press_position) < POINTER_DRAG_THRESHOLD
        });
        self.press_position = None;
        self.last_position = None;
        self.dragging = false;
        is_click
    }
}

#[derive(Resource)]
struct VisualAssets {
    atlas: Handle<TextureAtlasLayout>,
    grass: Handle<Image>,
    fog: Handle<Image>,
    ring: Handle<Image>,
    shadow: Handle<Image>,
}

#[derive(Component)]
struct CharacterLayer {
    owner: EntityId,
}

#[derive(Component)]
struct SelectionRing {
    owner: EntityId,
}

#[derive(Component)]
struct ItemLabel {
    owner: EntityId,
}

#[derive(Component)]
struct FogCenter;

#[derive(Component, Clone, Copy)]
enum FogSide {
    Left,
    Right,
    Top,
    Bottom,
}

fn setup(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut atlas_layouts: ResMut<Assets<TextureAtlasLayout>>,
) {
    let atlas = atlas_layouts.add(TextureAtlasLayout::from_grid(
        UVec2::splat(64),
        13,
        21,
        None,
        None,
    ));
    let visuals = VisualAssets {
        atlas,
        grass: assets.load("environment/grass1.png"),
        fog: assets.load("misc/fog-of-war.png"),
        ring: assets.load("misc/ring.png"),
        shadow: assets.load("misc/character-shadow.png"),
    };
    commands.spawn((
        Camera2d,
        Projection::Orthographic(OrthographicProjection {
            scale: 1.25,
            ..OrthographicProjection::default_2d()
        }),
        Transform::from_xyz(2500.0, -2500.0, 1000.0),
        WorldCamera,
    ));
    commands.spawn((
        Sprite {
            image: visuals.grass.clone(),
            custom_size: Some(bevy::math::Vec2::splat(12_000.0)),
            image_mode: SpriteImageMode::Tiled {
                tile_x: true,
                tile_y: true,
                stretch_value: 1.0,
            },
            ..default()
        },
        Transform::from_xyz(2048.0, -2048.0, -100.0),
    ));
    commands.spawn((
        Sprite {
            image: visuals.fog.clone(),
            color: Color::srgba(1.0, 1.0, 1.0, 0.52),
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, 20.0),
        Visibility::Hidden,
        FogCenter,
    ));
    for side in [FogSide::Left, FogSide::Right, FogSide::Top, FogSide::Bottom] {
        commands.spawn((
            Sprite::from_color(Color::srgba(0.02, 0.045, 0.0, 0.52), bevy::math::Vec2::ONE),
            Transform::from_xyz(0.0, 0.0, 20.0),
            Visibility::Hidden,
            side,
        ));
    }
    commands.insert_resource(visuals);
    if let Ok(path) = std::env::var("BOTFARM_SCREENSHOT_PATH") {
        commands.insert_resource(QaScreenshot {
            path,
            timer: Timer::from_seconds(3.0, TimerMode::Once),
        });
    }
}

fn capture_qa_screenshot(
    mut commands: Commands,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    request: Option<ResMut<QaScreenshot>>,
) {
    let Some(mut request) = request else { return };
    if request.timer.tick(time.delta()).just_finished() || keys.just_pressed(KeyCode::F12) {
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(request.path.clone()));
    }
}

fn receive_network(mut model: ResMut<AppModel>) {
    let events: Vec<_> = model.network.events().try_iter().collect();
    for event in events {
        if !model.session_active
            && matches!(
                &event,
                NetworkEvent::Connected | NetworkEvent::Disconnected(_) | NetworkEvent::Server(_)
            )
        {
            continue;
        }
        match event {
            NetworkEvent::AuthConfig(config) => {
                model.authentication_required = Some(config.authentication_required);
                if !config.authentication_required || model.has_login_session {
                    model.load_initial_destination();
                } else {
                    model.connection_status = "Sign in to continue".into();
                }
            }
            NetworkEvent::LoginCodeRequested => {
                model.login_code_requested = true;
                model.login_pending = false;
                model.connection_status = "Check your email for a six-digit code".into();
            }
            NetworkEvent::Authenticated(session) => model.apply_auth_session(session),
            NetworkEvent::LoggedOut => model.clear_login(),
            NetworkEvent::AuthRequired => {
                let expired = model.has_login_session;
                model.authentication_required = Some(true);
                model.clear_login();
                if expired {
                    model.last_error =
                        Some("Your sign-in session expired. Please sign in again.".into());
                }
            }
            NetworkEvent::Simulations(result) => {
                model.simulations = result.simulations;
                model.scenarios = result.scenarios;
                model.connection_status = "Choose a simulation".into();
            }
            NetworkEvent::Created(response) => {
                let id = response.simulation_info.simulation_id;
                model.connect_to_simulation(id);
            }
            NetworkEvent::Connected => {
                model.connection_status = "Connected; waiting for world…".into()
            }
            NetworkEvent::Disconnected(reason) => {
                model.clear_simulation_state();
                model.connection_status = "Disconnected".into();
                model.last_error = Some(reason);
                model.network.refresh(model.identity.user_secret.clone());
            }
            NetworkEvent::Error(error) => {
                model.login_pending = false;
                model.last_error = Some(error);
            }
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
                if model.snapshot.is_none()
                    && let Ok(selector) = std::env::var("BOTFARM_AUTO_INSPECT")
                {
                    match selector.as_str() {
                        "exchange/farmstead" => model.exchange.visit(None),
                        "exchange/freight" => model.exchange.open_freight_yard(),
                        _ => {
                            model.selected_entity = model
                                .entities
                                .values()
                                .find(|entity| {
                                    entity.entity_id == selector
                                        || component_character(entity).is_some_and(|character| {
                                            character.name.eq_ignore_ascii_case(&selector)
                                        })
                                })
                                .map(|entity| entity.entity_id.clone())
                        }
                    }
                }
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
    mut model: ResMut<AppModel>,
    mut entities: Query<(
        &NetworkEntity,
        &mut Transform,
        &mut Visibility,
        Option<&mut Sprite>,
    )>,
    mut camera: Query<&mut Transform, (With<WorldCamera>, Without<NetworkEntity>)>,
) {
    let simulation_time = model.simulation_time();
    let spectating = model.client_state().is_some_and(|state| {
        state.should_spectate_by_default && state.perspective_entity_id_override.is_none()
    });
    let perspective_position = model
        .perspective_entity()
        .and_then(|entity| entity.position(simulation_time));
    let character_positions = model
        .entities
        .values()
        .filter(|entity| component_character(entity).is_some())
        .filter_map(|entity| entity.position(simulation_time))
        .collect::<Vec<_>>();
    if let Some(position) = model.pending_camera_center.take()
        && let Ok(mut transform) = camera.single_mut()
    {
        transform.translation.x = position.x;
        transform.translation.y = -position.y;
    } else if let Some(snapshot) = &model.snapshot
        && model.last_centered_simulation.as_ref() != Some(&snapshot.simulation_id)
        && let Some(position) = perspective_position
        && let Ok(mut transform) = camera.single_mut()
    {
        transform.translation.x = position.x;
        transform.translation.y = -position.y;
        model.last_centered_simulation = Some(snapshot.simulation_id.clone());
    }
    for (network, mut transform, mut visibility, sprite) in &mut entities {
        let Some(data) = model.entities.get(&network.id) else {
            continue;
        };
        let Some(position) = data.position(simulation_time) else {
            continue;
        };
        let sprite_config = component_item(data)
            .and_then(|item| model.item_config(&item.item_config_key))
            .and_then(|item| model.sprite_config(&item.sprite_config_key));
        let offset = sprite_config
            .map(|sprite| sprite.base_offset)
            .unwrap_or(protocol::Vec2::ZERO);
        transform.translation.x = position.x + offset.x;
        transform.translation.y = -position.y - offset.y;
        transform.translation.z = position.y / 1000.0
            + sprite_config.map_or(0.0, |sprite| sprite.depth_offset / 10_000.0);
        if let Some(mut sprite) = sprite {
            let overlaps_character = component_item(data)
                .and_then(|item| model.item_config(&item.item_config_key))
                .and_then(|item| item.collision_config.as_ref())
                .is_some_and(|collision| {
                    collision.overlap_height > 0.0
                        && character_positions
                            .iter()
                            .any(|character| character.distance(position) < 75.0)
                });
            sprite.color = if overlaps_character {
                Color::srgba(1.0, 1.0, 1.0, 0.70)
            } else {
                Color::WHITE
            };
        }
        *visibility = if spectating || !component_fog(data).is_some_and(|fog| fog.is_stale) {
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
    visuals: Res<VisualAssets>,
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
            let sprite_config = model.sprite_config(&config.sprite_config_key);
            let path = sprite_config
                .map(|v| v.texture_url.trim_start_matches("/assets/"))
                .unwrap_or("misc/circle.png");
            let scale = sprite_config.map(|v| v.base_scale.x).unwrap_or(0.25);
            let offset = sprite_config
                .map(|v| v.base_offset)
                .unwrap_or(protocol::Vec2::ZERO);
            let root = commands
                .spawn((
                    Sprite::from_image(assets.load(path.to_string())),
                    Transform::from_xyz(
                        position.x + offset.x,
                        -position.y - offset.y,
                        position.y / 1000.0,
                    )
                    .with_scale(Vec3::splat(scale)),
                    NetworkEntity { id: id.clone() },
                ))
                .id();
            commands.entity(root).with_children(|parent| {
                if let Some(farm) = data.farm() {
                    spawn_farm_stall(parent, farm, &assets, scale);
                }
                parent.spawn((
                    Sprite {
                        image: visuals.ring.clone(),
                        color: Color::srgba(1.0, 1.0, 1.0, 0.92),
                        ..default()
                    },
                    Transform::from_xyz(-offset.x / scale, offset.y / scale, 12.0 / scale)
                        .with_scale(Vec3::splat(0.20 / scale)),
                    Visibility::Hidden,
                    SelectionRing { owner: id.clone() },
                ));
                parent.spawn((
                    Text2d::new(format!(
                        "{}{}",
                        data.farm()
                            .map_or(config.name.as_str(), |f| f.name.as_str()),
                        if item.amount > 1 {
                            format!(" (x{})", item.amount)
                        } else {
                            String::new()
                        }
                    )),
                    TextFont {
                        font_size: 18.0 / scale,
                        ..default()
                    },
                    TextColor(Color::WHITE),
                    TextLayout::new_with_justify(Justify::Center),
                    Anchor::TOP_CENTER,
                    Transform::from_xyz(
                        -offset.x / scale,
                        if data.farm().is_some() {
                            -89.0 / scale
                        } else {
                            -30.0 / scale
                        },
                        30.0 / scale,
                    ),
                    Visibility::Hidden,
                    ItemLabel { owner: id.clone() },
                ));
            });
        } else if let Some(load) = data.freight() {
            let wood = Color::srgb(0.42, 0.22, 0.12);
            let cargo = match load.product {
                farm::Produce::Tomatoes => Color::srgb(0.81, 0.28, 0.17),
                farm::Produce::Basil => Color::srgb(0.34, 0.52, 0.20),
                farm::Produce::Preserves => Color::srgb(0.85, 0.56, 0.19),
            };
            commands
                .spawn((
                    Transform::from_xyz(position.x, -position.y, position.y / 1000.),
                    Visibility::Inherited,
                    NetworkEntity { id: id.clone() },
                ))
                .with_children(|p| {
                    for (x, y, w, h, color, z) in [
                        (16., 2., 14., 3., wood, 0.),
                        (0., 5., 32., 13., wood, 0.),
                        (-8., 12., 10., 10., cargo, 0.01),
                        (4., 12., 10., 10., cargo, 0.01),
                        (0., 7., 35., 3., Color::srgb(0.85, 0.65, 0.34), 0.02),
                    ] {
                        p.spawn((
                            Sprite::from_color(color, bevy::math::Vec2::new(w, h)),
                            Transform::from_xyz(x, y, z),
                        ));
                    }
                    for x in [-10., 10.] {
                        p.spawn((
                            Sprite {
                                image: assets.load("misc/circle.png"),
                                custom_size: Some(bevy::math::Vec2::splat(11.)),
                                color: Color::srgb(0.17, 0.16, 0.12),
                                ..default()
                            },
                            Transform::from_xyz(x, -2., 0.03),
                        ));
                    }
                });
        } else if let Some(character) = component_character(data) {
            let is_agent = component_agent(data).is_some();
            let equipped = component_inventory(data)
                .and_then(|inventory| inventory.item_stacks.iter().find(|stack| stack.is_equipped))
                .map(|stack| stack.item_config_key.as_str());
            let root = commands
                .spawn((
                    Transform::from_xyz(position.x, -position.y, position.y / 1000.0),
                    Visibility::Inherited,
                    NetworkEntity { id: id.clone() },
                ))
                .id();
            let layers = character_layer_paths(&character.body_selections, equipped);
            commands.entity(root).with_children(|parent| {
                parent.spawn((
                    Sprite {
                        image: visuals.ring.clone(),
                        color: Color::srgba(1.0, 1.0, 1.0, 0.95),
                        ..default()
                    },
                    Transform::from_xyz(0.0, 0.0, 12.0).with_scale(Vec3::splat(0.20)),
                    Visibility::Hidden,
                    SelectionRing { owner: id.clone() },
                ));
                parent.spawn((
                    Sprite {
                        image: visuals.shadow.clone(),
                        color: Color::srgba(1.0, 1.0, 1.0, 0.45),
                        ..default()
                    },
                    Transform::from_xyz(-2.0, -10.0, -0.01).with_scale(Vec3::new(0.45, 0.35, 1.0)),
                ));
                for (path, layer_depth) in layers {
                    parent.spawn((
                        Sprite {
                            image: assets.load(path),
                            texture_atlas: Some(TextureAtlas {
                                layout: visuals.atlas.clone(),
                                index: 10 * 13,
                            }),
                            ..default()
                        },
                        Transform::from_xyz(0.0, 20.0, layer_depth * 0.0001)
                            .with_scale(Vec3::splat(1.2)),
                        CharacterLayer { owner: id.clone() },
                    ));
                }
                let label = format!(
                    "{}{}{}",
                    character.facial_expression_emoji.as_deref().unwrap_or(""),
                    if character.facial_expression_emoji.is_some() {
                        " "
                    } else {
                        ""
                    },
                    if is_agent {
                        format!("{}\n<Agent>", character.name)
                    } else {
                        character.name.clone()
                    }
                );
                parent.spawn((
                    Text2d::new(label),
                    TextFont {
                        font_size: 18.0,
                        ..default()
                    },
                    TextColor(if is_agent {
                        Color::WHITE
                    } else {
                        Color::srgb(0.96, 0.82, 0.42)
                    }),
                    TextLayout::new_with_justify(Justify::Center),
                    Anchor::TOP_CENTER,
                    Transform::from_xyz(0.0, -24.0, 30.0),
                ));
            });
        }
    }
}

fn variant_path(value: &str) -> String {
    value.replace(' ', "_")
}

fn character_layer_paths(
    body: &CharacterBodySelections,
    equipped: Option<&str>,
) -> Vec<(String, f32)> {
    let category = if body.body_type == "female" {
        "female"
    } else {
        "male"
    };
    let skin = variant_path(&body.skin_color);
    let mut layers = vec![(
        format!(
            "liberated-pixel-cup-characters/spritesheets/body/bodies/{category}/universal/{skin}.png"
        ),
        10.0,
    )];
    layers.push((
        "liberated-pixel-cup-characters/spritesheets/legs/pantaloons/male/white.png".into(),
        20.0,
    ));
    layers.push((
        "liberated-pixel-cup-characters/spritesheets/torso/clothes/sleeveless_laced/male/white.png"
            .into(),
        35.0,
    ));
    let head_folder = if body.head.as_deref() == Some("heads_human_female") {
        "human_female"
    } else {
        "human_male"
    };
    layers.push((
        format!("liberated-pixel-cup-characters/spritesheets/head/heads/{head_folder}/universal/{skin}.png"),
        100.0,
    ));
    if body.nose.is_some() {
        layers.push((
            format!("liberated-pixel-cup-characters/spritesheets/head/nose/straight/{skin}.png"),
            105.0,
        ));
    }
    if let Some(eyes) = &body.eyes {
        layers.push((
            format!(
                "liberated-pixel-cup-characters/spritesheets/eyes/male/{}.png",
                variant_path(&eyes.variant)
            ),
            106.0,
        ));
    }
    if body.wrinkles.is_some() {
        layers.push((
            format!("liberated-pixel-cup-characters/spritesheets/head/wrinkles/{skin}.png"),
            102.0,
        ));
    }
    if let Some(hair) = &body.hair {
        let hair_folder = hair.key.strip_prefix("hair_").unwrap_or(&hair.key);
        layers.push((
            format!(
                "liberated-pixel-cup-characters/spritesheets/hair/{hair_folder}/{category}/{}.png",
                variant_path(&hair.variant)
            ),
            120.0,
        ));
    }
    match equipped {
        Some("axe") => {
            layers.push((
                "liberated-pixel-cup-characters/spritesheets/weapon/blunt/waraxe/behind/waraxe.png"
                    .into(),
                9.0,
            ));
            layers.push((
                "liberated-pixel-cup-characters/spritesheets/weapon/blunt/waraxe/waraxe.png".into(),
                140.0,
            ));
        }
        Some("hoe") => {
            layers.push((
                "liberated-pixel-cup-characters/spritesheets/tools/thrust/background/hoe.png"
                    .into(),
                9.0,
            ));
            layers.push((
                "liberated-pixel-cup-characters/spritesheets/tools/thrust/foreground/hoe.png"
                    .into(),
                150.0,
            ));
        }
        Some("pickaxe") => {
            layers.push((
                "liberated-pixel-cup-characters/spritesheets/tools/smash/universal/behind/pickaxe.png".into(),
                9.0,
            ));
            layers.push((
                "liberated-pixel-cup-characters/spritesheets/tools/smash/universal/pickaxe.png"
                    .into(),
                140.0,
            ));
        }
        _ => {}
    }
    layers
}

fn animate_character_layers(
    model: Res<AppModel>,
    mut layers: Query<(&CharacterLayer, &mut Sprite)>,
) {
    let time = model.simulation_time();
    for (layer, mut sprite) in &mut layers {
        let Some(entity) = model.entities.get(&layer.owner) else {
            continue;
        };
        let Some(character) = component_character(entity) else {
            continue;
        };
        let (row, frame) = character_animation(entity, character, &model, time);
        if let Some(atlas) = &mut sprite.texture_atlas {
            atlas.index = row * 13 + frame;
        }
    }
}

fn character_animation(
    entity: &EntityData,
    character: &CharacterComponentData,
    model: &AppModel,
    time: f64,
) -> (usize, usize) {
    let position = entity
        .components
        .iter()
        .find_map(|component| match component {
            protocol::Component::PositionComponentData(value) => Some(value),
            _ => None,
        });
    let mut direction = (0.0, 1.0);
    let mut moving = false;
    if let Some(position) = position
        && let (Some(first), Some(last)) = (
            position.position_animation.key_frames.first(),
            position.position_animation.key_frames.last(),
        )
    {
        direction = (last.value.x - first.value.x, last.value.y - first.value.y);
        moving = first.value.distance(last.value) > 0.1 && time < last.time;
    }
    if let Some(action) = &character.performed_action
        && time <= action.started_at_simulation_time + action.duration
    {
        if let Some(target) = action
            .target_entity_id
            .as_ref()
            .and_then(|id| model.entities.get(id))
            .and_then(|target| target.position(time))
            && let Some(here) = entity.position(time)
        {
            direction = (target.x - here.x, target.y - here.y);
        }
        let direction_index = direction_index(direction);
        let (base_row, frames, fps) = match action.action_type {
            ActionType::UseToolToDamageEntity | ActionType::UseToolToKillEntity => (12, 6, 15.0),
            ActionType::UseEquippedTool => (4, 8, 10.0),
            _ => (20, 3, 20.0),
        };
        let elapsed = (time - action.started_at_simulation_time).max(0.0);
        return (
            if base_row == 20 {
                20
            } else {
                base_row + direction_index
            },
            ((elapsed * fps) as usize).min(frames - 1),
        );
    }
    let dir = direction_index(direction);
    let row = 8 + dir;
    let frame = if moving {
        (time * 10.0) as usize % 9
    } else {
        0
    };
    (row, frame)
}

fn direction_index((x, y): (f32, f32)) -> usize {
    if x.abs() > y.abs() - 0.01 {
        if x < 0.0 { 1 } else { 3 }
    } else if y < 0.0 {
        0
    } else {
        2
    }
}

fn spawn_farm_stall(
    parent: &mut ChildSpawnerCommands,
    farm: &farm::Farmstead,
    assets: &AssetServer,
    scale: f32,
) {
    let garden = farm.specialty == farm::Specialty::MarketGarden;
    let awning = if garden {
        Color::srgb(0.39, 0.53, 0.24)
    } else {
        Color::srgb(0.68, 0.31, 0.21)
    };
    let cream = Color::srgb(0.96, 0.87, 0.65);
    let timber = Color::srgb(0.40, 0.23, 0.12);
    parent
        .spawn((
            Transform::from_xyz(-78. / scale, -50. / scale, 0.18 / scale)
                .with_scale(Vec3::splat(1. / scale)),
            Visibility::Inherited,
        ))
        .with_children(|stall| {
            let mut plank = |x, y, z, w, h, color| {
                stall.spawn((
                    Sprite::from_color(color, bevy::math::Vec2::new(w, h)),
                    Transform::from_xyz(x, y, z),
                ));
            };
            for x in [-22., 22.] {
                plank(x, 0., 0., 4., 40., timber);
            }
            plank(0., -10., 0.01, 50., 11., timber);
            plank(0., -5., 0.02, 54., 4., cream);
            for i in 0..7 {
                plank(
                    (i - 3) as f32 * 8.,
                    17.,
                    0.03,
                    8.,
                    11.,
                    if i % 2 == 0 { awning } else { cream },
                );
            }
            if garden {
                for x in [-13., -1., 11.] {
                    stall.spawn((
                        Sprite {
                            image: assets.load("items/tomato/tomato.png"),
                            custom_size: Some(bevy::math::Vec2::splat(12.)),
                            ..default()
                        },
                        Transform::from_xyz(x, 1., 0.04),
                    ));
                }
            } else {
                for x in [-12., 0., 12.] {
                    plank(x, 1., 0.04, 8., 11., awning);
                    plank(x, 2., 0.05, 7., 4., cream);
                    plank(x, 7., 0.05, 9., 2., timber);
                }
            }
        });
}

fn update_world_decorations(
    model: Res<AppModel>,
    mut rings: Query<(&SelectionRing, &mut Visibility), Without<ItemLabel>>,
    mut labels: Query<(&ItemLabel, &mut Visibility), Without<SelectionRing>>,
) {
    let auto_target = auto_action(&model).and_then(|action| action.target_id().map(str::to_owned));
    for (ring, mut visibility) in &mut rings {
        *visibility = if model.selected_entity.as_ref() == Some(&ring.owner)
            || auto_target.as_ref() == Some(&ring.owner)
        {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
    for (label, mut visibility) in &mut labels {
        *visibility = if model.selected_entity.as_ref() == Some(&label.owner)
            || auto_target.as_ref() == Some(&label.owner)
            || model
                .entities
                .get(&label.owner)
                .is_some_and(|e| e.farm().is_some())
        {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
}

type FogCenterQuery<'world, 'state> = Query<
    'world,
    'state,
    (&'static mut Transform, &'static mut Visibility),
    (With<FogCenter>, Without<FogSide>),
>;

fn update_fog(
    model: Res<AppModel>,
    mut center: FogCenterQuery,
    mut sides: Query<(&FogSide, &mut Transform, &mut Visibility), Without<FogCenter>>,
) {
    let Some(perspective) = model.perspective_entity() else {
        for (_, mut visibility) in &mut center {
            *visibility = Visibility::Hidden;
        }
        for (_, _, mut visibility) in &mut sides {
            *visibility = Visibility::Hidden;
        }
        return;
    };
    let Some(position) = perspective.position(model.simulation_time()) else {
        return;
    };
    let radius = component_character(perspective).map_or(750.0, |value| value.observation_radius);
    if let Ok((mut transform, mut visibility)) = center.single_mut() {
        transform.translation = Vec3::new(position.x, -position.y, 20.0);
        transform.scale = Vec3::splat(radius / 512.0);
        *visibility = Visibility::Inherited;
    }
    let outer = radius * 2.0;
    let extent = 10_000.0;
    for (side, mut transform, mut visibility) in &mut sides {
        let (x, y, width, height) = match side {
            FogSide::Left => (
                position.x - outer - extent * 0.5,
                -position.y,
                extent,
                extent * 2.0,
            ),
            FogSide::Right => (
                position.x + outer + extent * 0.5,
                -position.y,
                extent,
                extent * 2.0,
            ),
            FogSide::Top => (
                position.x,
                -position.y + outer + extent * 0.5,
                outer * 2.0,
                extent,
            ),
            FogSide::Bottom => (
                position.x,
                -position.y - outer - extent * 0.5,
                outer * 2.0,
                extent,
            ),
        };
        transform.translation = Vec3::new(x, y, 20.0);
        transform.scale = Vec3::new(width, height, 1.0);
        *visibility = Visibility::Inherited;
    }
}

#[derive(Clone)]
enum AutoAction {
    PickUp { target: EntityId },
    Harvest { target: EntityId, item: String },
    Plant { target: EntityId, item: String },
    UseTool { item: String },
    Stop,
}

impl AutoAction {
    fn target_id(&self) -> Option<&str> {
        match self {
            Self::PickUp { target, .. }
            | Self::Harvest { target, .. }
            | Self::Plant { target, .. } => Some(target),
            Self::UseTool { .. } | Self::Stop => None,
        }
    }

    fn label(&self) -> String {
        match self {
            Self::PickUp { .. } => "Pick-up".into(),
            Self::Harvest { item, .. } => format!("Harvest {item}"),
            Self::Plant { item, .. } => format!("Plant {item}"),
            Self::UseTool { item } => format!("Use {item}"),
            Self::Stop => "Stop".into(),
        }
    }
}

fn auto_action(model: &AppModel) -> Option<AutoAction> {
    let controlled = model.active_controlled_entity()?;
    let here = controlled.position(model.simulation_time())?;
    let equipped = component_inventory(controlled)
        .and_then(|inventory| inventory.item_stacks.iter().find(|stack| stack.is_equipped))
        .map(|stack| stack.item_config_key.as_str());
    let moving = controlled
        .components
        .iter()
        .any(|component| match component {
            protocol::Component::PositionComponentData(position) => position
                .position_animation
                .key_frames
                .last()
                .is_some_and(|frame| model.simulation_time() < frame.time),
            _ => false,
        });
    let perspective = model.perspective_entity().and_then(|entity| {
        Some((
            entity.position(model.simulation_time())?,
            component_character(entity).map_or(750.0, |character| character.observation_radius),
        ))
    });
    let mut candidates = model
        .entities
        .values()
        .filter(|entity| entity.entity_id != controlled.entity_id)
        .filter_map(|entity| {
            let item = component_item(entity)?;
            let config = model.item_config(&item.item_config_key)?;
            let position = entity.position(model.simulation_time())?;
            if perspective.is_some_and(|(center, radius)| center.distance(position) > radius) {
                return None;
            }
            let distance = position.distance(here);
            if distance > 300.0 && model.selected_entity.as_ref() != Some(&entity.entity_id) {
                return None;
            }
            let action = if config.storable_config.is_some() {
                Some(AutoAction::PickUp {
                    target: entity.entity_id.clone(),
                })
            } else if config.damageable_config.as_ref().is_some_and(|damageable| {
                damageable
                    .damageable_by_equipped_tool_item_config_key
                    .as_deref()
                    == equipped
            }) {
                Some(AutoAction::Harvest {
                    target: entity.entity_id.clone(),
                    item: config.name.clone(),
                })
            } else if config.grower_config.as_ref().is_some_and(|grower| {
                equipped.is_some_and(|equipped| {
                    grower
                        .can_receive_growable_item_config_keys
                        .iter()
                        .any(|key| key == equipped)
                }) && component_grower(entity).is_none_or(|grower| grower.active_growth.is_none())
            }) {
                Some(AutoAction::Plant {
                    target: entity.entity_id.clone(),
                    item: equipped.unwrap_or("Seeds").to_owned(),
                })
            } else {
                None
            }?;
            Some((distance, action))
        })
        .collect::<Vec<_>>();
    candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
    if let Some(selected) = model.selected_entity.as_ref()
        && let Some((_, action)) = candidates
            .iter()
            .find(|(_, action)| action.target_id() == Some(selected))
    {
        return Some(action.clone());
    }
    candidates
        .into_iter()
        .next()
        .map(|(_, action)| action)
        .or_else(|| {
            if model.selected_entity.is_some() {
                return None;
            }
            let key = equipped?;
            let config = model.item_config(key)?;
            config.spawn_item_on_use_config.as_ref()?;
            Some(if moving {
                AutoAction::Stop
            } else {
                AutoAction::UseTool {
                    item: config.name.clone(),
                }
            })
        })
}

fn trigger_auto_action(model: &mut AppModel, action: AutoAction) {
    match action {
        AutoAction::PickUp { target, .. }
        | AutoAction::Harvest { target, .. }
        | AutoAction::Plant { target, .. } => {
            let here = model
                .active_controlled_entity()
                .and_then(|entity| entity.position(model.simulation_time()))
                .unwrap_or(protocol::Vec2::ZERO);
            let target_position = model
                .entities
                .get(&target)
                .and_then(|entity| entity.position(model.simulation_time()))
                .unwrap_or(here);
            let dx = here.x - target_position.x;
            let dy = here.y - target_position.y;
            let magnitude = (dx * dx + dy * dy).sqrt().max(0.001);
            let point = protocol::Vec2::new(
                target_position.x + dx / magnitude * 14.0,
                target_position.y + dy / magnitude * 14.0,
            );
            model.network.send(
                "MoveToPointRequest",
                json!({ "point": point, "pendingInteractionEntityId": target }),
            );
        }
        AutoAction::UseTool { .. } => {
            if let Some(key) = model
                .active_controlled_entity()
                .and_then(component_inventory)
                .and_then(|inventory| inventory.item_stacks.iter().find(|stack| stack.is_equipped))
                .map(|stack| stack.item_config_key.clone())
            {
                model.network.send(
                    "UseEquippedToolItemRequest",
                    json!({ "expectedItemConfigKey": key }),
                );
            }
        }
        AutoAction::Stop => {
            if let Some(point) = model
                .active_controlled_entity()
                .and_then(|entity| entity.position(model.simulation_time() + 0.3))
            {
                model
                    .network
                    .send("MoveToPointRequest", json!({ "point": point }));
            }
        }
    }
}

fn game_input(
    buttons: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut cameras: Query<(&Camera, &GlobalTransform, &mut Transform, &Projection), With<WorldCamera>>,
    mut gesture: ResMut<PointerGesture>,
    mut model: ResMut<AppModel>,
) {
    if model.snapshot.is_none() || model.exchange.open {
        *gesture = PointerGesture::default();
        return;
    }
    let primary_pressed = buttons.just_pressed(MouseButton::Left);
    let primary_held = buttons.pressed(MouseButton::Left);
    let primary_released = buttons.just_released(MouseButton::Left);
    let select_released = buttons.just_released(MouseButton::Right);
    if !primary_pressed && !primary_held && !primary_released && !select_released {
        return;
    }
    let Ok(window) = windows.single() else { return };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let Ok((camera, global_transform, mut transform, projection)) = cameras.single_mut() else {
        return;
    };

    if primary_pressed {
        gesture.press(cursor);
        return;
    }
    if primary_held {
        if let Some(delta) = gesture.update(cursor) {
            let scale = orthographic_scale(projection);
            transform.translation.x -= delta.x * scale;
            transform.translation.y += delta.y * scale;
        }
        return;
    }

    let primary_click = primary_released && gesture.release(cursor);
    if !primary_click && !select_released {
        return;
    }
    let Ok(world) = camera.viewport_to_world_2d(global_transform, cursor) else {
        return;
    };
    let point = protocol::Vec2::new(world.x, -world.y);
    let mut nearby = model
        .entities
        .values()
        .filter_map(|entity| {
            entity
                .position(model.simulation_time())
                .map(|position| (entity.entity_id.clone(), position.distance(point)))
        })
        .filter(|(_, distance)| *distance < 105.0)
        .collect::<Vec<_>>();
    nearby.sort_by(|a, b| {
        a.1.total_cmp(&b.1)
            .then_with(|| a.0.as_str().cmp(b.0.as_str()))
    });
    if select_released {
        let selected_index = model
            .selected_entity
            .as_ref()
            .and_then(|selected| nearby.iter().position(|(id, _)| id == selected));
        model.selected_entity = match selected_index {
            Some(index) => nearby.get(index + 1).map(|(id, _)| id.clone()),
            None => nearby.first().map(|(id, _)| id.clone()),
        };
    } else if model.active_controlled_entity().is_some() {
        model
            .network
            .send("MoveToPointRequest", json!({ "point": point }));
    }
}

fn action_keyboard_input(keys: Res<ButtonInput<KeyCode>>, mut model: ResMut<AppModel>) {
    if model.exchange.open {
        if keys.just_pressed(KeyCode::Escape) {
            model.exchange.open = false;
        }
        return;
    }
    if keys.just_pressed(KeyCode::Escape) && model.selected_entity.take().is_some() {
        model.inspector_debug = false;
        return;
    }
    if keys.just_pressed(KeyCode::Space)
        && let Some(action) = auto_action(&model)
    {
        trigger_auto_action(&mut model, action);
    }
}

fn camera_controls(
    model: Res<AppModel>,
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mut wheel: MessageReader<bevy::input::mouse::MouseWheel>,
    mut camera: Query<(&mut Transform, &mut Projection), With<WorldCamera>>,
) {
    if model.exchange.open {
        wheel.clear();
        return;
    }
    let Ok((mut transform, mut projection)) = camera.single_mut() else {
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
    let Projection::Orthographic(orthographic) = &mut *projection else {
        return;
    };
    let camera_scale = orthographic.scale;
    transform.translation +=
        (direction.normalize_or_zero() * 600.0 * time.delta_secs() * camera_scale).extend(0.0);
    for event in wheel.read() {
        orthographic.scale = zoom_scale(orthographic.scale, event.y);
    }
}

fn orthographic_scale(projection: &Projection) -> f32 {
    match projection {
        Projection::Orthographic(projection) => projection.scale,
        _ => 1.0,
    }
}

fn zoom_scale(current: f32, wheel_delta: f32) -> f32 {
    let factor = (1.0 - wheel_delta * 0.12).clamp(0.6, 1.4);
    (current * factor).clamp(MIN_CAMERA_SCALE, MAX_CAMERA_SCALE)
}

fn ui(
    mut contexts: EguiContexts,
    assets: Res<AssetServer>,
    camera: Query<(&Camera, &GlobalTransform), With<WorldCamera>>,
    mut model: ResMut<AppModel>,
) {
    let ui_textures = load_ui_textures(&mut contexts, &assets, &model);
    let Ok(ctx) = contexts.ctx_mut() else { return };
    configure_ui(ctx);
    if model.snapshot.is_none() {
        simulation_picker(ctx, &mut model);
        return;
    }
    if let Ok((camera, transform)) = camera.single() {
        speech_bubbles(ctx, camera, transform, &model);
    }
    if model.exchange.open {
        exchange::show(ctx, &mut model);
    } else {
        top_hud(ctx, &mut model, &ui_textures);
        side_panels(ctx, &mut model, &ui_textures);
        inspection_panel(ctx, &mut model, &ui_textures);
        bottom_bar(ctx, &mut model, &ui_textures);
        modal_panels(ctx, &mut model);
        long_message_panel(ctx, &mut model);
    }
    if let Some(error) = model.last_error.clone() {
        egui::Window::new("Message")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.label(error);
                if ui.button("Dismiss").clicked() {
                    model.last_error = None;
                }
            });
    }
}

fn load_ui_textures(
    contexts: &mut EguiContexts,
    assets: &AssetServer,
    model: &AppModel,
) -> HashMap<String, egui::TextureId> {
    let mut paths = HashSet::new();
    if let Some(snapshot) = &model.snapshot {
        for config in &snapshot.configs {
            if let Config::ItemConfig(item) = config {
                paths.insert(item.icon_url.trim_start_matches("/assets/").to_owned());
            }
        }
    }
    for entity in model.entities.values() {
        if let Some(character) = component_character(entity) {
            let (head, hair) = profile_paths(character);
            paths.insert(head);
            if let Some(hair) = hair {
                paths.insert(hair);
            }
        }
    }
    paths
        .into_iter()
        .map(|path| {
            let id = contexts.add_image(EguiTextureHandle::Strong(
                assets.load::<Image>(path.clone()),
            ));
            (path, id)
        })
        .collect()
}

fn configure_ui(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::light();
    visuals.override_text_color = Some(egui::Color32::from_rgb(35, 42, 31));
    visuals.widgets.inactive.bg_fill = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 155);
    visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(235, 246, 219);
    visuals.widgets.active.bg_fill = egui::Color32::from_rgb(34, 139, 230);
    visuals.selection.bg_fill = egui::Color32::from_rgb(34, 139, 230);
    visuals.window_fill = egui::Color32::from_rgba_unmultiplied(239, 246, 210, 242);
    visuals.panel_fill = egui::Color32::TRANSPARENT;
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(6.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 7.0);
        style
            .text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(16.0));
        style
            .text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(16.0));
        style
            .text_styles
            .insert(egui::TextStyle::Heading, egui::FontId::proportional(22.0));
    });
}

fn glass_frame(alpha: u8) -> egui::Frame {
    egui::Frame::new()
        .fill(egui::Color32::from_rgba_unmultiplied(244, 249, 219, alpha))
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::same(10))
}

fn top_hud(ctx: &egui::Context, model: &mut AppModel, textures: &HashMap<String, egui::TextureId>) {
    let screen = ctx.content_rect();
    egui::Area::new("menu-button".into())
        .fixed_pos(egui::pos2(5.0, 5.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .add_sized([40.0, 40.0], egui::Button::new("☰").frame(true))
                    .clicked()
                {
                    model.show_menu = !model.show_menu;
                }
                if ui
                    .add_sized(
                        [108.0, 40.0],
                        egui::Button::new(
                            egui::RichText::new("Farm exchange").color(egui::Color32::WHITE),
                        )
                        .fill(exchange::PINE),
                    )
                    .clicked()
                {
                    model.exchange.open = true;
                }
            });
        });

    let characters = model
        .entities
        .values()
        .filter(|entity| component_character(entity).is_some())
        .cloned()
        .collect::<Vec<_>>();
    let perspective_id = model
        .perspective_entity()
        .map(|entity| entity.entity_id.clone());
    egui::Area::new("perspective-header".into())
        .anchor(egui::Align2::CENTER_TOP, [0.0, 5.0])
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            glass_frame(165).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let observing_all = perspective_id.is_none();
                    let eye = egui::Button::new(egui::RichText::new("ALL").size(12.0)).fill(
                        if observing_all {
                            egui::Color32::from_rgb(34, 139, 230)
                        } else {
                            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 135)
                        },
                    );
                    if ui
                        .add_sized([46.0, 46.0], eye)
                        .on_hover_text("Spectate all")
                        .clicked()
                    {
                        model.network.send(
                            "SetShouldSpectateByDefaultRequest",
                            json!({ "shouldSpectateByDefault": true }),
                        );
                        model.network.send(
                            "SetPerspectiveEntityIdOverrideRequest",
                            json!({ "perspectiveEntityIdOverride": null }),
                        );
                    }
                    for entity in &characters {
                        let selected = perspective_id.as_ref() == Some(&entity.entity_id);
                        if profile_button(
                            ui,
                            component_character(entity).unwrap(),
                            textures,
                            42.0,
                            selected,
                        )
                        .on_hover_text(format!("View {}'s perspective", entity_name(Some(entity))))
                        .clicked()
                        {
                            model.selected_entity = Some(entity.entity_id.clone());
                            model.network.send(
                                "SetShouldSpectateByDefaultRequest",
                                json!({ "shouldSpectateByDefault": false }),
                            );
                            model.network.send(
                                "SetPerspectiveEntityIdOverrideRequest",
                                json!({ "perspectiveEntityIdOverride": entity.entity_id }),
                            );
                            model.last_centered_simulation = None;
                        }
                    }
                });
            });
        });

    egui::Area::new("build-info".into())
        .fixed_pos(egui::pos2(screen.right() - 190.0, 5.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(format!(
                    "Cost ${:.2}   v{}",
                    model.total_agent_cost(),
                    env!("CARGO_PKG_VERSION")
                ));
                if ui.add_sized([34.0, 34.0], egui::Button::new("?")).clicked() {
                    model.show_help = true;
                }
            });
        });
}

fn simulation_picker(ctx: &egui::Context, model: &mut AppModel) {
    egui::CentralPanel::default().show(ctx, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(80.0);
            ui.heading("Botfarm");
            ui.label("Multiplayer game platform for generative agents");
            ui.add_space(24.0);
            if let Some(error) = model.last_error.clone() {
                ui.colored_label(egui::Color32::from_rgb(160, 35, 35), error);
                if ui.small_button("Dismiss").clicked() {
                    model.last_error = None;
                }
                ui.add_space(8.0);
            }
            match model.authentication_required {
                None => {
                    ui.spinner();
                    ui.label(&model.connection_status);
                    if ui.button("Retry").clicked() {
                        model.last_error = None;
                        model.network.load_auth_config();
                    }
                    return;
                }
                Some(true) if !model.has_login_session => {
                    login_ui(ui, model);
                    return;
                }
                _ => {}
            }
            if let Some(email) = &model.authenticated_email {
                ui.horizontal(|ui| {
                    ui.label(format!("Signed in as {email}"));
                    if ui.small_button("Sign out").clicked() {
                        model.login_pending = true;
                        model.network.logout(model.identity.user_secret.clone());
                    }
                });
                ui.add_space(8.0);
            }
            if ui.button("Refresh simulations").clicked() {
                model.network.refresh(model.identity.user_secret.clone());
            }
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut model.join_code)
                        .desired_width(140.0)
                        .hint_text("Simulation code")
                        .char_limit(8),
                );
                let code = model.join_code.trim().to_ascii_uppercase();
                if ui
                    .add_enabled(
                        code.len() == 8 && code.bytes().all(|b| b.is_ascii_hexdigit()),
                        egui::Button::new("Join by code"),
                    )
                    .clicked()
                {
                    model.connect_to_simulation(code);
                }
            });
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
                    model.connect_to_simulation(simulation.simulation_id);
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

fn login_ui(ui: &mut egui::Ui, model: &mut AppModel) {
    ui.set_max_width(420.0);
    ui.heading("Sign in");
    ui.label("Enter your email and we'll send a one-time sign-in code.");
    ui.add_space(8.0);
    ui.add_enabled(
        !model.login_code_requested && !model.login_pending,
        egui::TextEdit::singleline(&mut model.login_email)
            .hint_text("you@example.com")
            .desired_width(320.0),
    );
    if model.login_code_requested {
        ui.add(
            egui::TextEdit::singleline(&mut model.login_code)
                .hint_text("Six-digit code")
                .desired_width(180.0),
        );
        ui.label("The code expires in 10 minutes.");
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!model.login_pending, egui::Button::new("Sign in"))
                .clicked()
            {
                model.login_pending = true;
                model.last_error = None;
                model.network.verify_login_code(
                    model.login_email.trim().to_owned(),
                    model.login_code.trim().to_owned(),
                );
            }
            if ui
                .add_enabled(!model.login_pending, egui::Button::new("Use another email"))
                .clicked()
            {
                model.login_code.clear();
                model.login_code_requested = false;
                model.connection_status = "Sign in to continue".into();
            }
        });
    } else if ui
        .add_enabled(
            !model.login_pending && !model.login_email.trim().is_empty(),
            egui::Button::new("Email me a code"),
        )
        .clicked()
    {
        model.login_pending = true;
        model.last_error = None;
        model
            .network
            .request_login_code(model.login_email.trim().to_owned());
    }
    if model.login_pending {
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label("Please wait…");
        });
    }
}

fn side_panels(
    ctx: &egui::Context,
    model: &mut AppModel,
    textures: &HashMap<String, egui::TextureId>,
) {
    let screen = ctx.content_rect();
    let top = 100.0;
    let panel_height = (screen.height() - 185.0).max(260.0);
    if model.show_activity {
        let width = screen.width().mul_add(0.32, 0.0).clamp(275.0, 350.0);
        egui::Area::new("activity-panel".into())
            .fixed_pos(egui::pos2(0.0, top))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                glass_frame(205).show(ui, |ui| {
                    ui.set_width(width);
                    ui.set_min_height(panel_height);
                    ui.horizontal(|ui| {
                        ui.heading("Activity");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("×").clicked() {
                                model.show_activity = false;
                            }
                        });
                    });
                    ui.separator();
                    let entries = activity_entries(model);
                    let perspective = model
                        .perspective_entity()
                        .map(|entity| entity.entity_id.clone());
                    egui::ScrollArea::vertical()
                        .id_salt("activity-scroll")
                        .stick_to_bottom(true)
                        .max_height(panel_height - 50.0)
                        .show(ui, |ui| {
                            for entry in entries.iter().rev().take(100).rev().filter(|entry| {
                                if entry.only_show_for_perspective_entity {
                                    perspective.as_ref() == entry.source_entity_id.as_ref()
                                } else if let (Some(perspective), Some(observed)) =
                                    (perspective.as_ref(), entry.observed_by_entity_ids.as_ref())
                                {
                                    observed.contains(perspective)
                                } else {
                                    true
                                }
                            }) {
                                activity_entry_ui(ui, model, entry, textures);
                            }
                        });
                });
            });
    }
    if model.show_inventory {
        egui::Area::new("inventory-panel".into())
            .fixed_pos(egui::pos2(screen.right() - 280.0, top))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                glass_frame(205).show(ui, |ui| {
                    ui.set_width(260.0);
                    ui.set_min_height(panel_height);
                    ui.horizontal(|ui| {
                        ui.heading("Inventory");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("×").clicked() {
                                model.show_inventory = false;
                            }
                        });
                    });
                    ui.separator();
                    if model.show_inventory {
                        inventory_ui(ui, model, textures, panel_height - 50.0);
                    }
                });
            });
    }
    if model.show_crafting {
        egui::Area::new("crafting-panel".into())
            .fixed_pos(egui::pos2(screen.right() - 300.0, top))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                glass_frame(220).show(ui, |ui| {
                    ui.set_width(280.0);
                    ui.horizontal(|ui| {
                        ui.heading("Crafting");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("×").clicked() {
                                model.show_crafting = false;
                            }
                        });
                    });
                    ui.separator();
                    crafting_ui(ui, model, textures);
                });
            });
    }
}

fn inspection_panel(
    ctx: &egui::Context,
    model: &mut AppModel,
    textures: &HashMap<String, egui::TextureId>,
) {
    let Some(selected_id) = model.selected_entity.clone() else {
        return;
    };
    let Some(entity) = model.entities.get(&selected_id).cloned() else {
        model.selected_entity = None;
        return;
    };
    let screen = ctx.content_rect();
    let width = if model.inspector_debug {
        (screen.width() * 0.48).clamp(400.0, 700.0)
    } else {
        400.0_f32.min(screen.width() - 20.0)
    };
    let max_height = (screen.height() - 250.0).clamp(220.0, 620.0);
    egui::Area::new("entity-inspector".into())
        .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -185.0])
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            glass_frame(225).show(ui, |ui| {
                ui.set_width(width);
                inspection_header(ui, model, &entity, textures);
                ui.separator();
                egui::ScrollArea::vertical()
                    .id_salt("entity-inspector-scroll")
                    .max_height(max_height)
                    .show(ui, |ui| {
                        inspection_summary(ui, model, &entity);
                        if model.inspector_debug {
                            ui.add_space(8.0);
                            ui.separator();
                            inspection_debug(ui, model, &entity, textures);
                        }
                    });
            });
        });
}

fn inspection_header(
    ui: &mut egui::Ui,
    model: &mut AppModel,
    entity: &EntityData,
    textures: &HashMap<String, egui::TextureId>,
) {
    ui.horizontal(|ui| {
        if let Some(character) = component_character(entity) {
            profile_icon(ui, character, textures, 42.0);
            ui.heading(&character.name);
            if let Some(agent) = component_agent(entity) {
                let status = agent.agent_status.as_deref().unwrap_or("Unknown");
                ui.colored_label(agent_status_color(status), status);
            }
        } else if let Some(item) = component_item(entity) {
            if let Some(config) = model.item_config(&item.item_config_key) {
                item_icon(ui, config, textures, 42.0);
                ui.heading(
                    entity
                        .farm()
                        .map_or(config.name.as_str(), |f| f.name.as_str()),
                );
            } else {
                ui.heading(&item.item_config_key);
            }
        } else if entity.freight().is_some() {
            ui.heading("Freight wagon");
        } else {
            ui.heading("Entity");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("×").on_hover_text("Close inspector").clicked() {
                model.selected_entity = None;
                model.inspector_debug = false;
            }
            if ui
                .selectable_label(model.inspector_debug, "Debug")
                .on_hover_text("Agent telemetry, inventory, and raw component data")
                .clicked()
            {
                model.inspector_debug = !model.inspector_debug;
            }
        });
    });
}

fn inspection_summary(ui: &mut egui::Ui, model: &mut AppModel, entity: &EntityData) {
    if let Some(farm) = entity.farm() {
        ui.strong(farm.specialty.label());
        ui.label(format!(
            "Storehouse   ·   {} tomatoes   ·   {} basil   ·   {} preserves",
            farm.count(farm::Produce::Tomatoes),
            farm.count(farm::Produce::Basil),
            farm.count(farm::Produce::Preserves)
        ));
        let mine = farm.owner == model.identity.user_id;
        if mine
            || model
                .entities
                .values()
                .any(|e| e.farm().is_some_and(|f| f.owner == model.identity.user_id))
        {
            if ui
                .button(if mine {
                    "Open farmstead"
                } else {
                    "Plan delivery here"
                })
                .clicked()
            {
                model.exchange.visit((!mine).then_some(&entity.entity_id));
            }
        }
        return;
    }
    if let Some(wagon) = entity.freight() {
        let farm_name = |id: &str| {
            model
                .entities
                .get(id)
                .and_then(EntityData::farm)
                .map_or("Farm", |f| f.name.as_str())
        };
        ui.strong(format!(
            "{} → {}",
            farm_name(&wagon.source),
            farm_name(&wagon.destination)
        ));
        ui.label(format!(
            "{} {}   ·   Arrival in {:.0}s",
            wagon.units,
            wagon.product.label().to_lowercase(),
            (wagon.arrival - model.simulation_time()).max(0.).ceil()
        ));
        return;
    }
    if let Some(position) = entity.position(model.simulation_time()) {
        ui.label(format!("Position  x{:.0}, y{:.0}", position.x, position.y));
    }
    if let Some(item) = component_item(entity) {
        if let Some(config) = model.item_config(&item.item_config_key) {
            ui.label(&config.description);
        }
        if item.amount > 1 {
            ui.label(format!("Amount  {}", item.amount));
        }
        if let Some(damageable) = component_damageable(entity) {
            ui.label(format!("Health  {}", damageable.hp));
        }
    }

    let active_controlled_id = model
        .active_controlled_entity()
        .map(|controlled| controlled.entity_id.clone());
    let is_active_player = active_controlled_id.as_ref() == Some(&entity.entity_id);
    let is_character = component_character(entity).is_some();
    let perspective_id = model
        .perspective_entity()
        .map(|perspective| perspective.entity_id.clone());
    ui.horizontal_wrapped(|ui| {
        if is_active_player {
            if ui.button("Re-Roll").clicked() {
                model.network.send("ReRollRequest", json!({}));
            }
            if ui.button("De-spawn").clicked() {
                model.network.send("DespawnRequest", json!({}));
                model.selected_entity = None;
            }
        }
        if is_character && perspective_id.as_ref() != Some(&entity.entity_id) {
            if ui.button("View Perspective").clicked() {
                model.network.send(
                    "SetShouldSpectateByDefaultRequest",
                    json!({ "shouldSpectateByDefault": false }),
                );
                model.network.send(
                    "SetPerspectiveEntityIdOverrideRequest",
                    json!({ "perspectiveEntityIdOverride": entity.entity_id }),
                );
                model.pending_camera_center = entity.position(model.simulation_time());
            }
        } else if is_character && !is_active_player && ui.button("Clear Perspective").clicked() {
            model.network.send(
                "SetPerspectiveEntityIdOverrideRequest",
                json!({ "perspectiveEntityIdOverride": null }),
            );
        }
        if let Some(position) = entity.position(model.simulation_time())
            && ui.button("Center Camera").clicked()
        {
            model.pending_camera_center = Some(position);
        }
    });

    if let Some(agent) = component_agent(entity) {
        ui.add_space(5.0);
        egui::Frame::new()
            .fill(egui::Color32::from_rgba_unmultiplied(40, 50, 30, 24))
            .corner_radius(egui::CornerRadius::same(6))
            .inner_margin(egui::Margin::same(7))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{} agent", agent.agent_type));
                    ui.label(format!("${:.4}", agent.cost_dollars));
                    ui.label(format!("{} prompts", agent.total_prompts));
                    if let Some(last) = agent.last_agent_response_unix_time {
                        ui.label(format!(
                            "updated {:.1}s ago",
                            (unix_time_seconds() - last).max(0.0)
                        ));
                    }
                });
            });
    }
}

fn inspection_debug(
    ui: &mut egui::Ui,
    model: &AppModel,
    entity: &EntityData,
    textures: &HashMap<String, egui::TextureId>,
) {
    ui.strong(format!("Entity  {}", entity.entity_id));
    if let Some(agent) = component_agent(entity) {
        ui.add_space(6.0);
        ui.heading("Agent");
        egui::Grid::new(format!("agent-grid:{}", entity.entity_id))
            .num_columns(2)
            .striped(true)
            .show(ui, |ui| {
                inspection_grid_row(ui, "Core personality", &agent.core_personality);
                inspection_grid_row(ui, "Agent ID", &agent.agent_id);
                inspection_grid_row(ui, "Agent type", &agent.agent_type);
                inspection_grid_row(
                    ui,
                    "Status",
                    agent.agent_status.as_deref().unwrap_or("Unknown"),
                );
                inspection_grid_row(
                    ui,
                    "Integration",
                    agent
                        .agent_integration_status
                        .as_deref()
                        .unwrap_or("Unknown"),
                );
                inspection_grid_row(
                    ui,
                    "Observation distance",
                    &format!("{:.0}", agent.observation_distance),
                );
                inspection_grid_row(ui, "Input tokens", &agent.total_input_tokens.to_string());
                inspection_grid_row(ui, "Output tokens", &agent.total_output_tokens.to_string());
                inspection_grid_row(ui, "Prompt count", &agent.total_prompts.to_string());
                inspection_grid_row(
                    ui,
                    "Agent requests",
                    &agent.total_remote_agent_requests.to_string(),
                );
                inspection_grid_row(ui, "Cost", &format!("${:.6}", agent.cost_dollars));
                if let Some(last) = agent.last_agent_response_unix_time {
                    inspection_grid_row(
                        ui,
                        "Status age",
                        &format!("{:.1}s", (unix_time_seconds() - last).max(0.0)),
                    );
                }
            });

        inspection_code_section(
            ui,
            "Running Action",
            agent.current_action_timeline.as_deref(),
        );
        if let Some(script_id) = &agent.executing_script_id {
            ui.strong(format!("Agent Script ({script_id})"));
            inspection_code(ui, agent.executing_script.as_deref().unwrap_or(""));
        }
        inspection_code_section(
            ui,
            "Remote Debug Info",
            (!agent.agent_remote_debug_info.is_empty())
                .then_some(agent.agent_remote_debug_info.as_str()),
        );
    }

    if let Some(inventory) = component_inventory(entity) {
        ui.add_space(8.0);
        ui.heading("Inventory");
        if inventory.item_stacks.is_empty() {
            ui.label("Empty");
        }
        for stack in &inventory.item_stacks {
            ui.horizontal(|ui| {
                if let Some(config) = model.item_config(&stack.item_config_key) {
                    item_icon(ui, config, textures, 30.0);
                    ui.label(&config.name);
                } else {
                    ui.label(&stack.item_config_key);
                }
                ui.label(format!("×{}", stack.amount));
                if stack.is_equipped {
                    ui.strong("Equipped");
                }
            });
        }
    }

    ui.add_space(8.0);
    ui.heading("Raw Entity Data");
    for component in &entity.components {
        egui::CollapsingHeader::new(component.type_name())
            .id_salt(format!(
                "raw:{}:{}",
                entity.entity_id,
                component.type_name()
            ))
            .show(ui, |ui| {
                let json = serde_json::to_string_pretty(component)
                    .unwrap_or_else(|error| format!("Could not serialize component: {error}"));
                inspection_code(ui, &json);
            });
    }
}

fn inspection_grid_row(ui: &mut egui::Ui, label: &str, value: &str) {
    ui.label(label);
    ui.strong(value);
    ui.end_row();
}

fn inspection_code_section(ui: &mut egui::Ui, title: &str, value: Option<&str>) {
    let Some(value) = value.filter(|value| !value.is_empty()) else {
        return;
    };
    ui.add_space(8.0);
    ui.strong(title);
    inspection_code(ui, value);
}

fn inspection_code(ui: &mut egui::Ui, value: &str) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgba_unmultiplied(255, 255, 255, 185))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::same(7))
        .show(ui, |ui| {
            ui.add(egui::Label::new(egui::RichText::new(value).monospace()).wrap());
        });
}

fn agent_status_color(status: &str) -> egui::Color32 {
    match status.to_ascii_lowercase().as_str() {
        "error" | "ratelimited" | "rate_limited" => egui::Color32::from_rgb(190, 45, 45),
        "idle" => egui::Color32::from_rgb(39, 125, 66),
        _ => egui::Color32::from_rgb(177, 109, 20),
    }
}

fn unix_time_seconds() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |duration| duration.as_secs_f64())
}

fn inventory_ui(
    ui: &mut egui::Ui,
    model: &mut AppModel,
    textures: &HashMap<String, egui::TextureId>,
    max_height: f32,
) {
    let viewed_id = model
        .perspective_entity()
        .map(|entity| entity.entity_id.clone());
    let controlled_id = model
        .controlled_entity()
        .map(|entity| entity.entity_id.clone());
    let stacks = model
        .perspective_entity()
        .and_then(component_inventory)
        .map(|v| v.item_stacks.clone())
        .unwrap_or_default();
    let read_only = viewed_id != controlled_id;
    if stacks.is_empty() {
        ui.label("Nothing carried yet. Pick up nearby resources.");
    }
    egui::ScrollArea::vertical().max_height(max_height).show(ui, |ui| {
        for (index, stack) in stacks.iter().enumerate() {
            let config = model.item_config(&stack.item_config_key).cloned();
            egui::Frame::new()
                .fill(egui::Color32::from_rgba_unmultiplied(40, 50, 30, 25))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::same(5))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.strong(config.as_ref().map_or(&stack.item_config_key, |value| &value.name));
                        if let Some(config) = &config {
                            item_icon(ui, config, textures, 38.0);
                        }
                        ui.strong(format!("x{}", stack.amount));
                        if !read_only && config.as_ref().is_some_and(|value| value.equippable_config.is_some()) {
                            let symbol = if stack.is_equipped { "Off" } else { "Use" };
                            if ui.add_sized([35.0, 35.0], egui::Button::new(symbol).fill(egui::Color32::from_rgb(112, 133, 151))).clicked() {
                                model.network.send(
                                    if stack.is_equipped { "UnequipItemRequest" } else { "EquipItemRequest" },
                                    json!({ "expectedItemConfigKey": stack.item_config_key, "stackIndex": index }),
                                );
                            }
                        }
                        if !read_only && config.as_ref().and_then(|value| value.storable_config.as_ref()).is_some_and(|value| value.can_be_dropped)
                            && ui.add_sized([35.0, 35.0], egui::Button::new("↓").fill(egui::Color32::from_rgb(112, 133, 151))).clicked()
                        {
                            model.network.send(
                                "DropItemRequest",
                                json!({ "itemConfigKey": stack.item_config_key, "stackIndex": index, "amountFromStack": null }),
                            );
                        }
                    });
                });
        }
    });
}

fn crafting_ui(
    ui: &mut egui::Ui,
    model: &mut AppModel,
    textures: &HashMap<String, egui::TextureId>,
) {
    let can_control = model.active_controlled_entity().is_some();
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
            ui.horizontal(|ui| {
                item_icon(ui, &recipe, textures, 36.0);
                ui.strong(&recipe.name);
            });
            let cost = craft
                .crafting_cost
                .entries
                .iter()
                .map(|v| format!("{} {}", v.amount, item_name(model, &v.item_config_key)))
                .collect::<Vec<_>>()
                .join(", ");
            ui.label(format!("Cost: {cost}"));
            if ui
                .add_enabled(can_control, egui::Button::new("Craft"))
                .on_disabled_hover_text("Crafting is unavailable while spectating")
                .clicked()
            {
                model
                    .network
                    .send("CraftItemRequest", json!({ "itemConfigKey": recipe.key }));
            }
        });
    }
}

fn bottom_bar(
    ctx: &egui::Context,
    model: &mut AppModel,
    textures: &HashMap<String, egui::TextureId>,
) {
    let screen = ctx.content_rect();
    let width = (screen.width() - 40.0).clamp(320.0, 620.0);
    egui::Area::new("bottom-controls".into())
        .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -7.0])
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.horizontal(|ui| {
                if ui
                    .add_sized(
                        [46.0, 44.0],
                        egui::Button::new("Chat").fill(if model.show_activity {
                            egui::Color32::from_rgb(34, 139, 230)
                        } else {
                            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 180)
                        }),
                    )
                    .on_hover_text("Activity")
                    .clicked()
                {
                    model.show_activity = !model.show_activity;
                }
                if ui
                    .add_sized(
                        [46.0, 44.0],
                        egui::Button::new("Craft").fill(if model.show_crafting {
                            egui::Color32::from_rgb(34, 139, 230)
                        } else {
                            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 180)
                        }),
                    )
                    .on_hover_text("Crafting")
                    .clicked()
                {
                    model.show_crafting = !model.show_crafting;
                    if model.show_crafting {
                        model.show_inventory = false;
                    }
                }
                if let Some(action) = auto_action(model) {
                    let label = action.label();
                    if ui
                        .add_sized(
                            [ui.available_width(), 44.0],
                            egui::Button::new(
                                egui::RichText::new(label)
                                    .color(egui::Color32::WHITE)
                                    .strong(),
                            )
                            .fill(egui::Color32::from_rgb(34, 139, 230)),
                        )
                        .clicked()
                    {
                        trigger_auto_action(model, action);
                    }
                } else {
                    ui.add_enabled(
                        false,
                        egui::Button::new(if model.active_controlled_entity().is_some() {
                            "Move near an item to interact"
                        } else {
                            "Spectating"
                        })
                        .min_size(egui::vec2(ui.available_width(), 44.0))
                        .fill(egui::Color32::from_rgba_unmultiplied(255, 255, 255, 135)),
                    );
                }
            });
            glass_frame(185).show(ui, |ui| {
                ui.set_width(width - 20.0);
                quick_inventory(ui, model, textures);
            });
            glass_frame(185).show(ui, |ui| {
                ui.set_width(width - 20.0);
                let can_control = model.active_controlled_entity().is_some();
                ui.add_enabled_ui(can_control, |ui| {
                    ui.horizontal(|ui| {
                        let response = ui.add_sized(
                            [ui.available_width() - 52.0, 40.0],
                            egui::TextEdit::singleline(&mut model.chat).hint_text("Chat..."),
                        );
                        let send = ui
                            .add_sized([44.0, 40.0], egui::Button::new("Send"))
                            .clicked()
                            || (response.lost_focus()
                                && ui.input(|input| input.key_pressed(egui::Key::Enter)));
                        if send && !model.chat.trim().is_empty() {
                            let message = std::mem::take(&mut model.chat);
                            model
                                .network
                                .send("AddCharacterMessageRequest", json!({ "message": message }));
                            response.request_focus();
                        }
                    });
                });
            });
        });
}

fn quick_inventory(
    ui: &mut egui::Ui,
    model: &mut AppModel,
    textures: &HashMap<String, egui::TextureId>,
) {
    let stacks = model
        .active_controlled_entity()
        .and_then(component_inventory)
        .map(|inventory| inventory.item_stacks.clone())
        .unwrap_or_default();
    let mut seen = HashSet::new();
    ui.horizontal(|ui| {
        egui::ScrollArea::horizontal().show(ui, |ui| {
            ui.horizontal(|ui| {
                for (index, stack) in stacks.iter().enumerate() {
                    if !seen.insert(stack.item_config_key.clone()) {
                        continue;
                    }
                    let Some(config) = model.item_config(&stack.item_config_key).cloned() else { continue };
                    if config.equippable_config.as_ref().is_none_or(|value| value.equipment_slot != "Tool") {
                        continue;
                    }
                    let response = icon_button(ui, &config.icon_url, textures, 48.0, stack.is_equipped);
                    if response.on_hover_text(format!("{} x{}", config.name, stack.amount)).clicked() {
                        model.network.send(
                            if stack.is_equipped { "UnequipItemRequest" } else { "EquipItemRequest" },
                            json!({ "expectedItemConfigKey": stack.item_config_key, "stackIndex": index }),
                        );
                    }
                }
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.add_sized([48.0, 48.0], egui::Button::new("Bag").fill(if model.show_inventory { egui::Color32::from_rgb(34,139,230) } else { egui::Color32::from_rgba_unmultiplied(255,255,255,170) })).clicked() {
                model.show_inventory = !model.show_inventory;
                if model.show_inventory {
                    model.show_crafting = false;
                }
            }
        });
    });
}

fn activity_entry_ui(
    ui: &mut egui::Ui,
    model: &mut AppModel,
    entry: &ActivityStreamEntry,
    textures: &HashMap<String, egui::TextureId>,
) {
    let source = entry
        .source_entity_id
        .as_ref()
        .and_then(|id| model.entities.get(id))
        .cloned();
    ui.horizontal_top(|ui| {
        if let Some(character) = source.as_ref().and_then(component_character) {
            let source_id = source.as_ref().map(|source| source.entity_id.clone());
            if profile_icon(ui, character, textures, 38.0)
                .on_hover_text("Inspect and center")
                .clicked()
            {
                model.selected_entity = source_id;
                model.pending_camera_center = entry.source_location;
            }
        } else {
            ui.add_space(40.0);
        }
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 8.0).max(120.0));
            ui.strong(activity_title(model, entry));
            if let Some(message) = &entry.message
                && matches!(
                    entry.action_type,
                    Some(ActionType::Speak | ActionType::Thought)
                )
            {
                egui::Frame::new()
                    .fill(egui::Color32::WHITE)
                    .corner_radius(egui::CornerRadius::same(7))
                    .inner_margin(egui::Margin::same(7))
                    .show(ui, |ui| {
                        ui.label(message);
                    });
            }
            if let Some(key) = entry.target_item_config_key.as_ref()
                && let Some(config) = model.item_config(key)
            {
                item_icon(ui, config, textures, 36.0);
            }
            if let Some(long_message) = &entry.long_message
                && ui.button("View details").clicked()
            {
                model.viewing_long_message = Some(LongMessage {
                    title: activity_title(model, entry),
                    message: long_message.clone(),
                });
            }
            ui.small(format_time(entry.time));
        });
    });
    ui.add_space(5.0);
}

fn activity_title(model: &AppModel, entry: &ActivityStreamEntry) -> String {
    if let Some(title) = &entry.title {
        return title.clone();
    }
    let perspective = model
        .perspective_entity()
        .map(|entity| entity.entity_id.as_str());
    let source = entry.source_entity_id.as_deref();
    let source_name = if source.is_some() && source == perspective {
        "You".into()
    } else {
        source
            .and_then(|id| model.entities.get(id))
            .map(|entity| entity_name(Some(entity)))
            .unwrap_or_else(|| "Someone".into())
    };
    let target = entry
        .target_item_config_key
        .as_deref()
        .map(|key| item_name(model, key))
        .unwrap_or_else(|| "item".into());
    match entry.action_type {
        Some(ActionType::UseToolToKillEntity) => format!("{source_name} harvested a {target}"),
        Some(ActionType::UseToolToDamageEntity) => format!("{source_name} damaged a {target}"),
        Some(ActionType::PlaceGrowableInGrower) => format!("{source_name} planted {target}"),
        Some(ActionType::DropItem) => format!("{source_name} dropped a {target}"),
        Some(ActionType::PickUpItem) => format!("{source_name} picked up a {target}"),
        Some(ActionType::UseEquippedTool) => format!("{source_name} used a {target}"),
        Some(ActionType::EquipItem) => format!("{source_name} equipped a {target}"),
        Some(ActionType::UnequipItem) => format!("{source_name} unequipped a {target}"),
        Some(ActionType::Speak) => format!("{source_name} said..."),
        Some(ActionType::Thought) => format!("{source_name} thought..."),
        Some(ActionType::Craft) => format!("{source_name} crafted a {target}"),
        None => entry.message.clone().unwrap_or_else(|| "Activity".into()),
    }
}

fn format_time(seconds: f64) -> String {
    let seconds = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn speech_bubbles(
    ctx: &egui::Context,
    camera: &Camera,
    camera_transform: &GlobalTransform,
    model: &AppModel,
) {
    let time = model.simulation_time();
    let perspective = model.perspective_entity().and_then(|entity| {
        Some((
            entity.position(time)?,
            component_character(entity).map_or(750.0, |value| value.observation_radius),
        ))
    });
    for entity in model.entities.values() {
        let Some(character) = component_character(entity) else {
            continue;
        };
        let Some(message) = character.recent_spoken_messages.last() else {
            continue;
        };
        let age = time - message.sent_simulation_time;
        if !(0.0..10.0).contains(&age) {
            continue;
        }
        let Some(position) = entity.position(time) else {
            continue;
        };
        if perspective.is_some_and(|(center, radius)| center.distance(position) > radius) {
            continue;
        }
        let Ok(viewport) = camera.world_to_viewport(
            camera_transform,
            bevy::math::Vec3::new(position.x, -position.y + 58.0, 0.0),
        ) else {
            continue;
        };
        let alpha = ((age / 0.25).min(1.0) * ((10.0 - age) / 0.25).min(1.0)).clamp(0.0, 1.0);
        egui::Area::new(format!("speech:{}:{}", entity.entity_id, message.message_id).into())
            .fixed_pos(egui::pos2(viewport.x - 90.0, viewport.y - 65.0))
            .order(egui::Order::Background)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width(260.0);
                let fill =
                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, (255.0 * alpha) as u8);
                let stroke = egui::Stroke::new(
                    2.0_f32,
                    egui::Color32::from_rgba_unmultiplied(75, 75, 75, (255.0 * alpha) as u8),
                );
                let bubble = glass_frame(255).fill(fill).stroke(stroke).show(ui, |ui| {
                    ui.label(egui::RichText::new(&message.message).strong().color(
                        egui::Color32::from_rgba_unmultiplied(20, 20, 20, (255.0 * alpha) as u8),
                    ));
                });
                let rect = bubble.response.rect;
                ui.painter().add(egui::Shape::convex_polygon(
                    vec![
                        egui::pos2(rect.left() + 24.0, rect.bottom() - 1.0),
                        egui::pos2(rect.left() + 46.0, rect.bottom() - 1.0),
                        egui::pos2(rect.left() + 28.0, rect.bottom() + 16.0),
                    ],
                    fill,
                    stroke,
                ));
            });
    }
}

fn profile_paths(character: &CharacterComponentData) -> (String, Option<String>) {
    let body = &character.body_selections;
    let category = if body.body_type == "female" {
        "female"
    } else {
        "male"
    };
    let head = if body.head.as_deref() == Some("heads_human_female") {
        "human_female"
    } else {
        "human_male"
    };
    let skin = variant_path(&body.skin_color);
    let head_path = format!(
        "liberated-pixel-cup-characters/profile-icons/head/heads/{head}/universal/{skin}.png"
    );
    let hair_path = body.hair.as_ref().map(|hair| {
        let folder = hair.key.strip_prefix("hair_").unwrap_or(&hair.key);
        format!(
            "liberated-pixel-cup-characters/profile-icons/hair/{folder}/{category}/{}.png",
            variant_path(&hair.variant)
        )
    });
    (head_path, hair_path)
}

fn profile_button(
    ui: &mut egui::Ui,
    character: &CharacterComponentData,
    textures: &HashMap<String, egui::TextureId>,
    size: f32,
    selected: bool,
) -> egui::Response {
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(size + 8.0, size + 8.0), egui::Sense::click());
    ui.painter().rect_filled(
        rect,
        5.0,
        if selected {
            egui::Color32::from_rgb(34, 139, 230)
        } else {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 155)
        },
    );
    paint_profile(ui, character, textures, rect.shrink(4.0));
    response
}

fn profile_icon(
    ui: &mut egui::Ui,
    character: &CharacterComponentData,
    textures: &HashMap<String, egui::TextureId>,
    size: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    paint_profile(ui, character, textures, rect);
    response
}

fn paint_profile(
    ui: &egui::Ui,
    character: &CharacterComponentData,
    textures: &HashMap<String, egui::TextureId>,
    rect: egui::Rect,
) {
    let (head, hair) = profile_paths(character);
    paint_path(ui, &head, textures, rect, egui::Color32::WHITE);
    if let Some(hair) = hair {
        paint_path(ui, &hair, textures, rect, egui::Color32::WHITE);
    }
}

fn item_icon(
    ui: &mut egui::Ui,
    config: &ItemConfig,
    textures: &HashMap<String, egui::TextureId>,
    size: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    paint_path(
        ui,
        config.icon_url.trim_start_matches("/assets/"),
        textures,
        rect,
        egui::Color32::WHITE,
    );
    response
}

fn icon_button(
    ui: &mut egui::Ui,
    path: &str,
    textures: &HashMap<String, egui::TextureId>,
    size: f32,
    selected: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    ui.painter().rect_filled(
        rect,
        5.0,
        if selected {
            egui::Color32::from_rgb(34, 139, 230)
        } else {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 115)
        },
    );
    paint_path(
        ui,
        path.trim_start_matches("/assets/"),
        textures,
        rect.shrink(4.0),
        egui::Color32::WHITE,
    );
    response
}

fn paint_path(
    ui: &egui::Ui,
    path: &str,
    textures: &HashMap<String, egui::TextureId>,
    rect: egui::Rect,
    tint: egui::Color32,
) {
    if let Some(texture) = textures.get(path) {
        ui.painter().image(
            *texture,
            rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            tint,
        );
    }
}

fn long_message_panel(ctx: &egui::Context, model: &mut AppModel) {
    let Some(details) = model.viewing_long_message.clone() else {
        return;
    };
    egui::Window::new(&details.title)
        .id(egui::Id::new("long-message-panel"))
        .collapsible(false)
        .resizable(true)
        .default_width(680.0)
        .default_height(480.0)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(details.message.clone());
                }
                if ui.button("Close").clicked() {
                    model.viewing_long_message = None;
                }
            });
            ui.separator();
            egui::ScrollArea::both()
                .id_salt("long-message-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| inspection_code(ui, &details.message));
        });
}

fn modal_panels(ctx: &egui::Context, model: &mut AppModel) {
    if model.show_help {
        egui::Window::new("How to Play")
            .collapsible(false)
            .resizable(true)
            .default_width(460.0)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut model.show_help)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().max_height(560.0).show(ui, |ui| {
                    ui.heading("Explore, gather, craft, and collaborate");
                    ui.label("Click or tap the ground to move. Right-click an entity to inspect it; repeated clicks cycle overlapping entities. Press Escape to close the inspector. When an interaction is available, use the large blue action button or press Space.");
                    ui.separator();
                    ui.strong("Inventory and crafting");
                    ui.label("Pick up resources, equip tools from the quick bar, harvest trees with an axe, break boulders with a pickaxe, craft new tools, prepare farm plots with a hoe, plant seeds, and harvest the result.");
                    ui.separator();
                    ui.strong("Camera and perspective");
                    ui.label("Drag the world to pan, or use WASD/arrow keys while chat is not focused. Zoom with the scroll wheel. Use the portraits at the top to switch perspective; the eye button shows the full world.");
                    ui.separator();
                    ui.strong("Chat commands");
                    ui.monospace("/name <name>\n/give-item <item> <amount>\n/reroll <male|female> <skin> <hair>");
                });
            });
    }
    if model.show_menu {
        let mut exit_simulation = false;
        egui::Window::new("Botfarm")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut model.show_menu)
            .show(ctx, |ui| {
                ui.heading(&model.connection_status);
                if ui.button("Open activity").clicked() {
                    model.show_activity = true;
                }
                if ui.button("Open inventory").clicked() {
                    model.show_inventory = true;
                }
                if ui.button("How to play").clicked() {
                    model.show_help = true;
                }
                ui.separator();
                if ui.button("Exit simulation").clicked() {
                    exit_simulation = true;
                }
                if model.has_login_session && ui.button("Sign out").clicked() {
                    model.login_pending = true;
                    model.network.logout(model.identity.user_secret.clone());
                }
            });
        if exit_simulation {
            model.return_to_main_menu();
        }
    }
}

fn component_item(entity: &EntityData) -> Option<&ItemComponentData> {
    entity.components.iter().find_map(|v| match v {
        protocol::Component::ItemComponentData(value) => Some(value),
        _ => None,
    })
}
fn component_damageable(entity: &EntityData) -> Option<&DamageableComponentData> {
    entity.components.iter().find_map(|v| match v {
        protocol::Component::DamageableComponentData(value) => Some(value),
        _ => None,
    })
}
fn component_character(entity: &EntityData) -> Option<&CharacterComponentData> {
    entity.components.iter().find_map(|v| match v {
        protocol::Component::CharacterComponentData(value) => Some(value),
        _ => None,
    })
}
fn component_agent(entity: &EntityData) -> Option<&AgentControlledComponentData> {
    entity.components.iter().find_map(|v| match v {
        protocol::Component::AgentControlledComponentData(value) => Some(value),
        _ => None,
    })
}
fn component_fog(entity: &EntityData) -> Option<&FogOfWarComponentData> {
    entity.components.iter().find_map(|v| match v {
        protocol::Component::FogOfWarComponentData(value) => Some(value),
        _ => None,
    })
}
fn component_grower(entity: &EntityData) -> Option<&GrowerComponentData> {
    entity.components.iter().find_map(|v| match v {
        protocol::Component::GrowerComponentData(value) => Some(value),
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

fn guest_identity() -> Identity {
    let (user_id, secret) = if let Ok(user) = std::env::var("BOTFARM_USER_ID") {
        (user, "local-player-secret".to_owned())
    } else {
        stored_guest().unwrap_or_else(new_guest)
    };
    Identity {
        client_id: id("client"),
        user_id,
        user_secret: std::env::var("BOTFARM_USER_SECRET").unwrap_or(secret),
    }
}

fn new_guest() -> (String, String) {
    (
        id("guest"),
        format!("{:032x}", rand::rng().random::<u128>()),
    )
}

fn stored_guest() -> Option<(String, String)> {
    #[cfg(target_arch = "wasm32")]
    {
        let storage = web_sys::window()?.local_storage().ok()??;
        const KEY: &str = "botfarm.guest.v1";
        if let Ok(Some(value)) = storage.get_item(KEY)
            && let Ok(guest) = serde_json::from_str(&value)
        {
            return Some(guest);
        }
        let guest = new_guest();
        storage
            .set_item(KEY, &serde_json::to_string(&guest).ok()?)
            .ok()?;
        Some(guest)
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::{fs, io::Write};
        let dir = std::env::home_dir()?.join(".botfarm");
        let path = dir.join("guest.json");
        let read = || serde_json::from_slice(&fs::read(&path).ok()?).ok();
        if let Some(guest) = read() {
            return Some(guest);
        }
        fs::create_dir_all(&dir).ok()?;
        let guest = new_guest();
        let mut file = tempfile::NamedTempFile::new_in(&dir).ok()?;
        file.write_all(&serde_json::to_vec(&guest).ok()?).ok()?;
        match file.persist_noclobber(&path) {
            Ok(_) => Some(guest),
            Err(_) => read(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointer_press_waits_for_release_before_becoming_a_click() {
        let mut gesture = PointerGesture::default();
        let start = bevy::math::Vec2::new(50.0, 80.0);
        gesture.press(start);

        assert!(
            gesture
                .update(start + bevy::math::Vec2::splat(2.0))
                .is_none()
        );
        assert!(gesture.release(start + bevy::math::Vec2::splat(2.0)));
    }

    #[test]
    fn pointer_drag_pans_and_does_not_click() {
        let mut gesture = PointerGesture::default();
        let start = bevy::math::Vec2::new(50.0, 80.0);
        gesture.press(start);

        assert_eq!(
            gesture.update(start + bevy::math::Vec2::new(10.0, -8.0)),
            Some(bevy::math::Vec2::new(10.0, -8.0))
        );
        assert!(!gesture.release(start + bevy::math::Vec2::new(10.0, -8.0)));
    }

    #[test]
    fn zoom_scale_stays_inside_render_safe_bounds() {
        assert_eq!(zoom_scale(MIN_CAMERA_SCALE, 100.0), MIN_CAMERA_SCALE);
        assert_eq!(zoom_scale(MAX_CAMERA_SCALE, -100.0), MAX_CAMERA_SCALE);
        assert!(zoom_scale(1.0, 1.0) < 1.0);
        assert!(zoom_scale(1.0, -1.0) > 1.0);
    }
}
