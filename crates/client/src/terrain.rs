//! Terrain rendering: one mesh per chunk, rebuilt only when that chunk's voxels change.

use bevy::asset::RenderAssetUsages;
use bevy::light::{CascadeShadowConfigBuilder, GlobalAmbientLight};
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use craterlords_core::mesh::mesh_chunk;
use craterlords_sim::Authority;

pub struct TerrainPlugin;

impl Plugin for TerrainPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<TerrainView>().add_systems(Startup, setup_scene).add_systems(Update, sync_terrain);
    }
}

#[derive(Component)]
struct ChunkMeshView;

/// The glowing floor far below the battlefield.
#[derive(Component)]
struct Abyss;

#[derive(Resource, Default)]
struct TerrainView {
    key: Option<(u64, u32)>,
    versions: Vec<u32>,
    entities: Vec<Option<(Entity, Handle<Mesh>)>>,
    material: Handle<StandardMaterial>,
}

/// Chunks meshed per frame while a battlefield is first built, to keep the app responsive.
const BUILD_BUDGET: usize = 40;

fn setup_scene(mut commands: Commands, mut view: ResMut<TerrainView>, mut materials: ResMut<Assets<StandardMaterial>>, mut meshes: ResMut<Assets<Mesh>>) {
    view.material = materials.add(StandardMaterial { base_color: Color::WHITE, perceptual_roughness: 0.95, metallic: 0.0, reflectance: 0.15, ..default() });
    commands.insert_resource(GlobalAmbientLight { color: Color::srgb(0.75, 0.82, 1.0), brightness: 230.0, ..default() });
    commands.spawn((
        DirectionalLight { illuminance: 6500.0, shadows_enabled: true, color: Color::srgb(1.0, 0.95, 0.86), ..default() },
        CascadeShadowConfigBuilder { num_cascades: 3, maximum_distance: 180.0, first_cascade_far_bound: 30.0, ..default() }.build(),
        Transform::from_xyz(0.0, 0.0, 0.0).looking_to(Vec3::new(-0.45, -0.8, -0.35), Vec3::Y),
    ));
    // Whatever falls off the battlefield ends up in the glowing abyss below.
    commands.spawn((
        Abyss,
        Mesh3d(meshes.add(Plane3d::default().mesh().size(4000.0, 4000.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.10, 0.03, 0.02),
            emissive: LinearRgba::rgb(0.30, 0.06, 0.012),
            perceptual_roughness: 1.0,
            ..default()
        })),
        Transform::from_xyz(0.0, -11.0, 0.0),
        Visibility::Hidden,
    ));
}

fn sync_terrain(
    mut commands: Commands,
    authority: Res<Authority>,
    mut view: ResMut<TerrainView>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut abyss: Query<&mut Visibility, With<Abyss>>,
) {
    let battle = authority.battle();
    let key = authority.session.as_ref().filter(|_| battle.is_some()).map(|s| (authority.generation, s.round));
    if view.key != key {
        for (e, mesh) in view.entities.drain(..).flatten() {
            commands.entity(e).despawn();
            meshes.remove(&mesh);
        }
        view.versions.clear();
        view.key = key;
        for mut v in &mut abyss {
            *v = if key.is_some() { Visibility::Visible } else { Visibility::Hidden };
        }
    }
    let Some(battle) = battle else { return };
    let world = &battle.world;
    let n = world.chunk_count();
    if view.versions.len() != n {
        view.versions = vec![u32::MAX; n];
        view.entities = (0..n).map(|_| None).collect();
    }
    let mut built = 0;
    for i in 0..n {
        let version = world.chunk_version(i);
        if view.versions[i] == version {
            continue;
        }
        // The initial build is spread over frames; later edits (a crater touches only
        // a few chunks) are always applied immediately so they match the physics.
        let first_build = view.versions[i] == u32::MAX;
        if first_build && built >= BUILD_BUDGET {
            continue;
        }
        built += first_build as usize;
        view.versions[i] = version;
        if let Some((e, mesh)) = view.entities[i].take() {
            commands.entity(e).despawn();
            meshes.remove(&mesh);
        }
        let data = mesh_chunk(world, i);
        if data.is_empty() {
            continue;
        }
        let mut mesh = Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::RENDER_WORLD);
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, data.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_COLOR, data.colors);
        mesh.insert_indices(Indices::U32(data.indices));
        let handle = meshes.add(mesh);
        let e = commands
            .spawn((ChunkMeshView, Mesh3d(handle.clone()), MeshMaterial3d(view.material.clone()), Transform::from_translation(world.chunk_origin(i).as_vec3())))
            .id();
        view.entities[i] = Some((e, handle));
    }
}
