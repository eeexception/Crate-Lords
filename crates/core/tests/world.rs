mod common;
use common::*;
use craterlords_core::glam::{IVec3, Vec3};
use craterlords_core::mesh::mesh_chunk;
use craterlords_core::prelude::*;
use craterlords_core::worldgen;

#[test]
fn same_seed_gives_identical_voxels() {
    let cfg = small_world();
    let a = worldgen::generate(1234, &cfg);
    let b = worldgen::generate(1234, &cfg);
    assert_eq!(a, b);
    let c = worldgen::generate(1235, &cfg);
    assert_ne!(a, c);
    let other = WorldGenConfig { hill_amplitude: 3.0, ..cfg.clone() };
    assert_ne!(a, worldgen::generate(1234, &other));
}

#[test]
fn generated_world_has_ground_sky_and_variety() {
    let w = worldgen::generate(7, &WorldGenConfig::default());
    let size = w.size();
    let (mut min_h, mut max_h, mut caves) = (i32::MAX, 0, 0);
    let mut materials = std::collections::HashSet::new();
    for z in 0..size.z {
        for x in 0..size.x {
            let h = w.surface_height(x, z);
            min_h = min_h.min(h);
            max_h = max_h.max(h);
            assert!(w.is_solid(x, 0, z), "bedrock floor missing");
            assert!(!w.is_solid(x, size.y - 1, z), "sky blocked");
            let mut seen_air = false;
            for y in (0..h).rev() {
                materials.insert(w.material(x, y, z));
                if !w.is_solid(x, y, z) {
                    seen_air = true;
                } else if seen_air {
                    caves += 1;
                    break;
                }
            }
        }
    }
    assert!(max_h - min_h >= 12, "terrain too flat: {min_h}..{max_h}");
    assert!(caves > 50, "expected caves and overhangs, found {caves} covered columns");
    assert!(materials.len() >= 4);
}

#[test]
fn voxel_storage_and_modification() {
    let mut w = VoxelWorld::new(2, 2, 2);
    assert_eq!(w.size(), IVec3::splat(32));
    assert!(!w.is_solid(5, 5, 5));
    let before: Vec<u32> = (0..w.chunk_count()).map(|i| w.chunk_version(i)).collect();
    w.set(5, 5, 5, Material::Stone);
    assert_eq!(w.material(5, 5, 5), Material::Stone);
    let changed: Vec<usize> = (0..w.chunk_count()).filter(|i| w.chunk_version(*i) != before[*i]).collect();
    assert_eq!(changed, vec![0], "only the chunk containing the voxel changes");
    // A voxel on a chunk border also invalidates the neighbour that shares the face.
    w.set(15, 5, 5, Material::Dirt);
    assert_ne!(w.chunk_version(1), before[1]);
    // Outside the world is air and writes are ignored.
    w.set(-1, 0, 0, Material::Stone);
    assert!(!w.is_solid(-1, 0, 0));
    assert_eq!(w.surface_height(5, 5), 6);
}

#[test]
fn raycast_finds_first_solid_voxel() {
    let mut w = VoxelWorld::new(2, 2, 2);
    for x in 0..32 {
        for z in 0..32 {
            w.set(x, 3, z, Material::Stone);
        }
    }
    let hit = w.raycast(Vec3::new(10.5, 20.0, 10.5), Vec3::NEG_Y, 100.0).unwrap();
    assert_eq!(hit.voxel, IVec3::new(10, 3, 10));
    assert_eq!(hit.normal, IVec3::Y);
    assert!((hit.t - 16.0).abs() < 1e-4);
    assert!(w.raycast(Vec3::new(10.5, 20.0, 10.5), Vec3::Y, 100.0).is_none());
    assert!(w.raycast(Vec3::new(10.5, 20.0, 10.5), Vec3::NEG_Y, 5.0).is_none());
}

#[test]
fn explosions_carve_terrain_by_material_durability() {
    let cfg = TerrainConfig::default();
    let fill = |m: Material| {
        let mut w = VoxelWorld::new(2, 2, 2);
        for x in 0..32 {
            for y in 0..16 {
                for z in 0..32 {
                    w.set(x, y, z, m);
                }
            }
        }
        w
    };
    let mut dirt = fill(Material::Dirt);
    let mut stone = fill(Material::Stone);
    let center = Vec3::new(8.0, 16.0, 8.0);
    let before: Vec<u32> = (0..dirt.chunk_count()).map(|i| dirt.chunk_version(i)).collect();
    let removed_dirt = dirt.explode(center, 3.6, 4.0, &cfg);
    let removed_stone = stone.explode(center, 3.6, 4.0, &cfg);
    assert!(removed_dirt > 20);
    assert!(removed_stone > 0 && removed_stone < removed_dirt, "stone resists more: {removed_stone} vs {removed_dirt}");
    assert!(!dirt.is_solid(8, 15, 8));
    // Only chunks near the blast are touched; the far corner keeps its version.
    let far = dirt.chunk_count() - 1;
    assert_eq!(dirt.chunk_version(far), before[far]);
    assert_ne!(dirt.chunk_version(0), before[0]);
    // Damage accumulates: a second identical blast digs deeper into stone.
    let again = stone.explode(center, 3.6, 4.0, &cfg);
    assert!(again > 0);
}

#[test]
fn greedy_mesh_merges_faces_and_hides_internal_ones() {
    let mut w = VoxelWorld::new(2, 2, 2);
    for x in 0..32 {
        for z in 0..32 {
            for y in 0..4 {
                w.set(x, y, z, Material::Stone);
            }
        }
    }
    let m = mesh_chunk(&w, 0);
    // A naive mesher would emit 16*16 top faces alone; patches of equal shade merge.
    assert!(m.quad_count() < 16 * 16, "{} quads", m.quad_count());
    assert!(m.quad_count() > 0);
    // No faces towards the neighbouring chunk, which is also solid there.
    assert!(m.normals.iter().all(|n| n[0] != 1.0 && n[2] != 1.0));
    assert_eq!(m.positions.len(), m.normals.len());
    assert_eq!(m.positions.len(), m.colors.len());
    assert!(m.indices.iter().all(|i| (*i as usize) < m.positions.len()));
    // Empty chunks produce nothing.
    assert!(mesh_chunk(&w, w.chunk_count() - 1).is_empty());
}

#[test]
fn spawn_positions_are_valid_and_spread_out() {
    for format in BattleFormat::ALL {
        let s = battle_session(format, 99);
        let b = s.battle.as_ref().unwrap();
        assert_eq!(b.tanks.len(), format.player_count() * 4);
        let size = b.world.size().as_vec3();
        for (i, t) in b.tanks.iter().enumerate() {
            let tcfg = s.config.tanks.get(t.class);
            assert!(t.pos.x > 4.0 && t.pos.z > 4.0 && t.pos.x < size.x - 4.0 && t.pos.z < size.z - 4.0);
            // The hull box is in free space and there is ground right under the tracks.
            let [hx, hy, hz] = tcfg.hull_half_extents;
            for dx in [-hx, 0.0, hx] {
                for dz in [-hz, 0.0, hz] {
                    for dy in [-hy, hy, hy + 2.0] {
                        assert!(!b.world.is_solid_at(t.pos + Vec3::new(dx, dy, dz)), "tank {i} intersects terrain");
                    }
                    let below = t.pos + Vec3::new(dx, -hy - tcfg.ride_height - 0.5, dz);
                    assert!(b.world.is_solid_at(below), "tank {i} has no ground under it");
                }
            }
            for other in &b.tanks[i + 1..] {
                assert!((t.pos - other.pos).length() > 8.0, "tanks overlap");
            }
        }
    }
}
