//! Seed-based procedural battlefield generation and spawn placement.
//!
//! Only additions, multiplications and `floor` are used, so the same seed and
//! parameters give bit-identical voxel data on every platform.

use crate::config::WorldGenConfig;
use crate::rng::Rng64;
use crate::voxel::{Material, VoxelWorld, CHUNK};
use glam::Vec3;
use serde::{Deserialize, Serialize};

fn hash(seed: u64, x: i32, y: i32, z: i32) -> f32 {
    let mut h = seed
        ^ (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (y as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (z as i64 as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h = (h ^ (h >> 33)).wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h = (h ^ (h >> 33)).wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn smoothstep(lo: f32, hi: f32, v: f32) -> f32 {
    smooth(((v - lo) / (hi - lo)).clamp(0.0, 1.0))
}

fn noise2(seed: u64, x: f32, z: f32) -> f32 {
    let (xi, zi) = (x.floor(), z.floor());
    let (fx, fz) = (smooth(x - xi), smooth(z - zi));
    let (xi, zi) = (xi as i32, zi as i32);
    let a = lerp(hash(seed, xi, 0, zi), hash(seed, xi + 1, 0, zi), fx);
    let b = lerp(hash(seed, xi, 0, zi + 1), hash(seed, xi + 1, 0, zi + 1), fx);
    lerp(a, b, fz)
}

fn noise3(seed: u64, x: f32, y: f32, z: f32) -> f32 {
    let (xi, yi, zi) = (x.floor(), y.floor(), z.floor());
    let (fx, fy, fz) = (smooth(x - xi), smooth(y - yi), smooth(z - zi));
    let (xi, yi, zi) = (xi as i32, yi as i32, zi as i32);
    let plane = |yy: i32| {
        let a = lerp(hash(seed, xi, yy, zi), hash(seed, xi + 1, yy, zi), fx);
        let b = lerp(hash(seed, xi, yy, zi + 1), hash(seed, xi + 1, yy, zi + 1), fx);
        lerp(a, b, fz)
    };
    lerp(plane(yi), plane(yi + 1), fy)
}

/// Fractal noise in `[0, 1]`.
fn fbm2(seed: u64, x: f32, z: f32, octaves: u32) -> f32 {
    let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
    for o in 0..octaves {
        sum += noise2(seed.wrapping_add(o as u64 * 7919), x * freq, z * freq) * amp;
        norm += amp;
        amp *= 0.5;
        freq *= 2.0;
    }
    sum / norm
}

/// Terrain height of a column, before caves and overhangs.
fn column_height(seed: u64, cfg: &WorldGenConfig, x: i32, z: i32, max_y: i32) -> f32 {
    let u = x as f32 / cfg.feature_scale;
    let v = z as f32 / cfg.feature_scale;
    let continental = fbm2(seed ^ 0x11, u * 0.7, v * 0.7, 3);
    let hills = fbm2(seed ^ 0x22, u * 2.2, v * 2.2, 4);
    let mountain_mask = smoothstep(0.52, 0.74, continental);
    let valley_mask = smoothstep(0.42, 0.26, continental);

    let mut h = cfg.base_height;
    h += (hills - 0.5) * 2.0 * cfg.hill_amplitude * (0.45 + 0.55 * mountain_mask);
    // Ridged noise gives mountains sharp crests.
    let ridge = 1.0 - (fbm2(seed ^ 0x33, u * 1.6, v * 1.6, 3) - 0.5).abs() * 2.0;
    h += mountain_mask * cfg.mountain_amplitude * (0.45 + 0.55 * ridge * ridge);
    h -= valley_mask * cfg.valley_depth;

    // Terraces turn slopes into cliffs in some regions.
    let cliff_zone = smoothstep(0.55, 0.7, fbm2(seed ^ 0x44, u * 1.1, v * 1.1, 2)) * cfg.cliff_strength;
    if cliff_zone > 0.0 {
        let step = 5.0;
        let terraced = (h / step).floor() * step + smoothstep(0.75, 1.0, h / step - (h / step).floor()) * step;
        h = lerp(h, terraced, cliff_zone.min(1.0));
    }

    // A winding canyon follows the zero line of a low-frequency noise field.
    let c = (fbm2(seed ^ 0x55, u * 0.9, v * 0.9, 2) - 0.5).abs();
    if cfg.canyon_width > 0.0 && c < cfg.canyon_width {
        let depth = smoothstep(cfg.canyon_width, cfg.canyon_width * 0.35, c);
        h -= depth * cfg.canyon_depth;
    }
    h.clamp(3.0, (max_y - 6) as f32)
}

/// Generates the initial voxel data of a battlefield.
pub fn generate(seed: u64, cfg: &WorldGenConfig) -> VoxelWorld {
    let mut world = VoxelWorld::new(cfg.chunks_x.max(2), cfg.chunks_y.max(2), cfg.chunks_z.max(2));
    let size = world.size();
    let cave_threshold = 0.035 + 0.05 * cfg.cave_density;
    for z in 0..size.z {
        for x in 0..size.x {
            let h = column_height(seed, cfg, x, z, size.y);
            for y in 0..size.y {
                let yf = y as f32;
                let mut solid;
                if y == 0 {
                    solid = true;
                } else {
                    // Density is positive below the surface. Near the surface, 3D noise
                    // pushes it around to create overhangs.
                    let mut density = h - yf;
                    if cfg.overhang_amplitude > 0.0 && density.abs() < cfg.overhang_amplitude * 1.5 {
                        let n = noise3(seed ^ 0x66, x as f32 / 9.0, yf / 7.0, z as f32 / 9.0);
                        let zone = smoothstep(0.5, 0.68, noise2(seed ^ 0x77, x as f32 / 37.0, z as f32 / 37.0));
                        density += (n - 0.5) * 2.0 * cfg.overhang_amplitude * zone;
                    }
                    solid = density > 0.0;
                    // Caves: tunnels where two noise fields are both near their midpoint.
                    if solid && cfg.cave_density > 0.0 && y > 1 && density > 2.5 {
                        let a = noise3(seed ^ 0x88, x as f32 / 14.0, yf / 9.0, z as f32 / 14.0);
                        let b = noise3(seed ^ 0x99, x as f32 / 14.0, yf / 9.0, z as f32 / 14.0);
                        if (a - 0.5).abs() < cave_threshold && (b - 0.5).abs() < cave_threshold * 1.4 {
                            solid = false;
                        }
                    }
                }
                if solid {
                    world.set_raw(x, y, z, Material::Stone);
                }
            }
            paint_column(&mut world, cfg, x, z);
        }
    }
    world.bump_all();
    world
}

/// Assigns materials to a column from the top down: grass or sand or bare rock on
/// surfaces open to the sky, a few voxels of dirt below, stone underneath.
fn paint_column(world: &mut VoxelWorld, cfg: &WorldGenConfig, x: i32, z: i32) {
    let size = world.size();
    let top = world.surface_height(x, z);
    let high = cfg.base_height + cfg.mountain_amplitude * 0.55;
    let low = cfg.base_height - cfg.valley_depth * 0.6;
    let mut depth = 0;
    let mut open_sky = true;
    for y in (0..size.y.min(top + 1)).rev() {
        if !world.is_solid(x, y, z) {
            if y < top {
                open_sky = false;
                depth = 1;
            }
            continue;
        }
        let m = if y == 0 {
            Material::Bedrock
        } else if depth == 0 && open_sky {
            if (y as f32) > high {
                Material::Stone
            } else if (y as f32) < low {
                Material::Sand
            } else {
                Material::Grass
            }
        } else if depth < 4 && (y as f32) <= high {
            if (y as f32) < low {
                Material::Sand
            } else {
                Material::Dirt
            }
        } else {
            Material::Stone
        };
        world.set_raw(x, y, z, m);
        depth += 1;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpawnPoint {
    /// Centre of the pad on top of the ground.
    pub ground: Vec3,
    /// Heading in radians around the vertical axis, facing the middle of the map.
    pub yaw: f32,
}

/// Picks `count` spawn points spread over the map and levels a small pad under each,
/// so tanks start on solid, flat, unobstructed ground. Deterministic for a given generator state.
pub fn place_spawns(world: &mut VoxelWorld, count: usize, cfg: &WorldGenConfig, rng: &mut Rng64) -> Vec<SpawnPoint> {
    let size = world.size();
    let pad = cfg.spawn_pad_radius.max(2);
    let margin = cfg.spawn_margin.max(pad + 2).min(size.x / 4).min(size.z / 4);

    // Candidate columns on a coarse grid, preferring ground that is already fairly flat.
    let mut candidates: Vec<(i32, i32, i32, f32)> = Vec::new();
    let step = 3;
    let mut z = margin;
    while z < size.z - margin {
        let mut x = margin;
        while x < size.x - margin {
            let h = world.surface_height(x, z);
            if h >= 4 && h < size.y - 12 {
                let mut rough = 0.0f32;
                for (dx, dz) in [(-pad, 0), (pad, 0), (0, -pad), (0, pad), (-pad, -pad), (pad, pad), (-pad, pad), (pad, -pad)] {
                    rough = rough.max((world.surface_height(x + dx, z + dz) - h).abs() as f32);
                }
                candidates.push((x, z, h, rough));
            }
            x += step;
        }
        z += step;
    }
    let flat: Vec<_> = candidates.iter().copied().filter(|c| c.3 <= 3.0).collect();
    let pool = if flat.len() >= count * 4 { flat } else { candidates };

    // Farthest-point sampling: each new spawn maximises its distance to the ones already chosen.
    let mut chosen: Vec<(i32, i32, i32)> = Vec::new();
    if pool.is_empty() {
        // Degenerate world: fall back to a ring around the centre.
        for i in 0..count {
            let t = i as f32 / count.max(1) as f32;
            let x = (size.x as f32 * (0.5 + 0.3 * ring_cos(t))) as i32;
            let z = (size.z as f32 * (0.5 + 0.3 * ring_cos(t + 0.25))) as i32;
            chosen.push((x, z, world.surface_height(x, z).max(2)));
        }
    } else {
        let first = pool[rng.below(pool.len())];
        chosen.push((first.0, first.1, first.2));
        while chosen.len() < count {
            let mut best = pool[0];
            let mut best_score = -1.0f32;
            for c in &pool {
                let mut min_d = f32::MAX;
                for s in &chosen {
                    let (dx, dz) = ((c.0 - s.0) as f32, (c.1 - s.1) as f32);
                    min_d = min_d.min(dx * dx + dz * dz);
                }
                let score = min_d.sqrt() * (0.85 + 0.3 * rng.f32()) - c.3 * 2.0;
                if score > best_score {
                    best_score = score;
                    best = *c;
                }
            }
            chosen.push((best.0, best.1, best.2));
        }
    }

    let center = Vec3::new(size.x as f32 * 0.5, 0.0, size.z as f32 * 0.5);
    chosen
        .into_iter()
        .map(|(x, z, h)| {
            level_pad(world, x, z, h, pad);
            let ground = Vec3::new(x as f32 + 0.5, h as f32, z as f32 + 0.5);
            let to_center = center - ground;
            // Tank forward is -Z; yaw turns it around +Y.
            let yaw = (-to_center.x).atan2(-to_center.z);
            SpawnPoint { ground, yaw }
        })
        .collect()
}

/// Cheap periodic bump in [-1, 1] used only by the degenerate-world fallback.
fn ring_cos(t: f32) -> f32 {
    let f = t - t.floor();
    1.0 - 4.0 * (f - 0.5).abs()
}

fn level_pad(world: &mut VoxelWorld, cx: i32, cz: i32, h: i32, pad: i32) {
    let size = world.size();
    for dz in -pad..=pad {
        for dx in -pad..=pad {
            let (x, z) = (cx + dx, cz + dz);
            if x < 0 || z < 0 || x >= size.x || z >= size.z {
                continue;
            }
            for y in 1..h {
                if !world.is_solid(x, y, z) {
                    world.set(x, y, z, Material::Dirt);
                }
            }
            if h >= 1 && world.material(x, h - 1, z) != Material::Bedrock {
                world.set(x, h - 1, z, Material::Grass);
            }
            for y in h..(h + 10).min(size.y) {
                world.set(x, y, z, Material::Air);
            }
        }
    }
    let _ = CHUNK;
}
