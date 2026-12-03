//! Development helpers, switched on with environment variables:
//!
//! * `CRATERLORDS_AUTOSTART=duel|team|ffa[:human]` starts a session straight away,
//!   with every seat played by the AI unless `:human` is given for the first seat.
//! * `CRATERLORDS_AI_AIM_DELAY=<seconds>` makes AI players hold their aim longer before firing.
//! * `CRATERLORDS_SEED=<n>` picks the battlefield seed for the autostarted session.
//! * `CRATERLORDS_SCREENSHOTS=<dir>` with `CRATERLORDS_SHOT_TIMES=2,10,30` saves a
//!   screenshot at each of those seconds and exits after the last one.

use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};
use craterlords_core::prelude::*;
use craterlords_sim::Authority;

pub struct DevPlugin {
    pub config: GameConfig,
}

#[derive(Resource)]
struct Shots {
    dir: String,
    times: Vec<f32>,
    next: usize,
    exit_at: Option<f32>,
}

impl Plugin for DevPlugin {
    fn build(&self, app: &mut App) {
        if let Ok(spec) = std::env::var("CRATERLORDS_AUTOSTART") {
            let (format, human) = match spec.split_once(':') {
                Some((f, who)) => (f.to_string(), who == "human"),
                None => (spec.clone(), false),
            };
            let format = match format.as_str() {
                "team" => BattleFormat::TeamBattle,
                "ffa" => BattleFormat::FreeForAll,
                _ => BattleFormat::Duel,
            };
            let seed = std::env::var("CRATERLORDS_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or(7);
            let mut setup = SessionSetup::uniform(format, ControllerKind::Ai, seed, &self.config);
            if human {
                setup.players[0].controller = ControllerKind::Human;
                setup.players[0].name = "Player".into();
            }
            let mut config = self.config.clone();
            if let Some(delay) = std::env::var("CRATERLORDS_AI_AIM_DELAY").ok().and_then(|s| s.parse().ok()) {
                config.ai.aim_delay = delay;
            }
            app.add_systems(Startup, move |mut authority: ResMut<Authority>| {
                if let Err(e) = authority.start(config.clone(), setup.clone()) {
                    error!("autostart failed: {e}");
                }
            });
        }
        if let Ok(dir) = std::env::var("CRATERLORDS_SCREENSHOTS") {
            let times: Vec<f32> = std::env::var("CRATERLORDS_SHOT_TIMES")
                .unwrap_or_else(|_| "3".into())
                .split(',')
                .filter_map(|s| s.trim().parse().ok())
                .collect();
            let _ = std::fs::create_dir_all(&dir);
            app.insert_resource(Shots { dir, times, next: 0, exit_at: None }).add_systems(Update, take_shots);
        }
    }
}

fn take_shots(mut commands: Commands, mut shots: ResMut<Shots>, time: Res<Time>, mut exit: MessageWriter<AppExit>) {
    let now = time.elapsed_secs();
    if let Some(at) = shots.exit_at {
        if now > at {
            exit.write(AppExit::Success);
        }
        return;
    }
    let Some(&due) = shots.times.get(shots.next) else {
        shots.exit_at = Some(now + 1.0);
        return;
    };
    if now >= due {
        let path = format!("{}/shot_{:02}.png", shots.dir, shots.next);
        commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path));
        shots.next += 1;
    }
}
