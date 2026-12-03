//! Physics integration: keeps rigid bodies and terrain colliders in step with the
//! authoritative battle state, applies track forces, and reports motion back.

use crate::Authority;
use avian3d::prelude::*;
use bevy::prelude::*;
use craterlords_core::prelude::*;
use craterlords_core::tank::{component_local_box, ComponentKind as CK};
use std::collections::{HashMap, HashSet};

/// The rigid body of a tank, alive or wrecked.
#[derive(Component)]
pub struct TankBody {
    pub id: TankId,
    pub grounded: bool,
    mass: f32,
    /// Inverse of the principal moments of inertia in the body frame.
    inv_inertia: Vec3,
}

/// A loose component lying on the battlefield.
#[derive(Component)]
pub struct DebrisBody(pub DebrisId);

/// Static collider of one terrain chunk.
#[derive(Component)]
pub struct TerrainChunk(pub usize);

/// Density of loose parts in kg per cubic metre. Mass and inertia both follow from the
/// collider, so they always fit together.
const DEBRIS_DENSITY: f32 = 700.0;

fn debris_mass(half: Vec3) -> f32 {
    (8.0 * half.x * half.y * half.z * DEBRIS_DENSITY).max(20.0)
}
const TRACK_WIDTH: f32 = 0.28;

#[derive(Resource, Default)]
pub(crate) struct PhysicsWorld {
    /// Session generation and round the bodies were built for.
    key: Option<(u64, u32)>,
    chunk_versions: Vec<u32>,
    chunk_entities: Vec<Option<Entity>>,
    tanks: HashMap<TankId, Entity>,
    debris: HashMap<DebrisId, Entity>,
    /// Tanks that fell out of the world and no longer have a body.
    lost: HashSet<TankId>,
}

impl PhysicsWorld {
    fn clear(&mut self, commands: &mut Commands) {
        for e in self.chunk_entities.drain(..).flatten() {
            commands.entity(e).despawn();
        }
        for (_, e) in self.tanks.drain() {
            commands.entity(e).despawn();
        }
        for (_, e) in self.debris.drain() {
            commands.entity(e).despawn();
        }
        self.chunk_versions.clear();
        self.lost.clear();
        self.key = None;
    }
}

fn box_inverse_inertia(mass: f32, full: Vec3) -> Vec3 {
    let (x2, y2, z2) = (full.x * full.x, full.y * full.y, full.z * full.z);
    let k = mass / 12.0;
    Vec3::new(1.0 / (k * (y2 + z2)), 1.0 / (k * (x2 + z2)), 1.0 / (k * (x2 + y2)))
}

/// Size of the box used as the hull collider: the hull widened to cover the tracks.
fn hull_collider_size(tcfg: &TankClassConfig) -> Vec3 {
    let [hx, hy, hz] = tcfg.hull_half_extents;
    Vec3::new(2.0 * (hx + 2.0 * TRACK_WIDTH), 2.0 * hy, 2.0 * hz + 0.5)
}

/// Creates, updates and removes bodies and colliders so they match the battle.
pub(crate) fn sync_world(mut commands: Commands, authority: Res<Authority>, mut pw: ResMut<PhysicsWorld>) {
    let Some(session) = authority.session.as_ref() else {
        if pw.key.is_some() {
            pw.clear(&mut commands);
        }
        return;
    };
    let Some(battle) = session.battle.as_ref() else {
        if pw.key.is_some() {
            pw.clear(&mut commands);
        }
        return;
    };
    let key = (authority.generation, session.round);
    if pw.key != Some(key) {
        pw.clear(&mut commands);
        pw.key = Some(key);
        commands.insert_resource(Gravity(Vec3::NEG_Y * session.config.rules.gravity));
    }

    // Terrain: rebuild only the chunks whose voxel data changed.
    let world = &battle.world;
    let n = world.chunk_count();
    if pw.chunk_versions.len() != n {
        pw.chunk_versions = vec![u32::MAX; n];
        pw.chunk_entities = vec![None; n];
    }
    for i in 0..n {
        let version = world.chunk_version(i);
        if pw.chunk_versions[i] == version {
            continue;
        }
        pw.chunk_versions[i] = version;
        if let Some(e) = pw.chunk_entities[i].take() {
            commands.entity(e).despawn();
        }
        if world.chunk_is_empty(i) {
            continue;
        }
        let origin = world.chunk_origin(i);
        let mut coords = Vec::new();
        for y in 0..CHUNK {
            for z in 0..CHUNK {
                for x in 0..CHUNK {
                    if world.is_solid(origin.x + x, origin.y + y, origin.z + z) {
                        coords.push(IVec3::new(x, y, z));
                    }
                }
            }
        }
        let e = commands
            .spawn((TerrainChunk(i), RigidBody::Static, Collider::voxels(Vec3::ONE, &coords), Transform::from_translation(origin.as_vec3())))
            .id();
        pw.chunk_entities[i] = Some(e);
    }

    // Tanks: one dynamic body each, kept for wrecks too so they remain obstacles.
    for t in &battle.tanks {
        if pw.tanks.contains_key(&t.id) || pw.lost.contains(&t.id) {
            continue;
        }
        let tcfg = session.config.tanks.get(t.class);
        let hull = hull_collider_size(tcfg);
        let (turret_pos, _, turret_half) = component_local_box(tcfg, CK::Turret, 0.0, 0.0);
        let collider = Collider::compound(vec![
            (Vec3::ZERO, Quat::IDENTITY, Collider::cuboid(hull.x, hull.y, hull.z)),
            (turret_pos, Quat::IDENTITY, Collider::cuboid(turret_half.x * 2.0, turret_half.y * 2.0, turret_half.z * 2.0)),
        ]);
        let inertia_box = Vec3::new(hull.x, hull.y + tcfg.ride_height, hull.z);
        let inv_inertia = box_inverse_inertia(tcfg.mass, inertia_box);
        let e = commands
            .spawn((
                TankBody { id: t.id, grounded: false, mass: tcfg.mass, inv_inertia },
                RigidBody::Dynamic,
                collider,
                Mass(tcfg.mass),
                AngularInertia::new(Vec3::ONE / inv_inertia),
                CenterOfMass::new(0.0, 0.0, 0.0),
                (NoAutoMass, NoAutoAngularInertia, NoAutoCenterOfMass),
                LinearVelocity(t.lin_vel),
                AngularVelocity(t.ang_vel),
                LinearDamping(session.config.physics.linear_damping),
                AngularDamping(session.config.physics.angular_damping),
                Friction::new(0.6),
                Restitution::new(0.05),
                (SleepingDisabled, MaxLinearSpeed(90.0), MaxAngularSpeed(12.0)),
                Transform::from_translation(t.pos).with_rotation(t.rot),
            ))
            .id();
        pw.tanks.insert(t.id, e);
    }

    // Debris: spawn bodies for new pieces, drop bodies of pieces the rules removed.
    let live: HashSet<DebrisId> = battle.debris.iter().map(|d| d.id).collect();
    let stale: Vec<DebrisId> = pw.debris.keys().filter(|id| !live.contains(id)).copied().collect();
    for id in stale {
        if let Some(e) = pw.debris.remove(&id) {
            commands.entity(e).despawn();
        }
    }
    for d in &battle.debris {
        if pw.debris.contains_key(&d.id) {
            continue;
        }
        let e = commands
            .spawn((
                DebrisBody(d.id),
                RigidBody::Dynamic,
                Collider::cuboid(d.half.x * 2.0, d.half.y * 2.0, d.half.z * 2.0),
                ColliderDensity(DEBRIS_DENSITY),
                MaxLinearSpeed(60.0),
                MaxAngularSpeed(25.0),
                LinearVelocity(d.lin_vel),
                AngularVelocity(d.ang_vel),
                LinearDamping(0.1),
                AngularDamping(0.4),
                Friction::new(0.8),
                Restitution::new(0.2),
                Transform::from_translation(d.pos).with_rotation(d.rot),
            ))
            .id();
        pw.debris.insert(d.id, e);
    }
}

/// Applies explosion impulses, the suspension and the drive forces of every tank.
pub(crate) fn drive_tanks(
    mut authority: ResMut<Authority>,
    pw: Res<PhysicsWorld>,
    time: Res<Time>,
    mut tanks: Query<(&mut TankBody, &mut LinearVelocity, &mut AngularVelocity), Without<DebrisBody>>,
    mut debris: Query<(&mut LinearVelocity, &mut AngularVelocity), With<DebrisBody>>,
) {
    let Some(session) = authority.session.as_mut() else { return };
    let requests = session.take_physics_requests();
    let Some(battle) = session.battle.as_ref() else { return };
    let cfg = &session.config;
    let dt = time.delta_secs();

    for request in requests {
        let PhysicsRequest::Impulse { body, impulse, point } = request;
        match body {
            BodyRef::Tank(id) => {
                let Some(Ok((body, mut lv, mut av))) = pw.tanks.get(&id).map(|e| tanks.get_mut(*e)) else { continue };
                let t = battle.tank(id);
                let dv = impulse / body.mass;
                let torque = (point - t.pos).cross(impulse);
                let dw = t.rot * ((t.rot.inverse() * torque) * body.inv_inertia);
                if dv.is_finite() && dw.is_finite() {
                    lv.0 += dv;
                    av.0 = (av.0 + dw).clamp_length_max(10.0);
                }
            }
            BodyRef::Debris(id) => {
                let Some(Ok((mut lv, mut av))) = pw.debris.get(&id).map(|e| debris.get_mut(*e)) else { continue };
                let mass = battle.debris.iter().find(|d| d.id == id).map_or(200.0, |d| debris_mass(d.half));
                // The rules send a fraction of the tank impulse; scale it to the part's weight.
                let dv = (impulse * 8.0 / mass).clamp_length_max(14.0);
                if dv.is_finite() {
                    lv.0 = (lv.0 + dv).clamp_length_max(25.0);
                    av.0 = (av.0 + Vec3::new(dv.z, 0.0, -dv.x) * 0.4).clamp_length_max(15.0);
                }
            }
        }
    }

    for (mut body, mut lv, mut av) in &mut tanks {
        let t = battle.tank(body.id);
        let tcfg = cfg.tanks.get(t.class);
        let cmd = battle.drive_command(cfg, &session.players, t.id);
        let out = track_forces(&battle.world, cfg, tcfg, t.pos, t.rot, lv.0, av.0, cmd, dt, body.inv_inertia);
        if out.0.is_finite() && out.1.is_finite() {
            lv.0 += out.0;
            av.0 += out.1;
        }
        body.grounded = out.2;
    }
}

/// Suspension and track friction for one tank over one step.
///
/// Three support points under each track cast a ray down through the voxel grid.
/// Each one in reach of the ground pushes the hull up like a damped spring and grips
/// the ground: it tries to match the speed the track should have there (zero when
/// braking), limited by friction. Returns the change in linear and angular velocity
/// and whether any point touches the ground.
#[allow(clippy::too_many_arguments)]
fn track_forces(
    world: &VoxelWorld,
    cfg: &GameConfig,
    tcfg: &TankClassConfig,
    pos: Vec3,
    rot: Quat,
    vel: Vec3,
    ang: Vec3,
    cmd: DriveCommand,
    dt: f32,
    inv_inertia: Vec3,
) -> (Vec3, Vec3, bool) {
    let phys = &cfg.physics;
    let g = cfg.rules.gravity;
    let m = tcfg.mass;
    let [hx, hy, hz] = tcfg.hull_half_extents;
    let (up, fwd) = (rot * Vec3::Y, rot * Vec3::NEG_Z);
    let points = 6.0;
    let share = m / points;
    let sag = phys.suspension_sag.max(0.02);
    let stiffness = m * g / (points * sag);
    let damping = 2.0 * phys.suspension_damping * (stiffness * share).sqrt();
    let rest = tcfg.ride_height + sag;
    let probe = 0.6;
    let gravity_in_plane = {
        let gv = Vec3::NEG_Y * g;
        gv - up * gv.dot(up)
    };
    let driving = cmd.forward_speed != 0.0 || cmd.yaw_rate != 0.0;
    let grip = cmd.brake || driving;

    let (mut force, mut torque, mut contacts) = (Vec3::ZERO, Vec3::ZERO, 0);
    for side in [-1.0f32, 1.0] {
        for along in [-1.0f32, 0.0, 1.0] {
            let r = rot * Vec3::new(side * (hx + TRACK_WIDTH), -hy, along * (hz + 0.2));
            let Some(hit) = world.raycast(pos + r + up * probe, -up, rest + probe) else { continue };
            let dist = hit.t - probe;
            let compression = (rest - dist).clamp(0.0, rest + 0.3);
            let normal_force = (stiffness * compression - damping * (vel + ang.cross(r)).dot(up)).max(0.0);
            if normal_force <= 0.0 {
                continue;
            }
            contacts += 1;
            let rc = r - up * dist;
            let mut tangent = Vec3::ZERO;
            if grip {
                let ground_vel = vel + ang.cross(rc);
                let target = fwd * cmd.forward_speed + (up * cmd.yaw_rate).cross(rc);
                let mut err = target - ground_vel;
                err -= up * err.dot(up);
                let stiff = 0.35 / dt;
                let along_gain = if driving { phys.drive_response.min(stiff) } else { stiff };
                let e_long = fwd * err.dot(fwd);
                let e_lat = err - e_long;
                tangent = (e_long * along_gain + e_lat * stiff) * share - gravity_in_plane * share;
                tangent = tangent.clamp_length_max(phys.track_friction * normal_force);
            }
            force += up * normal_force + tangent;
            torque += r.cross(up * normal_force) + rc.cross(tangent);
        }
    }
    let dv = force * dt / m;
    let dw = rot * ((rot.inverse() * (torque * dt)) * inv_inertia);
    (dv, dw, contacts > 0)
}

/// After the physics step: hand the new body states to the rules.
pub(crate) fn read_back(
    mut commands: Commands,
    mut authority: ResMut<Authority>,
    mut pw: ResMut<PhysicsWorld>,
    time: Res<Time>,
    tanks: Query<(Entity, &TankBody, &Position, &Rotation, &LinearVelocity, &AngularVelocity)>,
    debris: Query<(&DebrisBody, &Position, &Rotation, &LinearVelocity, &AngularVelocity)>,
) {
    let Some(session) = authority.session.as_mut() else { return };
    if session.battle.is_none() || pw.key.is_none() {
        return;
    }
    let floor = session.config.rules.kill_height - 30.0;
    let mut updates = Vec::with_capacity(tanks.iter().len() + debris.iter().len());
    for (entity, body, pos, rot, lv, av) in &tanks {
        updates.push(BodyUpdate { body: BodyRef::Tank(body.id), pos: pos.0, rot: rot.0, lin_vel: lv.0, ang_vel: av.0, grounded: body.grounded });
        if pos.0.y < floor {
            // Fell out of the world: no need to simulate it any further.
            commands.entity(entity).despawn();
            pw.tanks.remove(&body.id);
            pw.lost.insert(body.id);
        }
    }
    for (body, pos, rot, lv, av) in &debris {
        updates.push(BodyUpdate { body: BodyRef::Debris(body.0), pos: pos.0, rot: rot.0, lin_vel: lv.0, ang_vel: av.0, grounded: false });
    }
    session.apply_physics(time.delta_secs(), &updates);
}
