//! Projectile motion. The same fixed-step integration is used by the authoritative
//! simulation and by AI players working out a firing solution.

use crate::config::{CollisionResponse, WeaponKind};
use crate::ids::{PlayerId, ProjectileId, TankId};
use crate::voxel::VoxelWorld;
use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Global horizontal wind for one turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Wind {
    /// Direction the wind blows towards, radians in the XZ plane (0 = +X).
    pub direction: f32,
    pub strength: f32,
}

impl Wind {
    pub fn vector(&self) -> Vec3 {
        Vec3::new(self.direction.cos(), 0.0, self.direction.sin()) * self.strength
    }
}

/// Constant acceleration acting on a projectile: gravity plus the push of the wind.
pub fn acceleration(gravity: f32, gravity_scale: f32, wind: Wind, wind_sensitivity: f32) -> Vec3 {
    Vec3::new(0.0, -gravity * gravity_scale, 0.0) + wind.vector() * wind_sensitivity
}

/// One semi-implicit Euler step. Returns the new position and velocity.
pub fn integrate(pos: Vec3, vel: Vec3, accel: Vec3, dt: f32) -> (Vec3, Vec3) {
    let v = vel + accel * dt;
    (pos + v * dt, v)
}

/// Launch velocity that carries a projectile from `from` to `to` in `steps` simulation
/// steps under constant acceleration. Exact for the integrator above.
pub fn launch_velocity(from: Vec3, to: Vec3, accel: Vec3, steps: u32, dt: f32) -> Vec3 {
    let n = steps.max(1) as f32;
    // p(n) = p0 + v0*n*dt + a*dt^2*n(n+1)/2
    (to - from - accel * dt * dt * n * (n + 1.0) * 0.5) / (n * dt)
}

/// Flies a projectile over the terrain alone and reports where it first touches ground.
pub fn trace_terrain(world: &VoxelWorld, start: Vec3, vel: Vec3, accel: Vec3, dt: f32, max_time: f32) -> Option<(Vec3, f32)> {
    let (mut p, mut v) = (start, vel);
    let steps = (max_time / dt) as u32;
    let size = world.size().as_vec3();
    for i in 0..steps {
        let (np, nv) = integrate(p, v, accel, dt);
        let seg = np - p;
        let len = seg.length();
        if let Some(hit) = world.raycast(p, seg, len) {
            return Some((p + seg / len.max(1e-6) * hit.t, i as f32 * dt));
        }
        p = np;
        v = nv;
        if p.y < -8.0 || p.x < -64.0 || p.z < -64.0 || p.x > size.x + 64.0 || p.z > size.z + 64.0 {
            return None;
        }
    }
    None
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectileState {
    pub id: ProjectileId,
    pub weapon: WeaponKind,
    pub owner_tank: TankId,
    pub owner_player: PlayerId,
    pub pos: Vec3,
    pub vel: Vec3,
    pub age: f32,
    pub bounces: u32,
    /// Lying still on the ground waiting for its fuse.
    pub resting: bool,
}

/// What a moving projectile ran into during one step.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub t: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// Velocity after a bounce: the part along the normal is reflected and damped by
/// `restitution`, the part along the surface loses `friction`. Slow contacts stop
/// bouncing and turn into rolling.
pub fn bounce(vel: Vec3, normal: Vec3, response: CollisionResponse) -> Vec3 {
    let (restitution, friction) = match response {
        CollisionResponse::Bounce { restitution, friction, .. } => (restitution, friction),
        CollisionResponse::Explode => (0.0, 1.0),
    };
    let vn = vel.dot(normal);
    if vn >= 0.0 {
        return vel;
    }
    let tangent = vel - normal * vn;
    let mut out_n = -vn * restitution;
    if out_n < 1.2 {
        out_n = 0.0;
    }
    tangent * (1.0 - friction).clamp(0.0, 1.0) + normal * out_n
}
