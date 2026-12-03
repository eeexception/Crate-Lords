//! The three battle cameras: third-person movement, first-person aiming and the
//! projectile camera that follows a shot and lingers on its consequences. Which one
//! is in use follows from the authoritative state and gameplay events; the camera
//! itself never influences the game.

use crate::{Actions, Screen};
use bevy::pbr::{DistanceFog, FogFalloff};
use bevy::prelude::*;
use craterlords_core::prelude::*;
use craterlords_sim::{Authority, SimEvents};

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<CameraRig>().add_systems(Startup, spawn_camera).add_systems(PostUpdate, update_camera.before(TransformSystems::Propagate));
    }
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum CameraMode {
    #[default]
    Overview,
    Movement,
    Aiming,
    Projectile,
    Aftermath,
}

/// A scripted camera move. Advanced weapons can push their own sequences here; the
/// rig plays the shot until its time is up and then returns to normal behaviour.
#[derive(Clone, Copy, Debug)]
pub struct CameraShot {
    pub eye: Vec3,
    pub look_at: Vec3,
    pub seconds: f32,
}

#[derive(Resource)]
pub struct CameraRig {
    pub mode: CameraMode,
    /// Orbit angle around the tank relative to its heading (0 = straight behind).
    pub orbit_yaw: f32,
    pub orbit_pitch: f32,
    pub distance: f32,
    /// Where the action is: the last impact or explosion.
    pub focus: Vec3,
    pub cinematic: Vec<CameraShot>,
    turn: u32,
    eye: Vec3,
    look: Vec3,
    chase_dir: Vec3,
}

impl Default for CameraRig {
    fn default() -> Self {
        Self {
            mode: CameraMode::Overview,
            orbit_yaw: 0.0,
            orbit_pitch: 0.42,
            distance: 13.0,
            focus: Vec3::ZERO,
            cinematic: Vec::new(),
            turn: 0,
            eye: Vec3::new(0.0, 40.0, 60.0),
            look: Vec3::ZERO,
            chase_dir: Vec3::NEG_Z,
        }
    }
}

#[derive(Component)]
pub struct MainCamera;

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        MainCamera,
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection { fov: 65f32.to_radians(), near: 0.15, far: 900.0, ..default() }),
        Transform::from_xyz(0.0, 40.0, 60.0).looking_at(Vec3::ZERO, Vec3::Y),
        DistanceFog {
            color: Color::srgb(0.60, 0.76, 0.92),
            falloff: FogFalloff::Linear { start: 140.0, end: 420.0 },
            ..default()
        },
    ));
}

fn smooth(current: Vec3, target: Vec3, rate: f32, dt: f32) -> Vec3 {
    current.lerp(target, 1.0 - (-rate * dt).exp())
}

fn update_camera(
    authority: Res<Authority>,
    events: Res<SimEvents>,
    actions: Res<Actions>,
    screen: Res<Screen>,
    time: Res<Time>,
    mut rig: ResMut<CameraRig>,
    mut cameras: Query<&mut Transform, With<MainCamera>>,
) {
    let Ok(mut transform) = cameras.single_mut() else { return };
    let dt = time.delta_secs().min(0.1);
    let t = time.elapsed_secs();

    let Some((session, battle)) = authority.session.as_ref().and_then(|s| s.battle.as_ref().map(|b| (s, b))) else {
        // No battlefield: drift slowly in the sky behind the menus.
        rig.mode = CameraMode::Overview;
        let eye = Vec3::new((t * 0.05).cos() * 60.0, 45.0, (t * 0.05).sin() * 60.0);
        rig.eye = smooth(rig.eye, eye, 2.0, dt);
        rig.look = smooth(rig.look, Vec3::new(0.0, 20.0, 0.0), 2.0, dt);
        *transform = Transform::from_translation(rig.eye).looking_at(rig.look, Vec3::Y);
        return;
    };
    let world = &battle.world;
    let size = world.size().as_vec3();

    for e in &events.events {
        match e {
            GameEvent::ExplosionOccurred { position, .. } | GameEvent::ProjectileImpacted { position, .. } => rig.focus = *position,
            GameEvent::WeaponFired { position, .. } => rig.focus = *position,
            _ => {}
        }
    }
    if battle.turn.number != rig.turn {
        rig.turn = battle.turn.number;
        rig.orbit_yaw = 0.0;
        rig.orbit_pitch = 0.42;
    }

    let tank = battle.active_tank();
    let tcfg = session.config.tanks.get(tank.class);
    let controlling = matches!(battle.turn.phase, TurnPhase::Control | TurnPhase::TracerFlight);
    let mode = if *screen == Screen::Results {
        CameraMode::Overview
    } else if !battle.projectiles.is_empty() {
        CameraMode::Projectile
    } else if !controlling {
        CameraMode::Aftermath
    } else if battle.turn.mode == ControlMode::Aiming {
        CameraMode::Aiming
    } else {
        CameraMode::Movement
    };
    rig.mode = mode;

    // A scripted shot overrides everything else while it lasts.
    if let Some(shot) = rig.cinematic.first_mut() {
        shot.seconds -= dt;
        let (eye, look) = (shot.eye, shot.look_at);
        if shot.seconds <= 0.0 {
            rig.cinematic.remove(0);
        }
        rig.eye = smooth(rig.eye, eye, 6.0, dt);
        rig.look = smooth(rig.look, look, 6.0, dt);
        *transform = Transform::from_translation(rig.eye).looking_at(rig.look, Vec3::Y);
        return;
    }

    match mode {
        CameraMode::Movement => {
            rig.orbit_yaw += actions.look.x;
            rig.orbit_pitch = (rig.orbit_pitch + actions.look.y * -1.0).clamp(-0.15, 1.35);
            rig.distance = (rig.distance - actions.zoom * 1.5).clamp(6.0, 40.0);
            let target = tank.pos + Vec3::Y * 1.8;
            let yaw = tank.yaw() + rig.orbit_yaw;
            let dir = Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-rig.orbit_pitch) * Vec3::Z;
            // Pull the camera in when terrain would block the view.
            let mut dist = rig.distance;
            if let Some(hit) = world.raycast(target, dir, dist + 0.6) {
                dist = (hit.t - 0.6).max(1.5);
            }
            rig.eye = smooth(rig.eye, target + dir * dist, 14.0, dt);
            rig.look = smooth(rig.look, target, 18.0, dt);
            *transform = Transform::from_translation(rig.eye).looking_at(rig.look, Vec3::Y);
        }
        CameraMode::Aiming => {
            let (_, dir) = tank.muzzle(tcfg);
            let eye = tank.sight(tcfg);
            // Snap rather than glide once close: the view is the gun sight.
            rig.eye = if (rig.eye - eye).length() < 1.0 { eye } else { smooth(rig.eye, eye, 16.0, dt) };
            rig.look = rig.eye + dir * 30.0;
            let up = if dir.cross(tank.up()).length() > 0.05 { tank.up() } else { Vec3::Y };
            *transform = Transform::from_translation(rig.eye).looking_to(dir, up);
        }
        CameraMode::Projectile => {
            let p = &battle.projectiles[0];
            let speed = p.vel.length();
            if speed > 3.0 {
                let flat = Vec3::new(p.vel.x, 0.0, p.vel.z).normalize_or_zero();
                if flat != Vec3::ZERO {
                    rig.chase_dir = flat;
                }
            }
            // Behind and above the projectile, further back when it is fast.
            let back = 7.0 + (speed * 0.12).min(6.0);
            let mut eye = p.pos - rig.chase_dir * back + Vec3::Y * (3.5 + (-p.vel.y * 0.08).clamp(-1.5, 4.0));
            if let Some(ground) = world.ground_below(eye.x.floor() as i32, (eye.y + 30.0) as i32, eye.z.floor() as i32) {
                eye.y = eye.y.max(ground as f32 + 1.5);
            }
            rig.eye = smooth(rig.eye, eye, 7.0, dt);
            rig.look = smooth(rig.look, p.pos + p.vel * 0.12, 12.0, dt);
            rig.focus = p.pos;
            *transform = Transform::from_translation(rig.eye).looking_at(rig.look, Vec3::Y);
        }
        CameraMode::Aftermath => {
            // Watch the place of impact; drift towards whatever is still moving most
            // (a falling tank, a tumbling turret) until the world has settled.
            let mut focus = rig.focus;
            let mut fastest = 1.5;
            for tk in &battle.tanks {
                let s = tk.lin_vel.length();
                if s > fastest && tk.pos.y > session.config.rules.kill_height {
                    fastest = s;
                    focus = tk.pos;
                }
            }
            for d in &battle.debris {
                let s = d.lin_vel.length() * 0.6;
                if s > fastest && (d.pos - rig.focus).length() < 40.0 {
                    fastest = s;
                    focus = d.pos;
                }
            }
            let mut away = rig.eye - focus;
            away.y = 0.0;
            let away = if away.length() < 0.5 { -rig.chase_dir } else { away.normalize() };
            let orbit = Quat::from_rotation_y(0.25 * dt) * away;
            let mut eye = focus + orbit * 17.0 + Vec3::Y * 10.0;
            if let Some(ground) = world.ground_below(eye.x.floor() as i32, (eye.y + 30.0) as i32, eye.z.floor() as i32) {
                eye.y = eye.y.max(ground as f32 + 3.0);
            }
            rig.eye = smooth(rig.eye, eye, 2.5, dt);
            rig.look = smooth(rig.look, focus, 6.0, dt);
            *transform = Transform::from_translation(rig.eye).looking_at(rig.look, Vec3::Y);
        }
        CameraMode::Overview => {
            let centre = Vec3::new(size.x * 0.5, 22.0, size.z * 0.5);
            let r = size.x.max(size.z) * 0.75;
            let eye = centre + Vec3::new((t * 0.08).cos() * r, 55.0, (t * 0.08).sin() * r);
            rig.eye = smooth(rig.eye, eye, 1.5, dt);
            rig.look = smooth(rig.look, centre, 2.0, dt);
            *transform = Transform::from_translation(rig.eye).looking_at(rig.look, Vec3::Y);
        }
    }
}
