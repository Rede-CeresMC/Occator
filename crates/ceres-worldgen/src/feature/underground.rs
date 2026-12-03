//! Underground features: amethyst geodes, speleothems (pointed dripstone and 26.x's sulfur spikes)
//! alone, in clusters and as large columns, azalea root systems, sculk patches and fossils.

use super::blocks::{FULL_CUBE, SOLID};
use super::features::place_placed;
use super::place::{self, Placing, Pos, add, float, int, provide};
use super::region::{Heightmap, Region};
use super::template::{self, Processors, Rotation};
use crate::block::BlockState;
use crate::noise::{NoiseParams, NormalNoise};
use crate::random::{AnyRandom, LegacyRandom, Random};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// down, up, north, south, west, east (vanilla's Direction order)
const DIRS: [Pos; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
const DIR_NAMES: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
/// north, east, south, west
const NESW: [Pos; 4] = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];

fn name(reg: &Region, p: Pos) -> String {
    reg.state(p[0], p[1], p[2]).name
}

fn is(reg: &Region, p: Pos, n: &str) -> bool {
    name(reg, p) == n
}

fn in_set(reg: &mut Region, p: Pos, set: &Value) -> bool {
    let n = name(reg, p);
    match set {
        Value::String(s) if s.starts_with('#') => reg.name_has_tag(&n, &s[1..]),
        Value::String(s) => crate::registry::full_id(s) == n,
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).any(|s| if let Some(t) = s.strip_prefix('#') { reg.name_has_tag(&n, t) } else { crate::registry::full_id(s) == n }),
        _ => false,
    }
}

fn empty_or_water(reg: &mut Region, p: Pos) -> bool {
    reg.is_air(p[0], p[1], p[2]) || is(reg, p, "minecraft:water")
}

fn solid(reg: &mut Region, p: Pos) -> bool {
    reg.flags(p[0], p[1], p[2]).0 & SOLID != 0
}

fn full(reg: &mut Region, p: Pos) -> bool {
    reg.flags(p[0], p[1], p[2]).0 & FULL_CUBE != 0
}

fn set(reg: &mut Region, p: Pos, s: &BlockState) {
    reg.set_state(p[0], p[1], p[2], s);
}

fn between(r: &mut AnyRandom, a: i32, b: i32) -> i32 {
    if b < a { a } else { a + r.next_int_bounded(b - a + 1) }
}

// ---------------------------------------------------------------- geodes

pub fn geode(def: &Value, reg: &mut Region, r: &mut AnyRandom, origin: Pos) -> bool {
    let blocks = &def["blocks"];
    let layers = &def["layers"];
    let crack = &def["crack"];
    let num = |v: &Value, k: &str, d: f64| v[k].as_f64().unwrap_or(d);
    let min_off = def["min_gen_offset"].as_i64().unwrap_or(-16) as i32;
    let max_off = def["max_gen_offset"].as_i64().unwrap_or(16) as i32;
    let dist_default = serde_json::json!({"type": "minecraft:uniform", "min_inclusive": 4, "max_inclusive": 5});
    let wall = if def["outer_wall_distance"].is_null() { &dist_default } else { &def["outer_wall_distance"] };
    let points_default = serde_json::json!({"type": "minecraft:uniform", "min_inclusive": 3, "max_inclusive": 4});
    let points_v = if def["distribution_points"].is_null() { &points_default } else { &def["distribution_points"] };
    let offset_default = serde_json::json!({"type": "minecraft:uniform", "min_inclusive": 1, "max_inclusive": 2});
    let offset_v = if def["point_offset"].is_null() { &offset_default } else { &def["point_offset"] };

    let k = int(points_v, r);
    let noise = geode_noise(reg.dim.seed);
    let wall_max = wall["max_inclusive"].as_i64().or(wall.as_i64()).unwrap_or(5) as f64;
    let d0 = k as f64 / wall_max;
    let d1 = 1.0 / num(layers, "filling", 1.7).sqrt();
    let d2 = 1.0 / (num(layers, "inner_layer", 2.2) + d0).sqrt();
    let d3 = 1.0 / (num(layers, "middle_layer", 3.2) + d0).sqrt();
    let d4 = 1.0 / (num(layers, "outer_layer", 4.2) + d0).sqrt();
    let d5 = 1.0 / (num(crack, "base_crack_size", 2.0) + r.next_double() / 2.0 + if k > 3 { d0 } else { 0.0 }).sqrt();
    let cracked = (r.next_float() as f64) < num(crack, "generate_crack_chance", 1.0);
    let threshold = def["invalid_blocks_threshold"].as_i64().unwrap_or(1) as i32;
    let mut invalid = 0;
    let mut points = Vec::new();
    for _ in 0..k {
        let p = add(origin, [int(wall, r), int(wall, r), int(wall, r)]);
        if reg.is_air(p[0], p[1], p[2]) || in_set(reg, p, &blocks["invalid_blocks"]) {
            invalid += 1;
            if invalid > threshold {
                return false;
            }
        }
        points.push((p, int(offset_v, r)));
    }
    let mut cracks = Vec::new();
    if cracked {
        let j = k * 2 + 1;
        let o = match r.next_int_bounded(4) {
            0 => [j, 0, 0],
            1 => [0, 0, j],
            2 => [j, 0, j],
            _ => [0, 0, 0],
        };
        for y in [7, 5, 1] {
            cracks.push(add(origin, [o[0], y, o[2]]));
        }
    }
    let crack_offset = crack["crack_point_offset"].as_f64().unwrap_or(2.0);
    let multiplier = num(def, "noise_multiplier", 0.05);
    let alt_chance = num(def, "use_alternate_layer0_chance", 0.0) as f32;
    let require_alt = def["placements_require_layer0_alternate"].as_bool().unwrap_or(true);
    let crystal_chance = num(def, "use_potential_placements_chance", 0.35) as f32;
    let cannot = blocks["cannot_replace"].clone();
    let safe = |reg: &mut Region, p: Pos, s: Option<BlockState>| {
        if let Some(s) = s {
            if !in_set(reg, p, &cannot) {
                set(reg, p, &s);
            }
        }
    };
    let mut crystals = Vec::new();
    let size = max_off - min_off + 1;
    for i in 0..size * size * size {
        let p = add(origin, [min_off + i % size, min_off + (i / size) % size, min_off + i / (size * size)]);
        let n = noise.get(p[0] as f64, p[1] as f64, p[2] as f64) * multiplier;
        let d6: f64 = points.iter().map(|(q, off)| 1.0 / (dist2(p, *q) + *off as f64).sqrt() + n).sum();
        let d7: f64 = cracks.iter().map(|q| 1.0 / (dist2(p, *q) + crack_offset).sqrt() + n).sum();
        if d6 < d4 {
            continue;
        }
        if cracked && d7 >= d5 && d6 < d1 {
            safe(reg, p, Some(BlockState::new("minecraft:air")));
        } else if d6 >= d1 {
            let s = provide(&blocks["filling_provider"], reg, r, p);
            safe(reg, p, s);
        } else if d6 >= d2 {
            let alt = r.next_float() < alt_chance;
            let s = provide(if alt { &blocks["alternate_inner_layer_provider"] } else { &blocks["inner_layer_provider"] }, reg, r, p);
            safe(reg, p, s);
            if (!require_alt || alt) && r.next_float() < crystal_chance {
                crystals.push(p);
            }
        } else if d6 >= d3 {
            let s = provide(&blocks["middle_layer_provider"], reg, r, p);
            safe(reg, p, s);
        } else {
            let s = provide(&blocks["outer_layer_provider"], reg, r, p);
            safe(reg, p, s);
        }
    }
    let buds: Vec<BlockState> = blocks["inner_placements"].as_array().map(|a| a.iter().map(BlockState::from_json).collect()).unwrap_or_default();
    if buds.is_empty() {
        return true;
    }
    for c in crystals {
        let mut s = super::blocks::with_defaults(&buds[r.next_int_bounded(buds.len() as i32) as usize]);
        for (i, d) in DIRS.iter().enumerate() {
            if s.prop("facing").is_some() {
                place::set_prop(&mut s, "facing", DIR_NAMES[i]);
            }
            let q = add(c, *d);
            let here = reg.state(q[0], q[1], q[2]);
            let water = here.name == "minecraft:water" && here.prop("level").is_none_or(|l| l == "0");
            if s.prop("waterlogged").is_some() {
                place::set_prop(&mut s, "waterlogged", if water { "true" } else { "false" });
            }
            if here.is_air() || water {
                safe(reg, q, Some(s.clone()));
                break;
            }
        }
    }
    true
}

fn dist2(a: Pos, b: Pos) -> f64 {
    let (x, y, z) = ((a[0] - b[0]) as f64, (a[1] - b[1]) as f64, (a[2] - b[2]) as f64);
    x * x + y * y + z * z
}

/// The geode wall noise: seeded from the world seed (as vanilla), made once per seed.
fn geode_noise(seed: i64) -> Arc<NormalNoise> {
    thread_local! {
        static NOISES: std::cell::RefCell<HashMap<i64, Arc<NormalNoise>>> = std::cell::RefCell::new(HashMap::new());
    }
    NOISES.with(|m| m.borrow_mut().entry(seed).or_insert_with(|| Arc::new(NormalNoise::create(&mut LegacyRandom::new(seed), &NoiseParams::new(1.0, -4, &[1.0])))).clone())
}

// ---------------------------------------------------------------- speleothems

struct Speleothem {
    base: BlockState,
    pointed: BlockState,
    replaceable: Value,
}

impl Speleothem {
    fn of(def: &Value) -> Speleothem {
        let block = |k: &str, d: &str| if def[k].is_null() { BlockState::new(d) } else { BlockState::from_json(&def[k]) };
        Speleothem {
            base: block("base_block", "minecraft:dripstone_block"),
            pointed: block("pointed_block", "minecraft:pointed_dripstone"),
            replaceable: if def["replaceable_blocks"].is_null() { Value::String("#minecraft:dripstone_replaceable_blocks".into()) } else { def["replaceable_blocks"].clone() },
        }
    }

    fn is_base(&self, reg: &mut Region, p: Pos) -> bool {
        name(reg, p) == self.base.name || in_set(reg, p, &self.replaceable)
    }

    fn place_base(&self, reg: &mut Region, p: Pos) -> bool {
        if in_set(reg, p, &self.replaceable) {
            set(reg, p, &self.base);
            return true;
        }
        false
    }

    fn pointed(&self, up: bool, thickness: &str) -> BlockState {
        let mut s = self.pointed.clone();
        place::set_prop(&mut s, "vertical_direction", if up { "up" } else { "down" });
        place::set_prop(&mut s, "thickness", thickness);
        s
    }

    /// A column of pointed blocks from `p` going `up` (or down), base to tip.
    fn grow(&self, reg: &mut Region, p: Pos, up: bool, height: i32, merge: bool) {
        let back = [p[0], p[1] + if up { -1 } else { 1 }, p[2]];
        if !self.is_base(reg, back) {
            return;
        }
        let mut column = Vec::new();
        if height >= 3 {
            column.push("base");
            for _ in 0..height - 3 {
                column.push("middle");
            }
        }
        if height >= 2 {
            column.push("frustum");
        }
        if height >= 1 {
            column.push(if merge { "tip_merge" } else { "tip" });
        }
        let mut q = p;
        for t in column {
            let mut s = self.pointed(up, t);
            let water = is(reg, q, "minecraft:water");
            place::set_prop(&mut s, "waterlogged", if water { "true" } else { "false" });
            set(reg, q, &s);
            q[1] += if up { 1 } else { -1 };
        }
    }
}

/// One pointed dripstone (or sulfur spike) under a ceiling or on a floor, with a little patch of
/// base blocks around its root.
pub fn speleothem(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let sp = Speleothem::of(def);
    let chance = |k: &str, d: f32| def[k].as_f64().map(|v| v as f32).unwrap_or(d);
    let up_base = sp.is_base(reg, add(pos, [0, 1, 0]));
    let down_base = sp.is_base(reg, add(pos, [0, -1, 0]));
    let up = match (up_base, down_base) {
        (true, true) => !place::next_bool(r),
        (true, false) => false,
        (false, true) => true,
        _ => return false,
    };
    let root = add(pos, [0, if up { -1 } else { 1 }, 0]);
    sp.place_base(reg, root);
    for d in NESW {
        if r.next_float() > chance("chance_of_directional_spread", 0.7) {
            continue;
        }
        let p = add(root, d);
        sp.place_base(reg, p);
        if r.next_float() > chance("chance_of_spread_radius2", 0.5) {
            continue;
        }
        let p2 = add(p, DIRS[r.next_int_bounded(6) as usize]);
        sp.place_base(reg, p2);
        if r.next_float() > chance("chance_of_spread_radius3", 0.5) {
            continue;
        }
        let p3 = add(p2, DIRS[r.next_int_bounded(6) as usize]);
        sp.place_base(reg, p3);
    }
    let next = add(pos, [0, if up { 1 } else { -1 }, 0]);
    let height = if r.next_float() < chance("chance_of_taller_dripstone", 0.2) && empty_or_water(reg, next) { 2 } else { 1 };
    sp.grow(reg, pos, up, height, false);
    true
}

/// The floor and ceiling around an open spot (vanilla's Column.scan).
struct Column {
    floor: Option<i32>,
    ceiling: Option<i32>,
}

impl Column {
    fn height(&self) -> Option<i32> {
        Some(self.ceiling? - self.floor? - 1)
    }
}

fn scan(reg: &mut Region, pos: Pos, range: i32, inside: &dyn Fn(&mut Region, Pos) -> bool, edge: &dyn Fn(&mut Region, Pos) -> bool) -> Option<Column> {
    if !inside(reg, pos) {
        return None;
    }
    let mut dir = |dy: i32| {
        let mut m = pos;
        let mut i = 1;
        while i < range && inside(reg, m) {
            m[1] += dy;
            i += 1;
        }
        edge(reg, m).then_some(m[1])
    };
    let ceiling = dir(1);
    let floor = dir(-1);
    Some(Column { floor, ceiling })
}

/// A cluster of stalactites and stalagmites (with puddles) over a patch of base blocks.
pub fn speleothem_cluster(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    if !empty_or_water(reg, pos) {
        return false;
    }
    let sp = Speleothem::of(def);
    let height = int(&def["height"], r);
    let wetness = float(&def["wetness"], r);
    let density = float(&def["density"], r);
    let rx = int(&def["radius"], r);
    let rz = int(&def["radius"], r);
    let edge_reach = def["max_distance_from_edge_affecting_chance_of_speleothem"].as_f64().or(def["max_distance_from_edge_affecting_chance_of_dripstone_column"].as_f64()).unwrap_or(3.0) as f32;
    let edge_chance = def["chance_of_speleothem_at_max_distance_from_center"].as_f64().or(def["chance_of_dripstone_column_at_max_distance_from_center"].as_f64()).unwrap_or(0.1) as f32;
    for x in -rx..=rx {
        for z in -rz..=rz {
            let k = (rx - x.abs()).min(rz - z.abs());
            let chance = crate::math::map((k as f32).clamp(0.0, edge_reach) as f64, 0.0, edge_reach as f64, edge_chance as f64, 1.0);
            cluster_column(def, &sp, reg, r, add(pos, [x, 0, z]), x, z, wetness, chance, height, density);
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn cluster_column(def: &Value, sp: &Speleothem, reg: &mut Region, r: &mut AnyRandom, pos: Pos, x: i32, z: i32, wetness: f32, chance: f64, height: i32, density: f32) {
    let range = def["floor_to_ceiling_search_range"].as_i64().unwrap_or(12) as i32;
    let Some(col) = scan(reg, pos, range, &|reg, p| empty_or_water(reg, p), &|reg, p| !empty_or_water(reg, p)) else { return };
    let (ceil, floor0) = (col.ceiling, col.floor);
    if ceil.is_none() && floor0.is_none() {
        return;
    }
    let at = |y: i32| [pos[0], y, pos[2]];
    let wet = r.next_float() < wetness;
    let mut floor = floor0;
    if wet {
        if let Some(f) = floor0 {
            if can_pool(sp, reg, at(f)) {
                floor = Some(f - 1);
                set(reg, at(f), &BlockState::new("minecraft:water"));
            }
        }
    }
    let thickness = &def["speleothem_block_layer_thickness"].clone();
    let thickness = if thickness.is_null() { &def["dripstone_block_layer_thickness"] } else { thickness };
    let top_go = r.next_double() < chance;
    let j = match ceil {
        Some(c) if top_go && !is(reg, at(c), "minecraft:lava") => {
            let k = int(thickness, r);
            replace_with_base(sp, reg, at(c), k, 1);
            let l = match floor {
                Some(f) => height.min(c - f),
                None => height,
            };
            cluster_height(def, r, x, z, density, l)
        }
        _ => 0,
    };
    let bottom_go = r.next_double() < chance;
    let diff = def["max_stalagmite_stalactite_height_diff"].as_i64().unwrap_or(1) as i32;
    let i3 = match floor {
        Some(f) if bottom_go && !is(reg, at(f), "minecraft:lava") => {
            let k = int(thickness, r);
            replace_with_base(sp, reg, at(f), k, -1);
            if ceil.is_some() { (j + between(r, -diff, diff)).max(0) } else { cluster_height(def, r, x, z, density, height) }
        }
        _ => 0,
    };
    let (down_len, up_len) = match (ceil, floor) {
        (Some(c), Some(f)) if c - j <= f + i3 => {
            let lo = (c - j).max(f + 1);
            let hi = (f + i3).min(c - 1);
            let meet = between(r, lo, hi + 1);
            (c - meet, meet - 1 - f)
        }
        _ => (j, i3),
    };
    let column_height = Column { floor, ceiling: ceil }.height();
    let merge = place::next_bool(r) && down_len > 0 && up_len > 0 && column_height == Some(down_len + up_len);
    if let Some(c) = ceil {
        sp.grow(reg, at(c - 1), false, down_len, merge);
    }
    if let Some(f) = floor {
        sp.grow(reg, at(f + 1), true, up_len, merge);
    }
}

fn can_pool(sp: &Speleothem, reg: &mut Region, p: Pos) -> bool {
    let n = name(reg, p);
    if n == "minecraft:water" || n == sp.base.name || n == sp.pointed.name {
        return false;
    }
    if is(reg, add(p, [0, 1, 0]), "minecraft:water") {
        return false;
    }
    let ok = |reg: &mut Region, q: Pos| reg.has_tag(q[0], q[1], q[2], "minecraft:base_stone_overworld") || is(reg, q, "minecraft:water");
    NESW.iter().all(|d| ok(reg, add(p, *d))) && ok(reg, add(p, [0, -1, 0]))
}

fn replace_with_base(sp: &Speleothem, reg: &mut Region, p: Pos, thickness: i32, dy: i32) {
    let mut q = p;
    for _ in 0..thickness {
        if !sp.place_base(reg, q) {
            return;
        }
        q[1] += dy;
    }
}

fn cluster_height(def: &Value, r: &mut AnyRandom, x: i32, z: i32, density: f32, height: i32) -> i32 {
    if r.next_float() > density {
        return 0;
    }
    let reach = def["max_distance_from_center_affecting_height_bias"].as_f64().unwrap_or(8.0);
    let i = (x.abs() + z.abs()) as f64;
    let mean = crate::math::map(i.clamp(0.0, reach), 0.0, reach, height as f64 / 2.0, 0.0) as f32;
    let dev = def["height_deviation"].as_f64().unwrap_or(3.0) as f32;
    // ClampedNormalFloat
    let g = gaussian(r) as f32;
    (mean + g * dev).clamp(0.0, height as f32) as i32
}

fn gaussian(r: &mut AnyRandom) -> f64 {
    place::gaussian(r)
}

// ---------------------------------------------------------------- large dripstone

struct Large {
    root: Pos,
    up: bool,
    radius: i32,
    bluntness: f64,
    scale: f64,
}

struct Wind {
    origin_y: i32,
    speed: Option<(f64, f64)>,
}

impl Wind {
    fn offset(&self, p: Pos) -> Pos {
        match self.speed {
            None => p,
            Some((vx, vz)) => {
                let i = (self.origin_y - p[1]) as f64;
                [p[0] + (vx * i).floor() as i32, p[1], p[2] + (vz * i).floor() as i32]
            }
        }
    }
}

fn dripstone_height(radius: f64, scale: f64, height_scale: f64, bluntness: f64) -> f64 {
    let radius = radius.max(bluntness);
    let d1 = radius / scale * 0.384;
    let d2 = 0.75 * d1.powf(4.0 / 3.0);
    let d3 = d1.powf(2.0 / 3.0);
    let d4 = d1.ln() / 3.0;
    let d5 = (height_scale * (d2 - d3 - d4)).max(0.0);
    d5 / 0.384 * scale
}

impl Large {
    fn height_at(&self, r: f32) -> i32 {
        dripstone_height(r as f64, self.radius as f64, self.scale, self.bluntness) as i32
    }

    fn settle(&mut self, reg: &mut Region, wind: &Wind) -> bool {
        while self.radius > 1 {
            let mut m = self.root;
            let n = 10.min(self.height_at(0.0));
            for _ in 0..n {
                if is(reg, m, "minecraft:lava") {
                    return false;
                }
                if embedded(reg, wind.offset(m), self.radius) {
                    self.root = m;
                    return true;
                }
                m[1] += if self.up { -1 } else { 1 };
            }
            self.radius /= 2;
        }
        false
    }

    fn place(&self, reg: &mut Region, r: &mut AnyRandom, wind: &Wind, block: &BlockState) {
        for i in -self.radius..=self.radius {
            for j in -self.radius..=self.radius {
                let f = ((i * i + j * j) as f32).sqrt();
                if f > self.radius as f32 {
                    continue;
                }
                let mut k = self.height_at(f);
                if k <= 0 {
                    continue;
                }
                if r.next_float() < 0.2 {
                    k = (k as f32 * (r.next_float() * 0.2 + 0.8)) as i32;
                }
                let mut m = add(self.root, [i, 0, j]);
                let mut placed = false;
                let limit = if self.up { reg.height(Heightmap::WorldSurfaceWg, m[0], m[2]) } else { i32::MAX };
                let mut n = 0;
                while n < k && m[1] < limit {
                    let p = wind.offset(m);
                    if empty_or_water(reg, p) || is(reg, p, "minecraft:lava") {
                        placed = true;
                        set(reg, p, block);
                    } else if placed && reg.has_tag(p[0], p[1], p[2], "minecraft:base_stone_overworld") {
                        break;
                    }
                    m[1] += if self.up { 1 } else { -1 };
                    n += 1;
                }
            }
        }
    }
}

fn embedded(reg: &mut Region, p: Pos, radius: i32) -> bool {
    let empty = |reg: &mut Region, q: Pos| empty_or_water(reg, q) || is(reg, q, "minecraft:lava");
    if empty(reg, p) {
        return false;
    }
    let step = 6.0 / radius as f32;
    let mut a = 0.0f32;
    while a < std::f32::consts::PI * 2.0 {
        let q = add(p, [(crate::math::mth_cos(a) * radius as f32) as i32, 0, (crate::math::mth_sin(a) * radius as f32) as i32]);
        if empty(reg, q) {
            return false;
        }
        a += step;
    }
    true
}

pub fn large_dripstone(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    if !empty_or_water(reg, pos) {
        return false;
    }
    let sp = Speleothem::of(def);
    let range = def["floor_to_ceiling_search_range"].as_i64().unwrap_or(30) as i32;
    let Some(col) = scan(reg, pos, range, &|reg, p| empty_or_water(reg, p), &|reg, p| sp.is_base(reg, p) || is(reg, p, "minecraft:lava")) else { return false };
    let (Some(floor), Some(ceiling)) = (col.floor, col.ceiling) else { return false };
    let height = ceiling - floor - 1;
    if height < 4 {
        return false;
    }
    let radius_v = &def["column_radius"];
    let (rmin, rmax) = provider_bounds(radius_v);
    let i = (height as f32 * def["max_column_radius_to_cave_height_ratio"].as_f64().unwrap_or(0.33) as f32) as i32;
    let j = i.clamp(rmin, rmax);
    let k = between(r, rmin, j);
    let mut top = Large { root: [pos[0], ceiling - 1, pos[2]], up: false, radius: k, bluntness: float(&def["stalactite_bluntness"], r) as f64, scale: float(&def["height_scale"], r) as f64 };
    let mut bottom = Large { root: [pos[0], floor + 1, pos[2]], up: true, radius: k, bluntness: float(&def["stalagmite_bluntness"], r) as f64, scale: float(&def["height_scale"], r) as f64 };
    let min_r = def["min_radius_for_wind"].as_i64().unwrap_or(4) as i32;
    let min_b = def["min_bluntness_for_wind"].as_f64().unwrap_or(0.6);
    let windy = |l: &Large| l.radius >= min_r && l.bluntness >= min_b;
    let wind = if windy(&top) && windy(&bottom) {
        let speed = float(&def["wind_speed"], r);
        let a = r.next_float() * std::f32::consts::PI;
        Wind { origin_y: pos[1], speed: Some(((crate::math::mth_cos(a) * speed) as f64, (crate::math::mth_sin(a) * speed) as f64)) }
    } else {
        Wind { origin_y: pos[1], speed: None }
    };
    let a = top.settle(reg, &wind);
    let b = bottom.settle(reg, &wind);
    if a {
        top.place(reg, r, &wind, &sp.base);
    }
    if b {
        bottom.place(reg, r, &wind, &sp.base);
    }
    true
}

/// The min and max an IntProvider can give.
fn provider_bounds(v: &Value) -> (i32, i32) {
    if let Some(n) = v.as_i64() {
        return (n as i32, n as i32);
    }
    let g = |k: &str| v[k].as_i64().map(|n| n as i32);
    match v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
        "clamped" => {
            let (lo, hi) = provider_bounds(&v["source"]);
            let (a, b) = (g("min_inclusive").unwrap_or(lo), g("max_inclusive").unwrap_or(hi));
            (lo.max(a), hi.min(b))
        }
        "constant" => provider_bounds(&v["value"]),
        _ => (g("min_inclusive").unwrap_or(1), g("max_inclusive").unwrap_or(1)),
    }
}

// ---------------------------------------------------------------- root systems

/// A tree (azalea, or 26.x's sulfur spring) on the surface above a cave, with a column of rooted
/// dirt down to the cave and hanging roots under it.
pub fn root_system(def: &Value, reg: &mut Region, r: &mut AnyRandom, origin: Pos, ctx: &Placing, depth: u32) -> bool {
    if !reg.is_air(origin[0], origin[1], origin[2]) {
        return false;
    }
    let g = |k: &str, d: i64| def[k].as_i64().unwrap_or(d) as i32;
    let space = g("required_vertical_space_for_tree", 3);
    let water_ok = g("allowed_vertical_water_for_tree", 2);
    let mut m = origin;
    let mut planted = false;
    for i in 0..g("root_column_max_height", 100) {
        m[1] += 1;
        if m[1] > reg.height(Heightmap::WorldSurface, m[0], m[2]) {
            return true;
        }
        if place::test(&def["allowed_tree_position"], reg, r, m) && space_for_tree(reg, m, space, water_ok) {
            let below = add(m, [0, -1, 0]);
            if is(reg, below, "minecraft:lava") || !solid(reg, below) {
                return true;
            }
            if place_placed(&def["feature"], reg, r, m, ctx, depth + 1) {
                // the rooted column, from the cave up to the tree
                let radius = g("root_radius", 3).max(1);
                for y in origin[1]..origin[1] + i {
                    for _ in 0..g("root_placement_attempts", 20) {
                        let p = [origin[0] + r.next_int_bounded(radius) - r.next_int_bounded(radius), y, origin[2] + r.next_int_bounded(radius) - r.next_int_bounded(radius)];
                        if in_set(reg, p, &def["root_replaceable"]) {
                            if let Some(s) = provide(&def["root_state_provider"], reg, r, p) {
                                set(reg, p, &s);
                            }
                        }
                    }
                }
                planted = true;
                break;
            }
        }
    }
    if planted {
        let (radius, span) = (g("hanging_root_radius", 3).max(1), g("hanging_roots_vertical_span", 2).max(1));
        for _ in 0..g("hanging_root_placement_attempts", 20) {
            let p = add(origin, [r.next_int_bounded(radius) - r.next_int_bounded(radius), r.next_int_bounded(span) - r.next_int_bounded(span), r.next_int_bounded(radius) - r.next_int_bounded(radius)]);
            if reg.is_air(p[0], p[1], p[2]) {
                let Some(s) = provide(&def["hanging_root_state_provider"], reg, r, p) else { continue };
                let above = add(p, [0, 1, 0]);
                let sturdy = reg.flags(above[0], above[1], above[2]).1 & 1 != 0 || full(reg, above);
                if sturdy {
                    set(reg, p, &s);
                }
            }
        }
    }
    true
}

fn space_for_tree(reg: &mut Region, p: Pos, space: i32, water_ok: i32) -> bool {
    for i in 1..=space {
        let q = add(p, [0, i, 0]);
        if reg.is_air(q[0], q[1], q[2]) {
            continue;
        }
        if !(i + 1 <= water_ok && is(reg, q, "minecraft:water")) {
            return false;
        }
    }
    true
}

// ---------------------------------------------------------------- sculk

fn sculk_like(n: &str) -> bool {
    matches!(n, "minecraft:sculk" | "minecraft:sculk_vein" | "minecraft:sculk_catalyst" | "minecraft:sculk_sensor" | "minecraft:sculk_shrieker" | "minecraft:calibrated_sculk_sensor")
}

fn exposed(reg: &mut Region, p: Pos) -> bool {
    DIRS.iter().any(|d| empty_or_water(reg, add(p, *d)))
}

/// A patch of sculk spreading from a spot on a cave surface, with veins around its edges (a
/// simpler take on vanilla's charge cursors: each charge walks over exposed stone, turning it to
/// sculk).
pub fn sculk_patch(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let here = name(reg, pos);
    if !sculk_like(&here) && !(empty_or_water(reg, pos) && DIRS.iter().any(|d| full(reg, add(pos, *d)))) {
        return false;
    }
    let g = |k: &str, d: i64| def[k].as_i64().unwrap_or(d) as i32;
    let rounds = g("spread_rounds", 1) + g("growth_rounds", 0);
    let sculk = BlockState::new("minecraft:sculk");
    for _ in 0..rounds {
        let mut cursors: Vec<(Pos, i32)> = Vec::new();
        for _ in 0..g("charge_count", 10) {
            // start on a solid face next to the spot
            let mut order = DIRS;
            shuffle(&mut order, r);
            if let Some(d) = order.iter().find(|d| full(reg, add(pos, **d))) {
                cursors.push((add(pos, *d), g("amount_per_charge", 32)));
            }
        }
        for _ in 0..g("spread_attempts", 64) {
            for c in cursors.iter_mut() {
                if c.1 <= 0 {
                    continue;
                }
                let p = c.0;
                if !sculk_like(&name(reg, p)) && reg.has_tag(p[0], p[1], p[2], "minecraft:sculk_replaceable_world_gen") && exposed(reg, p) {
                    set(reg, p, &sculk);
                    c.1 -= 1;
                    veins_around(reg, r, p);
                }
                // walk to an exposed neighbour that is (or can become) sculk
                let mut moved = false;
                let mut order: Vec<Pos> = (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [x, y, z]))).filter(|d| *d != [0, 0, 0]).collect();
                shuffle(&mut order, r);
                for d in order {
                    let q = add(p, d);
                    let n = name(reg, q);
                    if (n == "minecraft:sculk" || reg.has_tag(q[0], q[1], q[2], "minecraft:sculk_replaceable_world_gen")) && exposed(reg, q) {
                        c.0 = q;
                        moved = true;
                        break;
                    }
                }
                if !moved {
                    c.1 = 0;
                }
            }
        }
    }
    true
}

/// Veins on the stone next to newly made sculk, and none left on the sculk itself.
fn veins_around(reg: &mut Region, r: &mut AnyRandom, p: Pos) {
    for (i, d) in DIRS.iter().enumerate() {
        let a = add(p, *d);
        if !empty_or_water(reg, a) && name(reg, a) != "minecraft:sculk_vein" {
            continue;
        }
        let mut s = vein_at(reg, a);
        // the face on the new sculk block goes away
        place::set_prop(&mut s, DIR_NAMES[i ^ 1], "false");
        for (j, e) in DIRS.iter().enumerate() {
            let n = add(a, *e);
            if n == p || !full(reg, n) || sculk_like(&name(reg, n)) || !reg.has_tag(n[0], n[1], n[2], "minecraft:sculk_replaceable_world_gen") {
                continue;
            }
            if r.next_float() < 0.35 {
                place::set_prop(&mut s, DIR_NAMES[j], "true");
            }
        }
        if DIR_NAMES.iter().any(|f| s.prop(f) == Some("true")) {
            set(reg, a, &s);
        } else if name(reg, a) == "minecraft:sculk_vein" {
            let water = s.prop("waterlogged") == Some("true");
            set(reg, a, &BlockState::new(if water { "minecraft:water" } else { "minecraft:air" }));
        }
    }
}

fn vein_at(reg: &Region, p: Pos) -> BlockState {
    let here = reg.state(p[0], p[1], p[2]);
    if here.name == "minecraft:sculk_vein" {
        return here;
    }
    let mut s = BlockState::new("minecraft:sculk_vein");
    for f in DIR_NAMES {
        place::set_prop(&mut s, f, "false");
    }
    place::set_prop(&mut s, "waterlogged", if here.name == "minecraft:water" { "true" } else { "false" });
    s
}

fn shuffle<T>(v: &mut [T], r: &mut AnyRandom) {
    for i in (1..v.len()).rev() {
        let j = r.next_int_bounded(i as i32 + 1) as usize;
        v.swap(i, j);
    }
}

// ---------------------------------------------------------------- fossils

pub fn fossil(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let list = |k: &str| -> Vec<String> { def[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default() };
    let (fossils, overlays) = (list("fossil_structures"), list("overlay_structures"));
    if fossils.is_empty() || fossils.len() != overlays.len() {
        return false;
    }
    let rotation = Rotation::random(r);
    let i = r.next_int_bounded(fossils.len() as i32) as usize;
    let registry = reg.registry;
    let (Some(fossil), Some(overlay)) = (template::get(registry, &fossils[i]), template::get(registry, &overlays[i])) else {
        if std::env::var_os("FOSSIL_DEBUG").is_some() {
            eprintln!("fossil: no template {} / {}", fossils[i], overlays[i]);
        }
        return false;
    };
    if std::env::var_os("FOSSIL_DEBUG").is_some() {
        eprintln!("fossil {} at {pos:?}, {} blocks", fossils[i], fossil.blocks.len());
    }
    let size = rotation.size(fossil.size);
    let (x0, z0) = (pos[0] - size[0] / 2, pos[2] - size[2] / 2);
    let mut floor = pos[1];
    for x in 0..size[0] {
        for z in 0..size[2] {
            floor = floor.min(reg.height(Heightmap::OceanFloorWg, x0 + x, z0 + z));
        }
    }
    let y0 = (floor - 15 - r.next_int_bounded(10)).max(reg.min_y + 10);
    let origin = [x0, y0, z0];
    let max = [x0 + size[0] - 1, y0 + size[1] - 1, z0 + size[2] - 1];
    let mut empty = 0;
    for x in [origin[0], max[0]] {
        for y in [origin[1], max[1]] {
            for z in [origin[2], max[2]] {
                let n = name(reg, [x, y, z]);
                if reg.is_air(x, y, z) || n == "minecraft:lava" || n == "minecraft:water" {
                    empty += 1;
                }
            }
        }
    }
    if empty > def["max_empty_corners_allowed"].as_i64().unwrap_or(4) as i32 {
        return false;
    }
    let (bx, bz) = ((pos[0] >> 4) << 4, (pos[2] >> 4) << 4);
    let bounds = ([bx - 16, reg.min_y, bz - 16], [bx + 31, reg.max_y, bz + 31]);
    let fossil_proc = Processors::new(&def["fossil_processors"], registry);
    template::place(&fossil, reg, r, origin, rotation, &fossil_proc, bounds);
    let overlay_proc = Processors::new(&def["overlay_processors"], registry);
    template::place(&overlay, reg, r, origin, rotation, &overlay_proc, bounds);
    true
}
