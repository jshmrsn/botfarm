use super::*;
use bevy::{
    asset::RenderAssetUsages,
    camera::ScalingMode,
    core_pipeline::tonemapping::Tonemapping,
    gltf::GltfAssetLabel,
    light::{CascadeShadowConfigBuilder, NotShadowCaster},
    mesh::PrimitiveTopology,
};
use botfarm_protocol::appearance::*;

const METRES: f32 = 0.025;
const CAMERA_OFFSET: Vec3 = Vec3::new(8.5, 15.0, 20.0);
pub const STAGE: Vec3 = Vec3::new(-500., 0., -500.);
pub struct FarmScenePlugin;
impl Plugin for FarmScenePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<StudioView>()
            .add_systems(Startup, setup)
            .add_systems(
                Update,
                (
                    sync,
                    move_entities,
                    animate_limbs,
                    selection,
                    fade_scenery,
                    studio_view,
                )
                    .chain()
                    .after(receive_network)
                    .after(advance_time),
            );
    }
}
#[derive(Component)]
pub struct WorldCamera;
#[derive(Component)]
struct MapObject {
    id: String,
    look: Visual,
}
#[derive(Component)]
struct Ring(String);
#[derive(Component)]
struct Fog;
#[derive(Component)]
struct Mannequin;
#[derive(Resource, Default)]
struct StudioView {
    saved: Option<(Transform, f32)>,
    look: Option<FarmerLook>,
}
#[derive(Clone, PartialEq)]
enum Visual {
    Prop(String),
    Farmer(FarmerLook, Option<String>),
    Wagon(&'static str),
}
#[derive(Resource)]
struct Library {
    meshes: HashMap<String, Handle<Mesh>>,
    finishes: HashMap<u32, Handle<StandardMaterial>>,
    faded: Handle<StandardMaterial>,
}
const WHITE: u32 = 0xffffff;
pub fn skin(c: Skin) -> u32 {
    match c {
        Skin::Light => 0xf2c5a1,
        Skin::Amber => 0xe3af82,
        Skin::Olive => 0xc99d71,
        Skin::Bronze => 0xba805c,
        Skin::Brown => 0x925f48,
        Skin::Dark => 0x664535,
    }
}
pub fn hair(c: HairColor) -> u32 {
    match c {
        HairColor::Black => 0x393336,
        HairColor::Chestnut => 0x744735,
        HairColor::Blonde => 0xe7be79,
        HairColor::Ash => 0x988b78,
        HairColor::Sandy => 0xb78a58,
        HairColor::Gray => 0xa2a39b,
        HairColor::White => 0xe8e5d8,
        HairColor::Rose => 0xad6471,
    }
}
pub fn eyes(c: Eyes) -> u32 {
    match c {
        Eyes::Brown => 0x71503c,
        Eyes::Hazel => 0x9a804b,
        Eyes::Blue => 0x5888a7,
        Eyes::Green => 0x6d926b,
    }
}
pub fn dye(c: Dye) -> u32 {
    match c {
        Dye::Wheat => 0xe6c78a,
        Dye::Sage => 0x8fa482,
        Dye::Indigo => 0x5c759d,
        Dye::Clay => 0xbd704d,
        Dye::Berry => 0xa9697a,
        Dye::Seafoam => 0x76a8a2,
    }
}
pub fn rgb(c: u32) -> [u8; 3] {
    [(c >> 16) as u8, (c >> 8) as u8, c as u8]
}
fn color(c: u32) -> Color {
    let [r, g, b] = rgb(c);
    Color::srgb_u8(r, g, b)
}
pub fn scene_point(p: protocol::Vec2) -> Vec3 {
    Vec3::new(p.x * METRES, 0., p.y * METRES)
}
pub fn game_point(p: Vec3) -> protocol::Vec2 {
    protocol::Vec2::new(p.x / METRES, p.z / METRES)
}
pub fn ground_point(
    camera: &Camera,
    transform: &GlobalTransform,
    cursor: bevy::math::Vec2,
) -> Option<Vec3> {
    let ray = camera.viewport_to_world(transform, cursor).ok()?;
    Some(ray.get_point(ray.intersect_plane(Vec3::ZERO, InfinitePlane3d::new(Dir3::Y))?))
}
fn camera_at(focus: Vec3) -> Transform {
    Transform::from_translation(focus + CAMERA_OFFSET).looking_at(focus, Vec3::Y)
}
fn setup(
    mut commands: Commands,
    assets: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let names: Vec<String> = serde_json::from_str(include_str!(
        "../../../client/public/assets/farm3d/meshes.json"
    ))
    .expect("baked mesh catalogue");
    let mut finishes = HashMap::new();
    for tint in [WHITE, 0xffdb94]
        .into_iter()
        .chain(Skin::ALL.iter().copied().map(skin))
        .chain(HairColor::ALL.iter().copied().map(hair))
        .chain(Eyes::ALL.iter().copied().map(eyes))
        .chain(Dye::ALL.iter().copied().map(dye))
    {
        finishes.entry(tint).or_insert_with(|| {
            materials.add(StandardMaterial {
                base_color: color(tint),
                perceptual_roughness: 0.92,
                ..default()
            })
        });
    }
    let lib = Library {
        faded: materials.add(StandardMaterial {
            base_color: Color::srgba(1., 1., 1., 0.22),
            alpha_mode: AlphaMode::Blend,
            perceptual_roughness: 0.95,
            ..default()
        }),
        finishes,
        meshes: names
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                (
                    name,
                    assets.load(
                        GltfAssetLabel::Primitive {
                            mesh: i,
                            primitive: 0,
                        }
                        .from_asset("farm3d/farm.glb"),
                    ),
                )
            })
            .collect(),
    };
    commands.spawn((
        Camera3d::default(),
        Projection::Orthographic(OrthographicProjection {
            scale: 1.,
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 16.5,
            },
            far: 320.,
            ..OrthographicProjection::default_3d()
        }),
        camera_at(Vec3::new(62.5, 0., 62.5)),
        Tonemapping::ReinhardLuminance,
        WorldCamera,
    ));
    commands.insert_resource(GlobalAmbientLight {
        color: color(0xe4eeed),
        brightness: 640.,
        ..default()
    });
    commands.spawn((
        DirectionalLight {
            color: color(0xfff0da),
            illuminance: 8400.,
            shadows_enabled: true,
            shadow_depth_bias: 0.025,
            shadow_normal_bias: 1.1,
            ..default()
        },
        Transform::from_xyz(-7., 12., 6.).looking_at(Vec3::ZERO, Vec3::Y),
        CascadeShadowConfigBuilder {
            num_cascades: 1,
            maximum_distance: 90.,
            ..default()
        }
        .build(),
    ));
    commands.spawn((
        Mesh3d(lib.meshes["pasture"].clone()),
        MeshMaterial3d(lib.finishes[&WHITE].clone()),
        Transform::from_xyz(51., -0.012, 51.),
        NotShadowCaster,
    ));
    for x in 0..10 {
        for z in 0..10 {
            commands.spawn((
                Mesh3d(lib.meshes["meadow"].clone()),
                MeshMaterial3d(lib.finishes[&WHITE].clone()),
                Transform::from_xyz(x as f32 * 12., 0., z as f32 * 12.).with_rotation(
                    Quat::from_rotation_y((x * 13 + z * 7) as f32 * std::f32::consts::FRAC_PI_2),
                ),
                NotShadowCaster,
            ));
        }
    }
    let stage_mat = materials.add(StandardMaterial {
        base_color: color(0xb7bd9e),
        perceptual_roughness: 1.,
        ..default()
    });
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(100., 100.))),
        MeshMaterial3d(stage_mat),
        Transform::from_translation(STAGE - Vec3::Y * 0.065),
    ));
    commands.spawn((
        Mesh3d(meshes.add(Cylinder::new(1.05, 0.10).mesh().resolution(64))),
        MeshMaterial3d(materials.add(color(0xdac6a0))),
        Transform::from_translation(STAGE - Vec3::Y * 0.05),
    ));
    commands.spawn((
        Mesh3d(meshes.add(fog_mesh())),
        MeshMaterial3d(materials.add(StandardMaterial {
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            cull_mode: None,
            ..default()
        })),
        Visibility::Hidden,
        NotShadowCaster,
        Fog,
    ));
    commands.insert_resource(lib);
}

fn fog_mesh() -> Mesh {
    let mut points = Vec::new();
    let mut colors = Vec::new();
    for i in 0..96 {
        let a = std::f32::consts::TAU * i as f32 / 96.;
        let b = std::f32::consts::TAU * (i + 1) as f32 / 96.;
        for (r1, r2, o1, o2) in [(0.96, 1.08, 0., 0.26), (1.08, 40., 0.26, 0.26)] {
            for (r, t, o) in [
                (r1, a, o1),
                (r1, b, o1),
                (r2, b, o2),
                (r1, a, o1),
                (r2, b, o2),
                (r2, a, o2),
            ] {
                points.push([r * t.cos(), 0., r * t.sin()]);
                colors.push([0.08, 0.12, 0.08, o]);
            }
        }
    }
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 1., 0.]; points.len()])
    .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, points)
    .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, colors)
}

fn visual(e: &EntityData) -> Option<Visual> {
    if let Some(c) = component_character(e) {
        return Some(Visual::Farmer(
            FarmerLook::from_body(&c.body_selections),
            component_inventory(e)
                .and_then(|i| i.item_stacks.iter().find(|s| s.is_equipped))
                .map(|s| s.item_config_key.clone()),
        ));
    }
    if let Some(w) = e.freight() {
        return Some(Visual::Wagon(match w.product {
            farm::Produce::Tomatoes => "wagon-tomatoes",
            farm::Produce::Basil => "wagon-basil",
            farm::Produce::Preserves => "wagon-preserves",
        }));
    }
    let key = component_item(e)?.item_config_key.as_str();
    let name = if let Some(book) = e.market() {
        if book.complete() {
            "market-fair"
        } else if book.deliveries.is_empty() {
            "market"
        } else {
            "market-stocked"
        }
    } else if let Some(f) = e.farm() {
        match f.specialty {
            farm::Specialty::MarketGarden => "garden",
            farm::Specialty::HerbKitchen => "kitchen",
        }
    } else if key == "tree" {
        ["oak", "orchard", "fir", "oak"][seed(&e.entity_id) as usize % 4]
    } else if component_grower(e).is_some_and(|g| g.active_growth.is_some()) {
        "planted"
    } else {
        key
    };
    Some(Visual::Prop(name.into()))
}
fn seed(id: &str) -> u32 {
    id.bytes()
        .fold(2166136261, |v, b| (v ^ b as u32).wrapping_mul(16777619))
}
fn part(p: &mut ChildSpawnerCommands, lib: &Library, mesh: &str, tint: u32, t: Transform) {
    p.spawn((
        Mesh3d(lib.meshes[mesh].clone()),
        MeshMaterial3d(lib.finishes[&tint].clone()),
        t,
    ));
}
fn sync(
    mut commands: Commands,
    mut model: ResMut<AppModel>,
    existing: Query<(Entity, &MapObject)>,
    lib: Res<Library>,
) {
    if model.deleted_entities.is_empty() && model.dirty_entities.is_empty() {
        return;
    }
    let objects: HashMap<_, _> = existing
        .iter()
        .map(|(e, o)| (o.id.as_str(), (e, &o.look)))
        .collect();
    let dirty = std::mem::take(&mut model.dirty_entities);
    for id in std::mem::take(&mut model.deleted_entities) {
        if !dirty.contains(&id)
            && let Some(&(entity, _)) = objects.get(id.as_str())
        {
            commands.entity(entity).despawn();
        }
    }
    for id in dirty {
        let Some(data) = model.entities.get(&id) else {
            continue;
        };
        let Some(look) = visual(data) else { continue };
        if let Some(&(entity, previous)) = objects.get(id.as_str()) {
            if previous == &look {
                continue;
            }
            commands.entity(entity).despawn();
        }
        let Some(pos) = data.position(model.simulation_time()) else {
            continue;
        };
        let seed = seed(&id);
        let mut root = commands.spawn((
            MapObject {
                id: id.clone(),
                look: look.clone(),
            },
            Transform::from_translation(scene_point(pos)),
            Visibility::Inherited,
        ));
        root.with_children(|p| {
            let radius = match &look {
                Visual::Farmer(look, tool) => {
                    farmer(p, &lib, *look, Some(id.as_str()), tool.as_deref());
                    0.60
                }
                Visual::Wagon(key) => {
                    part(p, &lib, key, WHITE, Transform::default());
                    0.95
                }
                Visual::Prop(key) => {
                    let mut t = Transform::default();
                    let radius = match key.as_str() {
                        "oak" | "orchard" | "fir" | "boulder" | "stone" => {
                            t.rotation = Quat::from_rotation_y(seed as f32 * 0.017);
                            t.scale = Vec3::splat(0.88 + (seed % 31) as f32 * 0.009);
                            1.4
                        }
                        "axe" | "hoe" | "pickaxe" => {
                            t.rotation = Quat::from_rotation_z(-1.25);
                            t.translation = Vec3::new(-0.45, 0.09, 0.);
                            0.65
                        }
                        "house" | "garden" | "kitchen" | "market" | "market-stocked"
                        | "market-fair" => 2.1,
                        _ => 0.70,
                    };
                    if lib.meshes.contains_key(key) {
                        let mut mesh = p.spawn((
                            Mesh3d(lib.meshes[key].clone()),
                            MeshMaterial3d(lib.finishes[&WHITE].clone()),
                            t,
                        ));
                        if matches!(
                            key.as_str(),
                            "oak"
                                | "orchard"
                                | "fir"
                                | "house"
                                | "garden"
                                | "kitchen"
                                | "market"
                                | "market-stocked"
                                | "market-fair"
                                | "boulder"
                        ) {
                            mesh.insert(Occluder {
                                id: id.clone(),
                                bounds: dimensions(data),
                            });
                        }
                    }
                    radius
                }
            };
            p.spawn((
                Mesh3d(lib.meshes["ring"].clone()),
                MeshMaterial3d(lib.finishes[&0xffdb94].clone()),
                Transform::from_xyz(0., 0.035, 0.).with_scale(Vec3::splat(radius)),
                Ring(id),
                Visibility::Hidden,
                NotShadowCaster,
            ));
        });
    }
}
#[derive(Component)]
struct Limb {
    owner: String,
    kind: Joint,
    side: f32,
}
#[derive(Clone, Copy)]
enum Joint {
    Shoulder,
    Elbow,
    Hip,
    Knee,
}
fn farmer(
    parent: &mut ChildSpawnerCommands,
    lib: &Library,
    look: FarmerLook,
    owner: Option<&str>,
    tool: Option<&str>,
) {
    let w = look.wardrobe;
    let width = match w.frame {
        Frame::Compact => 0.89,
        Frame::Regular => 1.,
        Frame::Broad => 1.15,
    };
    let height = match w.stature {
        Stature::Short => 0.91,
        Stature::Medium => 1.,
        Stature::Tall => 1.11,
    };
    let garment = dye(w.dye);
    parent
        .spawn((
            Transform::from_scale(Vec3::new(width, height, width.sqrt())),
            Visibility::Inherited,
        ))
        .with_children(|p| {
            part(
                p,
                lib,
                &format!("torso-{}", w.outfit.key()),
                garment,
                Transform::default(),
            );
            part(
                p,
                lib,
                &format!("detail-{}", w.outfit.key()),
                WHITE,
                Transform::default(),
            );
            let head = Transform::from_xyz(0., 1.38, 0.);
            part(p, lib, "face", skin(look.skin), head);
            part(p, lib, "features", WHITE, head);
            part(p, lib, "iris", eyes(look.eyes), head);
            if look.hair != Hair::Bald {
                part(p, lib, &hair_mesh(look), hair(look.color), head);
            }
            if w.headwear != Headwear::None {
                part(p, lib, &format!("hat-{}", w.headwear.key()), WHITE, head);
            }
            for side in [-1., 1.] {
                for (joint, lower, x, y, drop, upper_mesh, lower_mesh, top_tint, bottom_tint) in [
                    (
                        Joint::Shoulder,
                        Joint::Elbow,
                        0.245,
                        1.295,
                        0.20,
                        "upper-arm",
                        "forearm",
                        garment,
                        skin(look.skin),
                    ),
                    (
                        Joint::Hip,
                        Joint::Knee,
                        0.112,
                        0.798,
                        0.384,
                        "thigh",
                        "shin",
                        WHITE,
                        WHITE,
                    ),
                ] {
                    let mut upper =
                        p.spawn((Transform::from_xyz(side * x, y, 0.), Visibility::Inherited));
                    if let Some(id) = owner {
                        upper.insert(Limb {
                            owner: id.into(),
                            kind: joint,
                            side,
                        });
                    }
                    upper.with_children(|p| {
                        part(p, lib, upper_mesh, top_tint, Transform::default());
                        let mut lower_joint =
                            p.spawn((Transform::from_xyz(0., -drop, 0.), Visibility::Inherited));
                        if let Some(id) = owner {
                            lower_joint.insert(Limb {
                                owner: id.into(),
                                kind: lower,
                                side,
                            });
                        }
                        lower_joint.with_children(|p| {
                            part(p, lib, lower_mesh, bottom_tint, Transform::default());
                            if matches!(lower, Joint::Elbow)
                                && side < 0.
                                && let Some(key @ ("axe" | "hoe" | "pickaxe")) = tool
                            {
                                part(
                                    p,
                                    lib,
                                    key,
                                    WHITE,
                                    Transform::from_xyz(0., -0.25, -0.11)
                                        .with_rotation(Quat::from_rotation_x(1.18))
                                        .with_scale(Vec3::splat(0.84)),
                                );
                            }
                        });
                    });
                }
            }
        });
}
fn move_entities(
    mut model: ResMut<AppModel>,
    mut actors: Query<(&MapObject, &mut Transform, &mut Visibility)>,
    mut camera: Query<&mut Transform, (With<WorldCamera>, Without<MapObject>)>,
    mut fog: Query<
        (&mut Transform, &mut Visibility),
        (With<Fog>, Without<MapObject>, Without<WorldCamera>),
    >,
) {
    let time = model.simulation_time();
    let perspective = model.perspective_entity().and_then(|e| {
        Some((
            e.position(time)?,
            component_character(e)?.observation_radius,
        ))
    });
    if model.studio.is_none() {
        let id = model.snapshot.as_ref().map(|s| s.simulation_id.clone());
        let center = model.pending_camera_center.take().or_else(|| {
            if id != model.last_centered_simulation {
                perspective.map(|p| p.0)
            } else {
                None
            }
        });
        if let Some(pos) = center
            && let Ok(mut t) = camera.single_mut()
        {
            *t = camera_at(scene_point(pos));
            model.last_centered_simulation = id;
        }
    }
    if let Ok((mut t, mut vis)) = fog.single_mut() {
        if let Some((pos, r)) = perspective {
            t.translation = scene_point(pos) + Vec3::Y * 0.022;
            t.scale = Vec3::splat(r * METRES);
            *vis = Visibility::Inherited;
        } else {
            *vis = Visibility::Hidden;
        }
    }
    for (object, mut t, mut vis) in &mut actors {
        let Some(e) = model.entities.get(&object.id) else {
            continue;
        };
        let Some(pos) = e.position(time) else {
            continue;
        };
        t.translation = scene_point(pos);
        if !matches!(object.look, Visual::Prop(_))
            && let Some(next) = e.position(time + 0.10)
        {
            let d = scene_point(next) - t.translation;
            if d.length_squared() > 0.000001 {
                t.rotation = Quat::from_rotation_y(d.x.atan2(d.z));
            }
        }
        *vis = if perspective.is_some() && component_fog(e).is_some_and(|f| f.is_stale) {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
    }
}
fn animate_limbs(model: Res<AppModel>, mut limbs: Query<(&Limb, &mut Transform)>) {
    let time = model.simulation_time();
    for (limb, mut t) in &mut limbs {
        let Some(e) = model.entities.get(&limb.owner) else {
            continue;
        };
        let walking = e
            .position(time)
            .zip(e.position(time + 0.10))
            .is_some_and(|(a, b)| a.distance(b) > 0.3);
        let phase = (time as f32 * 8.8 + (seed(&limb.owner) % 99) as f32).sin() * limb.side;
        let gait = if walking { phase } else { 0. };
        let work = component_character(e)
            .and_then(|c| c.performed_action.as_ref())
            .filter(|a| {
                matches!(
                    a.action_type,
                    ActionType::UseToolToDamageEntity
                        | ActionType::UseToolToKillEntity
                        | ActionType::UseEquippedTool
                        | ActionType::PlaceGrowableInGrower
                        | ActionType::PickUpItem
                        | ActionType::Craft
                )
            })
            .map(|a| ((time - a.started_at_simulation_time) / a.duration.max(0.01)) as f32)
            .filter(|p| (0.0..1.).contains(p))
            .map_or(0., |p| (p * std::f32::consts::PI).sin());
        let x = match limb.kind {
            Joint::Shoulder => gait * 0.47 - if limb.side < 0. { work * 1.6 } else { 0. },
            Joint::Elbow => -0.12 - gait.max(0.) * 0.28 - work * 0.20,
            Joint::Hip => -gait * 0.52,
            Joint::Knee => gait.max(0.) * 0.53,
        };
        let z = if matches!(limb.kind, Joint::Shoulder) {
            limb.side * 0.09
        } else {
            0.
        };
        t.rotation = Quat::from_euler(EulerRot::ZXY, z, x, 0.);
    }
}
fn selection(model: Res<AppModel>, mut rings: Query<(&Ring, &mut Visibility)>) {
    let target = auto_action(&model).and_then(|a| a.target_id().map(String::from));
    for (r, mut v) in &mut rings {
        *v = if model.selected_entity.as_ref() == Some(&r.0) || target.as_ref() == Some(&r.0) {
            Visibility::Inherited
        } else {
            Visibility::Hidden
        };
    }
}
pub fn hair_mesh(look: FarmerLook) -> String {
    format!(
        "hair-{}{}",
        look.hair.key(),
        if look.wardrobe.headwear == Headwear::None {
            ""
        } else {
            "-tucked"
        }
    )
}

#[derive(Component)]
struct Occluder {
    id: String,
    bounds: (f32, f32),
}
fn fade_scenery(
    model: Res<AppModel>,
    camera: Query<&Transform, With<WorldCamera>>,
    lib: Res<Library>,
    mut props: Query<(&Occluder, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    if model.studio.is_some() {
        return;
    }
    let Ok(cam) = camera.single() else { return };
    let now = model.simulation_time();
    let people: Vec<_> = model
        .entities
        .values()
        .filter(|e| {
            component_character(e).is_some() && !component_fog(e).is_some_and(|f| f.is_stale)
        })
        .filter_map(|e| e.position(now))
        .map(|p| scene_point(p) + Vec3::Y * 1.05)
        .collect();
    for (prop, mut material) in &mut props {
        let Some(pos) = model.entities.get(&prop.id).and_then(|e| e.position(now)) else {
            continue;
        };
        let base = scene_point(pos);
        let (r, h) = prop.bounds;
        let obscures = people.iter().any(|head| {
            let d = *head - base;
            let y = d.dot(cam.up().as_vec3());
            // Test the silhouette in camera space, including its depth toward the viewer.
            d.dot(cam.back().as_vec3()) < h * 0.60 * cam.up().y
                && d.dot(cam.right().as_vec3()).abs() < r + 0.18
                && y > -r * 0.38
                && y < h * cam.up().y + r * 0.55
        });
        let finish = if obscures {
            &lib.faded
        } else {
            &lib.finishes[&WHITE]
        };
        if &material.0 != finish {
            material.0 = finish.clone();
        }
    }
}

pub fn overlay_point(
    ctx: &egui::Context,
    camera: &Camera,
    p: bevy::math::Vec2,
) -> Option<egui::Pos2> {
    let size = camera.logical_viewport_size()?;
    let screen = ctx.content_rect();
    Some(
        screen.min
            + egui::vec2(
                p.x / size.x * screen.width(),
                p.y / size.y * screen.height(),
            ),
    )
}

fn studio_view(
    mut commands: Commands,
    model: Res<AppModel>,
    window: Query<&Window, With<PrimaryWindow>>,
    lib: Res<Library>,
    mut state: ResMut<StudioView>,
    mut camera: Query<(&mut Transform, &mut Projection), With<WorldCamera>>,
    mut mannequins: Query<(Entity, &mut Transform), (With<Mannequin>, Without<WorldCamera>)>,
) {
    let Ok((mut cam, mut proj)) = camera.single_mut() else {
        return;
    };
    let Projection::Orthographic(proj) = &mut *proj else {
        return;
    };
    if let Some(s) = &model.studio {
        if state.saved.is_none() {
            state.saved = Some((*cam, proj.scale));
        }
        let Ok(win) = window.single() else { return };
        let narrow = win.width() < 670.;
        let view = if s.portrait {
            if narrow { 1.85 } else { 1.03 }
        } else if narrow {
            3.95
        } else {
            2.72
        };
        proj.scale = view / 16.5;
        let offset = if narrow {
            Vec3::Y * (-0.19 * view)
        } else {
            Vec3::X * (view * (wardrobe::panel_width(win.width()) + 24.) / win.height() / 2.)
        };
        let height = match s.look.wardrobe.stature {
            Stature::Short => 0.91,
            Stature::Medium => 1.,
            Stature::Tall => 1.11,
        };
        let focus = STAGE + Vec3::Y * if s.portrait { 1.61 * height } else { 0.99 } + offset;
        *cam = Transform::from_translation(focus + Vec3::new(0., 0.70, 5.7))
            .looking_at(focus, Vec3::Y);
        if state.look != Some(s.look) {
            for (e, _) in &mut mannequins {
                commands.entity(e).despawn();
            }
            commands
                .spawn((
                    Mannequin,
                    Transform::from_translation(STAGE)
                        .with_rotation(Quat::from_rotation_y(s.angle)),
                    Visibility::Inherited,
                ))
                .with_children(|p| farmer(p, &lib, s.look, None, None));
            state.look = Some(s.look);
        } else {
            for (_, mut t) in &mut mannequins {
                t.rotation = Quat::from_rotation_y(s.angle);
            }
        }
    } else if let Some((old, scale)) = state.saved.take() {
        *cam = old;
        proj.scale = scale;
        for (e, _) in &mut mannequins {
            commands.entity(e).despawn();
        }
        state.look = None;
    }
}

fn dimensions(e: &EntityData) -> (f32, f32) {
    if component_character(e).is_some() {
        return (0.45, 1.92);
    }
    if e.freight().is_some() {
        return (0.85, 0.96);
    }
    match component_item(e).map(|i| i.item_config_key.as_str()) {
        Some("tree") => (1.38, 3.8),
        Some("house") => (1.7, 3.),
        Some("boulder") => (0.85, 1.3),
        Some("farm-plot") => (0.68, 0.22),
        _ => (0.44, 0.45),
    }
}
pub fn pick_entities(
    model: &AppModel,
    camera: &Camera,
    transform: &GlobalTransform,
    cursor: bevy::math::Vec2,
) -> Vec<(String, f32)> {
    let mut found = Vec::new();
    for e in model.entities.values() {
        let Some(pos) = e.position(model.simulation_time()) else {
            continue;
        };
        if model.perspective_entity().is_some() && component_fog(e).is_some_and(|f| f.is_stale) {
            continue;
        }
        let (r, h) = dimensions(e);
        let base = scene_point(pos);
        let mid = base + Vec3::Y * (h * 0.48);
        let (Ok(a), Ok(b), Ok(c)) = (
            camera.world_to_viewport(transform, base),
            camera.world_to_viewport(transform, base + Vec3::Y * h),
            camera.world_to_viewport(transform, mid + transform.right().as_vec3() * r),
        ) else {
            continue;
        };
        let line = b - a;
        let closest =
            a + line * ((cursor - a).dot(line) / line.length_squared().max(0.1)).clamp(0., 1.);
        let width = (c.x - (a.x + b.x) * 0.5).abs().max(8.);
        let d = closest.distance(cursor);
        if d <= width {
            found.push((e.entity_id.clone(), d / width));
        }
    }
    found.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
    found
}
pub fn labels(ctx: &egui::Context, camera: &Camera, t: &GlobalTransform, model: &AppModel) {
    let target = auto_action(model).and_then(|a| a.target_id().map(str::to_owned));
    let now = model.simulation_time();
    let paint = ctx.layer_painter(egui::LayerId::background());
    for e in model.entities.values() {
        let Some(pos) = e.position(now) else { continue };
        if model.perspective_entity().is_some() && component_fog(e).is_some_and(|f| f.is_stale) {
            continue;
        }
        let title = if let Some(c) = component_character(e) {
            if component_agent(e).is_some() {
                format!("{} · Agent", c.name)
            } else {
                c.name.clone()
            }
        } else if let Some(book) = e.market() {
            if book.complete() {
                "Market day!"
            } else {
                "Village market"
            }
            .into()
        } else if let Some(f) = e.farm() {
            f.name.clone()
        } else if target.as_ref() == Some(&e.entity_id)
            || model.selected_entity.as_ref() == Some(&e.entity_id)
        {
            if let Some(i) = component_item(e) {
                let name = item_name(model, &i.item_config_key);
                if i.amount > 1 {
                    format!("{name} ×{}", i.amount)
                } else {
                    name
                }
            } else {
                "Wagon".into()
            }
        } else {
            continue;
        };
        let Ok(p) = camera.world_to_viewport(t, scene_point(pos)) else {
            continue;
        };
        let Some(pt) = overlay_point(ctx, camera, p) else {
            continue;
        };
        let pt = pt + egui::vec2(0., 7.);
        if !ctx.content_rect().contains(pt) {
            continue;
        }
        let galley =
            paint.layout_no_wrap(title, egui::FontId::proportional(12.), egui::Color32::WHITE);
        let corner = pt - egui::vec2(galley.size().x / 2., 0.);
        paint.rect_filled(
            egui::Rect::from_min_size(corner, galley.size()).expand2(egui::vec2(5., 2.)),
            4,
            egui::Color32::from_rgba_unmultiplied(41, 52, 40, 198),
        );
        paint.galley(corner, galley, egui::Color32::WHITE);
    }
}
