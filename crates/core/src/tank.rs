//! Modular tanks: nine individually destructible components, their geometry and the
//! functional consequences of losing them. There is no overall health pool.

use crate::config::{EliminationRule, RulesConfig, TankClass, TankClassConfig, WeaponKind};
use crate::ids::{PlayerId, TankId, TeamId};
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ComponentKind {
    Hull,
    Armour,
    Turret,
    Barrel,
    Engine,
    LeftTrack,
    RightTrack,
    Ammo,
    Fuel,
}

impl ComponentKind {
    pub const ALL: [ComponentKind; 9] = [
        ComponentKind::Hull,
        ComponentKind::Armour,
        ComponentKind::Turret,
        ComponentKind::Barrel,
        ComponentKind::Engine,
        ComponentKind::LeftTrack,
        ComponentKind::RightTrack,
        ComponentKind::Ammo,
        ComponentKind::Fuel,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> &'static str {
        match self {
            ComponentKind::Hull => "Hull",
            ComponentKind::Armour => "Armour",
            ComponentKind::Turret => "Turret",
            ComponentKind::Barrel => "Barrel",
            ComponentKind::Engine => "Engine",
            ComponentKind::LeftTrack => "Left track",
            ComponentKind::RightTrack => "Right track",
            ComponentKind::Ammo => "Ammo store",
            ComponentKind::Fuel => "Fuel tank",
        }
    }

    /// Components shielded by armour while it is intact.
    pub fn is_protected(self) -> bool {
        matches!(self, ComponentKind::Hull | ComponentKind::Engine | ComponentKind::Ammo | ComponentKind::Fuel)
    }

    /// Destroying these counts as a critical hit.
    pub fn is_critical(self) -> bool {
        matches!(self, ComponentKind::Turret | ComponentKind::Ammo)
    }

    /// Components that break off and become loose debris when destroyed.
    pub fn detaches(self) -> bool {
        matches!(
            self,
            ComponentKind::Turret | ComponentKind::Barrel | ComponentKind::LeftTrack | ComponentKind::RightTrack | ComponentKind::Armour
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ComponentState {
    pub hp: f32,
    pub max_hp: f32,
    pub destroyed: bool,
}

impl ComponentState {
    pub fn health_fraction(&self) -> f32 {
        if self.destroyed || self.max_hp <= 0.0 {
            0.0
        } else {
            (self.hp / self.max_hp).clamp(0.0, 1.0)
        }
    }
}

/// An oriented box, used for component hit detection and blast distance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obb {
    pub center: Vec3,
    pub rot: Quat,
    pub half: Vec3,
}

impl Obb {
    pub fn closest_point(&self, p: Vec3) -> Vec3 {
        let local = self.rot.inverse() * (p - self.center);
        self.center + self.rot * local.clamp(-self.half, self.half)
    }

    pub fn distance(&self, p: Vec3) -> f32 {
        (self.closest_point(p) - p).length()
    }

    /// Ray against the box grown by `inflate`. Returns distance and world-space surface normal.
    pub fn ray(&self, origin: Vec3, dir: Vec3, max_t: f32, inflate: f32) -> Option<(f32, Vec3)> {
        let inv = self.rot.inverse();
        let o = inv * (origin - self.center);
        let d = inv * dir;
        let half = self.half + Vec3::splat(inflate);
        let (mut t_min, mut t_max) = (0.0f32, max_t);
        let mut normal = Vec3::ZERO;
        for axis in 0..3 {
            if d[axis].abs() < 1e-9 {
                if o[axis].abs() > half[axis] {
                    return None;
                }
                continue;
            }
            let inv_d = 1.0 / d[axis];
            let mut t1 = (-half[axis] - o[axis]) * inv_d;
            let mut t2 = (half[axis] - o[axis]) * inv_d;
            let mut sign = -1.0;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
                sign = 1.0;
            }
            if t1 > t_min {
                t_min = t1;
                normal = Vec3::ZERO;
                normal[axis] = sign;
            }
            t_max = t_max.min(t2);
            if t_min > t_max {
                return None;
            }
        }
        if normal == Vec3::ZERO {
            // Started inside the box: push back out the way we came.
            normal = -d.normalize_or_zero();
        }
        Some((t_min, self.rot * normal))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DriveInput {
    /// -1 (reverse) to 1 (forward).
    pub throttle: f32,
    /// -1 (right) to 1 (left).
    pub steer: f32,
}

/// What a tank can currently do, derived from its component states.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mobility {
    pub can_move: bool,
    pub speed_factor: f32,
    pub turn_factor: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TankState {
    pub id: TankId,
    pub owner: PlayerId,
    pub team: TeamId,
    pub class: TankClass,
    /// Position in the owner's squad, 0..4.
    pub slot: u8,
    /// Centre of the hull.
    pub pos: Vec3,
    pub rot: Quat,
    pub lin_vel: Vec3,
    pub ang_vel: Vec3,
    pub grounded: bool,
    pub components: [ComponentState; 9],
    /// Turret rotation relative to the hull, radians, positive to the left.
    pub turret_yaw: f32,
    /// Barrel elevation relative to the turret, radians, positive up.
    pub barrel_pitch: f32,
    /// Firing power as a 0..1 fraction of the class maximum.
    pub power: f32,
    pub weapon: WeaponKind,
    pub drive: DriveInput,
    pub burning_turns: u8,
    /// Hull destroyed or ammunition detonated: a physical obstacle, nothing more.
    pub wreck: bool,
    /// Out of the battle according to the elimination rule. Skipped in the turn queue.
    pub eliminated: bool,
}

impl TankState {
    pub fn new(id: TankId, owner: PlayerId, team: TeamId, class: TankClass, slot: u8, cfg: &TankClassConfig, pos: Vec3, yaw: f32) -> Self {
        let hp = &cfg.hp;
        let mk = |v: f32| ComponentState { hp: v, max_hp: v, destroyed: false };
        let pitch = (15.0f32.max(cfg.min_elevation_deg)).to_radians();
        Self {
            id,
            owner,
            team,
            class,
            slot,
            pos,
            rot: Quat::from_rotation_y(yaw),
            lin_vel: Vec3::ZERO,
            ang_vel: Vec3::ZERO,
            grounded: true,
            components: [
                mk(hp.hull),
                mk(hp.armour),
                mk(hp.turret),
                mk(hp.barrel),
                mk(hp.engine),
                mk(hp.track),
                mk(hp.track),
                mk(hp.ammo),
                mk(hp.fuel),
            ],
            turret_yaw: 0.0,
            barrel_pitch: pitch,
            power: 0.6,
            weapon: WeaponKind::Shell,
            drive: DriveInput::default(),
            burning_turns: 0,
            wreck: false,
            eliminated: false,
        }
    }

    pub fn component(&self, kind: ComponentKind) -> &ComponentState {
        &self.components[kind.index()]
    }

    pub fn alive(&self, kind: ComponentKind) -> bool {
        !self.components[kind.index()].destroyed
    }

    pub fn forward(&self) -> Vec3 {
        self.rot * Vec3::NEG_Z
    }

    pub fn up(&self) -> Vec3 {
        self.rot * Vec3::Y
    }

    /// Heading around the vertical axis in radians.
    pub fn yaw(&self) -> f32 {
        let f = self.forward();
        (-f.x).atan2(-f.z)
    }

    /// Loss of firing capability: the turret and barrel must both work.
    pub fn can_fire(&self) -> bool {
        !self.wreck && self.alive(ComponentKind::Turret) && self.alive(ComponentKind::Barrel) && self.alive(ComponentKind::Hull)
    }

    /// Mechanical ability to move under power, ignoring diesel and the per-turn allowance.
    pub fn mobility(&self, rules: &RulesConfig) -> Mobility {
        let none = Mobility { can_move: false, speed_factor: 0.0, turn_factor: 0.0 };
        if self.wreck || !self.alive(ComponentKind::Engine) || !self.alive(ComponentKind::Hull) {
            return none;
        }
        if rules.fuel_tank_loss_disables_movement && !self.alive(ComponentKind::Fuel) {
            return none;
        }
        let left = self.component(ComponentKind::LeftTrack);
        let right = self.component(ComponentKind::RightTrack);
        if left.destroyed && right.destroyed {
            return none;
        }
        // A damaged engine or damaged tracks slow the tank down.
        let engine = 0.4 + 0.6 * self.component(ComponentKind::Engine).health_fraction();
        let mut factor = engine;
        if left.destroyed || right.destroyed {
            factor *= rules.one_track_speed_factor;
        } else {
            factor *= 0.5 + 0.5 * left.health_fraction().min(right.health_fraction());
        }
        Mobility { can_move: true, speed_factor: factor, turn_factor: factor.max(0.35) }
    }

    /// Loss of combat capability under the configured elimination rule.
    pub fn should_be_eliminated(&self, rules: &RulesConfig) -> bool {
        if self.wreck {
            return true;
        }
        match rules.elimination {
            EliminationRule::HullOrAmmoOnly => false,
            EliminationRule::CannotFire => !self.can_fire(),
            EliminationRule::HullAmmoOrHelpless => !self.can_fire() && !self.mobility(rules).can_move,
        }
    }

    /// Component box in the tank's own frame: centre, rotation and half extents.
    pub fn local_box(&self, cfg: &TankClassConfig, kind: ComponentKind) -> (Vec3, Quat, Vec3) {
        component_local_box(cfg, kind, self.turret_yaw, self.barrel_pitch)
    }

    pub fn world_obb(&self, cfg: &TankClassConfig, kind: ComponentKind) -> Obb {
        let (c, r, h) = self.local_box(cfg, kind);
        Obb { center: self.pos + self.rot * c, rot: self.rot * r, half: h }
    }

    /// World position of the muzzle and the direction the barrel points.
    pub fn muzzle(&self, cfg: &TankClassConfig) -> (Vec3, Vec3) {
        let (pivot, rot) = barrel_pivot(cfg, self.turret_yaw, self.barrel_pitch);
        let world_rot = self.rot * rot;
        let dir = world_rot * Vec3::NEG_Z;
        (self.pos + self.rot * pivot + dir * (cfg.barrel_length + 0.25), dir)
    }

    /// Point the aiming camera sits at: just above the base of the barrel.
    pub fn sight(&self, cfg: &TankClassConfig) -> Vec3 {
        let (pivot, rot) = barrel_pivot(cfg, self.turret_yaw, self.barrel_pitch);
        self.pos + self.rot * (pivot + rot * Vec3::new(0.0, 0.45, 0.2))
    }

    /// Turret yaw and barrel pitch (unclamped) that make the barrel point along a world direction.
    pub fn aim_for_direction(&self, dir: Vec3) -> (f32, f32) {
        let local = self.rot.inverse() * dir.normalize_or_zero();
        let yaw = (-local.x).atan2(-local.z);
        let pitch = local.y.clamp(-1.0, 1.0).asin();
        (yaw, pitch)
    }

    /// Total remaining hit points over all components, for scoring and AI target choice.
    pub fn total_health_fraction(&self) -> f32 {
        let (hp, max) = self.components.iter().fold((0.0, 0.0), |(h, m), c| (h + if c.destroyed { 0.0 } else { c.hp }, m + c.max_hp));
        if max > 0.0 {
            hp / max
        } else {
            0.0
        }
    }
}

fn turret_center(cfg: &TankClassConfig) -> (Vec3, Vec3) {
    let [hx, hy, hz] = cfg.hull_half_extents;
    let half = Vec3::new(hx * 0.58, hy * 0.75, hz * 0.42);
    (Vec3::new(0.0, hy + half.y, hz * 0.1), half)
}

/// Barrel pivot in the tank frame and the barrel's rotation relative to the tank.
fn barrel_pivot(cfg: &TankClassConfig, turret_yaw: f32, barrel_pitch: f32) -> (Vec3, Quat) {
    let (tc, th) = turret_center(cfg);
    let yaw = Quat::from_rotation_y(turret_yaw);
    let pivot = tc + yaw * Vec3::new(0.0, 0.0, -th.z);
    (pivot, yaw * Quat::from_rotation_x(barrel_pitch))
}

/// Component geometry in the tank frame (forward is -Z, up is +Y, right is +X).
pub fn component_local_box(cfg: &TankClassConfig, kind: ComponentKind, turret_yaw: f32, barrel_pitch: f32) -> (Vec3, Quat, Vec3) {
    let [hx, hy, hz] = cfg.hull_half_extents;
    let ride = cfg.ride_height;
    let track_w = 0.28;
    match kind {
        ComponentKind::Hull => (Vec3::ZERO, Quat::IDENTITY, Vec3::new(hx, hy, hz)),
        ComponentKind::Armour => (Vec3::ZERO, Quat::IDENTITY, Vec3::new(hx + 0.1, hy + 0.1, hz + 0.1)),
        ComponentKind::Turret => {
            let (c, h) = turret_center(cfg);
            (c, Quat::from_rotation_y(turret_yaw), h)
        }
        ComponentKind::Barrel => {
            let (pivot, rot) = barrel_pivot(cfg, turret_yaw, barrel_pitch);
            let half_len = cfg.barrel_length * 0.5;
            (pivot + rot * Vec3::new(0.0, 0.0, -half_len), rot, Vec3::new(0.13, 0.13, half_len))
        }
        ComponentKind::Engine => (Vec3::new(0.0, 0.0, hz * 0.6), Quat::IDENTITY, Vec3::new(hx * 0.6, hy * 0.7, hz * 0.28)),
        ComponentKind::LeftTrack | ComponentKind::RightTrack => {
            let side = if kind == ComponentKind::LeftTrack { -1.0 } else { 1.0 };
            let half_h = (ride + hy * 0.6) * 0.5;
            (
                Vec3::new(side * (hx + track_w), -hy - ride + half_h, 0.0),
                Quat::IDENTITY,
                Vec3::new(track_w, half_h, hz + 0.35),
            )
        }
        ComponentKind::Ammo => (Vec3::new(-hx * 0.3, 0.0, -hz * 0.35), Quat::IDENTITY, Vec3::new(hx * 0.4, hy * 0.6, hz * 0.25)),
        ComponentKind::Fuel => (Vec3::new(hx * 0.45, 0.0, hz * 0.05), Quat::IDENTITY, Vec3::new(hx * 0.3, hy * 0.6, hz * 0.22)),
    }
}

/// Height of the hull centre above the ground when the tank rests on its tracks.
pub fn rest_height(cfg: &TankClassConfig) -> f32 {
    cfg.ride_height + cfg.hull_half_extents[1]
}
