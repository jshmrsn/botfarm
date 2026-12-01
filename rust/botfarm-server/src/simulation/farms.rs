use super::*;
use botfarm_protocol::farm::*;

impl Simulation {
    fn publish_farm_entity(&mut self, id: &str) {
        self.broadcast(ServerMessage::EntityCreatedWebSocketMessage {
            entity_data: self.entities[id].clone(),
            simulation_time: self.simulation_time,
        });
    }

    fn farm_mut(&mut self, id: &str) -> &mut Farmstead {
        self.entities
            .get_mut(id)
            .unwrap()
            .components
            .iter_mut()
            .find_map(|c| match c {
                Component::Farmstead(farm) => Some(farm),
                _ => None,
            })
            .expect("validated farm entity")
    }

    pub(super) fn farm_action(&mut self, user: &str, action: FarmAction) -> Result<(), String> {
        let player = self
            .player_id(user)
            .ok_or("Spawn a character to run a farm.")?;
        let owned = self
            .entities
            .values()
            .find(|e| e.farm().is_some_and(|f| f.owner == user))
            .map(|e| e.entity_id.clone());
        if let FarmAction::Found { name, specialty } = action {
            let name = name.trim();
            if owned.is_some() {
                return Err("You already have a farm here.".into());
            }
            if !(1..=28).contains(&name.chars().count()) || name.chars().any(char::is_control) {
                return Err("Choose a farm name of 1–28 characters.".into());
            }
            if self
                .entities
                .values()
                .any(|e| e.farm().is_some_and(|f| f.name.eq_ignore_ascii_case(name)))
            {
                return Err("That farm name is taken.".into());
            }
            let here = self.entities[&player]
                .position(self.simulation_time)
                .unwrap();
            let id = self.spawn_item("house", 1, Vec2::new(here.x + 120.0, here.y - 100.0), false);
            self.entities
                .get_mut(&id)
                .unwrap()
                .components
                .push(Component::Farmstead(Farmstead {
                    name: name.into(),
                    specialty,
                    owner: user.into(),
                    stock: BTreeMap::new(),
                    coins: 0,
                    batch: None,
                    wagon_upgraded: false,
                    workshop_upgraded: false,
                }));
            self.publish_farm_entity(&id);
            self.add_activity(
                Some(player),
                Some(format!(
                    "{name} opened a {}.",
                    specialty.label().to_lowercase()
                )),
                None,
                None,
            );
            return Ok(());
        }
        let id = owned.ok_or("Found a farm first.")?;
        let farm = self.entities[&id].farm().unwrap();
        match action {
            FarmAction::Grow | FarmAction::Cook => {
                if farm.batch.is_some() {
                    return Err("Your current batch is still in production.".into());
                }
                let product = if matches!(action, FarmAction::Cook) {
                    if farm.specialty != Specialty::HerbKitchen {
                        return Err("Preserves require an herb kitchen.".into());
                    }
                    if RECIPE.iter().any(|&(p, n)| farm.count(p) < n) {
                        return Err("Preserves need 3 tomatoes and 1 basil.".into());
                    }
                    Produce::Preserves
                } else {
                    farm.specialty.crop()
                };
                let started = self.simulation_time;
                let farm = self.farm_mut(&id);
                if product == Produce::Preserves {
                    for (p, n) in RECIPE {
                        *farm.stock.get_mut(&p).unwrap() -= n;
                    }
                }
                farm.batch = Some(Batch {
                    product,
                    units: farm.yield_for(product),
                    started,
                    ready: started
                        + if product == Produce::Preserves {
                            12.0
                        } else {
                            18.0
                        },
                });
            }
            FarmAction::DepositTomatoes => {
                let units = inventory(&self.entities[&player])
                    .unwrap()
                    .item_stacks
                    .iter()
                    .filter(|s| s.item_config_key == "tomato")
                    .map(|s| s.amount)
                    .sum();
                if units == 0 {
                    return Err("Pick up tomatoes in the field first.".into());
                }
                self.take_item(user, "tomato", units)?;
                *self
                    .farm_mut(&id)
                    .stock
                    .entry(Produce::Tomatoes)
                    .or_default() += units;
            }
            FarmAction::Sell { product, units } => {
                if units == 0 || units > farm.count(product) {
                    return Err("Insufficient stock to sell.".into());
                }
                let farm = self.farm_mut(&id);
                *farm.stock.get_mut(&product).unwrap() -= units;
                farm.coins = farm
                    .coins
                    .saturating_add(units.saturating_mul(product.price()));
            }
            FarmAction::UpgradeWorkshop | FarmAction::UpgradeWagon => {
                let farm = self.farm_mut(&id);
                let upgraded = if matches!(action, FarmAction::UpgradeWagon) {
                    &mut farm.wagon_upgraded
                } else {
                    &mut farm.workshop_upgraded
                };
                if *upgraded || farm.coins < UPGRADE_COST {
                    return Err("Upgrade unavailable.".into());
                }
                farm.coins -= UPGRADE_COST;
                *upgraded = true;
            }
            FarmAction::Dispatch {
                destination,
                product,
                units,
            } => {
                if destination == id
                    || self
                        .entities
                        .get(&destination)
                        .and_then(EntityData::farm)
                        .is_none()
                {
                    return Err("Choose a neighboring farm.".into());
                }
                if units == 0 || units > farm.capacity() || units > farm.count(product) {
                    return Err("Check stock and wagon capacity.".into());
                }
                if self
                    .entities
                    .values()
                    .any(|e| e.freight().is_some_and(|load| load.source == id))
                {
                    return Err("Your wagon is making a delivery.".into());
                }
                self.dispatch_wagon(&id, &destination, product, units);
            }
            FarmAction::Found { .. } => unreachable!(),
        }
        self.publish_farm_entity(&id);
        Ok(())
    }

    fn dispatch_wagon(&mut self, source: &str, destination: &str, product: Produce, units: u32) {
        let departed = self.simulation_time;
        let gate = |id: &str| {
            let pos = self.entities[id].position(departed).unwrap();
            self.nearest_open_walking_point(Vec2::new(pos.x, pos.y + 98.0))
        };
        let start = gate(source);
        let end = gate(destination);
        let path = self.find_walking_path(start, end);
        let speed = if self.entities[source].farm().unwrap().wagon_upgraded {
            44.0
        } else {
            28.0
        };
        let mut frames = vec![KeyFrame {
            time: departed,
            value: start,
        }];
        let mut arrival = departed + 2.0;
        frames.push(KeyFrame {
            time: arrival,
            value: start,
        });
        let mut prev = start;
        for point in path {
            arrival += f64::from(prev.distance(point)) / speed;
            frames.push(KeyFrame {
                time: arrival,
                value: point,
            });
            prev = point;
        }
        *self.farm_mut(source).stock.get_mut(&product).unwrap() -= units;
        let id = self.next_id("wagon");
        self.entities.insert(
            id.clone(),
            EntityData {
                entity_id: id.clone(),
                components: vec![
                    Component::PositionComponentData(PositionComponentData {
                        position_animation: Vec2Animation { key_frames: frames },
                        movement_id: id.clone(),
                    }),
                    Component::Freight(Freight {
                        source: source.into(),
                        destination: destination.into(),
                        product,
                        units,
                        departed,
                        arrival,
                    }),
                ],
            },
        );
        self.publish_farm_entity(&id);
    }

    pub(super) fn finish_batch(&mut self, id: &str) {
        let farm = self.farm_mut(id);
        let batch = farm.batch.take().unwrap();
        *farm.stock.entry(batch.product).or_default() += batch.units;
        self.publish_farm_entity(id);
    }

    pub(super) fn deliver_freight(&mut self, id: &str) {
        let load = self.entities[id].freight().unwrap().clone();
        let from = self.entities[&load.source].farm().unwrap().name.clone();
        let farm = self.farm_mut(&load.destination);
        *farm.stock.entry(load.product).or_default() += load.units;
        let message = format!(
            "{from} delivered {} {} to {}.",
            load.units,
            load.product.label().to_lowercase(),
            farm.name
        );
        self.publish_farm_entity(&load.destination);
        self.destroy_entity(id);
        self.add_activity(None, Some(message), None, None);
    }
}
