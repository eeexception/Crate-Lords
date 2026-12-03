//! CRATERLORDS core: the authoritative game rules and game state.
//!
//! This crate is pure Rust. It knows nothing about rendering, input devices, audio,
//! windows, networking or the physics engine. Everything here is deterministic given
//! the same seed and the same sequence of commands and rigid-body updates.
//!
//! The host (see `craterlords_sim`) drives a [`session::Session`] like this each fixed tick:
//!
//! 1. `session.submit(player, command)` for every queued command.
//! 2. `session.step(dt)` - timers, projectiles, explosions, damage.
//! 3. Apply `session.take_physics_requests()` and the drive commands to the rigid bodies,
//!    then step the physics engine.
//! 4. `session.apply_physics(dt, &updates)` - poses come back, movement is paid for,
//!    the turn advances.
//! 5. `session.drain_events()` goes to whoever presents the game.

pub mod ballistics;
pub mod battle;
pub mod command;
pub mod config;
pub mod economy;
pub mod event;
pub mod ids;
pub mod mesh;
pub mod rng;
pub mod session;
pub mod tank;
pub mod turn;
pub mod voxel;
pub mod worldgen;

pub use glam;

pub mod prelude {
    pub use crate::ballistics::{ProjectileState, Wind};
    pub use crate::battle::{Battle, BodyRef, BodyUpdate, DebrisState, DriveCommand, PhysicsRequest};
    pub use crate::command::{Command, ControlMode, Reject, ShopItem};
    pub use crate::config::*;
    pub use crate::economy::{Inventory, PlayerState, ProcurementDraft};
    pub use crate::event::{GameEvent, HitTarget};
    pub use crate::ids::*;
    pub use crate::rng::Rng64;
    pub use crate::session::{
        BattleFormat, BattleResults, ControllerKind, GameMode, Phase, PlayerSetup, Session, SessionSetup, Winner,
    };
    pub use crate::tank::{ComponentKind, ComponentState, Obb, TankState};
    pub use crate::turn::{TurnPhase, TurnState};
    pub use crate::voxel::{Material, VoxelWorld, CHUNK};
}
