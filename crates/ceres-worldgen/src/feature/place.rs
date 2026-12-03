//! The building blocks of features, read straight from their JSON: int, float and height
//! providers, block state providers, block predicates, ore rule tests and the placement
//! modifiers of placed features.

use super::region::{Heightmap, Region};
use super::blocks::{FULL_CUBE, LIQUID, REPLACEABLE, SOLID};
use crate::block::{AIR, BlockState};
use crate::noise::{NoiseParams, NormalNoise};
use crate::random::{AnyRandom, LegacyRandom, Random};
use crate::registry::full_id;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;

pub type Pos = [i32; 3];

pub fn next_bool(r: &mut AnyRandom) -> bool {
    r.next_long() & 1 != 0
}

pub fn offset_of(v: &Value) -> Pos {
    let a = v.as_array();
    let g = |i: usize| a.and_then(|a| a.get(i)).and_then(|x| x.as_i64()).unwrap_or(0) as i32;
    [g(0), g(1), g(2)]
}

pub fn add(p: Pos, o: Pos) -> Pos {
    [p[0] + o[0], p[1] + o[1], p[2] + o[2]]
}

/// Direction names -> offsets.
pub fn direction(s: &str) -> Pos {
    match s.trim_start_matches("minecraft:") {
        "down" => [0, -1, 0],
        "up" => [0, 1, 0],
        "north" => [0, 0, -1],
        "south" => [0, 0, 1],
        "west" => [-1, 0, 0],
        _ => [1, 0, 0],
    }
}

pub const HORIZONTAL: [(&str, Pos); 4] = [("north", [0, 0, -1]), ("south", [0, 0, 1]), ("west", [-1, 0, 0]), ("east", [1, 0, 0])];

// ---------------------------------------------------------------- numbers

/// IntProvider: a number or {type: constant|uniform|biased_to_bottom|clamped|clamped_normal|
/// weighted_list|trapezoid}.
pub fn int(v: &Value, r: &mut AnyRandom) -> i32 {
    if let Some(n) = v.as_i64() {
        return n as i32;
    }
    if let Some(n) = v.as_f64() {
        return n as i32;
    }
    let g = |k: &str| v[k].as_i64().unwrap_or(0) as i32;
    match v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
        "constant" => int(&v["value"], r),
        "uniform" => {
            let (lo, hi) = (g("min_inclusive"), g("max_inclusive"));
            if hi <= lo { lo } else { lo + r.next_int_bounded(hi - lo + 1) }
        }
        "biased_to_bottom" => {
            let (lo, hi) = (g("min_inclusive"), g("max_inclusive"));
            let a = r.next_int_bounded((hi - lo + 1).max(1));
            lo + r.next_int_bounded(a + 1)
        }
        "very_biased_to_bottom" => {
            let (lo, hi) = (g("min_inclusive"), g("max_inclusive"));
            let inner = v["inner"].as_i64().unwrap_or(1) as i32;
            if hi - lo - inner < 0 {
                return lo;
            }
            let between = |r: &mut AnyRandom, a: i32, b: i32| if b <= a { a } else { a + r.next_int_bounded(b - a + 1) };
            let upper = between(r, lo + inner, hi);
            let biased = between(r, lo, upper - 1);
            between(r, lo, biased - 1 + inner)
        }
        "clamped" => int(&v["source"], r).clamp(g("min_inclusive"), g("max_inclusive").max(g("min_inclusive"))),
        "clamped_normal" => {
            let n = v["mean"].as_f64().unwrap_or(0.0) + gaussian(r) * v["deviation"].as_f64().unwrap_or(1.0);
            (n as i32).clamp(g("min_inclusive").min(g("min")), g("max_inclusive").max(g("max")))
        }
        "weighted_list" => {
            let list = v["distribution"].as_array().cloned().unwrap_or_default();
            match weighted(&list, r) {
                Some(e) => int(&e["data"], r),
                None => 0,
            }
        }
        "trapezoid" => {
            let (lo, hi, plateau) = (g("min"), g("max"), g("plateau"));
            let range = hi - lo;
            let half = (range - plateau) / 2;
            let rest = range - half;
            lo + r.next_int_bounded(rest + 1) + r.next_int_bounded(half + 1)
        }
        _ => 0,
    }
}

/// FloatProvider.
pub fn float(v: &Value, r: &mut AnyRandom) -> f32 {
    if let Some(n) = v.as_f64() {
        return n as f32;
    }
    let g = |k: &str| v[k].as_f64().unwrap_or(0.0) as f32;
    match v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
        "constant" => float(&v["value"], r),
        "uniform" => g("min_inclusive") + r.next_float() * (g("max_exclusive") - g("min_inclusive")),
        "clamped_normal" => (g("mean") + gaussian(r) as f32 * g("deviation")).clamp(g("min"), g("max")),
        "trapezoid" => {
            let (lo, hi, plateau) = (g("min"), g("max"), g("plateau"));
            let range = hi - lo;
            let half = (range - plateau) / 2.0;
            lo + r.next_float() * (range - half) + r.next_float() * half
        }
        _ => 0.0,
    }
}

pub fn gaussian(r: &mut AnyRandom) -> f64 {
    // Box-Muller (vanilla uses java.util.Random.nextGaussian; any normal sample will do)
    let (u, v) = (r.next_double().max(1e-12), r.next_double());
    (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
}

/// A weighted entry of [{data, weight}].
pub fn weighted<'v>(list: &'v [Value], r: &mut AnyRandom) -> Option<&'v Value> {
    let total: i64 = list.iter().map(|e| e["weight"].as_i64().unwrap_or(1)).sum();
    if total <= 0 {
        return None;
    }
    let mut pick = r.next_int_bounded(total as i32) as i64;
    for e in list {
        pick -= e["weight"].as_i64().unwrap_or(1);
        if pick < 0 {
            return Some(e);
        }
    }
    list.last()
}

/// Vertical anchors: {absolute|above_bottom|below_top|relative_to_sea_level}.
pub fn anchor(v: &Value, reg: &Region) -> i32 {
    if let Some(a) = v["absolute"].as_i64() {
        a as i32
    } else if let Some(a) = v["above_bottom"].as_i64() {
        reg.min_y + a as i32
    } else if let Some(a) = v["below_top"].as_i64() {
        reg.max_y - a as i32
    } else if let Some(a) = v["relative_to_sea_level"].as_i64() {
        reg.sea_level() + a as i32
    } else {
        0
    }
}

/// HeightProvider (height_range).
pub fn height(v: &Value, reg: &Region, r: &mut AnyRandom) -> Option<i32> {
    let lo = anchor(&v["min_inclusive"], reg);
    let hi = anchor(&v["max_inclusive"], reg);
    match v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
        "constant" => Some(anchor(&v["value"], reg)),
        "uniform" => (hi >= lo).then(|| lo + r.next_int_bounded(hi - lo + 1)),
        "biased_to_bottom" => {
            let inner = v["inner"].as_i64().unwrap_or(1) as i32;
            (hi - lo - inner + 1 > 0).then(|| {
                let a = r.next_int_bounded(hi - lo - inner + 1);
                lo + r.next_int_bounded(a + inner)
            })
        }
        "very_biased_to_bottom" => {
            let inner = v["inner"].as_i64().unwrap_or(1) as i32;
            (hi - lo - inner + 1 > 0).then(|| {
                let a = lo + inner + r.next_int_bounded(hi - lo - inner + 1);
                let b = lo + r.next_int_bounded((a - lo).max(1));
                lo + r.next_int_bounded((b - lo + inner).max(1))
            })
        }
        "trapezoid" => {
            let plateau = v["plateau"].as_i64().unwrap_or(0) as i32;
            let range = hi - lo;
            (range >= 0).then(|| {
                if plateau >= range {
                    lo + r.next_int_bounded(range + 1)
                } else {
                    let half = (range - plateau) / 2;
                    lo + r.next_int_bounded(range - half + 1) + r.next_int_bounded(half + 1)
                }
            })
        }
        "weighted_list" => {
            let list = v["distribution"].as_array().cloned().unwrap_or_default();
            let e = weighted(&list, r)?;
            height(&e["data"], reg, r)
        }
        _ => (hi >= lo).then(|| lo + r.next_int_bounded(hi - lo + 1)),
    }
}

// ---------------------------------------------------------------- block states

/// Noises of noise-based state providers, by (seed, definition).
static NOISES: Mutex<Option<HashMap<String, std::sync::Arc<NormalNoise>>>> = Mutex::new(None);

fn provider_noise(seed: i64, params: &Value) -> std::sync::Arc<NormalNoise> {
    // definitions live in the registry for the whole run: their address is a key that costs nothing
    thread_local! {
        static NEAR: std::cell::RefCell<HashMap<(i64, usize), std::sync::Arc<NormalNoise>>> = std::cell::RefCell::new(HashMap::new());
    }
    let fast = (seed, params as *const Value as usize);
    if let Some(n) = NEAR.with(|m| m.borrow().get(&fast).cloned()) {
        return n;
    }
    let n = shared_noise(seed, params);
    NEAR.with(|m| m.borrow_mut().insert(fast, n.clone()));
    n
}

fn shared_noise(seed: i64, params: &Value) -> std::sync::Arc<NormalNoise> {
    let key = format!("{seed}:{params}");
    let mut g = NOISES.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    map.entry(key)
        .or_insert_with(|| std::sync::Arc::new(NormalNoise::create(&mut LegacyRandom::new(seed), &NoiseParams::from_json(params))))
        .clone()
}

fn state_list(v: &Value) -> Vec<BlockState> {
    v.as_array().map(|a| a.iter().map(BlockState::from_json).collect()).unwrap_or_default()
}

/// BlockStateProvider: a block, {id, properties}, a provider id in the registry, or {type: simple|
/// weighted|rotated|noise|dual_noise|noise_threshold|randomized_int|rule_based}. None = nothing.
pub fn provide(v: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> Option<BlockState> {
    match v {
        Value::String(s) => {
            let registry = reg.registry;
            if let Some(def) = registry.get("worldgen/block_state_provider", s) {
                return provide(def, reg, r, pos);
            }
            return Some(BlockState::from_json(v));
        }
        Value::Object(o) if o.contains_key("id") || o.contains_key("Name") => return Some(BlockState::from_json(v)),
        Value::Object(_) => {}
        _ => return None,
    }
    let ty = v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:");
    match ty {
        "simple_state_provider" | "simple" => provide(&v["state"], reg, r, pos),
        "weighted" | "weighted_state_provider" => {
            let list: &[Value] = v["entries"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
            let e = weighted(list, r)?;
            provide(&e["data"], reg, r, pos)
        }
        "rotated" | "rotated_block_provider" => {
            let mut s = provide(&v["state"], reg, r, pos)?;
            let axis = ["x", "y", "z"][r.next_int_bounded(3) as usize];
            set_prop(&mut s, "axis", axis);
            Some(s)
        }
        "noise" | "noise_provider" => {
            let states = state_list(&v["states"]);
            if states.is_empty() {
                return None;
            }
            let n = provider_noise(v["seed"].as_i64().unwrap_or(0), &v["noise"]);
            let scale = v["scale"].as_f64().unwrap_or(1.0);
            let value = n.get(pos[0] as f64 * scale, pos[1] as f64 * scale, pos[2] as f64 * scale);
            let i = (((1.0 + value) / 2.0).clamp(0.0, 0.9999) * states.len() as f64) as usize;
            Some(states[i].clone())
        }
        "dual_noise" | "dual_noise_provider" => {
            let states = state_list(&v["states"]);
            if states.is_empty() {
                return None;
            }
            let seed = v["seed"].as_i64().unwrap_or(0);
            let slow = provider_noise(seed.wrapping_add(1), &v["slow_noise"]);
            let s = v["slow_scale"].as_f64().unwrap_or(1.0);
            let slow_v = slow.get(pos[0] as f64 * s, pos[1] as f64 * s, pos[2] as f64 * s);
            let variety = v["variety"].as_array();
            let (lo, hi) = (variety.and_then(|a| a.first()).and_then(|x| x.as_i64()).unwrap_or(2) as f64, variety.and_then(|a| a.get(1)).and_then(|x| x.as_i64()).unwrap_or(4) as f64);
            let count = crate::math::clamped_map(slow_v, -1.0, 1.0, lo, hi + 1.0) as usize;
            let n = provider_noise(seed, &v["noise"]);
            let scale = v["scale"].as_f64().unwrap_or(1.0);
            let mut pool: Vec<&BlockState> = Vec::new();
            for i in 0..count.max(1) {
                let value = n.get(pos[0] as f64 * scale + i as f64 * 54545.0, pos[1] as f64 * scale, pos[2] as f64 * scale + i as f64 * 54545.0);
                pool.push(&states[(((1.0 + value) / 2.0).clamp(0.0, 0.9999) * states.len() as f64) as usize]);
            }
            Some(pool[r.next_int_bounded(pool.len() as i32) as usize].clone())
        }
        "noise_threshold" | "noise_threshold_provider" => {
            let n = provider_noise(v["seed"].as_i64().unwrap_or(0), &v["noise"]);
            let scale = v["scale"].as_f64().unwrap_or(1.0);
            let value = n.get(pos[0] as f64 * scale, pos[1] as f64 * scale, pos[2] as f64 * scale);
            if value < v["threshold"].as_f64().unwrap_or(0.0) {
                let low = state_list(&v["low_states"]);
                (!low.is_empty()).then(|| low[r.next_int_bounded(low.len() as i32) as usize].clone())
            } else if (r.next_float() as f64) < v["high_chance"].as_f64().unwrap_or(0.0) {
                let high = state_list(&v["high_states"]);
                (!high.is_empty()).then(|| high[r.next_int_bounded(high.len() as i32) as usize].clone())
            } else {
                Some(BlockState::from_json(&v["default_state"]))
            }
        }
        "randomized_int" | "randomized_int_state_provider" => {
            let mut s = provide(&v["source"], reg, r, pos)?;
            let value = int(&v["values"], r);
            set_prop(&mut s, v["property"].as_str().unwrap_or("age"), &value.to_string());
            Some(s)
        }
        "rule_based" | "rule_based_state_provider" => {
            for rule in v["rules"].as_array().into_iter().flatten() {
                if test(&rule["if_true"], reg, r, pos) {
                    return provide(&rule["then"], reg, r, pos);
                }
            }
            if v["fallback"].is_null() { None } else { provide(&v["fallback"], reg, r, pos) }
        }
        _ => None,
    }
}

pub fn set_prop(s: &mut BlockState, key: &str, value: &str) {
    match s.properties.iter_mut().find(|(k, _)| k == key) {
        Some(p) => p.1 = value.to_string(),
        None => {
            s.properties.push((key.to_string(), value.to_string()));
            s.properties.sort();
        }
    }
}

// ---------------------------------------------------------------- predicates

fn block_list(v: &Value) -> Vec<String> {
    match v {
        Value::String(s) => vec![full_id(s)],
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(full_id).collect(),
        _ => Vec::new(),
    }
}

/// BlockPredicate at `pos` (plus its own offset).
pub fn test(v: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let p = add(pos, offset_of(&v["offset"]));
    match v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
        "true" => true,
        "matching_blocks" | "matching_block_tag" => {
            // the answer depends only on the block there: cached per (palette, predicate, block)
            thread_local! {
                static CACHE: std::cell::RefCell<HashMap<(usize, usize, u16), bool>> = std::cell::RefCell::new(HashMap::new());
            }
            let id = reg.get(p[0], p[1], p[2]);
            let key = (&reg.dim.palette as *const _ as usize, v as *const Value as usize, id);
            if let Some(hit) = CACHE.with(|c| c.borrow().get(&key).copied()) {
                return hit;
            }
            let name = reg.dim.palette.get(id).name;
            let hit = if v["type"].as_str().unwrap_or("").ends_with("matching_block_tag") {
                reg.name_has_tag(&name, v["tag"].as_str().unwrap_or(""))
            } else {
                match &v["blocks"] {
                    Value::String(s) if s.starts_with('#') => reg.name_has_tag(&name, &s[1..]),
                    other => block_list(other).contains(&name),
                }
            };
            CACHE.with(|c| c.borrow_mut().insert(key, hit));
            hit
        }
        "matching_fluids" => {
            let name = reg.state(p[0], p[1], p[2]).name;
            let fluids = block_list(&v["fluids"]);
            fluids.iter().any(|f| *f == name || f.trim_start_matches("minecraft:flowing_") == name.trim_start_matches("minecraft:"))
        }
        "solid" => reg.flags(p[0], p[1], p[2]).0 & SOLID != 0,
        "replaceable" => {
            let f = reg.flags(p[0], p[1], p[2]).0;
            f & REPLACEABLE != 0 || reg.get(p[0], p[1], p[2]) == AIR
        }
        "would_survive" => {
            let s = BlockState::from_json(&v["state"]);
            would_survive(&s, reg, p)
        }
        "has_sturdy_face" => {
            let d = direction(v["direction"].as_str().unwrap_or("up"));
            let face = match d {
                [0, -1, 0] => 0,
                [0, 1, 0] => 1,
                [0, 0, -1] => 2,
                [0, 0, 1] => 3,
                [-1, 0, 0] => 4,
                _ => 5,
            };
            let (f, sides) = reg.flags(p[0], p[1], p[2]);
            sides & (1 << face) != 0 || f & FULL_CUBE != 0
        }
        "inside_world_bounds" => p[1] >= reg.min_y && p[1] <= reg.max_y,
        "unobstructed" => true,
        "height_range" => {
            let (lo, hi) = (anchor(&v["min_inclusive"], reg), anchor(&v["max_inclusive"], reg));
            p[1] >= lo && p[1] <= hi
        }
        "all_of" => v["predicates"].as_array().into_iter().flatten().all(|x| test(x, reg, r, pos)),
        "any_of" => v["predicates"].as_array().into_iter().flatten().any(|x| test(x, reg, r, pos)),
        "not" => !test(&v["predicate"], reg, r, pos),
        _ => false,
    }
}

/// Simplified survival rules: plants need soil, everything else is fine.
pub fn would_survive(s: &BlockState, reg: &mut Region, p: Pos) -> bool {
    let n = s.name.trim_start_matches("minecraft:");
    let below = reg.state(p[0], p[1] - 1, p[2]).name;
    let b = below.trim_start_matches("minecraft:");
    // the upper half of a tall plant stands on its lower half
    if s.prop("half") == Some("upper") {
        return b == n;
    }
    match n {
        "lily_pad" => return b == "water" && reg.state(p[0], p[1], p[2]).name != "minecraft:water" || reg.name_has_tag(&below, "minecraft:supports_lily_pad"),
        "dead_bush" | "short_dry_grass" | "tall_dry_grass" => return reg.name_has_tag(&below, "minecraft:supports_dry_vegetation"),
        "leaf_litter" => return reg.flags(p[0], p[1] - 1, p[2]).1 & 2 != 0 || reg.flags(p[0], p[1] - 1, p[2]).0 & FULL_CUBE != 0,
        "sugar_cane" => {
            if b == "sugar_cane" {
                return true;
            }
            if !reg.name_has_tag(&below, "minecraft:supports_sugar_cane") {
                return false;
            }
            return [[1, 0], [-1, 0], [0, 1], [0, -1]].iter().any(|d| {
                let q = reg.state(p[0] + d[0], p[1] - 1, p[2] + d[1]).name;
                q == "minecraft:water" || q == "minecraft:frosted_ice" || reg.name_has_tag(&q, "minecraft:supports_sugar_cane_adjacently")
            });
        }
        "cactus" => {
            if [[1, 0], [-1, 0], [0, 1], [0, -1]].iter().any(|d| reg.flags(p[0] + d[0], p[1], p[2] + d[1]).0 & SOLID != 0) {
                return false;
            }
            return b == "cactus" || reg.name_has_tag(&below, "minecraft:supports_cactus");
        }
        _ => {}
    }
    if n.ends_with("mushroom") {
        return reg.flags(p[0], p[1] - 1, p[2]).0 & SOLID != 0;
    }
    // a block with its own supports_<name> tag (bamboo, azalea, fungi, roots, dripleaves...)
    let own = format!("minecraft:supports_{n}");
    let registry = reg.registry;
    if !reg.blocks.tag(registry, &own).is_empty() {
        return reg.name_has_tag(&below, &own);
    }
    if reg.name_has_tag(&s.name, "minecraft:flowers") && reg.flags(p[0], p[1], p[2]).0 & SOLID == 0 && !n.ends_with("_leaves") && !matches!(n, "spore_blossom" | "cactus_flower" | "chorus_flower")
        || reg.name_has_tag(&s.name, "minecraft:saplings")
        || n.ends_with("_sapling")
        || n.ends_with("grass") && n != "grass_block"
        || n.ends_with("fern")
        || n.ends_with("petals")
        || n.ends_with("bush")
        || matches!(n, "wildflowers" | "pitcher_plant" | "torchflower")
    {
        return reg.name_has_tag(&below, "minecraft:supports_vegetation");
    }
    true
}

/// Ore targets: {predicate_type: tag_match|block_match|blockstate_match|random_block_match|
/// random_blockstate_match|always_true}.
pub fn rule_test(v: &Value, state: &BlockState, reg: &mut Region, r: &mut AnyRandom, y: i32) -> bool {
    match v["predicate_type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
        "always_true" => true,
        "any_of" => v["rules"].as_array().into_iter().flatten().any(|x| rule_test(x, state, reg, r, y)),
        "all_of" => v["rules"].as_array().into_iter().flatten().all(|x| rule_test(x, state, reg, r, y)),
        "not" => !rule_test(&v["rule"], state, reg, r, y),
        "height_match" => y >= v["min_inclusive"].as_i64().unwrap_or(i64::MIN) as i32 && y <= v["max_inclusive"].as_i64().unwrap_or(i64::MAX) as i32,
        "tag_match" => reg.name_has_tag(&state.name, v["tag"].as_str().unwrap_or("")),
        "block_match" => full_id(v["block"].as_str().unwrap_or("")) == state.name,
        "blockstate_match" => super::blocks::with_defaults(&BlockState::from_json(&v["block_state"])) == super::blocks::with_defaults(state),
        "random_block_match" => full_id(v["block"].as_str().unwrap_or("")) == state.name && (r.next_float() as f64) < v["probability"].as_f64().unwrap_or(1.0),
        "random_blockstate_match" => {
            super::blocks::with_defaults(&BlockState::from_json(&v["block_state"])) == super::blocks::with_defaults(state) && (r.next_float() as f64) < v["probability"].as_f64().unwrap_or(1.0)
        }
        _ => false,
    }
}

// ---------------------------------------------------------------- placement

/// What a placement needs besides the region: the top-level feature (for the biome filter) and
/// its step.
pub struct Placing<'a> {
    pub top: &'a str,
    pub step: usize,
    /// placed feature ids per biome index and step (the biome filter)
    pub biome_features: &'a dyn Fn(u16, usize, &str) -> bool,
}

/// Runs the placement modifiers on the start position and calls `place` at each resulting
/// position, depth first as vanilla's lazy streams: one position goes through the whole chain
/// (and its feature is placed) before the next one is made, so later filters and heightmaps see
/// the features already placed.
pub fn each_position(mods: &[Value], reg: &mut Region, r: &mut AnyRandom, p: Pos, ctx: &Placing, place: &mut dyn FnMut(&mut Region, &mut AnyRandom, Pos)) {
    let Some((m, rest)) = mods.split_first() else {
        place(reg, r, p);
        return;
    };
    let ty = m["type"].as_str().unwrap_or("").trim_start_matches("minecraft:");
    match ty {
        // the ones that make several positions hand each on before making the next
        "count" => {
            for _ in 0..int(&m["count"], r).max(0) {
                each_position(rest, reg, r, p, ctx, place);
            }
        }
        _ => {
            for q in step(m, ty, reg, r, p, ctx) {
                each_position(rest, reg, r, q, ctx, place);
            }
        }
    }
}

/// One modifier on one position.
fn step(m: &Value, ty: &str, reg: &mut Region, r: &mut AnyRandom, p: Pos, ctx: &Placing) -> Vec<Pos> {
    let mut next = Vec::new();
    {
        {
            match ty {
                "in_square" => next.push([p[0] + r.next_int_bounded(16), p[1], p[2] + r.next_int_bounded(16)]),
                // the faces of a box (or its edges, or its inside), from the old coral mushrooms
                "cuboid" => {
                    let (sx, sy, sz) = (int(&m["xz_size"], r), int(&m["y_size"], r), int(&m["xz_size"], r));
                    let edges = m["include_edges"].as_bool().unwrap_or(true);
                    let interior = m["include_interior"].as_bool().unwrap_or(true);
                    for x in 0..=sx {
                        for y in 0..=sy {
                            for z in 0..=sz {
                                let sides = (x == 0 || x == sx) as i32 + (y == 0 || y == sy) as i32 + (z == 0 || z == sz) as i32;
                                if sides == 0 && !interior || sides >= 2 && !edges {
                                    continue;
                                }
                                next.push([p[0] + x, p[1] + y, p[2] + z]);
                            }
                        }
                    }
                }
                "biome" => {
                    let b = reg.biome(p[0], p[1], p[2]);
                    if (ctx.biome_features)(b, ctx.step, ctx.top) {
                        next.push(p);
                    }
                }
                "heightmap" => {
                    let map = Heightmap::parse(m["heightmap"].as_str().unwrap_or("WORLD_SURFACE_WG"));
                    let y = reg.height(map, p[0], p[2]);
                    if y > reg.min_y {
                        next.push([p[0], y, p[2]]);
                    }
                }
                "height_range" => {
                    if let Some(y) = height(&m["height"], reg, r) {
                        next.push([p[0], y, p[2]]);
                    }
                }
                "rarity_filter" => {
                    let chance = m["chance"].as_f64().unwrap_or(1.0).max(1.0);
                    if r.next_float() < 1.0 / chance as f32 {
                        next.push(p);
                    }
                }
                "random_chance" => {
                    if (r.next_float() as f64) < m["chance"].as_f64().unwrap_or(1.0) {
                        next.push(p);
                    }
                }
                "block_predicate_filter" => {
                    if test(&m["predicate"], reg, r, p) {
                        next.push(p);
                    }
                }
                "offset" | "random_offset" => {
                    let (x, y, z) = if m["x"].is_null() {
                        let xz = int(&m["xz_spread"], r);
                        let y = int(&m["y_spread"], r);
                        (xz, y, int(&m["xz_spread"], r))
                    } else {
                        (int(&m["x"], r), int(&m["y"], r), int(&m["z"], r))
                    };
                    next.push([p[0] + x, p[1] + y, p[2] + z]);
                }
                "noise_based_count" => {
                    let factor = m["noise_factor"].as_f64().unwrap_or(1.0);
                    let n = biome_info_noise(p[0] as f64 / factor, p[2] as f64 / factor);
                    let count = ((n + m["noise_offset"].as_f64().unwrap_or(0.0)) * m["noise_to_count_ratio"].as_f64().unwrap_or(1.0)).ceil() as i32;
                    for _ in 0..count.max(0) {
                        next.push(p);
                    }
                }
                "noise_threshold_count" => {
                    let n = biome_info_noise(p[0] as f64 / 200.0, p[2] as f64 / 200.0);
                    let count = if n < m["noise_level"].as_f64().unwrap_or(0.0) { m["below_noise"].as_i64().unwrap_or(0) } else { m["above_noise"].as_i64().unwrap_or(0) };
                    for _ in 0..count.max(0) {
                        next.push(p);
                    }
                }
                "environment_scan" => {
                    let d = direction(m["direction_of_search"].as_str().unwrap_or("down"));
                    let steps = m["max_steps"].as_i64().unwrap_or(1) as i32;
                    let mut q = p;
                    let allowed = &m["allowed_search_condition"];
                    if !allowed.is_null() && !test(allowed, reg, r, q) {
                        return next;
                    }
                    for _ in 0..steps {
                        if test(&m["target_condition"], reg, r, q) {
                            next.push(q);
                            break;
                        }
                        q = add(q, d);
                        if q[1] < reg.min_y || q[1] > reg.max_y {
                            break;
                        }
                        if !allowed.is_null() && !test(allowed, reg, r, q) {
                            break;
                        }
                    }
                }
                "surface_water_depth_filter" => {
                    let ocean = reg.height(Heightmap::OceanFloor, p[0], p[2]);
                    let surface = reg.height(Heightmap::WorldSurface, p[0], p[2]);
                    if surface - ocean <= m["max_water_depth"].as_i64().unwrap_or(0) as i32 {
                        next.push(p);
                    }
                }
                "surface_relative_threshold_filter" => {
                    let map = Heightmap::parse(m["heightmap"].as_str().unwrap_or("WORLD_SURFACE_WG"));
                    let h = reg.height(map, p[0], p[2]);
                    let lo = m["min_inclusive"].as_i64().map(|v| v as i32).unwrap_or(i32::MIN / 2);
                    let hi = m["max_inclusive"].as_i64().map(|v| v as i32).unwrap_or(i32::MAX / 2);
                    if p[1] >= h + lo && p[1] <= h + hi {
                        next.push(p);
                    }
                }
                "count_on_every_layer" => {
                    let count = int(&m["count"], r);
                    let mut layer = 0;
                    loop {
                        let mut found = false;
                        for _ in 0..count {
                            let x = p[0] + r.next_int_bounded(16);
                            let z = p[2] + r.next_int_bounded(16);
                            if let Some(y) = nth_floor(reg, x, z, layer) {
                                next.push([x, y, z]);
                                found = true;
                            }
                        }
                        if !found {
                            break;
                        }
                        layer += 1;
                    }
                }
                "fixed_placement" => {
                    for q in m["positions"].as_array().into_iter().flatten() {
                        let q = offset_of(q);
                        if (q[0] >> 4) == (p[0] >> 4) && (q[2] >> 4) == (p[2] >> 4) {
                            next.push(q);
                        }
                    }
                }
                _ => next.push(p),
            }
        }
    }
    next
}

/// The `layer`-th floor from the top of a column (count_on_every_layer).
fn nth_floor(reg: &mut Region, x: i32, z: i32, layer: i32) -> Option<i32> {
    let mut found = 0;
    let mut y = reg.max_y;
    let mut above_empty = false;
    while y > reg.min_y {
        let (f, _) = reg.flags(x, y, z);
        let empty = f & (SOLID | LIQUID) == 0 || reg.get(x, y, z) == AIR;
        if !empty && above_empty {
            if found == layer {
                return Some(y + 1);
            }
            found += 1;
        }
        above_empty = empty;
        y -= 1;
    }
    None
}

/// Biome.BIOME_INFO_NOISE: a fixed simplex noise (seed 2345) used by count modifiers.
fn biome_info_noise(x: f64, z: f64) -> f64 {
    static NOISE: std::sync::OnceLock<crate::noise::SimplexNoise> = std::sync::OnceLock::new();
    let n = NOISE.get_or_init(|| crate::noise::SimplexNoise::new(&mut LegacyRandom::new(2345)));
    n.get2d(x, z)
}
