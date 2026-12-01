use super::*;
use botfarm_protocol::appearance::*;
use egui::{Color32, RichText};

pub struct Studio {
    pub look: FarmerLook,
    pub angle: f32,
    pub portrait: bool,
    clothes: bool,
    name: String,
}
pub fn open(model: &mut AppModel) {
    if let Some(c) = model
        .active_controlled_entity()
        .and_then(component_character)
    {
        model.studio = Some(Studio {
            look: FarmerLook::from_body(&c.body_selections),
            angle: 0.22,
            portrait: false,
            clothes: false,
            name: c.name.clone(),
        });
    }
}
pub fn panel_width(w: f32) -> f32 {
    (w * 0.34).clamp(310., 405.)
}
fn chip_color(v: u32) -> Color32 {
    let [r, g, b] = scene::rgb(v);
    Color32::from_rgb(r, g, b)
}
pub fn portrait(
    ui: &egui::Ui,
    c: &CharacterComponentData,
    textures: &HashMap<String, egui::TextureId>,
    rect: egui::Rect,
) {
    let a = FarmerLook::from_body(&c.body_selections);
    let draw = |name: &str, tint| {
        paint_path(
            ui,
            &format!("farm3d/icons/{name}.png"),
            textures,
            rect,
            tint,
        )
    };
    draw("face", chip_color(scene::skin(a.skin)));
    draw("iris", chip_color(scene::eyes(a.eyes)));
    draw("features", Color32::WHITE);
    if a.hair != Hair::Bald {
        draw(&scene::hair_mesh(a), chip_color(scene::hair(a.color)));
    }
    if a.wardrobe.headwear != Headwear::None {
        draw(
            &format!("hat-{}", a.wardrobe.headwear.key()),
            Color32::WHITE,
        );
    }
}
fn label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(3.);
    ui.label(RichText::new(text).size(13.).strong().color(exchange::PINE));
}
fn choices<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    title: &str,
    items: &[T],
    value: &mut T,
    key: fn(T) -> &'static str,
) {
    label(ui, title);
    ui.horizontal_wrapped(|ui| {
        for &v in items {
            let key = key(v);
            let title = format!("{}{}", key[..1].to_uppercase(), &key[1..]);
            ui.selectable_value(value, v, title);
        }
    });
}
fn swatches<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    title: &str,
    items: &[T],
    value: &mut T,
    key: fn(T) -> &'static str,
    color: fn(T) -> u32,
) {
    label(ui, &format!("{title}   ·   {}", key(*value)));
    ui.horizontal_wrapped(|ui| {
        for &v in items {
            let (r, response) = ui.allocate_exact_size(egui::vec2(28., 28.), egui::Sense::click());
            if response.on_hover_text(key(v)).clicked() {
                *value = v;
            }
            let p = ui.painter();
            p.circle_filled(r.center(), 11., chip_color(color(v)));
            p.circle_stroke(
                r.center(),
                11.,
                egui::Stroke::new(1.0_f32, Color32::BLACK.gamma_multiply(0.35)),
            );
            if *value == v {
                p.circle_stroke(r.center(), 13., egui::Stroke::new(2.0_f32, exchange::PINE));
            }
        }
    });
}
pub fn panel(ctx: &egui::Context, model: &mut AppModel) {
    let Some(s) = &mut model.studio else { return };
    let size = ctx.content_rect().size();
    let narrow = size.x < 670.;
    let width = if narrow {
        (size.x - 28.).max(180.)
    } else {
        panel_width(size.x)
    };
    let anchor = if narrow {
        egui::Align2::CENTER_BOTTOM
    } else {
        egui::Align2::RIGHT_CENTER
    };
    let mut save = false;
    let mut close = false;
    egui::Window::new("Wardrobe")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(
            anchor,
            if narrow {
                egui::vec2(0., -5.)
            } else {
                egui::vec2(-18., 0.)
            },
        )
        .default_size(egui::vec2(width, size.y * 0.86))
        .frame(
            egui::Frame::window(&ctx.style())
                .fill(chip_color(0xf8f5e8))
                .inner_margin(15)
                .corner_radius(10),
        )
        .show(ctx, |ui| {
            ui.set_width(width - 20.);
            ui.visuals_mut().selection.bg_fill = chip_color(0xc9d9b8);
            ui.label(
                RichText::new(&s.name)
                    .size(14.)
                    .strong()
                    .color(exchange::PINE),
            );
            ui.label(
                RichText::new("Farmer wardrobe")
                    .size(30.)
                    .strong()
                    .color(exchange::PINE),
            );
            ui.horizontal(|ui| {
                ui.selectable_value(&mut s.clothes, false, "Appearance");
                ui.selectable_value(&mut s.clothes, true, "Workwear");
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("fitting options")
                .max_height(if narrow {
                    (size.y * 0.33 - 70.).max(75.)
                } else {
                    (size.y - 285.).max(125.)
                })
                .show(ui, |ui| {
                    ui.set_min_width(width - 30.);
                    if s.clothes {
                        choices(
                            ui,
                            "Outfit",
                            Outfit::ALL,
                            &mut s.look.wardrobe.outfit,
                            Outfit::key,
                        );
                        swatches(
                            ui,
                            "Fabric",
                            Dye::ALL,
                            &mut s.look.wardrobe.dye,
                            Dye::key,
                            scene::dye,
                        );
                        choices(
                            ui,
                            "Headwear",
                            Headwear::ALL,
                            &mut s.look.wardrobe.headwear,
                            Headwear::key,
                        );
                    } else {
                        choices(
                            ui,
                            "Build",
                            Frame::ALL,
                            &mut s.look.wardrobe.frame,
                            Frame::key,
                        );
                        choices(
                            ui,
                            "Height",
                            Stature::ALL,
                            &mut s.look.wardrobe.stature,
                            Stature::key,
                        );
                        swatches(
                            ui,
                            "Skin",
                            Skin::ALL,
                            &mut s.look.skin,
                            Skin::key,
                            scene::skin,
                        );
                        choices(ui, "Hairstyle", Hair::ALL, &mut s.look.hair, Hair::key);
                        if s.look.hair != Hair::Bald {
                            swatches(
                                ui,
                                "Hair color",
                                HairColor::ALL,
                                &mut s.look.color,
                                HairColor::key,
                                scene::hair,
                            );
                        }
                        swatches(
                            ui,
                            "Eyes",
                            Eyes::ALL,
                            &mut s.look.eyes,
                            Eyes::key,
                            scene::eyes,
                        );
                    }
                });
            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Preview");
                ui.selectable_value(&mut s.portrait, false, "Full body");
                ui.selectable_value(&mut s.portrait, true, "Portrait");
            });
            ui.horizontal(|ui| {
                ui.label("Rotate");
                ui.add(
                    egui::Slider::new(&mut s.angle, -std::f32::consts::PI..=std::f32::consts::PI)
                        .show_value(false),
                );
                if ui.small_button("Front").clicked() {
                    s.angle = 0.;
                }
            });
            ui.horizontal(|ui| {
                save = ui
                    .add(
                        egui::Button::new(
                            RichText::new("Save appearance")
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(exchange::PINE),
                    )
                    .clicked();
                close = ui.button("Cancel").clicked();
            });
        });
    if save {
        model.network.send(
            "CustomizeAppearanceRequest",
            serde_json::to_value(s.look).expect("typed appearance"),
        );
    }
    if save || close {
        model.studio = None;
    }
}
