use super::*;
use botfarm_protocol::{farm::*, market::*};

impl Simulation {
    pub(super) fn spawn_market(&mut self) {
        // Use the building footprint so walking and freight routing respect the market gate.
        let id = self.spawn_item("house", 1, Vec2::new(2290., 2610.), false);
        let mut entity = self.entities.remove(&id).unwrap();
        entity.entity_id = MARKET_ID.into();
        entity
            .components
            .push(Component::VillageMarket(VillageMarket::new(
                1,
                Commission::VillagePicnic,
            )));
        self.entities.insert(entity.entity_id.clone(), entity);
    }

    fn market_mut(&mut self) -> &mut VillageMarket {
        self.entities
            .get_mut(MARKET_ID)
            .unwrap()
            .components
            .iter_mut()
            .find_map(|c| match c {
                Component::VillageMarket(m) => Some(m),
                _ => None,
            })
            .expect("market entity has an order book")
    }

    fn receive_market_delivery(&mut self, load: &Freight) {
        let payment = load.units * crate_price(load.product);
        let source = self.farm_mut(&load.source);
        source.coins = source.coins.saturating_add(payment);
        let name = source.name.clone();
        let book = self.market_mut();
        *book
            .deliveries
            .entry(load.source.clone())
            .or_default()
            .entry(load.product)
            .or_default() += load.units;
        let commission = book.commission;
        let complete = book.complete();
        let contributors: Vec<_> = if complete {
            book.deliveries.keys().cloned().collect()
        } else {
            vec![load.source.clone()]
        };
        for id in contributors {
            if complete {
                let f = self.farm_mut(&id);
                f.coins = f.coins.saturating_add(commission.bonus());
                f.skills.ribbons = f.skills.ribbons.saturating_add(1);
                f.skills.fairs = f.skills.fairs.saturating_add(1);
            }
            self.publish_farm_entity(&id);
        }
        self.publish_farm_entity(MARKET_ID);
        self.add_activity(
            None,
            Some(format!(
                "{name} delivered {} {} to the market for {payment} coins.",
                load.units,
                load.product.label().to_lowercase()
            )),
            None,
            None,
        );
        if complete {
            self.add_activity(
                None,
                Some(format!(
                    "{} is ready! Each contributing farm earned a ribbon and {} bonus coins.",
                    commission.title(),
                    commission.bonus()
                )),
                None,
                None,
            );
        }
    }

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
                    skills: Default::default(),
                    request: Default::default(),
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
                let f = self.farm_mut(&id);
                *f.stock.entry(Produce::Tomatoes).or_default() += units;
                f.request.remaining = f.request.remaining.saturating_sub(units);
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
            FarmAction::RequestTomatoes { number } => {
                let shortage = 3u32.saturating_sub(farm.count(Produce::Tomatoes));
                let request = TomatoRequest {
                    number: number.checked_add(1).ok_or("Request limit reached")?,
                    remaining: shortage,
                };
                if farm.specialty != Specialty::HerbKitchen
                    || farm.request.number != number
                    || farm.request.remaining != 0
                    || request.open(&id, self.entities.values().filter_map(EntityData::freight))
                        == 0
                {
                    return Err(
                        "Your kitchen already has tomatoes stored, requested or on the way.".into(),
                    );
                }
                let message = format!(
                    "{} requested tomatoes for its next batch of preserves.",
                    farm.name
                );
                self.farm_mut(&id).request = request;
                self.add_activity(Some(player), Some(message), None, None);
            }
            FarmAction::CancelRequest { number } => {
                if farm.request.number != number {
                    return Err("That request has changed.".into());
                }
                self.farm_mut(&id).request.remaining = 0;
            }
            FarmAction::SupplyKitchen {
                destination,
                number,
                units,
            } => {
                let recipient = self
                    .entities
                    .get(&destination)
                    .and_then(EntityData::farm)
                    .ok_or("That kitchen is unavailable.")?;
                if farm.specialty != Specialty::MarketGarden
                    || recipient.specialty != Specialty::HerbKitchen
                    || recipient.request.number != number
                    || units
                        > recipient.request.open(
                            &destination,
                            self.entities.values().filter_map(EntityData::freight),
                        )
                {
                    return Err("That request has already been covered.".into());
                }
                self.load_wagon(&id, &destination, Produce::Tomatoes, units)?;
            }
            FarmAction::LearnSkill { skill, rank } => {
                let skills = &mut self.farm_mut(&id).skills;
                if rank >= MAX_SKILL || skills.rank(skill) != rank || skills.ribbons < rank + 1 {
                    return Err("That training is unavailable.".into());
                }
                skills.ribbons -= rank + 1;
                match skill {
                    Skill::Production => skills.production += 1,
                    Skill::Hauling => skills.hauling += 1,
                }
            }
            FarmAction::OpenMarket { day, commission } => {
                let book = self.market_mut();
                if day != book.day || !book.complete() || commission == book.commission {
                    return Err("Choose a new order after the market closes.".into());
                }
                *book = VillageMarket::new(
                    day.checked_add(1).ok_or("Market season is over")?,
                    commission,
                );
                self.publish_farm_entity(MARKET_ID);
                self.add_activity(
                    Some(player),
                    Some(format!(
                        "The village booked {}.",
                        commission.title().to_lowercase()
                    )),
                    None,
                    None,
                );
                return Ok(());
            }
            FarmAction::MarketDelivery {
                day,
                product,
                units,
            } => {
                let book = self.entities[MARKET_ID].market().unwrap();
                let reserved = book.in_transit(
                    product,
                    self.entities.values().filter_map(EntityData::freight),
                );
                if day != book.day
                    || farm.specialty != supplier(product)
                    || units > book.needed(product).saturating_sub(reserved)
                {
                    return Err("Check the open crates and specialty on the market board.".into());
                }
                self.load_wagon(&id, MARKET_ID, product, units)?;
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
                self.load_wagon(&id, &destination, product, units)?;
            }
            FarmAction::Found { .. } => unreachable!(),
        }
        self.publish_farm_entity(&id);
        Ok(())
    }

    fn load_wagon(
        &mut self,
        source: &str,
        destination: &str,
        product: Produce,
        units: u32,
    ) -> Result<(), String> {
        let farm = self.entities[source].farm().unwrap();
        if units == 0 || units > farm.capacity() || units > farm.count(product) {
            return Err("Check stock and wagon capacity.".into());
        }
        if self
            .entities
            .values()
            .any(|e| e.freight().is_some_and(|load| load.source == source))
        {
            return Err("Your wagon is making a delivery.".into());
        }

        let departed = self.simulation_time;
        let gate = |id: &str| {
            let pos = self.entities[id].position(departed).unwrap();
            self.nearest_open_walking_point(Vec2::new(pos.x, pos.y + 98.0))
        };
        let start = gate(source);
        let end = gate(destination);
        let path = self.find_walking_path(start, end);
        let speed = if farm.wagon_upgraded { 44.0 } else { 28.0 }
            * (1.0 + 0.15 * farm.skills.hauling as f64);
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
        Ok(())
    }

    pub(super) fn finish_batch(&mut self, id: &str) {
        let farm = self.farm_mut(id);
        let batch = farm.batch.take().unwrap();
        *farm.stock.entry(batch.product).or_default() += batch.units;
        self.publish_farm_entity(id);
    }

    pub(super) fn deliver_freight(&mut self, id: &str) {
        let load = self.entities[id].freight().unwrap().clone();
        if load.destination == MARKET_ID {
            self.receive_market_delivery(&load);
            self.destroy_entity(id);
            return;
        }
        let from = self.entities[&load.source].farm().unwrap().name.clone();
        let farm = self.farm_mut(&load.destination);
        *farm.stock.entry(load.product).or_default() += load.units;
        if load.product == Produce::Tomatoes {
            farm.request.remaining = farm.request.remaining.saturating_sub(load.units);
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn market_reserves_crates_and_rewards_each_contributing_farm_once() {
        use FarmAction::*;
        use Produce::*;
        let scenario = catalog::scenarios()
            .into_iter()
            .find(|s| s.identifier == "default-no-agent")
            .unwrap();
        let mut sim = Simulation::new("fair".into(), scenario, "host".into(), false);
        for (name, specialty) in [
            ("Aster", Specialty::MarketGarden),
            ("Thyme", Specialty::HerbKitchen),
            ("Fern", Specialty::MarketGarden),
        ] {
            sim.connect(ConnectionRequest {
                simulation_id: "fair".into(),
                client_id: name.into(),
                user_id: name.into(),
                user_secret: name.into(),
            });
            sim.farm_action(
                name,
                Found {
                    name: name.into(),
                    specialty,
                },
            )
            .unwrap();
            sim.farm_action(name, Grow).unwrap();
        }
        let farm_id = |sim: &Simulation, name: &str| {
            sim.entities
                .values()
                .find(|e| e.farm().is_some_and(|f| f.name == name))
                .unwrap()
                .entity_id
                .clone()
        };
        let a = farm_id(&sim, "Aster");
        let k = farm_id(&sim, "Thyme");
        let f = farm_id(&sim, "Fern");
        let shipment = |product, units| MarketDelivery {
            day: 1,
            product,
            units,
        };
        sim.tick(20.);
        assert!(sim.farm_action("Aster", shipment(Preserves, 1)).is_err());
        sim.farm_action("Thyme", RequestTomatoes { number: 0 })
            .unwrap();
        assert!(
            sim.farm_action("Thyme", RequestTomatoes { number: 0 })
                .is_err()
        );
        let supply = || SupplyKitchen {
            destination: k.clone(),
            number: 1,
            units: 3,
        };
        sim.farm_action("Aster", supply()).unwrap();
        assert!(sim.farm_action("Fern", supply()).is_err());
        assert!(sim.farm_action("Aster", shipment(Tomatoes, 3)).is_err());
        sim.tick(1000.);
        assert_eq!(sim.entities[&k].farm().unwrap().request.remaining, 0);
        sim.farm_action("Thyme", Cook).unwrap();
        sim.farm_action("Aster", shipment(Tomatoes, 3)).unwrap();
        assert_eq!(
            sim.entities[MARKET_ID]
                .market()
                .unwrap()
                .delivered(Tomatoes),
            0
        );
        assert!(sim.farm_action("Fern", shipment(Tomatoes, 1)).is_err());
        assert_eq!(sim.entities[&f].farm().unwrap().count(Tomatoes), 6);
        sim.disconnect("Aster");
        sim.tick(1000.);
        let book = sim.entities[MARKET_ID].market().unwrap();
        assert_eq!(book.delivered(Tomatoes), 3);
        assert!(!book.complete());
        sim.farm_action("Thyme", shipment(Preserves, 3)).unwrap();
        assert!(
            sim.farm_action(
                "Thyme",
                OpenMarket {
                    day: 1,
                    commission: Commission::SeedSwap
                }
            )
            .is_err()
        );
        sim.tick(1000.);
        sim.tick(1000.);
        assert!(sim.entities[MARKET_ID].market().unwrap().complete());
        for (id, money) in [(&a, 12), (&k, 24)] {
            let farm = sim.entities[id].farm().unwrap();
            assert_eq!(
                (farm.coins, farm.skills.ribbons, farm.skills.fairs),
                (money, 1, 1)
            );
        }
        assert_eq!(sim.entities[&f].farm().unwrap().skills.ribbons, 0);
        sim.connect(ConnectionRequest {
            simulation_id: "fair".into(),
            client_id: "Aster".into(),
            user_id: "Aster".into(),
            user_secret: "Aster".into(),
        });
        sim.farm_action(
            "Aster",
            LearnSkill {
                skill: Skill::Hauling,
                rank: 0,
            },
        )
        .unwrap();
        assert!(
            sim.farm_action(
                "Aster",
                LearnSkill {
                    skill: Skill::Hauling,
                    rank: 0
                }
            )
            .is_err()
        );
        assert_eq!(sim.entities[&a].farm().unwrap().capacity(), 6);
        sim.farm_action(
            "Thyme",
            LearnSkill {
                skill: Skill::Production,
                rank: 0,
            },
        )
        .unwrap();
        assert_eq!(sim.entities[&k].farm().unwrap().yield_for(Preserves), 5);
        assert_eq!(sim.entities[&k].farm().unwrap().yield_for(Basil), 4);
        sim.farm_action(
            "Thyme",
            OpenMarket {
                day: 1,
                commission: Commission::SeedSwap,
            },
        )
        .unwrap();
        assert!(sim.farm_action("Fern", shipment(Tomatoes, 1)).is_err());
        assert!(
            sim.farm_action(
                "Thyme",
                OpenMarket {
                    day: 1,
                    commission: Commission::LanternSupper
                }
            )
            .is_err()
        );
        let next = sim.entities[MARKET_ID].market().unwrap();
        assert_eq!(next.day, 2);
        assert!(next.deliveries.is_empty());
    }
}
