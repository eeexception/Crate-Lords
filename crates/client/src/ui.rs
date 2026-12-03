//! User interface: main menu, procurement, battle HUD and results.
//!
//! The UI only reads the session and sends commands; it holds no game state of its own
//! apart from the choices being made on the main menu before a session exists.

use crate::camera::{CameraMode, CameraRig, MainCamera};
use crate::{local_human, player_color, BaseConfig, ClientSettings, LocalView, Screen};
use bevy::prelude::*;
use bevy_egui::egui::{self, Align2, Color32, FontId, RichText, Stroke};
use bevy_egui::{EguiContexts, EguiPrimaryContextPass};
use craterlords_core::command::Command;
use craterlords_core::economy::item_price;
use craterlords_core::prelude::*;
use craterlords_sim::{Authority, CommandQueue};

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MenuState>().add_systems(EguiPrimaryContextPass, draw_ui).add_systems(Update, apply_settings);
    }
}

/// Choices made on the main menu for the next session.
#[derive(Resource)]
pub struct MenuState {
    pub format: BattleFormat,
    pub players: Vec<(String, ControllerKind)>,
    pub seed: u64,
    pub rounds: u32,
    pub world: Option<WorldGenConfig>,
    pub show_settings: bool,
    pub error: Option<String>,
}

impl Default for MenuState {
    fn default() -> Self {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() % 1_000_000).unwrap_or(1);
        Self {
            format: BattleFormat::Duel,
            players: vec![
                ("Player".into(), ControllerKind::Human),
                ("Rust Baron".into(), ControllerKind::Ai),
                ("Iron Duke".into(), ControllerKind::Ai),
                ("Lady Mortar".into(), ControllerKind::Ai),
            ],
            seed,
            rounds: 3,
            world: None,
            show_settings: false,
            error: None,
        }
    }
}

const ACCENT: Color32 = Color32::from_rgb(240, 130, 40);
const PANEL: Color32 = Color32::from_rgba_premultiplied(16, 18, 24, 215);

fn color32(c: [f32; 3]) -> Color32 {
    let g = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8;
    Color32::from_rgb(g(c[0]), g(c[1]), g(c[2]))
}

fn player_c32(p: PlayerId) -> Color32 {
    let c = player_color(p);
    color32([c[0] * 1.3 + 0.08, c[1] * 1.3 + 0.08, c[2] * 1.3 + 0.08])
}

fn panel() -> egui::Frame {
    egui::Frame::new().fill(PANEL).corner_radius(8.0).inner_margin(10.0).stroke(Stroke::new(1.0, Color32::from_rgb(70, 60, 50)))
}

fn apply_settings(settings: Res<ClientSettings>, mut lights: Query<&mut DirectionalLight>, mut volume: ResMut<GlobalVolume>) {
    if !settings.is_changed() {
        return;
    }
    for mut light in &mut lights {
        light.shadows_enabled = settings.shadows;
    }
    // Individual sounds already scale with the volume setting; keep the global one neutral.
    volume.volume = bevy::audio::Volume::Linear(1.0);
}

#[allow(clippy::too_many_arguments)]
fn draw_ui(
    mut contexts: EguiContexts,
    mut authority: ResMut<Authority>,
    mut queue: ResMut<CommandQueue>,
    mut menu: ResMut<MenuState>,
    mut settings: ResMut<ClientSettings>,
    mut view: ResMut<LocalView>,
    base: Res<BaseConfig>,
    screen: Res<Screen>,
    rig: Res<CameraRig>,
    cameras: Query<(&Camera, &GlobalTransform), With<MainCamera>>,
    mut exit: MessageWriter<AppExit>,
    mut styled: Local<bool>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    if !*styled {
        *styled = true;
        let mut visuals = egui::Visuals::dark();
        visuals.selection.bg_fill = ACCENT.linear_multiply(0.75);
        visuals.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
        visuals.override_text_color = Some(Color32::from_rgb(228, 226, 220));
        visuals.window_fill = Color32::from_rgb(20, 22, 28);
        visuals.window_stroke = Stroke::new(1.0, Color32::from_rgb(90, 70, 50));
        ctx.set_visuals(visuals);
        ctx.style_mut(|s| {
            s.spacing.item_spacing = egui::vec2(8.0, 6.0);
            s.spacing.button_padding = egui::vec2(10.0, 5.0);
        });
    }

    match *screen {
        Screen::MainMenu => main_menu(ctx, &mut authority, &mut menu, &mut settings, &base, &mut exit),
        Screen::Procurement => {
            if let Some(session) = authority.session.as_ref() {
                procurement(ctx, session, &mut queue);
            }
        }
        Screen::Battle => {
            if let Some(session) = authority.session.as_ref() {
                let camera = cameras.single().ok();
                hud(ctx, session, &rig, camera, &settings);
            }
            if view.paused {
                pause_menu(ctx, &mut authority, &mut view, &mut settings, &mut exit);
            }
        }
        Screen::Results => results(ctx, &mut authority, &mut queue),
    }

    // Short messages: turn changes, eliminations, refused commands.
    if !view.toasts.is_empty() {
        egui::Area::new(egui::Id::new("toasts")).anchor(Align2::CENTER_TOP, [0.0, 86.0]).interactable(false).show(ctx, |ui| {
            for (text, left) in &view.toasts {
                let alpha = (left / 0.6).clamp(0.0, 1.0);
                egui::Frame::new().fill(PANEL.linear_multiply(alpha)).corner_radius(6.0).inner_margin(6.0).show(ui, |ui| {
                    ui.label(RichText::new(text).size(15.0).color(Color32::WHITE.linear_multiply(alpha)));
                });
            }
        });
    }
    Ok(())
}

// -------------------------------------------------------------------- main menu

fn settings_ui(ui: &mut egui::Ui, settings: &mut ClientSettings) {
    egui::Grid::new("settings").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
        ui.label("Mouse sensitivity");
        ui.add(egui::Slider::new(&mut settings.mouse_sensitivity, 0.2..=3.0));
        ui.end_row();
        ui.label("Invert vertical look");
        ui.checkbox(&mut settings.invert_y, "");
        ui.end_row();
        ui.label("Volume");
        ui.add(egui::Slider::new(&mut settings.volume, 0.0..=1.0));
        ui.end_row();
        ui.label("Effects detail");
        ui.add(egui::Slider::new(&mut settings.effects, 0.0..=1.0));
        ui.end_row();
        ui.label("Maximum particles");
        ui.add(egui::Slider::new(&mut settings.max_particles, 50..=2000));
        ui.end_row();
        ui.label("Shadows");
        ui.checkbox(&mut settings.shadows, "");
        ui.end_row();
        ui.label("Tank labels");
        ui.checkbox(&mut settings.show_labels, "");
        ui.end_row();
    });
}

fn main_menu(ctx: &egui::Context, authority: &mut Authority, menu: &mut MenuState, settings: &mut ClientSettings, base: &BaseConfig, exit: &mut MessageWriter<AppExit>) {
    let world = menu.world.get_or_insert_with(|| base.0.world.clone());
    egui::Area::new(egui::Id::new("title")).anchor(Align2::CENTER_TOP, [0.0, 28.0]).interactable(false).show(ctx, |ui| {
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("CRATERLORDS").size(64.0).strong().color(ACCENT));
            ui.label(RichText::new("turn-based voxel artillery").size(16.0).color(Color32::from_rgb(40, 40, 50)));
        });
    });
    egui::Window::new("New game").anchor(Align2::CENTER_CENTER, [0.0, 50.0]).collapsible(false).resizable(false).default_width(560.0).show(ctx, |ui| {
        ui.label(RichText::new("Battle format").strong());
        ui.horizontal(|ui| {
            for f in BattleFormat::ALL {
                ui.selectable_value(&mut menu.format, f, f.label());
            }
        });
        ui.label(match menu.format {
            BattleFormat::Duel => "Two players, four tanks each. Last player standing wins.",
            BattleFormat::TeamBattle => "Two teams of two players, four tanks per player. Last team standing wins.",
            BattleFormat::FreeForAll => "Four players, four tanks each, everyone for themselves.",
        });
        ui.separator();

        ui.label(RichText::new("Players").strong());
        egui::Grid::new("players").num_columns(4).min_col_width(20.0).spacing([12.0, 6.0]).show(ui, |ui| {
            for i in 0..menu.format.player_count() {
                let id = PlayerId(i as u8);
                ui.label(RichText::new("■").color(player_c32(id)).size(18.0));
                ui.add_sized([180.0, 22.0], egui::TextEdit::singleline(&mut menu.players[i].0).char_limit(16));
                egui::ComboBox::from_id_salt(("controller", i))
                    .selected_text(if menu.players[i].1 == ControllerKind::Human { "Human" } else { "AI" })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut menu.players[i].1, ControllerKind::Human, "Human");
                        ui.selectable_value(&mut menu.players[i].1, ControllerKind::Ai, "AI");
                    });
                if menu.format == BattleFormat::TeamBattle {
                    ui.label(format!("Team {}", if menu.format.team_of(i).0 == 0 { "A" } else { "B" }));
                } else {
                    ui.label("");
                }
                ui.end_row();
            }
        });
        ui.separator();

        ui.label(RichText::new("Battlefield").strong());
        egui::Grid::new("world").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            ui.label("Seed");
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(&mut menu.seed).speed(1.0));
                if ui.button("Random").clicked() {
                    menu.seed = (menu.seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 20) % 1_000_000;
                }
            });
            ui.end_row();
            ui.label("Size");
            ui.horizontal(|ui| {
                for (label, n) in [("Small", 6), ("Medium", 8), ("Large", 10)] {
                    if ui.selectable_label(world.chunks_x == n, label).clicked() {
                        world.chunks_x = n;
                        world.chunks_z = n;
                    }
                }
                ui.label(format!("{0} x {0} m", world.chunks_x * 16));
            });
            ui.end_row();
            ui.label("Hills");
            ui.add(egui::Slider::new(&mut world.hill_amplitude, 0.0..=14.0));
            ui.end_row();
            ui.label("Mountains");
            ui.add(egui::Slider::new(&mut world.mountain_amplitude, 0.0..=34.0));
            ui.end_row();
            ui.label("Cliffs");
            ui.add(egui::Slider::new(&mut world.cliff_strength, 0.0..=1.0));
            ui.end_row();
            ui.label("Canyon depth");
            ui.add(egui::Slider::new(&mut world.canyon_depth, 0.0..=16.0));
            ui.end_row();
            ui.label("Caves");
            ui.add(egui::Slider::new(&mut world.cave_density, 0.0..=1.0));
            ui.end_row();
            ui.label("Rounds");
            ui.add(egui::Slider::new(&mut menu.rounds, 1..=9));
            ui.end_row();
        });
        ui.separator();

        if menu.show_settings {
            ui.label(RichText::new("Settings").strong());
            settings_ui(ui, settings);
            ui.separator();
        }
        if let Some(e) = &menu.error {
            ui.colored_label(Color32::LIGHT_RED, e);
        }
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new(RichText::new("Start").size(18.0).strong()).fill(ACCENT.linear_multiply(0.6))).clicked() {
                let n = menu.format.player_count();
                let setup = SessionSetup {
                    format: menu.format,
                    mode: GameMode::Skirmish,
                    players: menu.players[..n]
                        .iter()
                        .enumerate()
                        .map(|(i, (name, controller))| PlayerSetup {
                            name: if name.trim().is_empty() { format!("Player {}", i + 1) } else { name.trim().to_string() },
                            controller: *controller,
                        })
                        .collect(),
                    seed: menu.seed,
                    rounds: menu.rounds,
                    world: world.clone(),
                };
                menu.error = authority.start(base.0.clone(), setup).err();
            }
            ui.toggle_value(&mut menu.show_settings, "Settings");
            if ui.button("Exit").clicked() {
                exit.write(AppExit::Success);
            }
        });
    });
}

// -------------------------------------------------------------------- procurement

fn procurement(ctx: &egui::Context, session: &Session, queue: &mut CommandQueue) {
    let cfg = &session.config;
    let Some(player) = local_human(session) else {
        egui::Window::new("Procurement").anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).resizable(false).show(ctx, |ui| {
            ui.label("Waiting for the other players to finish buying...");
        });
        return;
    };
    let p = session.player(player);
    let cost = p.draft.total_cost(cfg);
    let title = format!("Round {} of {} - Procurement", session.round, session.setup.rounds);
    egui::Window::new(title).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).resizable(false).default_width(820.0).show(ctx, |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new("■").color(player_c32(player)).size(22.0));
            ui.label(RichText::new(&p.name).size(22.0).strong());
            if session.setup.format == BattleFormat::TeamBattle {
                ui.label(format!("(Team {})", if p.team.0 == 0 { "A" } else { "B" }));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(format!("Budget {}", p.budget)).size(18.0).color(ACCENT));
            });
        });
        ui.separator();

        ui.label(RichText::new("Tank classes").strong());
        egui::Grid::new("classes").striped(true).num_columns(9).spacing([14.0, 4.0]).show(ui, |ui| {
            for h in ["Class", "Price", "Speed", "Move/turn", "Diesel/m", "Armour", "Range", "Elevation", "Hull"] {
                ui.label(RichText::new(h).small().color(Color32::GRAY));
            }
            ui.end_row();
            for class in TankClass::ALL {
                let t = cfg.tanks.get(class);
                ui.label(&t.name);
                ui.label(t.price.to_string());
                ui.label(format!("{:.1} m/s", t.move_speed));
                ui.label(format!("{:.0} m", t.max_move_per_turn));
                ui.label(format!("{:.1} L", t.diesel_per_meter));
                ui.label(format!("{:.0}%", t.armour_protection * 100.0));
                ui.label(format!("{:.0} m", t.max_power * t.max_power / cfg.rules.gravity));
                ui.label(format!("{:.0}° to {:.0}°", t.min_elevation_deg, t.max_elevation_deg));
                ui.label(format!("{:.0} hp", t.hp.hull));
                ui.end_row();
            }
        });
        ui.add_space(6.0);

        ui.label(RichText::new("Your squad - choose four tanks").strong());
        ui.horizontal(|ui| {
            for slot in 0..4usize {
                let current = p.draft.squad[slot];
                let carried = p.draft.carried[slot].is_some() && p.draft.carried[slot] == current;
                ui.vertical(|ui| {
                    ui.label(RichText::new(format!("Tank {}{}", slot + 1, if carried { " (kept)" } else { "" })).small().color(Color32::GRAY));
                    let text = current.map(|c| cfg.tanks.get(c).name.clone()).unwrap_or_else(|| "- empty -".into());
                    egui::ComboBox::from_id_salt(("slot", slot)).width(150.0).selected_text(text).show_ui(ui, |ui| {
                        for class in TankClass::ALL {
                            let t = cfg.tanks.get(class);
                            if ui.selectable_label(current == Some(class), format!("{}  ({})", t.name, t.price)).clicked() {
                                queue.push(player, Command::SelectTank { slot: slot as u8, class: Some(class) });
                            }
                        }
                        if ui.selectable_label(current.is_none(), "- empty -").clicked() {
                            queue.push(player, Command::SelectTank { slot: slot as u8, class: None });
                        }
                    });
                });
            }
        });
        ui.add_space(6.0);

        ui.label(RichText::new("Supplies - shared by all four tanks").strong());
        egui::Grid::new("supplies").striped(true).num_columns(6).spacing([14.0, 4.0]).show(ui, |ui| {
            for h in ["Item", "Price", "In stock", "Buy", "", "Cost"] {
                ui.label(RichText::new(h).small().color(Color32::GRAY));
            }
            ui.end_row();
            for item in ShopItem::ALL {
                let (name, stock, step, note) = match item {
                    ShopItem::Diesel => ("Diesel", format!("{:.0} L", p.inventory.diesel), 10u32, "per litre; needed to move"),
                    ShopItem::Tracer => ("Tracer", p.inventory.tracers.to_string(), 1, "harmless ranging shot, does not end the turn"),
                    ShopItem::Shell => ("Standard Shell", p.inventory.shells.to_string(), 1, "explodes on impact"),
                    ShopItem::Mortar => ("Mortar", p.inventory.mortars.to_string(), 1, "bounces, explodes on a timer"),
                };
                let q = p.draft.quantity(item);
                let price = item_price(cfg, item);
                ui.label(name).on_hover_text(note);
                ui.label(price.to_string());
                ui.label(stock);
                ui.horizontal(|ui| {
                    let mut set = |ui: &mut egui::Ui, label: &str, next: u32| {
                        if ui.small_button(label).clicked() && next != q {
                            queue.push(player, Command::Purchase { item, quantity: next });
                        }
                    };
                    set(ui, "-5", q.saturating_sub(step * 5));
                    set(ui, "-", q.saturating_sub(step));
                    ui.label(RichText::new(format!("{q:>4}")).monospace());
                    set(ui, "+", q + step);
                    set(ui, "+5", q + step * 5);
                });
                ui.label(RichText::new(note).small().color(Color32::GRAY));
                ui.label((q as i64 * price).to_string());
                ui.end_row();
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            ui.label(format!("Total cost {cost}"));
            ui.label(RichText::new(format!("Remaining {}", p.budget - cost)).color(if p.budget - cost < 0 { Color32::LIGHT_RED } else { Color32::LIGHT_GREEN }));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let ready = p.draft.squad_complete();
                let button = egui::Button::new(RichText::new("Confirm and deploy").size(17.0).strong()).fill(ACCENT.linear_multiply(0.6));
                if ui.add_enabled(ready, button).on_disabled_hover_text("Choose four tanks first").clicked() {
                    queue.push(player, Command::ConfirmProcurement);
                }
                let waiting = session.players.iter().filter(|x| !x.ready && x.id != player).count();
                if waiting > 0 {
                    ui.label(RichText::new(format!("{waiting} other player(s) still buying")).small().color(Color32::GRAY));
                }
            });
        });
    });
}

// -------------------------------------------------------------------- battle HUD

fn bar(ui: &mut egui::Ui, fraction: f32, width: f32, color: Color32, text: String) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 15.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 3.0, Color32::from_rgb(40, 42, 50));
    let mut fill = rect;
    fill.set_width(rect.width() * fraction.clamp(0.0, 1.0));
    p.rect_filled(fill, 3.0, color);
    p.text(rect.center(), Align2::CENTER_CENTER, text, FontId::proportional(11.0), Color32::WHITE);
}

fn health_color(f: f32) -> Color32 {
    if f > 0.6 {
        Color32::from_rgb(70, 160, 70)
    } else if f > 0.3 {
        Color32::from_rgb(200, 150, 40)
    } else {
        Color32::from_rgb(200, 60, 40)
    }
}

fn hud(ctx: &egui::Context, session: &Session, rig: &CameraRig, camera: Option<(&Camera, &GlobalTransform)>, settings: &ClientSettings) {
    let Some(battle) = session.battle.as_ref() else { return };
    let cfg = &session.config;
    let turn = &battle.turn;
    let tank = battle.active_tank();
    let tcfg = cfg.tanks.get(tank.class);
    let owner = session.player(tank.owner);
    let human = owner.controller == ControllerKind::Human;
    let inv = owner.inventory;

    // Labels floating over the tanks.
    if let (true, Some((cam, cam_tf))) = (settings.show_labels, camera) {
        let painter = ctx.layer_painter(egui::LayerId::background());
        for t in &battle.tanks {
            if t.wreck || (t.id == tank.id && rig.mode == CameraMode::Aiming) {
                continue;
            }
            let anchor = t.pos + Vec3::Y * 3.2;
            if (anchor - cam_tf.translation()).length() > 220.0 {
                continue;
            }
            let Ok(screen) = cam.world_to_viewport(cam_tf, anchor) else { continue };
            let pos = egui::pos2(screen.x, screen.y);
            let color = if t.eliminated { Color32::from_rgb(110, 110, 110) } else { player_c32(t.owner) };
            let health = t.total_health_fraction();
            let rect = egui::Rect::from_center_size(pos, egui::vec2(34.0, 5.0));
            painter.rect_filled(rect.expand(1.0), 2.0, Color32::from_black_alpha(160));
            let mut fill = rect;
            fill.set_width(rect.width() * health);
            painter.rect_filled(fill, 1.0, color);
            let letter = match t.class {
                TankClass::Light => "L",
                TankClass::Medium => "M",
                TankClass::Heavy => "H",
                TankClass::Artillery => "A",
            };
            painter.text(pos + egui::vec2(0.0, -4.0), Align2::CENTER_BOTTOM, letter, FontId::proportional(12.0), color);
        }
    }

    // Crosshair in the aiming view.
    if rig.mode == CameraMode::Aiming {
        let painter = ctx.layer_painter(egui::LayerId::background());
        let c = ctx.content_rect().center();
        let stroke = Stroke::new(1.6, Color32::from_rgb(255, 235, 170));
        for (a, b) in [((-22.0, 0.0), (-7.0, 0.0)), ((7.0, 0.0), (22.0, 0.0)), ((0.0, -22.0), (0.0, -7.0)), ((0.0, 7.0), (0.0, 22.0))] {
            painter.line_segment([c + egui::vec2(a.0, a.1), c + egui::vec2(b.0, b.1)], stroke);
        }
        painter.circle_stroke(c, 2.0, stroke);
    }

    // Header: whose turn, which tank, time left.
    egui::Area::new(egui::Id::new("header")).anchor(Align2::CENTER_TOP, [0.0, 8.0]).interactable(false).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("■").color(player_c32(owner.id)).size(20.0));
                ui.label(RichText::new(&owner.name).size(20.0).strong());
                if battle.format == BattleFormat::TeamBattle {
                    ui.label(RichText::new(format!("Team {}", if owner.team.0 == 0 { "A" } else { "B" })).size(15.0));
                }
                ui.label(RichText::new(format!("{} #{}", tcfg.name, tank.slot + 1)).size(16.0));
                ui.separator();
                let (text, color) = match turn.phase {
                    TurnPhase::Control => (format!("{:>2.0} s", turn.time_left.ceil()), if turn.time_left < 10.0 { Color32::LIGHT_RED } else { Color32::WHITE }),
                    TurnPhase::TracerFlight => ("tracer".to_string(), Color32::LIGHT_GREEN),
                    TurnPhase::Resolving { .. } => ("resolving".to_string(), Color32::GRAY),
                };
                ui.label(RichText::new(text).size(20.0).monospace().color(color));
                ui.separator();
                ui.label(RichText::new(format!("Turn {}  Round {}/{}", turn.number, session.round, session.setup.rounds)).size(13.0).color(Color32::GRAY));
            });
        });
    });

    // Wind and turn queue.
    egui::Area::new(egui::Id::new("wind")).anchor(Align2::RIGHT_TOP, [-10.0, 8.0]).interactable(false).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.set_width(150.0);
            ui.label(RichText::new("Wind").small().color(Color32::GRAY));
            let (rect, _) = ui.allocate_exact_size(egui::vec2(150.0, 84.0), egui::Sense::hover());
            let p = ui.painter();
            let c = rect.center();
            p.circle_stroke(c, 36.0, Stroke::new(1.0, Color32::from_gray(90)));
            // The arrow is drawn relative to where the camera looks: up is straight ahead.
            let w = turn.wind.vector();
            let (fwd, right) = camera
                .map(|(_, tf)| {
                    let f = tf.forward().as_vec3();
                    let f = Vec3::new(f.x, 0.0, f.z).normalize_or(Vec3::NEG_Z);
                    (f, Vec3::new(-f.z, 0.0, f.x))
                })
                .unwrap_or((Vec3::NEG_Z, Vec3::X));
            let strength = turn.wind.strength / cfg.rules.wind_max.max(0.01);
            if turn.wind.strength > 0.05 {
                let d = egui::vec2(w.dot(right), -w.dot(fwd)).normalized();
                let len = 10.0 + 26.0 * strength;
                let (tail, tip) = (c - d * len, c + d * len);
                let stroke = Stroke::new(3.0, ACCENT);
                p.line_segment([tail, tip], stroke);
                let side = egui::vec2(-d.y, d.x);
                p.line_segment([tip, tip - d * 10.0 + side * 6.0], stroke);
                p.line_segment([tip, tip - d * 10.0 - side * 6.0], stroke);
            } else {
                p.text(c, Align2::CENTER_CENTER, "calm", FontId::proportional(14.0), Color32::GRAY);
            }
            ui.label(RichText::new(format!("Strength {:.1} / {:.0}", turn.wind.strength, cfg.rules.wind_max)).size(13.0));
            ui.add_space(4.0);
            ui.label(RichText::new("Up next").small().color(Color32::GRAY));
            for id in battle.upcoming(7) {
                let t = battle.tank(id);
                let o = session.player(t.owner);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("■").color(player_c32(o.id)));
                    ui.label(RichText::new(format!("{} {:?} #{}", o.name, t.class, t.slot + 1)).size(12.0));
                });
            }
        });
    });

    // Remaining tanks per player.
    egui::Area::new(egui::Id::new("players")).anchor(Align2::LEFT_TOP, [10.0, 8.0]).interactable(false).show(ctx, |ui| {
        panel().show(ui, |ui| {
            for pl in &session.players {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("■").color(player_c32(pl.id)));
                    let name = if battle.format == BattleFormat::TeamBattle { format!("{} ({})", pl.name, if pl.team.0 == 0 { "A" } else { "B" }) } else { pl.name.clone() };
                    ui.label(RichText::new(name).size(13.0).strong());
                    let mut pips = String::new();
                    for t in battle.tanks.iter().filter(|t| t.owner == pl.id) {
                        pips.push_str(if t.eliminated { "· " } else { "■ " });
                    }
                    ui.label(RichText::new(pips).size(13.0).color(player_c32(pl.id)));
                });
            }
        });
    });

    // Active tank: resources, weapon, aim, component damage.
    egui::Area::new(egui::Id::new("tank")).anchor(Align2::LEFT_BOTTOM, [10.0, -10.0]).interactable(false).show(ctx, |ui| {
        panel().show(ui, |ui| {
            ui.set_width(250.0);
            egui::Grid::new("tankstats").num_columns(2).spacing([10.0, 4.0]).show(ui, |ui| {
                ui.label("Diesel");
                bar(ui, inv.diesel / 200.0, 150.0, Color32::from_rgb(150, 110, 40), format!("{:.0} L", inv.diesel));
                ui.end_row();
                ui.label("Movement");
                bar(ui, turn.move_left / tcfg.max_move_per_turn.max(0.01), 150.0, Color32::from_rgb(60, 120, 180), format!("{:.0} / {:.0} m", turn.move_left, tcfg.max_move_per_turn));
                ui.end_row();
                ui.label("Weapon");
                let w = cfg.weapons.get(tank.weapon);
                ui.label(RichText::new(format!("{}  x{}", w.name, inv.ammo(tank.weapon))).strong().color(ACCENT));
                ui.end_row();
                ui.label("Ammo");
                ui.label(RichText::new(format!("Shell {}   Mortar {}   Tracer {}", inv.shells, inv.mortars, inv.tracers)).size(12.0));
                ui.end_row();
                ui.label("Direction");
                let heading = (-(tank.yaw() + tank.turret_yaw).to_degrees()).rem_euclid(360.0);
                ui.label(format!("{heading:.1}°  (turret {:+.1}°)", -tank.turret_yaw.to_degrees()));
                ui.end_row();
                ui.label("Elevation");
                ui.label(format!("{:+.1}°", tank.barrel_pitch.to_degrees()));
                ui.end_row();
                ui.label("Power");
                bar(ui, tank.power, 150.0, Color32::from_rgb(200, 70, 40), format!("{:.0}%  ({:.0} m/s)", tank.power * 100.0, tank.power * tcfg.max_power));
                ui.end_row();
            });
            ui.add_space(4.0);
            ui.label(RichText::new("Components").small().color(Color32::GRAY));
            egui::Grid::new("components").num_columns(2).spacing([10.0, 2.0]).show(ui, |ui| {
                for kind in ComponentKind::ALL {
                    let c = tank.component(kind);
                    ui.label(RichText::new(kind.label()).size(12.0));
                    if c.destroyed {
                        bar(ui, 0.0, 150.0, Color32::DARK_RED, "DESTROYED".into());
                    } else {
                        bar(ui, c.health_fraction(), 150.0, health_color(c.health_fraction()), format!("{:.0} / {:.0}", c.hp, c.max_hp));
                    }
                    ui.end_row();
                }
            });
            if tank.burning_turns > 0 {
                ui.colored_label(Color32::from_rgb(255, 120, 40), "On fire!");
            }
            let mob = tank.mobility(&cfg.rules);
            if !mob.can_move {
                ui.colored_label(Color32::LIGHT_RED, "Immobilised");
            }
            if !tank.can_fire() {
                ui.colored_label(Color32::LIGHT_RED, "Cannot fire");
            }
        });
    });

    // Controls for the current mode.
    egui::Area::new(egui::Id::new("hints")).anchor(Align2::CENTER_BOTTOM, [0.0, -10.0]).interactable(false).show(ctx, |ui| {
        panel().show(ui, |ui| {
            let text = if !human {
                format!("{} (AI) is taking its turn", owner.name)
            } else {
                match (turn.phase, turn.mode) {
                    (TurnPhase::Control, ControlMode::Movement) => "MOVEMENT   W/S drive   A/D turn   Mouse look   Tab aim   1/2 weapon   Enter end turn   Esc menu".into(),
                    (TurnPhase::Control, ControlMode::Aiming) => "AIMING   Mouse or arrows aim   W/S or Q/E power   Shift fine   T tracer   Space fire   Tab move   1/2 weapon".into(),
                    (TurnPhase::TracerFlight, _) => "Tracer in flight...".into(),
                    _ => "Waiting for the dust to settle...".into(),
                }
            };
            ui.label(RichText::new(text).size(13.0));
        });
    });
}

fn pause_menu(ctx: &egui::Context, authority: &mut Authority, view: &mut LocalView, settings: &mut ClientSettings, exit: &mut MessageWriter<AppExit>) {
    egui::Window::new("Paused").anchor(Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).resizable(false).show(ctx, |ui| {
        ui.label("The turn timer keeps running.");
        ui.separator();
        settings_ui(ui, settings);
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(RichText::new("Resume").strong()).clicked() {
                view.paused = false;
            }
            if ui.button("Abandon game").clicked() {
                authority.stop();
                view.paused = false;
            }
            if ui.button("Exit").clicked() {
                exit.write(AppExit::Success);
            }
        });
    });
}

// -------------------------------------------------------------------- results

fn results(ctx: &egui::Context, authority: &mut Authority, queue: &mut CommandQueue) {
    let Some(session) = authority.session.as_ref() else { return };
    let Some(r) = session.results.as_ref() else { return };
    let over = session.phase == Phase::SessionOver;
    let mut leave = false;
    egui::Window::new(if over { "Session complete".to_string() } else { format!("Round {} results", r.round) })
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0])
        .collapsible(false)
        .resizable(false)
        .default_width(720.0)
        .show(ctx, |ui| {
            let headline = match r.winner {
                Winner::Player(p) => format!("{} wins the battle!", session.player(p).name),
                Winner::Team(t) => format!("Team {} wins the battle!", if t.0 == 0 { "A" } else { "B" }),
                Winner::Draw => "The battle is a draw".to_string(),
            };
            ui.vertical_centered(|ui| ui.label(RichText::new(headline).size(26.0).strong().color(ACCENT)));
            ui.separator();
            egui::Grid::new("results").striped(true).num_columns(10).spacing([14.0, 5.0]).show(ui, |ui| {
                for h in ["", "Player", "Survived", "Lost", "Damage", "Parts", "Kills", "Criticals", "Reward", "Budget"] {
                    ui.label(RichText::new(h).small().color(Color32::GRAY));
                }
                ui.end_row();
                for pr in &r.players {
                    let p = session.player(pr.player);
                    ui.label(RichText::new("■").color(player_c32(p.id)));
                    ui.label(RichText::new(format!("{}{}", p.name, if pr.won { "  ★" } else { "" })).strong());
                    ui.label(pr.surviving.len().to_string());
                    ui.label(pr.destroyed.len().to_string());
                    ui.label(format!("{:.0}", pr.stats.damage_dealt));
                    ui.label(pr.stats.components_destroyed.to_string());
                    ui.label(pr.stats.eliminations.to_string());
                    ui.label(pr.stats.criticals.to_string());
                    ui.label(RichText::new(format!("+{}", pr.reward)).color(Color32::LIGHT_GREEN));
                    ui.label(pr.budget.to_string());
                    ui.end_row();
                }
            });
            if r.players.iter().any(|p| p.stats.friendly_damage > 0.0) {
                ui.label(RichText::new("Rewards are reduced for damage dealt to your own side.").small().color(Color32::GRAY));
            }
            ui.separator();
            if over || r.final_round {
                ui.label(RichText::new("Final standings").strong());
                for (place, id) in session.standings().iter().enumerate() {
                    let p = session.player(*id);
                    ui.horizontal(|ui| {
                        ui.label(format!("{}.", place + 1));
                        ui.label(RichText::new("■").color(player_c32(p.id)));
                        ui.label(format!("{}  -  {} round(s) won, budget {}", p.name, p.rounds_won, p.budget));
                    });
                }
                ui.separator();
            }
            ui.horizontal(|ui| {
                if !over && !r.final_round {
                    let button = egui::Button::new(RichText::new("Next round").size(17.0).strong()).fill(ACCENT.linear_multiply(0.6));
                    if ui.add(button).clicked() {
                        let who = local_human(session).unwrap_or(PlayerId(0));
                        queue.push(who, Command::NextRound);
                    }
                }
                if ui.button("Main menu").clicked() {
                    leave = true;
                }
            });
        });
    if leave {
        authority.stop();
    }
}
