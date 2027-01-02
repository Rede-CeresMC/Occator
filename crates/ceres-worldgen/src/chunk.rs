//! A dimension built from the packs (`dimension/<name>.json` or the normal world preset) and the
//! chunks it generates: biomes, terrain with aquifers, then the surface rules (deepslate's
//! NoiseChunkGenerator).

use crate::aquifer::{Aquifer, FluidStatus, GlobalFluid};
use crate::carver::{self, Carver, Mask};
use crate::block::{AIR, LAVA, Palette, STONE, WATER};
use crate::climate::{BiomeNames, BiomeSource, Sampler};
use crate::density::{Builder, Eval, Graph};
use crate::random::{AnyRandom, LegacyRandom, PositionalRandom, Random, Xoroshiro};
use crate::registry::Registry;
use crate::settings::NoiseSettings;
use crate::surface::{Compiler, Ctx, Surface};
use serde_json::Value;

/// A generated chunk: Java block state ids (see the dimension's palette) and biomes per quart.
pub struct ProtoChunk {
    pub x: i32,
    pub z: i32,
    pub min_y: i32,
    pub height: i32,
    /// index ((y - min_y) * 16 + z) * 16 + x
    pub blocks: Vec<u16>,
    /// index (qy * 4 + qz) * 4 + qx, qy counted from min_y
    pub biomes: Vec<u16>,
    /// chests with a loot table and spawners the features made
    pub block_entities: Vec<([i32; 3], BlockEntity)>,
    /// fluids that must start flowing when the chunk is loaded (springs; vanilla's scheduled ticks)
    pub fluid_ticks: Vec<[i32; 3]>,
    /// per column (z * 16 + x): the WORLD_SURFACE_WG and OCEAN_FLOOR_WG heights. As in vanilla
    /// they are the terrain's (here after the carvers) and stay as they are while features are
    /// placed: features that use them do not pile up on each other.
    pub wg: Vec<[i16; 2]>,
}

#[derive(Clone, Debug)]
pub enum BlockEntity {
    /// a chest filled from this loot table ("minecraft:chests/simple_dungeon") when opened
    Loot(String),
    /// a monster spawner of this entity
    Spawner(String),
}

impl ProtoChunk {
    #[inline]
    fn index(&self, x: i32, y: i32, z: i32) -> usize {
        (((y - self.min_y) * 16 + z) * 16 + x) as usize
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32, z: i32) -> u16 {
        if y < self.min_y || y >= self.min_y + self.height {
            return AIR;
        }
        self.blocks[self.index(x & 15, y, z & 15)]
    }

    #[inline]
    pub fn set(&mut self, x: i32, y: i32, z: i32, id: u16) {
        if y >= self.min_y && y < self.min_y + self.height {
            let i = self.index(x & 15, y, z & 15);
            self.blocks[i] = id;
        }
    }

    pub fn biome(&self, x: i32, y: i32, z: i32) -> u16 {
        let qy = ((y - self.min_y) >> 2).clamp(0, self.height / 4 - 1);
        self.biomes[((qy * 4 + ((z & 15) >> 2)) * 4 + ((x & 15) >> 2)) as usize]
    }

    /// The y above the highest non-air block of a column.
    pub fn top(&self, x: i32, z: i32) -> i32 {
        for y in (self.min_y..self.min_y + self.height).rev() {
            if self.get(x, y, z) != AIR {
                return y + 1;
            }
        }
        self.min_y
    }
}

pub struct Dimension {
    pub id: String,
    pub settings: NoiseSettings,
    pub graph: Graph,
    pub source: BiomeSource,
    pub sampler: Sampler,
    pub biomes: BiomeNames,
    /// temperature of each biome (by biome index)
    pub temperatures: Vec<f32>,
    pub palette: Palette,
    pub surface: Surface,
    aquifer_random: PositionalRandom,
    default_block: u16,
    default_fluid: u16,
    pub seed: i64,
    /// every carver the biomes use, then Occator's cave mouths
    carvers: Vec<Carver>,
    /// per biome index: its carvers (indices into `carvers`)
    biome_carvers: Vec<Vec<usize>>,
    /// the cave mouths (indices into `carvers`): every chunk of the dimension may start one
    mouths: Vec<usize>,
}

impl Dimension {
    /// The dimension `id` ("minecraft:overworld", "minecraft:the_nether"...) for a seed.
    pub fn load(registry: &Registry, id: &str, seed: i64) -> Result<Dimension, String> {
        let id = crate::registry::full_id(id);
        let def: Value = match registry.dimensions.get(&id) {
            Some(d) => d.clone(),
            None => registry
                .get("worldgen/world_preset", "minecraft:normal")
                .and_then(|p| p["dimensions"].get(&id).cloned())
                .ok_or_else(|| format!("no dimension {id} in the packs"))?,
        };
        Dimension::of(registry, id, &def, seed)
    }

    /// A dimension that generates nothing, for features placed by hand ([`crate::feature`]): it needs no
    /// packs.
    pub fn bare(registry: &Registry) -> Result<Dimension, String> {
        let def = serde_json::json!({"generator": {
            "type": "noise",
            "settings": {"noise": {"min_y": -64, "height": 384}, "sea_level": 63, "default_block": {"Name": "minecraft:stone"}, "default_fluid": {"Name": "minecraft:water"}},
            "biome_source": {"type": "minecraft:fixed", "biome": "minecraft:plains"},
        }});
        Dimension::of(registry, "occator:bare".into(), &def, 0)
    }

    fn of(registry: &Registry, id: String, def: &Value, seed: i64) -> Result<Dimension, String> {
        let generator = &def["generator"];
        if generator["type"].as_str().map(|t| t.trim_start_matches("minecraft:")) != Some("noise") {
            return Err(format!("{id}: generator {} is not a noise generator", generator["type"]));
        }
        let settings_json = match &generator["settings"] {
            Value::String(s) => registry.get("worldgen/noise_settings", s).cloned().ok_or_else(|| format!("no noise settings {s}"))?,
            other => other.clone(),
        };
        let legacy = settings_json["legacy_random_source"].as_bool().unwrap_or(false);
        let random = if legacy { LegacyRandom::new(seed).fork_positional() } else { Xoroshiro::new(seed).fork_positional() };
        let builder = Builder { registry, random: random.clone(), seed, legacy };
        let mut graph = Graph::new();
        let settings = NoiseSettings::from_json(&settings_json, &mut graph, &builder);
        let palette = Palette::default();
        let mut biomes = BiomeNames::default();
        let source = BiomeSource::from_json(&generator["biome_source"], registry, &mut biomes);
        let rule = {
            let mut names = biomes.clone();
            let mut biome_id = |n: &str| names.id(n);
            let mut c = Compiler {
                registry,
                builder: &builder,
                graph: &mut graph,
                palette: &palette,
                biome_id: &mut biome_id,
                min_y: settings.min_y,
                height: settings.height,
                sea_level: settings.sea_level,
                depth: 0,
            };
            let r = c.rule(&settings.surface_rule);
            drop(c);
            biomes = names;
            r
        };
        let surface = Surface::new(rule, &mut graph, &builder, &palette);
        let temperatures = biomes
            .names
            .iter()
            .map(|b| registry.get("worldgen/biome", b).and_then(|v| v["temperature"].as_f64()).unwrap_or(0.8) as f32)
            .collect();
        let aquifer_random = match random.from_hash_of("minecraft:aquifer") {
            AnyRandom::Legacy(mut r) => r.fork_positional(),
            AnyRandom::Xoroshiro(mut r) => r.fork_positional(),
        };
        let default_block = palette.id(&settings.default_block);
        let default_fluid = palette.id(&settings.default_fluid);
        let sampler = settings.sampler();
        // carvers: per biome, in its order (the order seeds them)
        let mut carvers: Vec<Carver> = Vec::new();
        let index_of = |carvers: &mut Vec<Carver>, cid: &str| -> Option<usize> {
            if let Some(i) = carvers.iter().position(|c| c.id == cid) {
                return Some(i);
            }
            let c = Carver::load(registry, cid)?;
            carvers.push(c);
            Some(carvers.len() - 1)
        };
        let biome_carvers = biomes
            .names
            .iter()
            .map(|b| {
                let v = registry.get("worldgen/biome", b).map(|v| v["carvers"].clone()).unwrap_or_default();
                let ids = match &v {
                    Value::Array(a) => a.iter().flat_map(|x| registry.holder_set("worldgen/carver", x)).collect(),
                    Value::Null => Vec::new(),
                    other => registry.holder_set("worldgen/carver", other),
                };
                ids.iter().filter_map(|cid| index_of(&mut carvers, cid)).collect()
            })
            .collect();
        let mut mouths = Vec::new();
        if id == "minecraft:overworld" {
            let mut ids: Vec<String> = registry.ids("worldgen/carver").into_iter().filter(|i| i.starts_with("occator:")).collect();
            ids.sort();
            for cid in ids {
                if let Some(i) = index_of(&mut carvers, &cid) {
                    mouths.push(i);
                }
            }
        }
        Ok(Dimension { id, settings, graph, source, sampler, biomes, temperatures, palette, surface, aquifer_random, default_block, default_fluid, seed, carvers, biome_carvers, mouths })
    }

    pub fn min_y(&self) -> i32 {
        self.settings.min_y
    }

    pub fn height(&self) -> i32 {
        self.settings.height
    }

    /// Ids or kinds the packs referenced but this generator does not know.
    pub fn missing(&self) -> &[String] {
        &self.graph.missing
    }

    pub fn generate(&self, cx: i32, cz: i32, e: &mut Eval) -> ProtoChunk {
        e.clear();
        let (min_y, height) = (self.settings.min_y, self.settings.height);
        let (bx, bz) = (cx * 16, cz * 16);
        let mut chunk = ProtoChunk { x: cx, z: cz, min_y, height, blocks: vec![AIR; (16 * 16 * height) as usize], biomes: vec![0; (16 * height / 4).max(1) as usize], block_entities: Vec::new(), fluid_ticks: Vec::new(), wg: Vec::new() };

        let timing = std::env::var_os("WORLDGEN_TIMING").is_some();
        let t0 = std::time::Instant::now();
        // biomes, per 4x4x4 cell
        for qy in 0..height / 4 {
            for qz in 0..4 {
                for qx in 0..4 {
                    let b = self.source.biome(&self.graph, &self.sampler, e, (bx >> 2) + qx, (min_y >> 2) + qy, (bz >> 2) + qz);
                    chunk.biomes[((qy * 4 + qz) * 4 + qx) as usize] = b;
                }
            }
        }

        let t1 = std::time::Instant::now();
        // terrain and fluids
        let global = GlobalFluid {
            sea: FluidStatus { level: self.settings.sea_level, fluid: self.default_fluid },
            lava: FluidStatus { level: -54, fluid: LAVA },
        };
        let mut aquifer = Aquifer::new(&self.graph, self.settings.aquifers, self.aquifer_random.clone(), global, [bx, min_y, bz], [16, height, 16], e);
        let fd = self.settings.router.final_density;
        if timing {
            let t = std::time::Instant::now();
            let mut sum = 0.0;
            let mut e2 = Eval::default();
            e2.counts = Some(Vec::new());
            for x in 0..16 {
                for z in 0..16 {
                    for y in (min_y..min_y + height).rev() {
                        sum += self.graph.compute(fd, &mut e2, bx + x, y, bz + z);
                    }
                }
            }
            eprintln!("  density only: {:?} ({sum})", t.elapsed());
            let mut by_kind: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
            for (i, c) in e2.counts.as_ref().unwrap().iter().enumerate() {
                let k = format!("{:?}", self.graph.nodes[i]);
                let k = k.split(|ch: char| !ch.is_alphanumeric()).next().unwrap_or("").to_string();
                *by_kind.entry(k).or_default() += c;
            }
            let mut v: Vec<_> = by_kind.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1));
            eprintln!("  {:?}", &v[..v.len().min(14)]);
        }
        for x in 0..16 {
            for z in 0..16 {
                for y in (min_y..min_y + height).rev() {
                    let d = self.graph.compute(fd, e, bx + x, y, bz + z);
                    let id = match aquifer.substance(e, bx + x, y, bz + z, d) {
                        None => self.default_block,
                        Some(f) => f,
                    };
                    if id != AIR {
                        chunk.set(x, y, z, id);
                    }
                }
            }
        }

        let t2 = std::time::Instant::now();
        self.build_surface(&mut chunk, e);
        self.carve(&mut chunk, e, &mut aquifer);
        // the worldgen heightmaps, frozen from here on
        let fluid = |id: u16| id == WATER || id == LAVA || id == self.default_fluid;
        chunk.wg = (0..256)
            .map(|i| {
                let (x, z) = (i % 16, i / 16);
                let surface = chunk.top(x, z);
                let mut floor = surface - 1;
                while floor >= min_y && (chunk.get(x, floor, z) == AIR || fluid(chunk.get(x, floor, z))) {
                    floor -= 1;
                }
                [surface as i16, (floor + 1) as i16]
            })
            .collect();
        if timing {
            eprintln!("chunk {cx},{cz}: biomes {:?}, terrain {:?}, surface {:?}", t1 - t0, t2 - t1, t2.elapsed());
        }
        chunk
    }

    /// The biome a carver starting in chunk (cx, cz) belongs to (sampled at y 0), cached.
    fn carver_biome(&self, cx: i32, cz: i32, e: &mut Eval) -> u16 {
        thread_local! {
            static CACHE: std::cell::RefCell<std::collections::HashMap<(usize, i32, i32), u16>> = std::cell::RefCell::new(std::collections::HashMap::new());
        }
        let key = (self as *const Dimension as usize, cx, cz);
        if let Some(b) = CACHE.with(|c| c.borrow().get(&key).copied()) {
            return b;
        }
        let b = self.source.biome(&self.graph, &self.sampler, e, cx * 4, 0, cz * 4);
        CACHE.with(|c| {
            let mut c = c.borrow_mut();
            if c.len() > 400_000 {
                c.clear();
            }
            c.insert(key, b);
        });
        b
    }

    /// Carvers and cave mouths: marks what they take out of this chunk, then fills it with air or
    /// the aquifer's fluid (grass taken off the top moves down onto the dirt below).
    fn carve(&self, chunk: &mut ProtoChunk, e: &mut Eval, aquifer: &mut Aquifer) {
        if self.carvers.is_empty() {
            return;
        }
        let (cx, cz) = (chunk.x, chunk.z);
        let (min_y, height) = (self.settings.min_y, self.settings.height);
        let tops: Vec<i32> = (0..256).map(|i| chunk.top(i % 16, i / 16)).collect();
        let ctx = carver::Ctx { seed: self.seed, min_y, height, sea_level: self.settings.sea_level, biome_names: &self.biomes.names, tops: &tops };
        let mut mask = Mask::new(min_y + 1, min_y + height - 1 - 7);
        let surface_df = self.settings.router.surface_level;
        for dx in -8..=8 {
            for dz in -8..=8 {
                let (sx, sz) = (cx + dx, cz + dz);
                let b = self.carver_biome(sx, sz, e);
                let Some(list) = self.biome_carvers.get(b as usize) else { continue };
                for (index, &ci) in list.iter().enumerate() {
                    let mut r = carver::start_random(self.seed.wrapping_add(index as i64), sx, sz);
                    carver::carve(&self.carvers[ci], &ctx, &mut r, sx, sz, cx, cz, &mut mask, &mut |_, _| 0);
                }
            }
        }
        let reach = self.mouths.iter().map(|&i| self.carvers[i].reach).max().unwrap_or(0);
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                let (sx, sz) = (cx + dx, cz + dz);
                for (index, &ci) in self.mouths.iter().enumerate() {
                    if self.carvers[ci].reach < dx.abs().max(dz.abs()) {
                        continue;
                    }
                    let mut r = carver::start_random(self.seed.wrapping_add(7_919 + index as i64), sx, sz);
                    let mut surface = |x: i32, z: i32| self.graph.compute(surface_df, e, x, 0, z).floor() as i32;
                    carver::carve(&self.carvers[ci], &ctx, &mut r, sx, sz, cx, cz, &mut mask, &mut surface);
                }
            }
        }
        if !mask.any && mask.piles.is_empty() && mask.replace.is_empty() {
            return;
        }
        let id = |n: &str| self.palette.id(&crate::block::BlockState::new(n));
        let (bedrock, grass, mycelium, dirt) = (id("minecraft:bedrock"), id("minecraft:grass_block"), id("minecraft:mycelium"), id("minecraft:dirt"));
        let (bx, bz) = (cx * 16, cz * 16);
        for x in 0..16 {
            for z in 0..16 {
                let mut top = None;
                for y in (mask.min_y..=mask.max_y).rev() {
                    if !mask.get(x as usize, y, z as usize) {
                        continue;
                    }
                    let old = chunk.get(x, y, z);
                    if old == bedrock {
                        continue;
                    }
                    if old == grass || old == mycelium {
                        top = Some(old);
                    }
                    // None: the aquifer keeps a wall of stone here (openings are always dry)
                    let new = if mask.is_dry(x as usize, y, z as usize) { AIR } else {
                        let Some(new) = aquifer.substance(e, bx + x, y, bz + z, 0.0) else { continue };
                        new
                    };
                    chunk.set(x, y, z, new);
                    if let Some(t) = top {
                        if chunk.get(x, y - 1, z) == dirt {
                            chunk.set(x, y - 1, z, t);
                        }
                    }
                }
            }
        }
        let fluid = |id: u16| id == WATER || id == LAVA || id == self.default_fluid;
        for (x, y, z, b) in &mask.replace {
            let old = chunk.get(*x as i32, *y, *z as i32);
            if old != AIR && old != bedrock && !fluid(old) {
                chunk.set(*x as i32, *y, *z as i32, id(b));
            }
        }
        for (x, y, z, b) in &mask.fills {
            chunk.set(*x as i32, *y, *z as i32, id(b));
        }
        for (x, z, pile) in &mask.piles {
            let top = chunk.top(*x as i32, *z as i32);
            if fluid(chunk.get(*x as i32, top - 1, *z as i32)) || top <= min_y {
                continue;
            }
            // the grass under a pile is dirt now
            if chunk.get(*x as i32, top - 1, *z as i32) == grass {
                chunk.set(*x as i32, top - 1, *z as i32, dirt);
            }
            for (i, b) in pile.iter().enumerate() {
                chunk.set(*x as i32, top + i as i32, *z as i32, id(b));
            }
        }
        for (qx, y, qz, b) in &mask.biomes {
            let qy = ((y - min_y) >> 2).clamp(0, height / 4 - 1);
            chunk.biomes[((qy * 4 + *qz as i32) * 4 + *qx as i32) as usize] = *b;
        }
    }

    fn build_surface(&self, chunk: &mut ProtoChunk, e: &mut Eval) {
        let (min_y, max_y) = (chunk.min_y, chunk.min_y + chunk.height - 1);
        let (bx, bz) = (chunk.x * 16, chunk.z * 16);
        let tops: Vec<i32> = (0..256).map(|i| chunk.top(i % 16, i / 16)).collect();
        let top = |x: i32, z: i32| tops[(z.clamp(0, 15) * 16 + x.clamp(0, 15)) as usize];
        let is_fluid = |id: u16| id == WATER || id == LAVA || id == self.default_fluid;
        for x in 0..16 {
            for z in 0..16 {
                let (wx, wz) = (bx + x, bz + z);
                let depth = self.surface.surface_depth(&self.graph, wx, wz);
                let secondary = self.surface.secondary(&self.graph, wx, wz);
                let min_surface = self.surface.min_surface_level(&self.graph, e, self.settings.router.surface_level, wx, wz, depth);
                let steep = top(x, z + 1) >= top(x, z - 1) + 4 || top(x - 1, z) >= top(x + 1, z) + 4;
                let mut stone_above = 0;
                let mut water_height = i32::MIN;
                let mut next_ceiling = i32::MAX;
                let mut y = max_y;
                while y >= min_y {
                    let old = chunk.get(x, y, z);
                    if old == AIR {
                        stone_above = 0;
                        water_height = i32::MIN;
                        y -= 1;
                        continue;
                    }
                    if is_fluid(old) {
                        if water_height == i32::MIN {
                            water_height = y + 1;
                        }
                        y -= 1;
                        continue;
                    }
                    if next_ceiling >= y {
                        next_ceiling = i32::MIN;
                        let mut ly = y - 1;
                        while ly >= min_y - 1 {
                            if ly < min_y {
                                next_ceiling = min_y;
                                break;
                            }
                            let s = chunk.get(x, ly, z);
                            if s == AIR || is_fluid(s) {
                                next_ceiling = ly + 1;
                                break;
                            }
                            ly -= 1;
                        }
                    }
                    stone_above += 1;
                    let stone_below = y - next_ceiling + 1;
                    // only the default block (stone) is replaced by the rules
                    if old == self.default_block {
                        let ctx = Ctx {
                            graph: &self.graph,
                            x: wx,
                            y,
                            z: wz,
                            stone_above,
                            stone_below,
                            water_height,
                            surface_depth: depth,
                            secondary,
                            min_surface,
                            biome: chunk.biome(x, y, z),
                            steep,
                            temps: &self.temperatures,
                            sea_level: self.settings.sea_level,
                        };
                        if let Some(b) = self.surface.apply(&ctx, e) {
                            chunk.set(x, y, z, b);
                        }
                    }
                    y -= 1;
                }
            }
        }
        let _ = STONE;
    }
}
