//! Decoration: the placed features of every biome in a chunk's 3x3 region, step by step (the 11
//! generation steps of vanilla), each seeded as vanilla does (decoration seed from the world seed
//! and chunk origin, then one per feature index and step).

pub mod blocks;
pub mod features;
pub mod place;
pub mod region;
pub mod template;
pub mod tree;
pub mod underground;
pub mod ocean;

use crate::chunk::Dimension;
use crate::random::{AnyRandom, Random, Xoroshiro};
use crate::registry::{Registry, full_id};
use place::Placing;
use region::Region;
use std::collections::HashSet;

/// Placed feature ids of each biome (by the dimension's biome index), per step.
pub struct BiomeFeatures {
    pub steps: Vec<Vec<Vec<String>>>,
}

impl BiomeFeatures {
    pub fn load(dim: &Dimension, registry: &Registry) -> BiomeFeatures {
        let steps = dim
            .biomes
            .names
            .iter()
            .map(|b| {
                let Some(def) = registry.get("worldgen/biome", b) else { return Vec::new() };
                def["features"]
                    .as_array()
                    .map(|steps| steps.iter().map(|s| registry.holder_set("worldgen/placed_feature", s)).collect())
                    .unwrap_or_default()
            })
            .collect();
        BiomeFeatures { steps }
    }

    pub fn has(&self, biome: u16, step: usize, feature: &str) -> bool {
        self.steps.get(biome as usize).and_then(|s| s.get(step)).is_some_and(|list| list.iter().any(|f| f == feature))
    }
}

fn decoration_seed(seed: i64, x: i32, z: i32) -> i64 {
    let mut r = Xoroshiro::new(seed);
    let a = r.next_long() | 1;
    let b = r.next_long() | 1;
    (x as i64).wrapping_mul(a).wrapping_add((z as i64).wrapping_mul(b)) ^ seed
}

/// Decorates the centre chunk of the region.
pub fn decorate(reg: &mut Region, features: &BiomeFeatures, seed: i64) {
    let (bx, bz) = (reg.cx * 16, reg.cz * 16);
    // the biomes of the 3x3 chunks, in a fixed order
    let mut biomes: Vec<u16> = Vec::new();
    for row in &reg.chunks {
        for c in row.iter().flatten() {
            for b in &c.biomes {
                if !biomes.contains(b) {
                    biomes.push(*b);
                }
            }
        }
    }
    biomes.sort();
    let deco = decoration_seed(seed, bx, bz);
    let start = [bx, reg.min_y, bz];
    for step in 0..11 {
        let mut order: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for b in &biomes {
            if let Some(list) = features.steps.get(*b as usize).and_then(|s| s.get(step)) {
                for f in list {
                    if seen.insert(f.clone()) {
                        order.push(f.clone());
                    }
                }
            }
        }
        for (index, id) in order.iter().enumerate() {
            let mut r = AnyRandom::Xoroshiro(Xoroshiro::new(deco.wrapping_add(index as i64).wrapping_add(10000 * step as i64)));
            let check = |b: u16, s: usize, f: &str| features.has(b, s, f);
            let ctx = Placing { top: id, step, biome_features: &check };
            let placed = serde_json::Value::String(full_id(id));
            if timing() {
                let t = std::time::Instant::now();
                features::place_placed(&placed, reg, &mut r, start, &ctx, 0);
                let mut m = FEATURE_TIMES.lock().unwrap();
                let e = m.get_or_insert_with(Default::default).entry(id.clone()).or_insert((0, 0));
                e.0 += t.elapsed().as_micros() as u64;
                e.1 += 1;
            } else {
                features::place_placed(&placed, reg, &mut r, start, &ctx, 0);
            }
        }
    }
}

fn timing() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("WORLDGEN_TIMING").is_some())
}

/// Per feature: (microseconds, runs), when WORLDGEN_TIMING is set.
pub static FEATURE_TIMES: std::sync::Mutex<Option<std::collections::HashMap<String, (u64, u64)>>> = std::sync::Mutex::new(None);

/// The slowest features so far.
pub fn print_feature_times(n: usize) {
    let m = FEATURE_TIMES.lock().unwrap();
    let Some(m) = m.as_ref() else { return };
    let mut v: Vec<_> = m.iter().collect();
    v.sort_by(|a, b| b.1.0.cmp(&a.1.0));
    let total: u64 = v.iter().map(|x| x.1.0).sum();
    eprintln!("features total {:.0} ms", total as f64 / 1000.0);
    for (id, (us, runs)) in v.into_iter().take(n) {
        eprintln!("  {id}: {:.0} ms in {runs} runs ({:.2} ms each)", *us as f64 / 1000.0, *us as f64 / 1000.0 / *runs as f64);
    }
}
