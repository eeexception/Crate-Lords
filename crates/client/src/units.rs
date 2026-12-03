//! Visuals for tanks, loose debris and projectiles. Every tank is a small set of
//! boxes, one per component, so damage and destruction can be shown piece by piece.

use crate::player_color;
use bevy::prelude::*;
use craterlords_core::prelude::*;
use craterlords_sim::Authority;
use std::collections::HashMap;

pub struct UnitsPlugin;

impl Plugin for UnitsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UnitViews>().add_systems(Startup, setup).add_systems(Update, (sync_units, update_parts).chain());
    }
}

#[derive(Resource, Default)]
struct UnitViews {
    key: Option<(u64, u32)>,
    tanks: HashMap<TankId, Entity>,
    debris: HashMap<DebrisId, Entity>,
    projectiles: HashMap<ProjectileId, Entity>,
    marker: Option<Entity>,
    cube: Handle<Mesh>,
    sphere: Handle<Mesh>,
    charred: Handle<StandardMaterial>,
    projectile_mats: [Handle<StandardMaterial>; 3],
    marker_mat: Handle<StandardMaterial>,
}

#[derive(Component)]
struct TankPart {
    tank: TankId,
    kind: ComponentKind,
    material: Handle<StandardMaterial>,
    base: [f32; 3],
    shown: f32,
}

#[derive(Component)]
struct ActiveMarker;

fn setup(mut views: ResMut<UnitViews>, mut meshes: ResMut<Assets<Mesh>>, mut materials: ResMut<Assets<StandardMaterial>>) {
    views.cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    views.sphere = meshes.add(Sphere::new(0.5).mesh().ico(2).unwrap());
    views.charred = materials.add(StandardMaterial { base_color: Color::srgb(0.05, 0.045, 0.04), perceptual_roughness: 1.0, ..default() });
    let glow = |m: &mut Assets<StandardMaterial>, base: Color, e: LinearRgba| m.add(StandardMaterial { base_color: base, emissive: e, ..default() });
    views.projectile_mats = [
        glow(&mut materials, Color::srgb(0.6, 1.0, 0.5), LinearRgba::rgb(4.0, 30.0, 3.0)),
        glow(&mut materials, Color::srgb(0.25, 0.22, 0.2), LinearRgba::rgb(6.0, 2.0, 0.3)),
        glow(&mut materials, Color::srgb(0.12, 0.2, 0.1), LinearRgba::rgb(0.6, 1.5, 0.2)),
    ];
    views.marker_mat = glow(&mut materials, Color::srgb(1.0, 0.9, 0.4), LinearRgba::rgb(8.0, 6.0, 1.0));
}

/// Where a component is drawn, in the tank's frame: centre, rotation, size.
/// Internal components get a visible stand-in on the outside of the hull.
fn part_visual(tcfg: &TankClassConfig, tank: &TankState, kind: ComponentKind) -> (Vec3, Quat, Vec3) {
    let [hx, hy, hz] = tcfg.hull_half_extents;
    match kind {
        ComponentKind::Armour => (Vec3::ZERO, Quat::IDENTITY, Vec3::new(hx + 0.1, hy * 0.55, hz + 0.1) * 2.0),
        ComponentKind::Engine => (Vec3::new(0.0, hy + 0.1, hz * 0.72), Quat::IDENTITY, Vec3::new(hx * 0.6, 0.1, hz * 0.22) * 2.0),
        ComponentKind::Ammo => (Vec3::new(-hx * 0.45, hy + 0.12, -hz * 0.72), Quat::IDENTITY, Vec3::new(hx * 0.3, 0.12, hz * 0.18) * 2.0),
        ComponentKind::Fuel => (Vec3::new(0.0, hy * 0.2, hz + 0.18), Quat::IDENTITY, Vec3::new(hx * 0.7, hy * 0.5, 0.18) * 2.0),
        _ => {
            let (c, r, h) = tank.local_box(tcfg, kind);
            (c, r, h * 2.0)
        }
    }
}

fn part_color(kind: ComponentKind, tank: &TankState, format: BattleFormat) -> [f32; 3] {
    let p = player_color(tank.owner);
    let scale = |c: [f32; 3], s: f32| [c[0] * s, c[1] * s, c[2] * s];
    match kind {
        ComponentKind::Hull => p,
        ComponentKind::Armour => scale(p, 0.62),
        ComponentKind::Turret => {
            if format == BattleFormat::TeamBattle {
                // Team-mates share a turret colour so sides are easy to tell apart.
                if tank.team.0 == 0 {
                    [0.86, 0.82, 0.70]
                } else {
                    [0.06, 0.22, 0.24]
                }
            } else {
                scale(p, 1.25)
            }
        }
        ComponentKind::Barrel => [0.10, 0.10, 0.11],
        ComponentKind::LeftTrack | ComponentKind::RightTrack => [0.07, 0.07, 0.08],
        ComponentKind::Engine => [0.20, 0.20, 0.23],
        ComponentKind::Ammo => [0.62, 0.55, 0.12],
        ComponentKind::Fuel => [0.45, 0.10, 0.08],
    }
}

fn sync_units(
    mut commands: Commands,
    authority: Res<Authority>,
    mut views: ResMut<UnitViews>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut transforms: Query<&mut Transform, Without<TankPart>>,
    mut visibility: Query<&mut Visibility, With<ActiveMarker>>,
    time: Res<Time>,
) {
    let battle = authority.battle();
    let session = authority.session.as_ref();
    let key = session.filter(|_| battle.is_some()).map(|s| (authority.generation, s.round));
    if views.key != key {
        let views = &mut *views;
        for (_, e) in views.tanks.drain() {
            commands.entity(e).despawn();
        }
        for (_, e) in views.debris.drain() {
            commands.entity(e).despawn();
        }
        for (_, e) in views.projectiles.drain() {
            commands.entity(e).despawn();
        }
        if let Some(e) = views.marker.take() {
            commands.entity(e).despawn();
        }
        views.key = key;
    }
    let (Some(battle), Some(session)) = (battle, session) else { return };
    let cfg = &session.config;

    // Tanks.
    for t in &battle.tanks {
        let pose = Transform::from_translation(t.pos).with_rotation(t.rot);
        if let Some(e) = views.tanks.get(&t.id) {
            if let Ok(mut tr) = transforms.get_mut(*e) {
                *tr = pose;
            }
            continue;
        }
        let tcfg = cfg.tanks.get(t.class);
        let root = commands.spawn((pose, Visibility::default())).id();
        for kind in ComponentKind::ALL {
            let (c, r, s) = part_visual(tcfg, t, kind);
            let base = part_color(kind, t, battle.format);
            let metal = matches!(kind, ComponentKind::Barrel | ComponentKind::Engine);
            let material = materials.add(StandardMaterial {
                base_color: Color::linear_rgb(base[0], base[1], base[2]),
                perceptual_roughness: if metal { 0.45 } else { 0.8 },
                metallic: if metal { 0.6 } else { 0.1 },
                ..default()
            });
            let part = commands
                .spawn((
                    TankPart { tank: t.id, kind, material: material.clone(), base, shown: -1.0 },
                    Mesh3d(views.cube.clone()),
                    MeshMaterial3d(material),
                    Transform { translation: c, rotation: r, scale: s },
                ))
                .id();
            commands.entity(root).add_child(part);
        }
        views.tanks.insert(t.id, root);
    }

    // Debris.
    let stale: Vec<DebrisId> = views.debris.keys().filter(|id| !battle.debris.iter().any(|d| d.id == **id)).copied().collect();
    for id in stale {
        if let Some(e) = views.debris.remove(&id) {
            commands.entity(e).despawn();
        }
    }
    for d in &battle.debris {
        let pose = Transform { translation: d.pos, rotation: d.rot, scale: d.half * 2.0 };
        if let Some(e) = views.debris.get(&d.id) {
            if let Ok(mut tr) = transforms.get_mut(*e) {
                *tr = pose;
            }
            continue;
        }
        let owner = battle.tank(d.tank);
        let c = part_color(d.component, owner, battle.format);
        let material = materials.add(StandardMaterial { base_color: Color::linear_rgb(c[0] * 0.35, c[1] * 0.35, c[2] * 0.35), perceptual_roughness: 0.9, ..default() });
        let e = commands.spawn((Mesh3d(views.cube.clone()), MeshMaterial3d(material), pose)).id();
        views.debris.insert(d.id, e);
    }

    // Projectiles.
    let stale: Vec<ProjectileId> = views.projectiles.keys().filter(|id| !battle.projectiles.iter().any(|p| p.id == **id)).copied().collect();
    for id in stale {
        if let Some(e) = views.projectiles.remove(&id) {
            commands.entity(e).despawn();
        }
    }
    for p in &battle.projectiles {
        let (mat, size, lift) = match p.weapon {
            WeaponKind::Tracer => (0, 0.34, 0.0),
            WeaponKind::Shell => (1, 0.36, 0.0),
            WeaponKind::Mortar => (2, 0.6, 0.3),
        };
        let pose = Transform::from_translation(p.pos + Vec3::Y * lift).with_scale(Vec3::splat(size));
        if let Some(e) = views.projectiles.get(&p.id) {
            if let Ok(mut tr) = transforms.get_mut(*e) {
                *tr = pose;
            }
            continue;
        }
        let e = commands.spawn((Mesh3d(views.sphere.clone()), MeshMaterial3d(views.projectile_mats[mat].clone()), pose)).id();
        views.projectiles.insert(p.id, e);
    }

    // A spinning marker floats over the tank whose turn it is.
    let marker = match views.marker {
        Some(e) => e,
        None => {
            let e = commands.spawn((ActiveMarker, Mesh3d(views.cube.clone()), MeshMaterial3d(views.marker_mat.clone()), Transform::default())).id();
            views.marker = Some(e);
            e
        }
    };
    let active = battle.active_tank();
    let show = matches!(battle.turn.phase, TurnPhase::Control | TurnPhase::TracerFlight) && battle.turn.mode == ControlMode::Movement;
    if let Ok(mut tr) = transforms.get_mut(marker) {
        let t = time.elapsed_secs();
        tr.translation = active.pos + Vec3::Y * (4.2 + 0.25 * (t * 3.0).sin());
        tr.rotation = Quat::from_rotation_y(t * 2.0) * Quat::from_rotation_x(0.785) * Quat::from_rotation_z(0.615);
        tr.scale = Vec3::splat(0.55);
    }
    if let Ok(mut v) = visibility.get_mut(marker) {
        *v = if show { Visibility::Visible } else { Visibility::Hidden };
    }
}

/// Moves turrets and barrels, darkens damaged components and removes destroyed ones.
fn update_parts(
    authority: Res<Authority>,
    views: Res<UnitViews>,
    mut parts: Query<(&mut TankPart, &mut Transform, &mut Visibility, &mut MeshMaterial3d<StandardMaterial>)>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let (Some(battle), Some(session)) = (authority.battle(), authority.session.as_ref()) else { return };
    for (mut part, mut transform, mut visibility, mut mesh_material) in &mut parts {
        let Some(tank) = battle.tanks.get(part.tank.index()) else { continue };
        let tcfg = session.config.tanks.get(tank.class);
        if matches!(part.kind, ComponentKind::Turret | ComponentKind::Barrel) {
            let (c, r, s) = part_visual(tcfg, tank, part.kind);
            *transform = Transform { translation: c, rotation: r, scale: s };
        }
        let comp = tank.component(part.kind);
        // -2: wreck, -3: detached, otherwise the health fraction.
        let state = if comp.destroyed {
            if part.kind.detaches() { -3.0 } else { -2.0 }
        } else if tank.wreck {
            -2.0
        } else {
            (comp.health_fraction() * 20.0).round() / 20.0
        };
        if state == part.shown {
            continue;
        }
        part.shown = state;
        if state == -3.0 {
            *visibility = Visibility::Hidden;
        } else if state == -2.0 {
            mesh_material.0 = views.charred.clone();
        } else if let Some(m) = materials.get_mut(&part.material) {
            let k = 0.3 + 0.7 * state;
            m.base_color = Color::linear_rgb(part.base[0] * k, part.base[1] * k, part.base[2] * k);
        }
    }
}
