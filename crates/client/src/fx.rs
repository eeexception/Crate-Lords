//! Visual and audio effects. They are triggered by gameplay events and by looking at
//! the authoritative state; they are decoration and never feed back into the game.

use crate::camera::MainCamera;
use crate::{local_human, ClientSettings, LocalView};
use bevy::audio::Volume;
use bevy::prelude::*;
use craterlords_core::mesh::material_color;
use craterlords_core::voxel::Material;
use craterlords_core::prelude::*;
use craterlords_sim::{Authority, SimEvents};

pub struct FxPlugin;

impl Plugin for FxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, setup).add_systems(Update, (react_to_events, ambient_effects, update_particles, update_flashes, engine_sound));
    }
}

#[derive(Component)]
struct Particle {
    vel: Vec3,
    life: f32,
    max_life: f32,
    gravity: f32,
    size: f32,
    grow: f32,
}

#[derive(Component)]
struct Flash {
    life: f32,
    max_life: f32,
    radius: f32,
}

#[derive(Component)]
struct EngineLoop;

#[derive(Clone, Copy)]
enum Look {
    Fire = 0,
    Ember = 1,
    Smoke = 2,
    Dust = 3,
    Dirt = 4,
    Stone = 5,
    Spark = 6,
    Trail = 7,
}

#[derive(Resource)]
struct FxAssets {
    cube: Handle<Mesh>,
    sphere: Handle<Mesh>,
    looks: Vec<Handle<StandardMaterial>>,
    flash: Handle<StandardMaterial>,
    shot: Handle<AudioSource>,
    tracer: Handle<AudioSource>,
    explosion: Handle<AudioSource>,
    explosion_big: Handle<AudioSource>,
    bounce: Handle<AudioSource>,
    impact: Handle<AudioSource>,
    breaking: Handle<AudioSource>,
    turn: Handle<AudioSource>,
    victory: Handle<AudioSource>,
    defeat: Handle<AudioSource>,
    rng: Rng64,
    timer: f32,
}

fn setup(mut commands: Commands, assets: Res<AssetServer>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mut solid = |c: [f32; 3], emissive: f32| {
        materials.add(StandardMaterial {
            base_color: Color::linear_rgb(c[0], c[1], c[2]),
            emissive: LinearRgba::rgb(c[0] * emissive, c[1] * emissive, c[2] * emissive),
            perceptual_roughness: 1.0,
            ..default()
        })
    };
    let dirt = material_color(Material::Dirt);
    let stone = material_color(Material::Stone);
    let looks = vec![
        solid([1.0, 0.45, 0.08], 14.0),
        solid([1.0, 0.18, 0.03], 6.0),
        solid([0.07, 0.07, 0.08], 0.0),
        solid([0.55, 0.48, 0.38], 0.0),
        solid(dirt, 0.0),
        solid(stone, 0.0),
        solid([1.0, 0.85, 0.4], 20.0),
        solid([0.5, 1.0, 0.4], 12.0),
    ];
    let flash = materials.add(StandardMaterial {
        base_color: Color::srgba(1.0, 0.8, 0.4, 0.35),
        emissive: LinearRgba::rgb(40.0, 22.0, 6.0),
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        ..default()
    });
    let engine: Handle<AudioSource> = assets.load("audio/engine.wav");
    commands.spawn((EngineLoop, AudioPlayer::new(engine), PlaybackSettings::LOOP.with_volume(Volume::Linear(0.0))));
    commands.insert_resource(FxAssets {
        cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        sphere: meshes.add(Sphere::new(1.0).mesh().ico(3).unwrap()),
        looks,
        flash,
        shot: assets.load("audio/shot.wav"),
        tracer: assets.load("audio/tracer.wav"),
        explosion: assets.load("audio/explosion.wav"),
        explosion_big: assets.load("audio/explosion_big.wav"),
        bounce: assets.load("audio/bounce.wav"),
        impact: assets.load("audio/impact.wav"),
        breaking: assets.load("audio/break.wav"),
        turn: assets.load("audio/turn.wav"),
        victory: assets.load("audio/victory.wav"),
        defeat: assets.load("audio/defeat.wav"),
        rng: Rng64::new(0xF00D),
        timer: 0.0,
    });
}

/// Helper that spawns particles while respecting the configured budget.
struct Emitter<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    fx: &'a mut FxAssets,
    budget: usize,
    scale: f32,
}

impl Emitter<'_, '_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn burst(&mut self, look: Look, count: usize, at: Vec3, spread: f32, speed: (f32, f32), up: f32, life: (f32, f32), size: (f32, f32), gravity: f32, grow: f32) {
        let n = ((count as f32 * self.scale).ceil() as usize).min(self.budget);
        self.budget -= n;
        for _ in 0..n {
            let r = &mut self.fx.rng;
            let dir = Vec3::new(r.range(-1.0, 1.0), r.range(-0.3, 1.0), r.range(-1.0, 1.0)).normalize_or_zero();
            let vel = dir * r.range(speed.0, speed.1) + Vec3::Y * up;
            let pos = at + Vec3::new(r.range(-1.0, 1.0), r.range(-1.0, 1.0), r.range(-1.0, 1.0)) * spread;
            let l = r.range(life.0, life.1);
            let s = r.range(size.0, size.1);
            let rot = Quat::from_euler(EulerRot::XYZ, r.range(0.0, 3.0), r.range(0.0, 3.0), r.range(0.0, 3.0));
            self.commands.spawn((
                Particle { vel, life: l, max_life: l, gravity, size: s, grow },
                Mesh3d(self.fx.cube.clone()),
                MeshMaterial3d(self.fx.looks[look as usize].clone()),
                Transform { translation: pos, rotation: rot, scale: Vec3::splat(s) },
            ));
        }
    }
}

fn play(commands: &mut Commands, sound: &Handle<AudioSource>, volume: f32) {
    if volume > 0.01 {
        commands.spawn((AudioPlayer::new(sound.clone()), PlaybackSettings::DESPAWN.with_volume(Volume::Linear(volume.min(1.5)))));
    }
}

#[allow(clippy::too_many_arguments)]
fn react_to_events(
    mut commands: Commands,
    events: Res<SimEvents>,
    authority: Res<Authority>,
    settings: Res<ClientSettings>,
    mut fx: ResMut<FxAssets>,
    mut view: ResMut<LocalView>,
    particles: Query<(), With<Particle>>,
    cameras: Query<&Transform, With<MainCamera>>,
) {
    if events.events.is_empty() {
        return;
    }
    let Some(session) = authority.session.as_ref() else { return };
    let listener = cameras.single().map(|t| t.translation).unwrap_or_default();
    let loud = |at: Vec3| settings.volume * (45.0 / (45.0 + (at - listener).length()));
    let budget = settings.max_particles.saturating_sub(particles.iter().len());
    let fx = &mut *fx;
    let handles = (
        fx.shot.clone(),
        fx.tracer.clone(),
        fx.explosion.clone(),
        fx.explosion_big.clone(),
        fx.bounce.clone(),
        fx.impact.clone(),
        fx.breaking.clone(),
        fx.turn.clone(),
        fx.victory.clone(),
        fx.defeat.clone(),
    );
    let (flash_mat, sphere) = (fx.flash.clone(), fx.sphere.clone());
    let mut sounds: Vec<(Handle<AudioSource>, f32)> = Vec::new();
    let mut flashes: Vec<(Vec3, f32)> = Vec::new();
    {
        let mut emit = Emitter { commands: &mut commands, fx, budget, scale: settings.effects.clamp(0.0, 1.0) };
        let tank_label = |id: TankId| {
            session
                .battle
                .as_ref()
                .map(|b| {
                    let t = b.tank(id);
                    format!("{}'s {}", session.player(t.owner).name, session.config.tanks.get(t.class).name)
                })
                .unwrap_or_default()
        };
        for e in &events.events {
            match e {
                GameEvent::WeaponFired { weapon, position, direction, .. } => {
                    sounds.push((if *weapon == WeaponKind::Tracer { handles.1.clone() } else { handles.0.clone() }, loud(*position)));
                    emit.burst(Look::Fire, 8, *position + *direction * 0.3, 0.1, (1.0, 4.0), 0.5, (0.1, 0.25), (0.15, 0.4), 0.0, -1.0);
                    emit.burst(Look::Smoke, 5, *position, 0.15, (0.5, 2.0), 1.0, (0.5, 1.0), (0.12, 0.28), -0.5, 0.6);
                }
                GameEvent::ExplosionOccurred { position, radius, secondary } => {
                    let big = *secondary || *radius > 5.0;
                    sounds.push((if big { handles.3.clone() } else { handles.2.clone() }, loud(*position) * 1.4));
                    flashes.push((*position, *radius));
                    let k = radius / 4.5;
                    emit.burst(Look::Fire, (26.0 * k) as usize, *position, 0.6, (3.0, 11.0 * k), 3.0, (0.25, 0.6), (0.3, 0.9), 4.0, -1.2);
                    emit.burst(Look::Ember, (18.0 * k) as usize, *position, 0.4, (6.0, 16.0 * k), 5.0, (0.6, 1.4), (0.1, 0.25), 12.0, -0.5);
                    emit.burst(Look::Dirt, (22.0 * k) as usize, *position, 0.8, (4.0, 13.0 * k), 6.0, (1.0, 2.2), (0.15, 0.4), 16.0, 0.0);
                    emit.burst(Look::Stone, (10.0 * k) as usize, *position, 0.8, (4.0, 12.0 * k), 6.0, (1.0, 2.2), (0.15, 0.35), 16.0, 0.0);
                    emit.burst(Look::Smoke, (14.0 * k) as usize, *position, 1.0, (0.5, 3.0), 2.5, (1.2, 2.4), (0.3, 0.7), -0.6, 0.7);
                }
                GameEvent::ProjectileBounced { position, speed, .. } => {
                    sounds.push((handles.4.clone(), loud(*position) * (speed / 12.0).clamp(0.3, 1.0)));
                    emit.burst(Look::Dust, 5, *position, 0.1, (0.5, 2.0), 1.0, (0.3, 0.6), (0.15, 0.3), 3.0, 0.3);
                }
                GameEvent::ProjectileImpacted { weapon: WeaponKind::Tracer, position, .. } => {
                    sounds.push((handles.5.clone(), loud(*position)));
                    emit.burst(Look::Trail, 14, *position, 0.1, (2.0, 6.0), 3.0, (0.5, 1.2), (0.12, 0.3), 9.0, -0.4);
                }
                GameEvent::ComponentDestroyed { tank, component, critical } => {
                    if let Some(b) = session.battle.as_ref() {
                        let t = b.tank(*tank);
                        let at = t.world_obb(session.config.tanks.get(t.class), *component).center;
                        sounds.push((handles.6.clone(), loud(at)));
                        emit.burst(Look::Spark, if *critical { 30 } else { 14 }, at, 0.3, (3.0, 9.0), 4.0, (0.4, 0.9), (0.08, 0.2), 14.0, -0.5);
                    }
                    if *critical {
                        view.toast(format!("Critical hit! {} loses its {}", tank_label(*tank), component.label().to_lowercase()));
                    }
                }
                GameEvent::TankEliminated { tank, wrecked, .. } => {
                    view.toast(format!("{} {}", tank_label(*tank), if *wrecked { "is destroyed" } else { "is out of action" }));
                }
                GameEvent::TankIgnited { tank } => view.toast(format!("{} is on fire", tank_label(*tank))),
                GameEvent::TurnStarted { player, .. } => {
                    if session.player(*player).controller == ControllerKind::Human {
                        sounds.push((handles.7.clone(), settings.volume * 0.6));
                    }
                }
                GameEvent::BattleCompleted { winner } => {
                    let human_won = session.players.iter().any(|p| {
                        p.controller == ControllerKind::Human
                            && match winner {
                                Winner::Player(id) => *id == p.id,
                                Winner::Team(team) => *team == p.team,
                                Winner::Draw => false,
                            }
                    });
                    let any_human = local_human(session).is_some();
                    sounds.push((if human_won || !any_human { handles.8.clone() } else { handles.9.clone() }, settings.volume));
                }
                _ => {}
            }
        }
    }
    for (sound, volume) in sounds {
        play(&mut commands, &sound, volume);
    }
    for (position, radius) in flashes {
        commands.spawn((
            Flash { life: 0.28, max_life: 0.28, radius: radius * 0.8 },
            Mesh3d(sphere.clone()),
            MeshMaterial3d(flash_mat.clone()),
            Transform::from_translation(position).with_scale(Vec3::splat(0.3)),
            PointLight { intensity: 4_000_000.0 * radius, range: radius * 8.0, color: Color::srgb(1.0, 0.7, 0.35), shadows_enabled: false, ..default() },
        ));
    }
}

/// Effects that follow state rather than events: fire on burning tanks, smoke from
/// wrecks, projectile trails and dust from moving tracks.
fn ambient_effects(mut commands: Commands, authority: Res<Authority>, settings: Res<ClientSettings>, mut fx: ResMut<FxAssets>, particles: Query<(), With<Particle>>, time: Res<Time>) {
    let Some(battle) = authority.battle() else { return };
    fx.timer -= time.delta_secs();
    if fx.timer > 0.0 {
        return;
    }
    fx.timer = 0.05;
    let budget = settings.max_particles.saturating_sub(particles.iter().len());
    let mut emit = Emitter { commands: &mut commands, fx: &mut fx, budget, scale: settings.effects.clamp(0.0, 1.0) };
    for p in &battle.projectiles {
        let look = if p.weapon == WeaponKind::Tracer { Look::Trail } else { Look::Smoke };
        if !p.resting {
            emit.burst(look, 2, p.pos, 0.05, (0.0, 0.4), 0.0, (0.4, 0.8), (0.08, 0.16), -0.2, if p.weapon == WeaponKind::Tracer { -0.6 } else { 0.3 });
        }
    }
    for t in &battle.tanks {
        if t.burning_turns > 0 {
            emit.burst(Look::Fire, 2, t.pos + t.up() * 0.6, 0.6, (0.2, 1.0), 2.5, (0.3, 0.7), (0.25, 0.5), -2.0, -1.0);
        }
        if t.wreck && emit.fx.rng.chance(0.25) {
            emit.burst(Look::Smoke, 1, t.pos + t.up() * 0.8, 0.5, (0.1, 0.5), 1.8, (1.5, 2.8), (0.25, 0.5), -0.3, 0.5);
        }
        let speed = t.lin_vel.length();
        if t.grounded && speed > 1.5 && !t.wreck && emit.fx.rng.chance(0.5) {
            emit.burst(Look::Dust, 1, t.pos - t.up() * 1.3 - t.forward() * -1.5, 0.8, (0.2, 1.0), 0.8, (0.5, 1.0), (0.2, 0.45), 1.0, 0.5);
        }
    }
}

fn update_particles(mut commands: Commands, authority: Res<Authority>, time: Res<Time>, mut particles: Query<(Entity, &mut Particle, &mut Transform)>) {
    let dt = time.delta_secs();
    let world = authority.battle().map(|b| &b.world);
    for (entity, mut p, mut transform) in &mut particles {
        p.life -= dt;
        if p.life <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        p.vel.y -= p.gravity * dt;
        let next = transform.translation + p.vel * dt;
        // Heavy bits come to rest on the terrain instead of falling through it.
        if p.gravity > 2.0 && world.is_some_and(|w| w.is_solid_at(next)) {
            p.vel = Vec3::ZERO;
            p.gravity = 0.0;
        } else {
            transform.translation = next;
            p.vel *= 1.0 - (0.8 * dt).min(1.0);
        }
        let age = 1.0 - p.life / p.max_life;
        let scale = (p.size * (1.0 + p.grow * age)).max(0.01) * (p.life / p.max_life).min(0.3) / 0.3;
        transform.scale = Vec3::splat(scale);
    }
}

fn update_flashes(mut commands: Commands, time: Res<Time>, mut flashes: Query<(Entity, &mut Flash, &mut Transform, &mut PointLight)>) {
    for (entity, mut flash, mut transform, mut light) in &mut flashes {
        flash.life -= time.delta_secs();
        if flash.life <= 0.0 {
            commands.entity(entity).despawn();
            continue;
        }
        let k = flash.life / flash.max_life;
        transform.scale = Vec3::splat(flash.radius * (1.0 - k * k) * 0.9 + 0.2);
        light.intensity = 4_000_000.0 * flash.radius * k * k;
    }
}

/// The engine is heard while the active tank drives.
fn engine_sound(authority: Res<Authority>, settings: Res<ClientSettings>, mut sinks: Query<&mut AudioSink, With<EngineLoop>>, mut level: Local<f32>, time: Res<Time>) {
    let driving = authority.battle().is_some_and(|b| {
        let t = b.active_tank();
        b.turn.phase == TurnPhase::Control && (t.drive.throttle != 0.0 || t.drive.steer != 0.0) && t.lin_vel.length() + t.ang_vel.length() > 0.2
    });
    let target = if driving { 0.35 * settings.volume } else { 0.0 };
    *level += (target - *level) * (6.0 * time.delta_secs()).min(1.0);
    for mut sink in &mut sinks {
        sink.set_volume(Volume::Linear(*level));
    }
}
