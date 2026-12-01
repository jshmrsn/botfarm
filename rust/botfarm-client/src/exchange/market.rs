use super::*;
use botfarm_protocol::market::{
    Commission, MAX_SKILL, Skill, TomatoRequest, VillageMarket, crate_price, supplier,
};

const GOLD: Color32 = Color32::from_rgb(223, 170, 80);
const LEAF: Color32 = Color32::from_rgb(102, 142, 91);
const PALE: Color32 = Color32::from_rgb(232, 232, 211);

pub(super) fn sign(ui: &mut Ui, book: &VillageMarket, textures: &HashMap<String, egui::TextureId>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 88.), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 8, PINE);
    let art_width = if rect.width() > 270. { 96. } else { 0. };
    if art_width > 0.
        && let Some(id) = textures.get(super::market_icon(book.complete()))
    {
        let center = pos2(rect.right() - 54., rect.center().y);
        p.circle_filled(center, 37., Color32::from_rgb(73, 98, 69));
        p.image(
            *id,
            egui::Rect::from_center_size(center, vec2(86., 86.)),
            egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    }
    let ink = p.with_clip_rect(egui::Rect::from_min_max(
        rect.min,
        rect.max - vec2(art_width, 0.),
    ));
    ink.text(
        rect.left_top() + vec2(15., 14.),
        Align2::LEFT_TOP,
        format!("VILLAGE MARKET   /   DAY {:02}", book.day),
        FontId::proportional(12.),
        GOLD,
    );
    ink.text(
        rect.left_top() + vec2(14., 35.),
        Align2::LEFT_TOP,
        book.commission.title(),
        FontId::proportional(27.),
        Color32::WHITE,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn panel(
    ui: &mut Ui,
    book: &VillageMarket,
    own: Option<(&str, &Farmstead)>,
    farms: &[(&str, &Farmstead)],
    loads: &[&Freight],
    now: f64,
    board: &mut ExchangeUi,
    network: &NetworkClient,
    playing: bool,
) -> bool {
    ui.label(book.commission.brief());
    section(
        ui,
        if book.complete() {
            "ORDER FILLED"
        } else {
            "DELIVERY BOARD"
        },
    );
    for &(p, goal) in book.commission.manifest() {
        let arrived = book.delivered(p);
        let transit = book.in_transit(p, loads.iter().copied());
        let open = goal.saturating_sub(arrived + transit);
        ui.push_id(p.label(), |ui| {
            Frame::new()
                .fill(PALE)
                .inner_margin(8)
                .corner_radius(6)
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(25., 24.), egui::Sense::hover());
                        produce_icon(ui.painter(), r.center(), p);
                        ui.strong(p.label());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.colored_label(PINE, format!("{arrived} / {goal} delivered"));
                        });
                    });
                    let (r, _) = ui
                        .allocate_exact_size(vec2(ui.available_width(), 5.), egui::Sense::hover());
                    let painter = ui.painter();
                    painter.rect_filled(r, 2, Color32::from_rgb(204, 207, 181));
                    for (n, c) in [(arrived + transit, GOLD), (arrived, LEAF)] {
                        if n > 0 {
                            painter.rect_filled(
                                egui::Rect::from_min_size(
                                    r.min,
                                    vec2(r.width() * n.min(goal) as f32 / goal as f32, r.height()),
                                ),
                                2,
                                c,
                            );
                        }
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}   ·   {} coins per crate",
                                supplier(p).label(),
                                crate_price(p)
                            ))
                            .size(13.0)
                            .color(PINE),
                        );
                        if transit > 0 {
                            ui.colored_label(CLAY, format!("{transit} coming by wagon"));
                        }
                        if open > 0
                            && let Some((id, farm)) =
                                own.filter(|(_, f)| f.specialty == supplier(p))
                        {
                            let qty = open.min(farm.count(p)).min(farm.capacity());
                            if loads.iter().any(|l| l.source == id) {
                                ui.colored_label(MOSS, "Wagon is out");
                            } else if qty > 0 {
                                if action(ui, playing, format!("Ship {qty}")) {
                                    order(
                                        network,
                                        FarmAction::MarketDelivery {
                                            day: book.day,
                                            product: p,
                                            units: qty,
                                        },
                                    );
                                }
                            } else if ui
                                .small_button(if p == Produce::Preserves {
                                    "Make preserves"
                                } else {
                                    "Grow a batch"
                                })
                                .clicked()
                            {
                                board.tab = Tab::Farmstead;
                            }
                        }
                    });
                });
        });
    }
    if book.complete() {
        section(ui, "CONTRIBUTORS");
        for (id, crates) in &book.deliveries {
            let name = farms
                .iter()
                .find(|(k, _)| *k == id)
                .map_or("Farm", |(_, f)| f.name.as_str());
            ui.horizontal_wrapped(|ui| {
                ui.strong(name);
                ui.label(format!(
                    "{} crates   ·   +{} coins   ·   +1 ribbon",
                    crates.values().sum::<u32>(),
                    book.commission.bonus()
                ));
            });
        }
        if own.is_some() && ui.button("Visit farm training").clicked() {
            board.tab = Tab::Farmstead;
        }
        section(ui, "BOOK THE NEXT MARKET");
        for c in Commission::ALL
            .into_iter()
            .filter(|c| *c != book.commission)
        {
            let manifest = c
                .manifest()
                .iter()
                .map(|(p, n)| format!("{n} {}", p.label().to_lowercase()))
                .collect::<Vec<_>>()
                .join(", ");
            ui.horizontal_wrapped(|ui| {
                if action(ui, playing && own.is_some(), c.title()) {
                    order(
                        network,
                        FarmAction::OpenMarket {
                            day: book.day,
                            commission: c,
                        },
                    );
                }
                ui.label(
                    RichText::new(format!("{manifest}   ·   {}c bonus", c.bonus()))
                        .size(13.0)
                        .color(PINE),
                );
            });
        }
    } else {
        ui.add_space(3.);
        ui.colored_label(PINE, format!(
            "Each contributing farm earns {} bonus coins and a ribbon when the full order arrives.",
            book.commission.bonus()
        ));
        for l in loads.iter().filter(|l| l.destination == MARKET_ID) {
            if let Some((_, f)) = farms.iter().find(|(id, _)| *id == l.source) {
                ui.label(
                    RichText::new(format!(
                        "{} → Village market   ·   {:.0}s to arrival",
                        f.name,
                        (l.arrival - now).ceil().max(0.)
                    ))
                    .size(13.0)
                    .color(PINE),
                );
            }
        }
        requests(ui, own, farms, loads, network, playing);
        if own.is_none() && playing && ui.button("Found a farm to contribute").clicked() {
            board.tab = Tab::Farmstead;
        }
    }
    ui.separator();
    ui.small_button("Locate market on map").clicked()
}

pub(super) fn requests(
    ui: &mut Ui,
    own: Option<(&str, &Farmstead)>,
    farms: &[(&str, &Farmstead)],
    loads: &[&Freight],
    network: &NetworkClient,
    playing: bool,
) {
    section(ui, "KITCHEN REQUESTS");
    let mut listed = false;
    for &(id, kitchen) in farms.iter().filter(|(_, f)| f.request.remaining > 0) {
        listed = true;
        let req = &kitchen.request;
        let open = req.open(id, loads.iter().copied());
        let reserved = req.remaining - open;
        ui.push_id(id, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.strong(&kitchen.name);
                let status = match (open, reserved) {
                    (0, n) => format!("{n} tomatoes on the way"),
                    (n, 0) => format!("Needs {n} tomatoes"),
                    (n, arriving) => format!("Needs {n} more   ·   {arriving} on the way"),
                };
                ui.label(status);
                if let Some((source, garden)) =
                    own.filter(|(_, f)| f.specialty == Specialty::MarketGarden)
                {
                    let qty = open
                        .min(garden.capacity())
                        .min(garden.count(Produce::Tomatoes));
                    let ready = !loads.iter().any(|l| l.source == source);
                    if open > 0 && qty == 0 {
                        ui.colored_label(MOSS, "Grow tomatoes to supply this kitchen.");
                    } else if open > 0 && !ready {
                        ui.colored_label(MOSS, "Your wagon is out.");
                    } else if qty > 0 && action(ui, playing, format!("Send {qty} tomatoes")) {
                        order(
                            network,
                            FarmAction::SupplyKitchen {
                                destination: id.into(),
                                number: req.number,
                                units: qty,
                            },
                        );
                    }
                } else if own.is_some_and(|(mine, _)| mine == id)
                    && ui
                        .add_enabled(playing, egui::Button::new("Withdraw"))
                        .clicked()
                {
                    order(network, FarmAction::CancelRequest { number: req.number });
                }
            });
        });
    }
    if let Some((id, kitchen)) =
        own.filter(|(_, f)| f.specialty == Specialty::HerbKitchen && f.request.remaining == 0)
    {
        let shortage = 3u32.saturating_sub(kitchen.count(Produce::Tomatoes));
        let needed = TomatoRequest {
            number: kitchen.request.number,
            remaining: shortage,
        }
        .open(id, loads.iter().copied());
        if needed > 0 {
            ui.horizontal_wrapped(|ui| {
                ui.label("For your next batch of preserves");
                if action(ui, playing, format!("Request {needed} tomatoes")) {
                    order(
                        network,
                        FarmAction::RequestTomatoes {
                            number: kitchen.request.number,
                        },
                    );
                }
            });
            listed = true;
        }
    }
    if !listed {
        ui.small(
            "No open requests. Kitchens can ask growers here for their next batch of preserves.",
        );
    }
}

pub(super) fn training(ui: &mut Ui, f: &Farmstead, network: &NetworkClient, playing: bool) {
    section(ui, "MARKET TRAINING");
    ui.label(format!(
        "{} ribbons to spend   ·   {} market days completed",
        f.skills.ribbons, f.skills.fairs
    ));
    for (skill, label, benefit) in [
        (
            Skill::Production,
            if f.specialty == Specialty::MarketGarden {
                "Cultivation"
            } else {
                "Preserving"
            },
            format!(
                "+2 {} per batch",
                f.specialty_product().label().to_lowercase()
            ),
        ),
        (
            Skill::Hauling,
            "Teamster",
            "+2 wagon slots and 15% base speed".into(),
        ),
    ] {
        let rank = f.skills.rank(skill);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{label}   {rank}/{MAX_SKILL}"));
            ui.label(RichText::new(benefit).size(13.0).color(PINE));
            let cost = rank + 1;
            if rank < MAX_SKILL
                && ui
                    .add_enabled(
                        playing && f.skills.ribbons >= cost,
                        egui::Button::new(if cost == 1 {
                            "1 ribbon".into()
                        } else {
                            format!("{cost} ribbons")
                        }),
                    )
                    .clicked()
            {
                order(network, FarmAction::LearnSkill { skill, rank });
            }
        });
    }
}
