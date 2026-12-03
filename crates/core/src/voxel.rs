//! Chunked voxel storage for the battlefield. Voxels are plain bytes inside chunks;
//! they are never individual objects.

use crate::config::TerrainConfig;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

/// Edge length of a chunk in voxels.
pub const CHUNK: i32 = 16;
const CHUNK_VOLUME: usize = (CHUNK * CHUNK * CHUNK) as usize;
/// Stored terrain damage is in sixteenths of a durability point.
const DAMAGE_SCALE: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum Material {
    Air = 0,
    Grass = 1,
    Dirt = 2,
    Sand = 3,
    Stone = 4,
    Bedrock = 5,
}

impl Material {
    pub fn from_u8(v: u8) -> Material {
        match v {
            1 => Material::Grass,
            2 => Material::Dirt,
            3 => Material::Sand,
            4 => Material::Stone,
            5 => Material::Bedrock,
            _ => Material::Air,
        }
    }

    pub fn durability(self, cfg: &TerrainConfig) -> f32 {
        match self {
            Material::Air => 0.0,
            Material::Grass => cfg.grass_durability,
            Material::Dirt => cfg.dirt_durability,
            Material::Sand => cfg.sand_durability,
            Material::Stone => cfg.stone_durability,
            Material::Bedrock => cfg.bedrock_durability,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(into = "ChunkRle", from = "ChunkRle")]
pub struct Chunk {
    voxels: Vec<u8>,
    /// Accumulated damage per voxel; empty until the chunk is first damaged.
    damage: Vec<u8>,
    /// Incremented on every change. Renderers and colliders compare it to know what to rebuild.
    pub version: u32,
}

/// Run-length encoded form used for snapshots: terrain is mostly long runs of one material.
#[derive(Serialize, Deserialize)]
struct ChunkRle {
    runs: Vec<(u8, u16)>,
    damage: Vec<u8>,
    version: u32,
}

impl From<Chunk> for ChunkRle {
    fn from(c: Chunk) -> Self {
        let mut runs: Vec<(u8, u16)> = Vec::new();
        for &v in &c.voxels {
            match runs.last_mut() {
                Some((m, n)) if *m == v && *n < u16::MAX => *n += 1,
                _ => runs.push((v, 1)),
            }
        }
        ChunkRle { runs, damage: c.damage, version: c.version }
    }
}

impl From<ChunkRle> for Chunk {
    fn from(r: ChunkRle) -> Self {
        let mut voxels = Vec::with_capacity(CHUNK_VOLUME);
        for (m, n) in r.runs {
            voxels.extend(std::iter::repeat(m).take(n as usize));
        }
        voxels.resize(CHUNK_VOLUME, 0);
        Chunk { voxels, damage: r.damage, version: r.version }
    }
}

impl Chunk {
    fn empty() -> Self {
        Chunk { voxels: vec![0; CHUNK_VOLUME], damage: Vec::new(), version: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.voxels.iter().all(|&v| v == 0)
    }
}

fn local_index(x: i32, y: i32, z: i32) -> usize {
    ((y * CHUNK + z) * CHUNK + x) as usize
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VoxelHit {
    pub voxel: IVec3,
    /// Face normal pointing back towards the ray origin.
    pub normal: IVec3,
    /// Distance along the ray.
    pub t: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoxelWorld {
    pub chunks_x: i32,
    pub chunks_y: i32,
    pub chunks_z: i32,
    chunks: Vec<Chunk>,
}

impl VoxelWorld {
    pub fn new(chunks_x: i32, chunks_y: i32, chunks_z: i32) -> Self {
        let n = (chunks_x * chunks_y * chunks_z) as usize;
        Self { chunks_x, chunks_y, chunks_z, chunks: (0..n).map(|_| Chunk::empty()).collect() }
    }

    /// World size in voxels.
    pub fn size(&self) -> IVec3 {
        IVec3::new(self.chunks_x * CHUNK, self.chunks_y * CHUNK, self.chunks_z * CHUNK)
    }

    pub fn chunk_count(&self) -> usize {
        self.chunks.len()
    }

    pub fn in_bounds(&self, x: i32, y: i32, z: i32) -> bool {
        let s = self.size();
        x >= 0 && y >= 0 && z >= 0 && x < s.x && y < s.y && z < s.z
    }

    fn chunk_index_of(&self, cx: i32, cy: i32, cz: i32) -> Option<usize> {
        if cx < 0 || cy < 0 || cz < 0 || cx >= self.chunks_x || cy >= self.chunks_y || cz >= self.chunks_z {
            None
        } else {
            Some(((cy * self.chunks_z + cz) * self.chunks_x + cx) as usize)
        }
    }

    /// Chunk coordinates of a chunk index.
    pub fn chunk_coords(&self, index: usize) -> IVec3 {
        let i = index as i32;
        let cx = i % self.chunks_x;
        let cz = (i / self.chunks_x) % self.chunks_z;
        let cy = i / (self.chunks_x * self.chunks_z);
        IVec3::new(cx, cy, cz)
    }

    /// World position of the minimum corner of a chunk.
    pub fn chunk_origin(&self, index: usize) -> IVec3 {
        self.chunk_coords(index) * CHUNK
    }

    pub fn chunk_version(&self, index: usize) -> u32 {
        self.chunks[index].version
    }

    pub fn chunk_is_empty(&self, index: usize) -> bool {
        self.chunks[index].is_empty()
    }

    /// Material id at a position; anything outside the world is air.
    pub fn get(&self, x: i32, y: i32, z: i32) -> u8 {
        if !self.in_bounds(x, y, z) {
            return 0;
        }
        let ci = ((y / CHUNK * self.chunks_z + z / CHUNK) * self.chunks_x + x / CHUNK) as usize;
        self.chunks[ci].voxels[local_index(x % CHUNK, y % CHUNK, z % CHUNK)]
    }

    pub fn material(&self, x: i32, y: i32, z: i32) -> Material {
        Material::from_u8(self.get(x, y, z))
    }

    pub fn is_solid(&self, x: i32, y: i32, z: i32) -> bool {
        self.get(x, y, z) != 0
    }

    pub fn is_solid_at(&self, p: Vec3) -> bool {
        let v = p.floor().as_ivec3();
        self.is_solid(v.x, v.y, v.z)
    }

    /// Accumulated damage of a voxel as a 0..1 fraction of a byte, used for darker rendering.
    pub fn damage(&self, x: i32, y: i32, z: i32) -> u8 {
        if !self.in_bounds(x, y, z) {
            return 0;
        }
        let ci = ((y / CHUNK * self.chunks_z + z / CHUNK) * self.chunks_x + x / CHUNK) as usize;
        let c = &self.chunks[ci];
        if c.damage.is_empty() {
            0
        } else {
            c.damage[local_index(x % CHUNK, y % CHUNK, z % CHUNK)]
        }
    }

    /// Bumps the version of the chunk containing the voxel and of any chunk sharing a face with it.
    fn touch(&mut self, x: i32, y: i32, z: i32) {
        let (cx, cy, cz) = (x / CHUNK, y / CHUNK, z / CHUNK);
        let (lx, ly, lz) = (x % CHUNK, y % CHUNK, z % CHUNK);
        let bump = |w: &mut VoxelWorld, cx: i32, cy: i32, cz: i32| {
            if let Some(i) = w.chunk_index_of(cx, cy, cz) {
                w.chunks[i].version = w.chunks[i].version.wrapping_add(1);
            }
        };
        bump(self, cx, cy, cz);
        if lx == 0 {
            bump(self, cx - 1, cy, cz);
        }
        if lx == CHUNK - 1 {
            bump(self, cx + 1, cy, cz);
        }
        if ly == 0 {
            bump(self, cx, cy - 1, cz);
        }
        if ly == CHUNK - 1 {
            bump(self, cx, cy + 1, cz);
        }
        if lz == 0 {
            bump(self, cx, cy, cz - 1);
        }
        if lz == CHUNK - 1 {
            bump(self, cx, cy, cz + 1);
        }
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, material: Material) {
        if !self.in_bounds(x, y, z) {
            return;
        }
        let ci = self.chunk_index_of(x / CHUNK, y / CHUNK, z / CHUNK).unwrap();
        let li = local_index(x % CHUNK, y % CHUNK, z % CHUNK);
        if self.chunks[ci].voxels[li] == material as u8 {
            return;
        }
        self.chunks[ci].voxels[li] = material as u8;
        if !self.chunks[ci].damage.is_empty() {
            self.chunks[ci].damage[li] = 0;
        }
        self.touch(x, y, z);
    }

    /// Sets a voxel without version tracking. Only for world generation, which
    /// marks everything as changed once at the end.
    pub(crate) fn set_raw(&mut self, x: i32, y: i32, z: i32, material: Material) {
        let ci = ((y / CHUNK * self.chunks_z + z / CHUNK) * self.chunks_x + x / CHUNK) as usize;
        self.chunks[ci].voxels[local_index(x % CHUNK, y % CHUNK, z % CHUNK)] = material as u8;
    }

    pub(crate) fn bump_all(&mut self) {
        for c in &mut self.chunks {
            c.version = c.version.wrapping_add(1);
        }
    }

    /// Height of the terrain column at `(x, z)`: one above the highest solid voxel, or 0.
    pub fn surface_height(&self, x: i32, z: i32) -> i32 {
        let top = self.size().y;
        for y in (0..top).rev() {
            if self.is_solid(x, y, z) {
                return y + 1;
            }
        }
        0
    }

    /// Height of the first solid surface at or below `from_y` in the column.
    pub fn ground_below(&self, x: i32, from_y: i32, z: i32) -> Option<i32> {
        let mut y = from_y.min(self.size().y - 1);
        while y >= 0 {
            if self.is_solid(x, y, z) {
                return Some(y + 1);
            }
            y -= 1;
        }
        None
    }

    /// Applies explosion damage to terrain. Returns the number of voxels removed.
    ///
    /// Strength falls off linearly from `power` at the centre to zero at `radius`.
    /// A voxel is removed when the strength plus the damage it already carries
    /// reaches the durability of its material; otherwise the damage is remembered.
    pub fn explode(&mut self, center: Vec3, radius: f32, power: f32, cfg: &TerrainConfig) -> u32 {
        if radius <= 0.0 || power <= 0.0 {
            return 0;
        }
        let min = (center - Vec3::splat(radius)).floor().as_ivec3();
        let max = (center + Vec3::splat(radius)).ceil().as_ivec3();
        let mut removed = 0;
        for y in min.y..=max.y {
            for z in min.z..=max.z {
                for x in min.x..=max.x {
                    if !self.in_bounds(x, y, z) {
                        continue;
                    }
                    let m = self.material(x, y, z);
                    if m == Material::Air {
                        continue;
                    }
                    let d = (Vec3::new(x as f32 + 0.5, y as f32 + 0.5, z as f32 + 0.5) - center).length();
                    if d > radius {
                        continue;
                    }
                    let strength = power * (1.0 - d / radius);
                    let total = strength + self.damage(x, y, z) as f32 / DAMAGE_SCALE;
                    if total >= m.durability(cfg) {
                        self.set(x, y, z, Material::Air);
                        removed += 1;
                    } else {
                        let stored = (total * DAMAGE_SCALE).min(255.0) as u8;
                        if stored > self.damage(x, y, z) {
                            let ci = self.chunk_index_of(x / CHUNK, y / CHUNK, z / CHUNK).unwrap();
                            let c = &mut self.chunks[ci];
                            if c.damage.is_empty() {
                                c.damage = vec![0; CHUNK_VOLUME];
                            }
                            c.damage[local_index(x % CHUNK, y % CHUNK, z % CHUNK)] = stored;
                            c.version = c.version.wrapping_add(1);
                        }
                    }
                }
            }
        }
        removed
    }

    /// Walks the voxel grid along a ray and returns the first solid voxel hit.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist: f32) -> Option<VoxelHit> {
        let len = dir.length();
        if len < 1e-9 || max_dist <= 0.0 {
            return None;
        }
        let dir = dir / len;
        let mut voxel = origin.floor().as_ivec3();
        if self.is_solid(voxel.x, voxel.y, voxel.z) {
            let a = dir.abs();
            let normal = if a.x >= a.y && a.x >= a.z {
                IVec3::new(-(dir.x.signum() as i32), 0, 0)
            } else if a.y >= a.z {
                IVec3::new(0, -(dir.y.signum() as i32), 0)
            } else {
                IVec3::new(0, 0, -(dir.z.signum() as i32))
            };
            return Some(VoxelHit { voxel, normal, t: 0.0 });
        }
        let step = IVec3::new(sign(dir.x), sign(dir.y), sign(dir.z));
        let inv = Vec3::new(safe_inv(dir.x), safe_inv(dir.y), safe_inv(dir.z));
        let next_boundary = |v: i32, s: i32| if s > 0 { v as f32 + 1.0 } else { v as f32 };
        let mut t_max = Vec3::new(
            if step.x != 0 { (next_boundary(voxel.x, step.x) - origin.x) * inv.x } else { f32::INFINITY },
            if step.y != 0 { (next_boundary(voxel.y, step.y) - origin.y) * inv.y } else { f32::INFINITY },
            if step.z != 0 { (next_boundary(voxel.z, step.z) - origin.z) * inv.z } else { f32::INFINITY },
        );
        let t_delta = Vec3::new(inv.x.abs(), inv.y.abs(), inv.z.abs());
        let size = self.size();
        loop {
            let (t, normal);
            if t_max.x <= t_max.y && t_max.x <= t_max.z {
                t = t_max.x;
                voxel.x += step.x;
                t_max.x += t_delta.x;
                normal = IVec3::new(-step.x, 0, 0);
            } else if t_max.y <= t_max.z {
                t = t_max.y;
                voxel.y += step.y;
                t_max.y += t_delta.y;
                normal = IVec3::new(0, -step.y, 0);
            } else {
                t = t_max.z;
                voxel.z += step.z;
                t_max.z += t_delta.z;
                normal = IVec3::new(0, 0, -step.z);
            }
            if t > max_dist {
                return None;
            }
            // Leaving the world on the way out: nothing more to hit.
            if (step.x > 0 && voxel.x >= size.x)
                || (step.x < 0 && voxel.x < 0)
                || (step.y > 0 && voxel.y >= size.y)
                || (step.y < 0 && voxel.y < 0)
                || (step.z > 0 && voxel.z >= size.z)
                || (step.z < 0 && voxel.z < 0)
            {
                return None;
            }
            if self.is_solid(voxel.x, voxel.y, voxel.z) {
                return Some(VoxelHit { voxel, normal, t });
            }
        }
    }
}

fn sign(v: f32) -> i32 {
    if v > 0.0 {
        1
    } else if v < 0.0 {
        -1
    } else {
        0
    }
}

fn safe_inv(v: f32) -> f32 {
    if v.abs() < 1e-12 {
        f32::INFINITY
    } else {
        1.0 / v
    }
}
