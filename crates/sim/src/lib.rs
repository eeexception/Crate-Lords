//! CRATERLORDS simulation host.
//!
//! Runs the authoritative [`Session`] from `craterlords_core` together with rigid-body
//! physics (Avian) on a fixed timestep. It has no rendering, cameras, audio, UI or
//! input code, so the same plugin runs a local game, a dedicated server or a test.
//!
//! Everything outside talks to it through three resources:
//!
//! * [`CommandQueue`] - gameplay commands in, from any kind of player controller.
//! * [`Authority`] - the authoritative session, read-only for everyone else.
//! * [`SimEvents`] - gameplay events out, for presentation.

mod physics;

use bevy::prelude::*;
use craterlords_core::command::Command;
use craterlords_core::prelude::*;

pub use physics::{DebrisBody, TankBody, TerrainChunk};

/// Owner of the authoritative game session.
#[derive(Resource, Default)]
pub struct Authority {
    pub session: Option<Session>,
    /// Changes whenever a new session is started, so derived state can be rebuilt.
    pub generation: u64,
}

impl Authority {
    pub fn start(&mut self, config: GameConfig, setup: SessionSetup) -> Result<(), String> {
        self.session = Some(Session::new(config, setup)?);
        self.generation += 1;
        Ok(())
    }

    /// Replaces the session with a previously saved snapshot.
    pub fn restore(&mut self, session: Session) {
        self.session = Some(session);
        self.generation += 1;
    }

    pub fn stop(&mut self) {
        self.session = None;
        self.generation += 1;
    }

    pub fn battle(&self) -> Option<&Battle> {
        self.session.as_ref().and_then(|s| s.battle.as_ref())
    }
}

/// Commands waiting to be validated and applied on the next simulation step.
/// Local humans, AI players, network peers, replays and tests all push here.
#[derive(Resource, Default)]
pub struct CommandQueue {
    pending: Vec<(PlayerId, Command)>,
}

impl CommandQueue {
    pub fn push(&mut self, player: PlayerId, command: Command) {
        self.pending.push((player, command));
    }
}

/// Gameplay events produced since the end of the previous frame.
#[derive(Resource, Default)]
pub struct SimEvents {
    pub events: Vec<GameEvent>,
    /// Commands the simulation refused, with the reason.
    pub rejections: Vec<(PlayerId, Command, Reject)>,
}

pub struct SimPlugin;

impl Plugin for SimPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(avian3d::PhysicsPlugins::default())
            .insert_resource(Time::<Fixed>::from_hz(60.0))
            .init_resource::<Authority>()
            .init_resource::<CommandQueue>()
            .init_resource::<SimEvents>()
            .init_resource::<physics::PhysicsWorld>()
            .add_systems(
                FixedUpdate,
                (process_commands, step_session, physics::sync_world, physics::drive_tanks).chain(),
            )
            .add_systems(FixedLast, (physics::read_back, publish_events).chain())
            .add_systems(First, clear_events);
    }
}

fn process_commands(mut authority: ResMut<Authority>, mut queue: ResMut<CommandQueue>, mut out: ResMut<SimEvents>) {
    let pending = std::mem::take(&mut queue.pending);
    let Some(session) = authority.session.as_mut() else { return };
    for (player, command) in pending {
        if let Err(reason) = session.submit(player, command) {
            debug!("command {command:?} from {player:?} rejected: {reason}");
            out.rejections.push((player, command, reason));
        }
    }
}

fn step_session(mut authority: ResMut<Authority>, time: Res<Time>) {
    if let Some(session) = authority.session.as_mut() {
        session.step(time.delta_secs());
    }
}

fn publish_events(mut authority: ResMut<Authority>, mut out: ResMut<SimEvents>) {
    if let Some(session) = authority.session.as_mut() {
        out.events.append(&mut session.drain_events());
    }
}

fn clear_events(mut out: ResMut<SimEvents>) {
    out.events.clear();
    out.rejections.clear();
}

/// An app that runs the simulation without any window or renderer. Each call to
/// `app.update()` advances the game by exactly one simulation step.
pub fn headless_app() -> App {
    headless_app_with(|_| {})
}

/// Like [`headless_app`], with a chance to add more plugins (player controllers, say)
/// before the app is made ready to step.
pub fn headless_app_with(configure: impl FnOnce(&mut App)) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, TransformPlugin, SimPlugin));
    app.insert_resource(bevy::time::TimeUpdateStrategy::ManualDuration(std::time::Duration::from_secs_f64(1.0 / 60.0)));
    configure(&mut app);
    app.finish();
    app.cleanup();
    app
}
