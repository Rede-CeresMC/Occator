//! The 3x3 chunks a chunk is decorated in (vanilla's WorldGenRegion): features read and write
//! anywhere in it; writes outside it are dropped.

use super::blocks::{Blocks, AIR as F_AIR, LIQUID, SOLID};
use crate::block::{AIR, BlockState};
use crate::chunk::{Dimension, ProtoChunk};
use crate::registry::Registry;

pub struct Region<'a> {
    pub dim: &'a Dimension,
    pub registry: &'a Registry,
    pub blocks: &'a mut Blocks,
    /// chunk x/z of the centre
    pub cx: i32,
    pub cz: i32,
    /// [dz + 1][dx + 1]
    pub chunks: [[Option<Box<ProtoChunk>>; 3]; 3],
    pub min_y: i32,
    pub max_y: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Heightmap {
    WorldSurface,
    OceanFloor,
    /// the terrain's, not changed by features
    WorldSurfaceWg,
    OceanFloorWg,
    MotionBlocking,
    MotionBlockingNoLeaves,
}

impl Heightmap {
    pub fn parse(s: &str) -> Heightmap {
        match s {
            "OCEAN_FLOOR" => Heightmap::OceanFloor,
            "OCEAN_FLOOR_WG" => Heightmap::OceanFloorWg,
            "MOTION_BLOCKING" => Heightmap::MotionBlocking,
            "MOTION_BLOCKING_NO_LEAVES" => Heightmap::MotionBlockingNoLeaves,
            "WORLD_SURFACE" => Heightmap::WorldSurface,
            _ => Heightmap::WorldSurfaceWg,
        }
    }
}

impl Region<'_> {
    fn chunk(&self, x: i32, z: i32) -> Option<&ProtoChunk> {
        let (dx, dz) = ((x >> 4) - self.cx + 1, (z >> 4) - self.cz + 1);
        if !(0..3).contains(&dx) || !(0..3).contains(&dz) {
            return None;
        }
        self.chunks[dz as usize][dx as usize].as_deref()
    }

    fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut ProtoChunk> {
        let (dx, dz) = ((x >> 4) - self.cx + 1, (z >> 4) - self.cz + 1);
        if !(0..3).contains(&dx) || !(0..3).contains(&dz) {
            return None;
        }
        self.chunks[dz as usize][dx as usize].as_deref_mut()
    }

    pub fn in_region(&self, x: i32, y: i32, z: i32) -> bool {
        y >= self.min_y && y <= self.max_y && self.chunk(x, z).is_some()
    }

    pub fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        self.chunk(x, z).map_or(AIR, |c| c.get(x, y, z))
    }

    pub fn set(&mut self, x: i32, y: i32, z: i32, id: u16) -> bool {
        if y < self.min_y || y > self.max_y {
            return false;
        }
        match self.chunk_mut(x, z) {
            Some(c) => {
                c.set(x, y, z, id);
                true
            }
            None => false,
        }
    }

    pub fn state(&self, x: i32, y: i32, z: i32) -> BlockState {
        self.dim.palette.get(self.get(x, y, z))
    }

    pub fn id_of(&self, s: &BlockState) -> u16 {
        self.dim.palette.id(s)
    }

    pub fn set_state(&mut self, x: i32, y: i32, z: i32, s: &BlockState) -> bool {
        let id = self.id_of(s);
        self.set(x, y, z, id)
    }

    pub fn biome(&self, x: i32, y: i32, z: i32) -> u16 {
        self.chunk(x, z).map_or(0, |c| c.biome(x, y, z))
    }

    pub fn biome_name(&self, x: i32, y: i32, z: i32) -> &str {
        let b = self.biome(x, y, z);
        self.dim.biomes.names.get(b as usize).map(String::as_str).unwrap_or("minecraft:plains")
    }

    pub fn flags(&mut self, x: i32, y: i32, z: i32) -> (u16, u8) {
        let id = self.get(x, y, z);
        self.blocks.flags(&self.dim.palette, id)
    }

    pub fn is_air(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.get(x, y, z) == AIR || self.flags(x, y, z).0 & F_AIR != 0
    }

    pub fn has_tag(&mut self, x: i32, y: i32, z: i32, tag: &str) -> bool {
        let name = self.state(x, y, z).name;
        self.blocks.has_tag(self.registry, &name, tag)
    }

    pub fn name_has_tag(&mut self, name: &str, tag: &str) -> bool {
        self.blocks.has_tag(self.registry, name, tag)
    }

    /// The y above the top block counted by this heightmap (min_y when the column is empty).
    pub fn height(&mut self, map: Heightmap, x: i32, z: i32) -> i32 {
        let Some(c) = self.chunk(x, z) else { return self.min_y };
        if matches!(map, Heightmap::WorldSurfaceWg | Heightmap::OceanFloorWg) {
            if let Some(h) = c.wg.get(((z & 15) * 16 + (x & 15)) as usize) {
                return h[(map == Heightmap::OceanFloorWg) as usize] as i32;
            }
        }
        let mut y = self.max_y;
        while y >= self.min_y {
            let id = self.get(x, y, z);
            if id != AIR {
                let (f, _) = self.blocks.flags(&self.dim.palette, id);
                let counts = match map {
                    Heightmap::WorldSurface | Heightmap::WorldSurfaceWg => f & F_AIR == 0,
                    Heightmap::OceanFloor | Heightmap::OceanFloorWg => f & SOLID != 0 && f & LIQUID == 0,
                    Heightmap::MotionBlocking => f & (SOLID | LIQUID) != 0,
                    Heightmap::MotionBlockingNoLeaves => {
                        f & (SOLID | LIQUID) != 0 && {
                            let name = self.dim.palette.get(id).name;
                            !self.blocks.has_tag(self.registry, &name, "minecraft:leaves")
                        }
                    }
                };
                if counts {
                    return y + 1;
                }
            }
            y -= 1;
        }
        self.min_y
    }

    /// A chest at `p` gets this loot table.
    pub fn mark_loot(&mut self, p: [i32; 3], table: &str) {
        if let Some(c) = self.chunk_mut(p[0], p[2]) {
            c.block_entities.retain(|(q, _)| *q != p);
            c.block_entities.push((p, crate::chunk::BlockEntity::Loot(table.to_string())));
        }
    }

    /// A spawner at `p` spawns this entity.
    pub fn mark_spawner(&mut self, p: [i32; 3], entity: &str) {
        if let Some(c) = self.chunk_mut(p[0], p[2]) {
            c.block_entities.retain(|(q, _)| *q != p);
            c.block_entities.push((p, crate::chunk::BlockEntity::Spawner(entity.to_string())));
        }
    }

    /// The fluid at `p` starts flowing when the chunk loads.
    pub fn schedule_fluid(&mut self, p: [i32; 3]) {
        if let Some(c) = self.chunk_mut(p[0], p[2]) {
            c.fluid_ticks.push(p);
        }
    }

    pub fn sea_level(&self) -> i32 {
        self.dim.settings.sea_level
    }
}
