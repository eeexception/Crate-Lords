//! CRATERLORDS client: everything a player sees, hears and touches.
//!
//! Nothing in this crate decides what happens in the game. It reads the authoritative
//! session, listens to gameplay events and turns device input into gameplay commands.

mod camera;
mod fx;
mod input;
mod terrain;
mod ui;
mod units;

use bevy::prelude::*;
use craterlords_core::prelude::*;
use craterlords_sim::Authority;

pub use input::Actions;

/// The game configuration new sessions are started with.
#[derive(Resource, Clone)]
pub struct BaseConfig(pub GameConfig);

/// Presentation settings. These never affect the simulation.
#[derive(Resource, Clone)]
pub struct ClientSettings {
    pub mouse_sensitivity: f32,
    pub invert_y: bool,
    pub volume: f32,
    /// 0..1: scales the number of particles and visual debris.
    pub effects: f32,
    pub max_particles: usize,
    pub shadows: bool,
    pub show_labels: bool,
}

impl Default for ClientSettings {
    fn default() -> Self {
        Self { mouse_sensitivity: 1.0, invert_y: false, volume: 0.7, effects: 1.0, max_particles: 700, shadows: true, show_labels: true }
    }
}

/// Which screen the player is looking at. Follows the session phase.
#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    #[default]
    MainMenu,
    Procurement,
    Battle,
    Results,
}

/// Local, non-authoritative interface state.
#[derive(Resource, Default)]
pub struct LocalView {
    /// The in-battle menu is open and the cursor is free.
    pub paused: bool,
    /// Short messages shown to the player, with the seconds they have left.
    pub toasts: Vec<(String, f32)>,
    pub quit_requested: bool,
}

impl LocalView {
    pub fn toast(&mut self, text: impl Into<String>) {
        self.toasts.push((text.into(), 4.0));
        if self.toasts.len() > 6 {
            self.toasts.remove(0);
        }
    }
}

/// The human player who may issue commands right now, if any.
pub fn local_human(session: &Session) -> Option<PlayerId> {
    match session.phase {
        Phase::Battle => session.active_player().filter(|p| session.player(*p).controller == ControllerKind::Human),
        Phase::Procurement => session.players.iter().find(|p| p.controller == ControllerKind::Human && !p.ready).map(|p| p.id),
        _ => session.players.iter().find(|p| p.controller == ControllerKind::Human).map(|p| p.id),
    }
}

/// Display colour of a player (linear RGB).
pub fn player_color(player: PlayerId) -> [f32; 3] {
    match player.0 % 4 {
        0 => [0.80, 0.22, 0.10],
        1 => [0.12, 0.34, 0.80],
        2 => [0.85, 0.62, 0.08],
        _ => [0.45, 0.16, 0.62],
    }
}

pub struct ClientPlugin {
    pub config: GameConfig,
}

impl Plugin for ClientPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(BaseConfig(self.config.clone()))
            .init_resource::<ClientSettings>()
            .init_resource::<Screen>()
            .init_resource::<LocalView>()
            .insert_resource(ClearColor(Color::srgb(0.53, 0.72, 0.90)))
            .add_plugins(bevy_egui::EguiPlugin::default())
            .add_plugins((input::InputPlugin, terrain::TerrainPlugin, units::UnitsPlugin, camera::CameraPlugin, fx::FxPlugin, ui::UiPlugin))
            .add_systems(PreUpdate, follow_session_phase);
    }
}

fn follow_session_phase(authority: Res<Authority>, mut screen: ResMut<Screen>, mut view: ResMut<LocalView>, time: Res<Time>) {
    let next = match authority.session.as_ref().map(|s| s.phase) {
        None => Screen::MainMenu,
        Some(Phase::Procurement) => Screen::Procurement,
        Some(Phase::Battle) => Screen::Battle,
        Some(Phase::Results) | Some(Phase::SessionOver) => Screen::Results,
    };
    if *screen != next {
        *screen = next;
        view.paused = false;
    }
    let dt = time.delta_secs();
    for t in &mut view.toasts {
        t.1 -= dt;
    }
    view.toasts.retain(|t| t.1 > 0.0);
}
