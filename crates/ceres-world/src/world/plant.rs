//! Trees, and everything else the Java generator decorates a world with, put by hand in any world:
//! the 3x3 chunks around it are handed to the generator, and what it changed comes back. Nothing in the
//! world changes here. Works without Mojang's data when the feature comes written in full.

use super::java_gen::{bedrock_biome, bedrock_block, java_of_block, registry};
use super::*;
use ceres_worldgen::feature::{blocks::Blocks, features, place::Placing, region::Region, template};
use ceres_worldgen::random::{AnyRandom, Random, Xoroshiro};
use ceres_worldgen::{BlockState, Dimension, ProtoChunk};
use serde_json::Value;
use std::cell::RefCell;

/// A block to put: where, which one, and whether it stands in water.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planted {
    pub at: [i32; 3],
    pub id: i32,
    pub wet: bool,
}

/// A structure of the game's own files.
pub struct Structure {
    pub size: [i32; 3],
    pub blocks: Vec<Planted>,
}

struct Garden {
    dim: Dimension,
    blocks: Blocks,
    random: AnyRandom,
    /// palette id -> what it is here
    ids: Vec<(i32, bool)>,
    /// what it is here -> palette id
    java: HashMap<i32, u16>,
    /// biome here -> index of the generator
    biomes: HashMap<i32, u16>,
}

thread_local!(static GARDEN: RefCell<Option<Garden>> = const { RefCell::new(None) });

/// Under water without saying so.
fn lives_in_water(s: &BlockState) -> bool {
    s.prop("waterlogged") == Some("true") || ["seagrass", "tall_seagrass", "kelp", "kelp_plant"].contains(&s.name.trim_start_matches("minecraft:"))
}

fn full(id: &str) -> String {
    ceres_worldgen::registry::full_id(id)
}

/// The features and the structures a server with the vanilla data can place by name.
pub fn names() -> (Vec<String>, Vec<String>) {
    let mut features = registry().ids("worldgen/feature");
    features.extend(registry().ids("worldgen/configured_feature"));
    features.sort();
    features.dedup();
    let mut structures = Vec::new();
    for root in registry().paths.iter().filter(|p| p.is_dir()) {
        let Ok(spaces) = std::fs::read_dir(root.join("data")) else { continue };
        for space in spaces.flatten() {
            let name = space.file_name().to_string_lossy().into_owned();
            collect(&space.path().join("structure"), &format!("{name}:"), &mut structures);
        }
    }
    structures.sort();
    structures.dedup();
    (features, structures)
}

fn collect(dir: &Path, prefix: &str, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if e.path().is_dir() {
            collect(&e.path(), &format!("{prefix}{name}/"), out);
        } else if let Some(name) = name.strip_suffix(".nbt") {
            out.push(format!("{prefix}{name}"));
        }
    }
}

impl Garden {
    fn new() -> Res<Garden> {
        ceres_worldgen::feature::blocks::load(&java_gen::data_dir().join("java_blocks.json"));
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.as_nanos() as i64);
        Ok(Garden {
            dim: Dimension::bare(registry())?,
            blocks: Blocks::default(),
            random: AnyRandom::Xoroshiro(Xoroshiro::new(seed)),
            ids: Vec::new(),
            java: HashMap::new(),
            biomes: HashMap::new(),
        })
    }

    fn java_id(&mut self, id: i32, gd: &GameData) -> u16 {
        if id == gd.air_id {
            return 0;
        }
        let dim = &self.dim;
        *self.java.entry(id).or_insert_with(|| {
            let text = java_of_block(id, gd);
            let (name, inside) = text.strip_suffix(']').and_then(|t| t.split_once('[')).unwrap_or((&text, ""));
            let mut properties: Vec<(String, String)> = inside.split(',').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.into(), v.into())).collect();
            // a fluid at rest is the palette's own
            if properties == [("level".to_string(), "0".to_string())] {
                properties.clear();
            }
            dim.palette.id(&BlockState { name: name.into(), properties })
        })
    }

    fn here(&mut self, java: u16, gd: &GameData) -> (i32, bool) {
        while self.ids.len() <= java as usize {
            let s = self.dim.palette.get(self.ids.len() as u16);
            self.ids.push((bedrock_block(&s, gd), lives_in_water(&s)));
        }
        self.ids[java as usize]
    }

    fn chunk(&mut self, w: &mut World, x: i32, z: i32, gd: &GameData) -> Box<ProtoChunk> {
        let height = (SUBCHUNK_COUNT * 16) as i32;
        let mut p = Box::new(ProtoChunk {
            x,
            z,
            min_y: MIN_Y,
            height,
            blocks: vec![0; (height * 256) as usize],
            biomes: vec![0; (height / 4 * 16) as usize],
            block_entities: Vec::new(),
            fluid_ticks: Vec::new(),
            wg: Vec::new(),
        });
        let mut cells = [0; 4096];
        let (mut last, mut java) = (gd.air_id, 0);
        for s in MIN_SUBCHUNK..=MAX_SUBCHUNK {
            if w.read_section([x, s, z], 0, &mut cells, gd) != Some(true) {
                continue;
            }
            for (i, id) in cells.iter().enumerate() {
                if *id != last {
                    last = *id;
                    java = self.java_id(last, gd);
                }
                if java != 0 {
                    let i = i as i32;
                    p.set(i >> 8, s * 16 + (i & 15), i >> 4 & 15, java);
                }
            }
        }
        // one biome for each column of the chunk is enough to choose the plants
        let biome = w.biome_at([x * 16 + 8, 64, z * 16 + 8], gd);
        let (names, temperatures) = (&mut self.dim.biomes, &mut self.dim.temperatures);
        let index = *self.biomes.entry(biome).or_insert_with(|| {
            let java = registry().ids("worldgen/biome").into_iter().find(|n| bedrock_biome(n, 0.8, "minecraft:overworld") == biome);
            java.map_or(0, |n| {
                let index = names.id(&n);
                temperatures.resize(names.names.len(), 0.8);
                temperatures[index as usize] = registry().get("worldgen/biome", &n).and_then(|v| v["temperature"].as_f64()).unwrap_or(0.8) as f32;
                index
            })
        });
        p.biomes.fill(index);
        p
    }
}

impl World {
    /// Places a feature (its name, or its definition) at each of these positions, all of the same chunk.
    /// Returns what has to change and how many took.
    pub fn grow(&mut self, feature: &Value, at: &[[i32; 3]], gd: &GameData) -> Res<(Vec<Planted>, usize)> {
        let Some(first) = at.first() else { return Ok((Vec::new(), 0)) };
        let (cx, cz) = (first[0] >> 4, first[2] >> 4);
        if at.iter().any(|p| (p[0] >> 4, p[2] >> 4) != (cx, cz)) {
            return Err("the positions are not of the same chunk".into());
        }
        let feature = match feature.as_str().map(full) {
            Some(id) => ["worldgen/feature", "worldgen/configured_feature"].iter().find_map(|r| registry().get(r, &id)).ok_or_else(|| format!("unknown feature {id}"))?,
            None => feature,
        };
        GARDEN.with_borrow_mut(|garden| {
            if garden.is_none() {
                *garden = Some(Garden::new()?);
            }
            let g = garden.as_mut().unwrap();
            let mut chunks: [[Option<Box<ProtoChunk>>; 3]; 3] = Default::default();
            for (dz, row) in chunks.iter_mut().enumerate() {
                for (dx, c) in row.iter_mut().enumerate() {
                    *c = Some(g.chunk(self, cx + dx as i32 - 1, cz + dz as i32 - 1, gd));
                }
            }
            let before: Vec<Vec<u16>> = chunks.iter().flatten().flatten().map(|c| c.blocks.clone()).collect();
            let mut reg = Region { dim: &g.dim, registry: registry(), blocks: &mut g.blocks, cx, cz, chunks, min_y: MIN_Y, max_y: MAX_Y };
            let ctx = Placing { top: "", step: 0, biome_features: &|_, _, _| true };
            let seed = g.random.next_long();
            let mut random = AnyRandom::Xoroshiro(Xoroshiro::new(seed));
            let took = at.iter().filter(|p| features::place_feature(feature, &mut reg, &mut random, **p, &ctx, 0)).count();
            let after = std::mem::take(&mut reg.chunks);
            let mut changed = Vec::new();
            for (c, old) in after.iter().flatten().flatten().zip(&before) {
                for (i, (new, old)) in c.blocks.iter().zip(old).enumerate() {
                    if new != old {
                        let i = i as i32;
                        let (id, wet) = g.here(*new, gd);
                        changed.push(Planted { at: [c.x * 16 + (i & 15), MIN_Y + (i >> 8), c.z * 16 + (i >> 4 & 15)], id, wet });
                    }
                }
            }
            Ok((changed, took))
        })
    }
}

/// A structure file of the packs ("minecraft:igloo/top"), block by block.
pub fn structure(id: &str, gd: &GameData) -> Option<Structure> {
    if id.contains("..") {
        return None;
    }
    let t = template::get(registry(), &full(id))?;
    let kept = t.blocks.iter().filter(|b| b.state.name != "minecraft:structure_void" && b.state.name != "minecraft:structure_block");
    let blocks = kept.map(|b| {
        // a jigsaw becomes what it says it will be
        let end = b.nbt.as_ref().and_then(|n| n.get("final_state")).and_then(|t| t.str().map(BlockState::parse));
        let state = if b.state.name == "minecraft:jigsaw" { end.unwrap_or_else(|| BlockState::new("minecraft:air")) } else { b.state.clone() };
        Planted { at: b.pos, id: bedrock_block(&state, gd), wet: lives_in_water(&state) }
    });
    Some(Structure { size: t.size, blocks: blocks.collect() })
}

/// Reads the table of Java's blocks on a thread of its own: the first schematic or tree does not hold
/// the server then.
pub fn warm_up() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let _ = std::thread::Builder::new().name("java-blocks".into()).spawn(|| {
            java_gen::warm_up();
            ceres_worldgen::feature::blocks::load(&java_gen::data_dir().join("java_blocks.json"));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_tree_grows_in_a_world_without_a_generator() {
        let gd = GameData::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")).unwrap();
        let dir = std::env::temp_dir().join(format!("occator-plant-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut w = World::create(&dir, "plant", &Generator::None, &gd).unwrap();
        let ground: Cells = std::array::from_fn(|i| if i & 15 == 15 { gd.default_block("grass_block").unwrap() } else { gd.air_id });
        for x in 9..=11 {
            for z in 9..=11 {
                w.write_section([x, 3, z], 0, &ground, &gd);
            }
        }
        let oak = json!({"type": "tree", "trunk_provider": {"id": "oak_log", "properties": {"axis": "y"}}, "foliage_provider": {"id": "oak_leaves"},
            "trunk_placer": {"type": "straight_trunk_placer", "base_height": 5, "height_rand_a": 0, "height_rand_b": 0},
            "foliage_placer": {"type": "blob_foliage_placer", "radius": 2, "offset": 0, "height": 3}, "minimum_size": {"type": "two_layers_feature_size"}, "ignore_vines": true});
        let (blocks, took) = w.grow(&oak, &[[168, 64, 168]], &gd).unwrap();
        let count = |n: &str| blocks.iter().filter(|b| gd.block_name(b.id) == format!("minecraft:{n}")).count();
        assert_eq!((took, count("oak_log"), count("dirt")), (1, 5, 1));
        assert!(count("oak_leaves") > 40, "{}", count("oak_leaves"));
        // the world is as it was
        assert_eq!(w.get_block([168, 64, 168], &gd), gd.air_id);
        // under a low ceiling it does not fit
        w.set_block([168, 66, 168], gd.default_block("stone").unwrap(), &gd);
        assert_eq!(w.grow(&oak, &[[168, 64, 168]], &gd).unwrap().1, 0);
        assert!(w.grow(&json!("no_such_thing"), &[[0, 0, 0]], &gd).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
