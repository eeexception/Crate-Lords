//! CRATERLORDS application glue: connects player controllers to the simulation.

pub mod dev;

use bevy::prelude::*;
use craterlords_ai::AiPlayer;
use craterlords_core::command::Command;
use craterlords_core::prelude::*;
use craterlords_sim::{Authority, CommandQueue};

/// Runs the AI-controlled players. They read the session and push commands into the
/// same queue every other controller uses.
pub struct ControllersPlugin;

impl Plugin for ControllersPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<AiControllers>().add_systems(FixedPreUpdate, run_ai_players);
    }
}

#[derive(Resource, Default)]
struct AiControllers {
    generation: u64,
    players: Vec<AiPlayer>,
    results_wait: f32,
}

fn run_ai_players(authority: Res<Authority>, mut queue: ResMut<CommandQueue>, mut ai: ResMut<AiControllers>, time: Res<Time>) {
    let Some(session) = authority.session.as_ref() else {
        ai.players.clear();
        return;
    };
    if ai.generation != authority.generation {
        ai.generation = authority.generation;
        ai.results_wait = 0.0;
        ai.players = session
            .players
            .iter()
            .filter(|p| p.controller == ControllerKind::Ai)
            .map(|p| AiPlayer::new(p.id, session.setup.seed))
            .collect();
    }
    let dt = time.delta_secs();
    for player in &mut ai.players {
        for command in player.think(session, dt) {
            queue.push(player.player, command);
        }
    }
    // With no human at the table, nobody would press "next round".
    let all_ai = session.players.iter().all(|p| p.controller == ControllerKind::Ai);
    if all_ai && session.phase == Phase::Results {
        ai.results_wait += dt;
        if ai.results_wait > 3.0 {
            ai.results_wait = 0.0;
            queue.push(PlayerId(0), Command::NextRound);
        }
    }
}

/// Finds the `assets` directory next to the executable, in the working directory or in the source tree.
pub fn assets_dir() -> std::path::PathBuf {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets"));
            candidates.push(dir.join("../Resources/assets"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets"));
    }
    candidates.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"));
    candidates.into_iter().find(|p| p.is_dir()).unwrap_or_else(|| "assets".into())
}

/// Loads `assets/config/game.ron`, or the built-in defaults when there is none.
pub fn load_config() -> GameConfig {
    let path = assets_dir().join("config/game.ron");
    let (cfg, warning) = GameConfig::load_or_default(&path);
    if let Some(w) = warning {
        eprintln!("warning: {w}");
    }
    cfg
}
