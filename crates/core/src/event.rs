//! Gameplay events: what the authoritative simulation tells everyone else happened.
//! Cameras, sound, effects and UI react to these; they never decide outcomes.

use crate::ballistics::Wind;
use crate::config::WeaponKind;
use crate::ids::{DebrisId, PlayerId, ProjectileId, TankId};
use crate::session::Winner;
use crate::tank::ComponentKind;
use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum HitTarget {
    Terrain,
    Tank { tank: TankId, component: ComponentKind },
    Debris,
    /// The fuse ran out.
    Timer,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum GameEvent {
    ProcurementConfirmed { player: PlayerId },
    BattleStarted { round: u32, seed: u64 },
    TurnStarted { turn: u32, tank: TankId, player: PlayerId },
    WindChanged { wind: Wind },
    TankMoved { tank: TankId, position: Vec3, distance: f32 },
    WeaponFired { tank: TankId, weapon: WeaponKind, position: Vec3, direction: Vec3 },
    ProjectileSpawned { id: ProjectileId, weapon: WeaponKind, position: Vec3, velocity: Vec3 },
    ProjectileBounced { id: ProjectileId, position: Vec3, speed: f32 },
    ProjectileImpacted { id: ProjectileId, weapon: WeaponKind, position: Vec3, target: HitTarget },
    ProjectileExpired { id: ProjectileId },
    ExplosionOccurred { position: Vec3, radius: f32, secondary: bool },
    TerrainModified { center: Vec3, radius: f32, removed: u32 },
    ComponentDamaged { tank: TankId, component: ComponentKind, amount: f32, remaining: f32 },
    ComponentDestroyed { tank: TankId, component: ComponentKind, critical: bool },
    DebrisSpawned { id: DebrisId, tank: TankId, component: ComponentKind },
    TankIgnited { tank: TankId },
    TankEliminated { tank: TankId, by: Option<PlayerId>, wrecked: bool },
    TurnCompleted { turn: u32, tank: TankId, attacked: bool },
    BattleCompleted { winner: Winner },
    RewardsDistributed { rewards: Vec<(PlayerId, i64)> },
    RoundPrepared { round: u32 },
    SessionCompleted,
}
