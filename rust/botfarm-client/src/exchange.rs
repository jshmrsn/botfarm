mod market;

use super::{AppModel, NetworkClient, component_inventory};
use bevy_egui::egui::{
    self, Align2, Color32, CornerRadius, FontId, Frame, RichText, Stroke, Ui, pos2, vec2,
};
use botfarm_protocol::{EntityData, farm::*, market::MARKET_ID};
use std::collections::HashMap;

pub const PINE: Color32 = Color32::from_rgb(34, 73, 56);
const PAPER: Color32 = Color32::from_rgb(248, 246, 232);
const CREAM: Color32 = Color32::from_rgb(250, 239, 200);
const MOSS: Color32 = Color32::from_rgb(92, 113, 62);
const CLAY: Color32 = Color32::from_rgb(172, 76, 46);

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Farmstead,
    Freight,
    Market,
}

pub struct ExchangeUi {
    pub open: bool,
    tab: Tab,
    specialty: Specialty,
    name: String,
    destination: String,
    product: Produce,
    units: u32,
    copied: bool,
}

impl Default for ExchangeUi {
    fn default() -> Self {
        Self {
            open: false,
            tab: Tab::Farmstead,
            specialty: Specialty::MarketGarden,
            name: String::new(),
            destination: String::new(),
            product: Produce::Tomatoes,
            units: 1,
            copied: false,
        }
    }
}

impl ExchangeUi {
    pub fn open_freight_yard(&mut self) {
        self.open = true;
        self.tab = Tab::Freight;
    }

    pub fn open_market(&mut self) {
        self.open = true;
        self.tab = Tab::Market;
    }

    pub fn visit(&mut self, destination: Option<&str>) {
        self.open = true;
        self.tab = if destination.is_some() {
            Tab::Freight
        } else {
            Tab::Farmstead
        };
        if let Some(id) = destination {
            self.destination = id.into();
        }
    }
}

fn order(network: &NetworkClient, action: FarmAction) {
    network.send(
        "FarmRequest",
        serde_json::to_value(action).expect("farm action serializes"),
    );
}

fn action(ui: &mut Ui, enabled: bool, label: impl Into<String>) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label.into()).color(Color32::WHITE).strong())
            .fill(PINE)
            .min_size(vec2(72.0, 27.0)),
    )
    .clicked()
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(5.0);
    ui.label(RichText::new(title).size(12.0).strong().color(MOSS));
}

fn produce_icon(p: &egui::Painter, center: egui::Pos2, product: Produce) {
    let at = |x, y| center + vec2(x, y);
    let leaf = |x, y, dx, dy| {
        p.add(egui::Shape::convex_polygon(
            vec![
                at(x, y),
                at(x + dx * 0.30 - dy * 0.22, y + dy * 0.30 + dx * 0.22),
                at(x + dx, y + dy),
                at(x + dx * 0.65 + dy * 0.20, y + dy * 0.65 - dx * 0.20),
            ],
            MOSS,
            Stroke::NONE,
        ));
    };
    match product {
        Produce::Tomatoes => {
            p.circle_filled(at(-3., 1.), 7., CLAY);
            p.circle_filled(at(3., 1.), 7., CLAY);
            leaf(0., -5., -6., -3.);
            leaf(0., -5., 5., -5.);
        }
        Produce::Basil => {
            p.line_segment([at(-2., 9.), at(4., -8.)], Stroke::new(1.7_f32, PINE));
            leaf(0., 4., -9., -8.);
            leaf(1., 1., 10., -6.);
            leaf(3., -4., -5., -7.);
        }
        Produce::Preserves => {
            p.rect_filled(egui::Rect::from_min_max(at(-7., -7.), at(7., 10.)), 3, CLAY);
            p.rect_filled(egui::Rect::from_min_max(at(-6., -1.), at(6., 5.)), 1, CREAM);
            p.rect_filled(
                egui::Rect::from_min_max(at(-8., -10.), at(8., -6.)),
                1,
                PINE,
            );
        }
    }
}

// A cut-paper field and glasshouse on the exchange's signboard.
fn sign(ui: &mut Ui, title: &str, subtitle: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 88.0), egui::Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 8, PINE);
    let right = r.right();
    let bottom = r.bottom();
    if r.width() > 385.0 {
        let art = p.with_clip_rect(egui::Rect::from_min_max(
            pos2(right - 154.0, r.top()),
            r.max,
        ));
        art.circle_filled(
            pos2(right - 31.0, r.top() + 21.0),
            11.0,
            Color32::from_rgb(236, 191, 101),
        );
        let pt = |x, y| pos2(right + x, bottom + y);
        for (dy, color) in [
            (-18., Color32::from_rgb(74, 114, 80)),
            (0., Color32::from_rgb(123, 143, 82)),
        ] {
            art.add(egui::Shape::convex_polygon(
                vec![
                    pt(-154., 0.),
                    pt(-110., -22. + dy),
                    pt(-65., -29. + dy),
                    pt(2., -19. + dy),
                    pt(2., 1.),
                ],
                color,
                Stroke::NONE,
            ));
        }
        let wall = Color32::from_rgb(217, 215, 164);
        art.rect_filled(
            egui::Rect::from_min_max(pt(-90., -45.), pt(-54., -24.)),
            0,
            wall,
        );
        art.add(egui::Shape::convex_polygon(
            vec![pt(-96., -45.), pt(-74., -61.), pt(-49., -45.)],
            Color32::from_rgb(197, 119, 76),
            Stroke::NONE,
        ));
        art.rect_filled(
            egui::Rect::from_min_max(pt(-75., -39.), pt(-67., -24.)),
            1,
            PINE,
        );
        for i in 0..7 {
            let x = -139. + i as f32 * 25.;
            art.line_segment(
                [pt(x, 0.), pt(-73. + i as f32 * 11., -18.)],
                Stroke::new(1.6_f32, CREAM.gamma_multiply(0.7)),
            );
        }
    }
    let text_area = if r.width() > 385.0 {
        egui::Rect::from_min_max(r.min, pos2(right - 155.0, bottom))
    } else {
        r
    };
    let text = p.with_clip_rect(text_area);
    text.text(
        r.left_top() + vec2(17., 15.),
        Align2::LEFT_TOP,
        subtitle,
        FontId::proportional(13.),
        CREAM,
    );
    text.text(
        r.left_top() + vec2(16., 35.),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(28.),
        Color32::WHITE,
    );
}

pub fn show(
    ctx: &egui::Context,
    model: &mut AppModel,
    textures: &HashMap<String, egui::TextureId>,
) {
    let mut farms: Vec<_> = model
        .entities
        .values()
        .filter_map(|e| Some((e.entity_id.as_str(), e.farm()?)))
        .collect();
    farms.sort_by(|a, b| a.1.name.cmp(&b.1.name));
    let own = farms
        .iter()
        .copied()
        .find(|(_, f)| f.owner == model.identity.user_id);
    let mut loads: Vec<_> = model
        .entities
        .values()
        .filter_map(EntityData::freight)
        .collect();
    loads.sort_by(|a, b| a.source.cmp(&b.source));
    let now = model.simulation_time();
    let playing = model.active_controlled_entity().is_some();
    let carried = model
        .active_controlled_entity()
        .and_then(component_inventory)
        .map(|inv| {
            inv.item_stacks
                .iter()
                .filter(|s| s.item_config_key == "tomato")
                .map(|s| s.amount)
                .sum()
        })
        .unwrap_or(0u32);
    let code = &model.snapshot.as_ref().unwrap().simulation_id;
    let book = model.entities.get(MARKET_ID).and_then(EntityData::market);
    let mut locate_market = false;
    let board = &mut model.exchange;
    let mut locate_wagon = None;
    let screen = ctx.content_rect();
    let width = (screen.width() - 48.).clamp(160., 490.);
    egui::Window::new("Farm exchange")
        .title_bar(false)
        .resizable(false)
        .collapsible(false)
        .default_size(vec2(width, (screen.height() - 70.).clamp(140., 650.)))
        .anchor(Align2::CENTER_CENTER, vec2(0., 0.))
        .frame(
            Frame::window(&ctx.style())
                .fill(PAPER)
                .inner_margin(14)
                .corner_radius(12),
        )
        .show(ctx, |ui| {
            ui.set_width(width);
            ui.visuals_mut().selection.bg_fill = Color32::from_rgb(201, 216, 173);
            ui.horizontal(|ui| {
                ui.strong("Farm exchange");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        board.open = false;
                    }
                    let label = format!(
                        "{} · {code}",
                        if board.copied { "Copied" } else { "Invite" }
                    );
                    if ui
                        .small_button(label)
                        .on_hover_text(
                            "Copy the simulation code. A friend can enter it under Join by code.",
                        )
                        .clicked()
                    {
                        ctx.copy_text(code.clone());
                        board.copied = true;
                    }
                });
            });
            ui.add_space(3.);
            egui::ScrollArea::vertical()
                .max_height((screen.height() - 105.).max(95.))
                .show(ui, |ui| {
                    ui.set_min_width((width - 10.).max(150.));
                    let title = own.map_or("Found your farm", |(_, f)| f.name.as_str());
                    let sub = own.map_or("COOPERATIVE  /  NEW FARM", |(_, f)| match f.specialty {
                        Specialty::MarketGarden => "COOPERATIVE  /  MARKET GARDEN",
                        Specialty::HerbKitchen => "COOPERATIVE  /  HERB KITCHEN",
                    });
                    if let Some(book) = book.filter(|_| board.tab == Tab::Market) {
                        market::sign(ui, book, textures);
                    } else {
                        sign(ui, title, sub);
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.selectable_value(&mut board.tab, Tab::Farmstead, "Farmstead");
                        if own.is_some() {
                            ui.selectable_value(&mut board.tab, Tab::Freight, "Freight yard");
                        }
                        if book.is_some() {
                            ui.selectable_value(&mut board.tab, Tab::Market, "Market day");
                        }
                        if let Some((_, farm)) = own {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.colored_label(PINE, format!("{} coins", farm.coins));
                                },
                            );
                        }
                    });
                    ui.separator();
                    if let Some(book) = book.filter(|_| board.tab == Tab::Market) {
                        locate_market = market::panel(
                            ui,
                            book,
                            own,
                            &farms,
                            &loads,
                            now,
                            board,
                            &model.network,
                            playing,
                        );
                    } else if let Some((id, farm)) = own {
                        if board.tab == Tab::Freight {
                            market::requests(ui, own, &farms, &loads, &model.network, playing);
                            locate_wagon = freight_ui(
                                ui,
                                board,
                                id,
                                farm,
                                &farms,
                                &loads,
                                now,
                                &model.network,
                                playing,
                            );
                        } else {
                            farm_ui(ui, farm, carried, now, &model.network, playing);
                        }
                    } else if playing {
                        section(ui, "FARM NAME");
                        ui.add(
                            egui::TextEdit::singleline(&mut board.name)
                                .hint_text("Name this farm")
                                .char_limit(28)
                                .desired_width(f32::INFINITY),
                        );
                        section(ui, "CHOOSE A SPECIALTY");
                        if !farms.is_empty() {
                            let gardens = farms
                                .iter()
                                .filter(|(_, f)| f.specialty == Specialty::MarketGarden)
                                .count();
                            ui.small(format!(
                                "Already here · {gardens} market gardens / {} herb kitchens",
                                farms.len() - gardens
                            ));
                        }
                        for (role, desc) in [
                            (
                                Specialty::MarketGarden,
                                "Grow tomatoes in bulk and send crates to a kitchen.",
                            ),
                            (
                                Specialty::HerbKitchen,
                                "Grow basil and cook your neighbors’ tomatoes into preserves.",
                            ),
                        ] {
                            if ui
                                .selectable_label(
                                    board.specialty == role,
                                    RichText::new(role.label()).strong(),
                                )
                                .clicked()
                            {
                                board.specialty = role;
                            }
                            ui.label(desc);
                        }
                        ui.add_space(8.);
                        if action(ui, !board.name.trim().is_empty(), "Found farm here") {
                            order(
                                &model.network,
                                FarmAction::Found {
                                    name: board.name.trim().into(),
                                    specialty: board.specialty,
                                },
                            );
                        }
                    } else {
                        ui.label("Switch to your character to found or manage a farm.");
                    }
                });
        });
    if locate_market && let Some(stall) = model.entities.get(MARKET_ID) {
        model.pending_camera_center = stall.position(now);
        model.selected_entity = Some(MARKET_ID.into());
        board.open = false;
    }
    if let Some(source) = locate_wagon
        && let Some(wagon) = model
            .entities
            .values()
            .find(|e| e.freight().is_some_and(|load| load.source == source))
    {
        model.pending_camera_center = wagon.position(now);
        model.selected_entity = Some(wagon.entity_id.clone());
        board.open = false;
    }
}

fn farm_ui(
    ui: &mut Ui,
    f: &Farmstead,
    carried: u32,
    now: f64,
    network: &NetworkClient,
    playing: bool,
) {
    section(ui, "STOREHOUSE");
    ui.columns(3, |cols| {
        for (ui, p) in cols.iter_mut().zip(Produce::ALL) {
            let color = match p {
                Produce::Tomatoes => CLAY,
                Produce::Basil => MOSS,
                Produce::Preserves => PINE,
            };
            Frame::new()
                .fill(Color32::from_rgb(234, 232, 212))
                .corner_radius(5)
                .inner_margin(8)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    let count = ui.label(
                        RichText::new(f.count(p).to_string())
                            .size(24.)
                            .strong()
                            .color(color),
                    );
                    if ui.available_width() > 65. {
                        produce_icon(
                            ui.painter(),
                            pos2(ui.max_rect().right() - 12., count.rect.center().y),
                            p,
                        );
                    }
                    ui.label(p.label());
                    let n = f.count(p);
                    if ui
                        .add_enabled(
                            playing && n > 0,
                            egui::Button::new(format!(
                                "Sell all · {}c",
                                n.saturating_mul(p.price())
                            )),
                        )
                        .on_hover_text("Sell all stock of this product")
                        .clicked()
                    {
                        order(
                            network,
                            FarmAction::Sell {
                                product: p,
                                units: n,
                            },
                        );
                    }
                });
        }
    });
    if carried > 0 && action(ui, playing, format!("Store {carried} carried tomatoes")) {
        order(network, FarmAction::DepositTomatoes);
    }
    section(ui, "PRODUCTION");
    if let Some(batch) = &f.batch {
        let t = ((now - batch.started) / (batch.ready - batch.started)).clamp(0., 1.);
        ui.label(format!(
            "{} × {} in production",
            batch.units,
            batch.product.label()
        ));
        ui.add(egui::ProgressBar::new(t as f32).fill(MOSS).text(format!(
            "{:.0}s remaining",
            (batch.ready - now).max(0.).ceil()
        )));
    } else {
        ui.horizontal_wrapped(|ui| {
            let crop = f.specialty.crop();
            if action(
                ui,
                playing,
                format!("Grow {} {}", f.yield_for(crop), crop.label().to_lowercase()),
            ) {
                order(network, FarmAction::Grow);
            }
            ui.colored_label(MOSS, "18s per harvest");
        });
        if f.specialty == Specialty::HerbKitchen {
            ui.horizontal_wrapped(|ui| {
                if action(
                    ui,
                    playing && RECIPE.iter().all(|&(p, n)| f.count(p) >= n),
                    format!("Cook {} preserves", f.yield_for(Produce::Preserves)),
                ) {
                    order(network, FarmAction::Cook);
                }
                ui.colored_label(MOSS, "3 tomatoes + 1 basil · 12s");
            });
        }
    }
    market::training(ui, f, network, playing);
    section(ui, "FARM INVESTMENTS");
    for (name, benefit, bought, upgrade) in [
        (
            "Workshop",
            "Double the yield of new batches",
            f.workshop_upgraded,
            FarmAction::UpgradeWorkshop,
        ),
        (
            "Freight wagon",
            "8 crates per trip and faster travel",
            f.wagon_upgraded,
            FarmAction::UpgradeWagon,
        ),
    ] {
        ui.horizontal(|ui| {
            let description_width = (ui.available_width() - 92.).max(60.);
            ui.allocate_ui_with_layout(
                vec2(description_width, 0.),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.spacing_mut().item_spacing.y = 1.;
                    ui.strong(name);
                    ui.label(RichText::new(benefit).color(MOSS).size(13.));
                },
            );
            if ui
                .add_enabled(
                    playing && !bought && f.coins >= UPGRADE_COST,
                    egui::Button::new(if bought {
                        "Installed".into()
                    } else {
                        format!("{UPGRADE_COST} coins")
                    })
                    .min_size(vec2(80., 28.)),
                )
                .clicked()
            {
                order(network, upgrade);
            }
        });
    }
}

#[allow(clippy::too_many_arguments)]
fn freight_ui(
    ui: &mut Ui,
    board: &mut ExchangeUi,
    id: &str,
    farm: &Farmstead,
    farms: &[(&str, &Farmstead)],
    loads: &[&Freight],
    now: f64,
    network: &NetworkClient,
    playing: bool,
) -> Option<String> {
    let others: Vec<_> = farms
        .iter()
        .copied()
        .filter(|(other, _)| *other != id)
        .collect();
    let outgoing = loads.iter().copied().find(|l| l.source == id);
    if let Some(load) = outgoing.filter(|l| l.destination == MARKET_ID) {
        section(ui, "MARKET DELIVERY");
        route(ui, &farm.name, "Village market", Some(load), now);
        ui.label(format!(
            "{} {}   ·   Arrival in {:.0}s",
            load.units,
            load.product.label().to_lowercase(),
            (load.arrival - now).ceil().max(0.)
        ));
        if ui.button("View market day").clicked() {
            board.open_market();
        }
        if ui.button("Locate wagon on map").clicked() {
            return Some(id.into());
        }
        return incoming(ui, id, farm, farms, loads, now);
    }
    if others.is_empty() {
        section(ui, "WAITING FOR A NEIGHBOR");
        ui.label("Copy the invite code above. Once another player founds a farm here, you can send them produce.");
        return None;
    }
    if !others.iter().any(|(other, _)| *other == board.destination) {
        board.destination = others[0].0.into();
    }
    section(ui, "WAGON ROUTE");
    if let Some(load) = outgoing {
        board.destination.clone_from(&load.destination);
    }
    ui.add_enabled_ui(outgoing.is_none(), |ui| {
        let dest = others
            .iter()
            .find(|(k, _)| *k == board.destination)
            .unwrap()
            .1;
        egui::ComboBox::from_id_salt("recipient")
            .selected_text(format!("{}   ·   {}", dest.name, dest.specialty.label()))
            .width(ui.available_width() - 10.)
            .show_ui(ui, |ui| {
                for &(k, f) in &others {
                    ui.selectable_value(
                        &mut board.destination,
                        k.into(),
                        format!("{}   ·   {}", f.name, f.specialty.label()),
                    );
                }
            });
    });
    let name = |id: &str| {
        farms
            .iter()
            .find(|(k, _)| *k == id)
            .map_or("Farm", |(_, f)| f.name.as_str())
    };
    route(ui, &farm.name, name(&board.destination), outgoing, now);
    let mut locate_wagon = None;
    if let Some((_, receiver)) = others.iter().find(|(k, _)| *k == board.destination) {
        ui.colored_label(
            PINE,
            format!(
                "At destination   ·   {} tomatoes   ·   {} basil   ·   {} preserves",
                receiver.count(Produce::Tomatoes),
                receiver.count(Produce::Basil),
                receiver.count(Produce::Preserves)
            ),
        );
    }
    if let Some(load) = outgoing {
        ui.label(format!(
            "{} {} on board   ·   Arrival in {:.0}s",
            load.units,
            load.product.label().to_lowercase(),
            (load.arrival - now).ceil().max(0.)
        ));
        if ui.button("Locate wagon on map").clicked() {
            locate_wagon = Some(load.source.clone());
        }
    } else {
        section(ui, "LOAD WAGON");
        ui.horizontal_wrapped(|ui| {
            for p in Produce::ALL {
                ui.selectable_value(
                    &mut board.product,
                    p,
                    format!("{} · {}", p.label(), farm.count(p)),
                );
            }
        });
        let limit = farm.count(board.product).min(farm.capacity());
        board.units = board.units.clamp(1, limit.max(1));
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled(
                limit > 0,
                egui::DragValue::new(&mut board.units).range(1..=limit.max(1)),
            );
            ui.label(format!("units / {} capacity", farm.capacity()));
            if action(ui, playing && limit > 0, "Dispatch wagon") {
                order(
                    network,
                    FarmAction::Dispatch {
                        destination: board.destination.clone(),
                        product: board.product,
                        units: board.units,
                    },
                );
            }
        });
    }
    incoming(ui, id, farm, farms, loads, now).or(locate_wagon)
}

fn incoming(
    ui: &mut Ui,
    id: &str,
    farm: &Farmstead,
    farms: &[(&str, &Farmstead)],
    loads: &[&Freight],
    now: f64,
) -> Option<String> {
    let mut locate_wagon = None;
    for load in loads.iter().filter(|l| l.destination == id) {
        section(ui, "INCOMING");
        ui.label(format!(
            "{} → {}   ·   {} {}   ·   {:.0}s",
            farms
                .iter()
                .find(|(k, _)| *k == load.source)
                .map_or("Farm", |(_, f)| f.name.as_str()),
            farm.name,
            load.units,
            load.product.label(),
            (load.arrival - now).max(0.).ceil()
        ));
        if ui
            .push_id(&load.source, |ui| ui.button("Locate incoming wagon"))
            .inner
            .clicked()
        {
            locate_wagon = Some(load.source.clone());
        }
    }
    locate_wagon
}

fn route(ui: &mut Ui, source: &str, dest: &str, load: Option<&Freight>, now: f64) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 80.), egui::Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, CornerRadius::same(7), Color32::from_rgb(230, 235, 213));
    let a = pos2(r.left() + 34., r.top() + 30.);
    let b = pos2(r.right() - 34., a.y);
    p.line_segment([a, b], Stroke::new(4_f32, Color32::from_rgb(178, 157, 111)));
    for i in 1..16 {
        p.circle_filled(a.lerp(b, i as f32 / 16.), 1.4, CREAM);
    }
    for pt in [a, b] {
        p.rect_filled(egui::Rect::from_center_size(pt, vec2(19., 15.)), 1, PINE);
        p.add(egui::Shape::convex_polygon(
            vec![
                pt + vec2(-13., -6.),
                pt + vec2(0., -16.),
                pt + vec2(13., -6.),
            ],
            CLAY,
            Stroke::NONE,
        ));
        p.rect_filled(
            egui::Rect::from_center_size(pt + vec2(0., 3.), vec2(5., 8.)),
            0,
            CREAM,
        );
    }
    if let Some(l) = load {
        let t = ((now - l.departed) / (l.arrival - l.departed)).clamp(0., 1.) as f32;
        let pt = a.lerp(b, t);
        p.rect_filled(
            egui::Rect::from_center_size(pt - vec2(0., 8.), vec2(22., 13.)),
            2,
            CLAY,
        );
        for dx in [-7., 7.] {
            p.circle_filled(pt + vec2(dx, 0.), 4., PINE);
        }
    }
    for (label, align, x) in [
        (source, Align2::LEFT_CENTER, r.left() + 12.),
        (dest, Align2::RIGHT_CENTER, r.right() - 12.),
    ] {
        let clip = if align == Align2::LEFT_CENTER {
            egui::Rect::from_min_max(r.min, pos2(r.center().x - 3., r.bottom()))
        } else {
            egui::Rect::from_min_max(pos2(r.center().x + 3., r.top()), r.max)
        };
        p.with_clip_rect(clip).text(
            pos2(x, r.bottom() - 20.),
            align,
            label,
            FontId::proportional(15.),
            PINE,
        );
    }
}

pub fn market_icon(complete: bool) -> &'static str {
    if complete {
        "farm3d/icons/market-fair.png"
    } else {
        "farm3d/icons/market-stocked.png"
    }
}
