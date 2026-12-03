//! Terrain geometry generation: turns one chunk of voxel data into a greedy-meshed
//! triangle list. Hidden faces between solid voxels are never emitted, and coplanar
//! faces that look the same are merged into larger quads.
//!
//! The result is plain data so both the renderer and the physics host can use it.

use crate::voxel::{Material, VoxelWorld, CHUNK};
use glam::IVec3;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChunkMesh {
    /// Positions relative to the chunk origin.
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Linear RGBA vertex colours.
    pub colors: Vec<[f32; 4]>,
    pub indices: Vec<u32>,
}

impl ChunkMesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    pub fn quad_count(&self) -> usize {
        self.indices.len() / 6
    }
}

/// Base colours of the terrain palette (linear RGB).
pub fn material_color(m: Material) -> [f32; 3] {
    match m {
        Material::Air => [0.0, 0.0, 0.0],
        Material::Grass => [0.30, 0.52, 0.16],
        Material::Dirt => [0.36, 0.23, 0.12],
        Material::Sand => [0.76, 0.62, 0.34],
        Material::Stone => [0.42, 0.42, 0.46],
        Material::Bedrock => [0.10, 0.09, 0.12],
    }
}

/// Appearance key of a voxel face: material, a patchwork shade and a scorched flag.
/// Faces are only merged when their keys match.
fn face_key(world: &VoxelWorld, p: IVec3) -> u16 {
    let m = world.get(p.x, p.y, p.z) as u16;
    let patch = ((p.x >> 2).wrapping_mul(7) ^ (p.z >> 2).wrapping_mul(13) ^ (p.y >> 1).wrapping_mul(5)) & 3;
    let scorched = (world.damage(p.x, p.y, p.z) > 0) as u16;
    m | ((patch as u16) << 8) | (scorched << 12)
}

fn key_color(key: u16, normal_axis: usize, positive: bool) -> [f32; 4] {
    let base = material_color(Material::from_u8((key & 0xff) as u8));
    let patch = ((key >> 8) & 3) as f32;
    let mut shade = 0.86 + 0.07 * patch;
    if (key >> 12) & 1 == 1 {
        shade *= 0.55;
    }
    // Side and bottom faces are slightly darker so blocks read clearly even in flat light.
    shade *= match (normal_axis, positive) {
        (1, true) => 1.0,
        (1, false) => 0.6,
        (0, _) => 0.82,
        _ => 0.9,
    };
    [base[0] * shade, base[1] * shade, base[2] * shade, 1.0]
}

/// Builds the mesh of one chunk. Neighbouring chunks are consulted so faces on chunk
/// borders are only emitted when they are actually exposed.
pub fn mesh_chunk(world: &VoxelWorld, chunk_index: usize) -> ChunkMesh {
    let mut mesh = ChunkMesh::default();
    if world.chunk_is_empty(chunk_index) {
        return mesh;
    }
    let origin = world.chunk_origin(chunk_index);
    let n = CHUNK as usize;
    let mut mask = vec![0u16; n * n];

    for d in 0..3usize {
        let u = (d + 1) % 3;
        let v = (d + 2) % 3;
        for positive in [true, false] {
            let dir = if positive { 1 } else { -1 };
            for slice in 0..CHUNK {
                // Collect the visible faces of this slice.
                let mut any = false;
                for j in 0..CHUNK {
                    for i in 0..CHUNK {
                        let mut local = [0i32; 3];
                        local[d] = slice;
                        local[u] = i;
                        local[v] = j;
                        let p = origin + IVec3::from_array(local);
                        let mut neighbour = p;
                        neighbour[d] += dir;
                        let visible = world.is_solid(p.x, p.y, p.z) && !world.is_solid(neighbour.x, neighbour.y, neighbour.z);
                        let key = if visible { face_key(world, p) } else { 0 };
                        mask[(j as usize) * n + i as usize] = key;
                        any |= visible;
                    }
                }
                if !any {
                    continue;
                }
                // Greedily merge equal neighbours into rectangles.
                for j in 0..n {
                    let mut i = 0;
                    while i < n {
                        let key = mask[j * n + i];
                        if key == 0 {
                            i += 1;
                            continue;
                        }
                        let mut w = 1;
                        while i + w < n && mask[j * n + i + w] == key {
                            w += 1;
                        }
                        let mut h = 1;
                        'grow: while j + h < n {
                            for k in 0..w {
                                if mask[(j + h) * n + i + k] != key {
                                    break 'grow;
                                }
                            }
                            h += 1;
                        }
                        for dj in 0..h {
                            for di in 0..w {
                                mask[(j + dj) * n + i + di] = 0;
                            }
                        }
                        emit_quad(&mut mesh, d, u, v, positive, slice, i as f32, j as f32, w as f32, h as f32, key);
                        i += w;
                    }
                }
            }
        }
    }
    mesh
}

#[allow(clippy::too_many_arguments)]
fn emit_quad(mesh: &mut ChunkMesh, d: usize, u: usize, v: usize, positive: bool, slice: i32, i: f32, j: f32, w: f32, h: f32, key: u16) {
    let plane = slice as f32 + if positive { 1.0 } else { 0.0 };
    let corner = |cu: f32, cv: f32| {
        let mut p = [0.0f32; 3];
        p[d] = plane;
        p[u] = cu;
        p[v] = cv;
        p
    };
    let base = mesh.positions.len() as u32;
    mesh.positions.extend([corner(i, j), corner(i + w, j), corner(i + w, j + h), corner(i, j + h)]);
    let mut normal = [0.0f32; 3];
    normal[d] = if positive { 1.0 } else { -1.0 };
    let color = key_color(key, d, positive);
    for _ in 0..4 {
        mesh.normals.push(normal);
        mesh.colors.push(color);
    }
    // (d, u, v) is a cyclic permutation of (x, y, z), so the corners run
    // counter-clockwise when seen from the positive side of the plane.
    if positive {
        mesh.indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    } else {
        mesh.indices.extend([base, base + 2, base + 1, base, base + 3, base + 2]);
    }
}
