use botfarm_protocol::*;

fn sprite(key: &str, texture_url: &str, scale: f32, offset: Vec2, depth: f32) -> Config {
    Config::SpriteConfig(SpriteConfig {
        key: format!("{key}_sprite"),
        texture_url: texture_url.into(),
        base_scale: Vec2::new(scale, scale),
        base_offset: offset,
        depth_offset: depth,
    })
}

#[allow(clippy::too_many_arguments)]
fn item(
    key: &str,
    name: &str,
    description: &str,
    icon_url: &str,
    storable: Option<u32>,
    equip: bool,
    craft: &[(&str, u32)],
    damage: Option<(i32, &str)>,
    collision: Option<(u32, u32)>,
) -> Config {
    let equipped_composite_animation = match key {
        "axe" => Some(CompositeAnimationSelection {
            key: "weapon_blunt_waraxe".into(),
            variant: "waraxe".into(),
        }),
        "hoe" => Some(CompositeAnimationSelection {
            key: "tool_thrust".into(),
            variant: "hoe".into(),
        }),
        "pickaxe" => Some(CompositeAnimationSelection {
            key: "pickaxe".into(),
            variant: "pickaxe".into(),
        }),
        _ => None,
    };
    Config::ItemConfig(ItemConfig {
        key: key.into(),
        name: name.into(),
        description: description.into(),
        sprite_config_key: format!("{key}_sprite"),
        icon_url: icon_url.into(),
        use_custom_animation_base_name: match key {
            "axe" | "pickaxe" => Some("slash".into()),
            "hoe" => Some("thrust".into()),
            _ => None,
        },
        collision_config: collision.map(|(width, height)| CollisionConfig {
            width,
            height,
            collision_offset: if key == "tree" {
                Vec2::new(0.0, -20.0)
            } else {
                Vec2::ZERO
            },
            flags: if key == "farm-plot" {
                vec!["Placement".into()]
            } else {
                vec!["Placement".into(), "Walking".into()]
            },
            overlap_height: if key == "tree" { 30.0 } else { 0.0 },
        }),
        equippable_config: equip.then(|| EquippableConfig {
            equipment_slot: "Tool".into(),
            equipped_composite_animation,
        }),
        storable_config: storable.map(|max| StorableConfig {
            can_be_dropped: true,
            max_stack_size: Some(max),
        }),
        damageable_config: damage.map(|(max_hp, tool)| DamageableConfig {
            max_hp,
            damageable_by_equipped_tool_item_config_key: Some(tool.into()),
        }),
        craftable_config: (!craft.is_empty()).then(|| CraftableConfig {
            crafting_cost: ItemCollection {
                entries: craft
                    .iter()
                    .map(|(key, amount)| ItemCollectionEntry {
                        item_config_key: (*key).into(),
                        amount: *amount,
                    })
                    .collect(),
            },
            crafting_amount: 1,
        }),
        spawn_item_on_kill_config: match key {
            "tree" => Some(SpawnItemConfig {
                spawn_item_config_key: "wood".into(),
                random_distance_scale: 50.0,
            }),
            "boulder" => Some(SpawnItemConfig {
                spawn_item_config_key: "stone".into(),
                random_distance_scale: 50.0,
            }),
            _ => None,
        },
        grower_config: (key == "farm-plot").then(|| GrowerConfig {
            can_receive_growable_item_config_keys: vec!["tomato-seeds".into()],
        }),
        growable_config: (key == "tomato-seeds").then(|| GrowableConfig {
            time_to_grow: 10.0,
            grows_into_item_config_key: "tomato".into(),
        }),
        spawn_item_on_use_config: (key == "hoe").then(|| SpawnItemConfig {
            spawn_item_config_key: "farm-plot".into(),
            random_distance_scale: 0.0,
        }),
    })
}

pub fn configs() -> Vec<Config> {
    let mut result = vec![Config::GameSimulationConfig(GameSimulationConfig {
        key: "game-simulation-config".into(),
        world_bounds: Vec2::new(4096.0, 4096.0),
        cell_width: 32.0,
        cell_height: 32.0,
    })];
    let definitions = [
        (
            "stone",
            "/assets/items/stone/stone_ground.png",
            0.25,
            Vec2::ZERO,
            0.0,
            item(
                "stone",
                "Stone",
                "Useful resource for crafting",
                "/assets/items/stone/stone_icon.png",
                Some(50),
                false,
                &[],
                None,
                None,
            ),
        ),
        (
            "wood",
            "/assets/items/wood/wood.png",
            0.30,
            Vec2::ZERO,
            0.0,
            item(
                "wood",
                "Wood",
                "Useful resource for crafting",
                "/assets/items/wood/wood.png",
                Some(50),
                false,
                &[],
                None,
                None,
            ),
        ),
        (
            "axe",
            "/assets/items/axe/axe.png",
            0.25,
            Vec2::ZERO,
            0.0,
            item(
                "axe",
                "Axe",
                "An axe for cutting down trees",
                "/assets/items/axe/axe.png",
                Some(1),
                true,
                &[("wood", 25)],
                None,
                None,
            ),
        ),
        (
            "hoe",
            "/assets/items/hoe/hoe.png",
            0.25,
            Vec2::ZERO,
            0.0,
            item(
                "hoe",
                "Hoe",
                "A hoe for preparing farm plots",
                "/assets/items/hoe/hoe.png",
                Some(1),
                true,
                &[("wood", 25)],
                None,
                None,
            ),
        ),
        (
            "pickaxe",
            "/assets/items/pickaxe/pickaxe.png",
            0.15,
            Vec2::ZERO,
            0.0,
            item(
                "pickaxe",
                "Pickaxe",
                "A pickaxe for breaking boulders",
                "/assets/items/pickaxe/pickaxe.png",
                Some(1),
                true,
                &[("wood", 75)],
                None,
                None,
            ),
        ),
        (
            "farm-plot",
            "/assets/items/farm-plot/farm-plot.png",
            0.85,
            Vec2::ZERO,
            -200.0,
            item(
                "farm-plot",
                "Farm Plot",
                "A small farm plot",
                "/assets/items/farm-plot/farm-plot.png",
                None,
                false,
                &[],
                None,
                Some((3, 3)),
            ),
        ),
        (
            "tomato-seeds",
            "/assets/items/tomato-seeds/tomato-seeds.png",
            0.25,
            Vec2::ZERO,
            0.0,
            item(
                "tomato-seeds",
                "Tomato Seeds",
                "Tomato seeds",
                "/assets/items/tomato-seeds/tomato-seeds.png",
                Some(10),
                true,
                &[],
                None,
                None,
            ),
        ),
        (
            "tomato",
            "/assets/items/tomato/tomato.png",
            0.20,
            Vec2::ZERO,
            0.0,
            item(
                "tomato",
                "Tomato",
                "Tomato",
                "/assets/items/tomato/tomato.png",
                Some(10),
                false,
                &[],
                None,
                None,
            ),
        ),
        (
            "tree",
            "/assets/items/tree/tree.png",
            0.70,
            Vec2::new(0.0, -38.0),
            0.0,
            item(
                "tree",
                "Tree",
                "A tree",
                "/assets/items/tree/tree.png",
                None,
                false,
                &[],
                Some((100, "axe")),
                Some((3, 4)),
            ),
        ),
        (
            "boulder",
            "/assets/items/boulder/boulder.png",
            0.35,
            Vec2::ZERO,
            0.0,
            item(
                "boulder",
                "Boulder",
                "A boulder",
                "/assets/items/boulder/boulder.png",
                None,
                false,
                &[],
                Some((100, "pickaxe")),
                Some((2, 2)),
            ),
        ),
        (
            "house",
            "/assets/items/house/house.png",
            0.80,
            Vec2::ZERO,
            0.0,
            item(
                "house",
                "House",
                "A house",
                "/assets/items/house/house.png",
                None,
                false,
                &[("wood", 150), ("stone", 50)],
                None,
                Some((4, 4)),
            ),
        ),
    ];
    for (key, texture, scale, offset, depth, item) in definitions {
        result.push(sprite(key, texture, scale, offset, depth));
        result.push(item);
    }
    result
}

pub fn item_config<'a>(configs: &'a [Config], key: &str) -> Option<&'a ItemConfig> {
    configs.iter().find_map(|config| match config {
        Config::ItemConfig(item) if item.key == key => Some(item),
        _ => None,
    })
}

pub fn scenarios() -> Vec<ScenarioInfo> {
    vec![
        ScenarioInfo {
            identifier: "default-no-agent".into(),
            game_identifier: "game".into(),
            name: Some("No Agents".into()),
            description: Some("A multiplayer gathering, crafting, and farming sandbox.".into()),
        },
        ScenarioInfo {
            identifier: "default".into(),
            game_identifier: "game".into(),
            name: Some("Single Agent".into()),
            description: Some("The sandbox with an HTTP-controlled agent named Joe.".into()),
        },
        ScenarioInfo {
            identifier: "json".into(),
            game_identifier: "game".into(),
            name: Some("Single Agent (JSON Actions)".into()),
            description: Some("Compatibility scenario for JSON action agent servers.".into()),
        },
        ScenarioInfo {
            identifier: "spectate-agents".into(),
            game_identifier: "game".into(),
            name: Some("Spectate Two Agents".into()),
            description: Some("Observe Joe and Linda.".into()),
        },
    ]
}
