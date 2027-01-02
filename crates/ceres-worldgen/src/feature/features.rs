//! Feature types (`worldgen/feature`), read from their JSON and placed in a region. The shapes
//! follow vanilla (via Pumpkin's ports, GPL-3.0); a few rare ones are simplified.

use super::place::{self, HORIZONTAL, Placing, Pos, add, int, next_bool, provide, test};
use super::blocks::{LIQUID, REPLACEABLE, SOLID};
use super::region::{Heightmap, Region};
use crate::block::{AIR, BlockState};
use crate::random::{AnyRandom, Random};
use crate::registry::full_id;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

/// A feature given by id or inline JSON.
pub fn place_feature(v: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos, ctx: &Placing, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    let registry = reg.registry;
    let def: &Value = match v {
        Value::String(id) => match registry.get("worldgen/feature", id) {
            Some(d) => d,
            None => return false,
        },
        other => other,
    };
    let ty = def["type"].as_str().unwrap_or("").trim_start_matches("minecraft:");
    match ty {
        "no_op" => false,
        "simple_block" => simple_block(&def, reg, r, pos),
        "random_selector" => {
            for e in def["features"].as_array().into_iter().flatten() {
                if r.next_float() < e["chance"].as_f64().unwrap_or(0.0) as f32 {
                    return place_placed(&e["feature"], reg, r, pos, ctx, depth + 1);
                }
            }
            place_placed(&def["default"], reg, r, pos, ctx, depth + 1)
        }
        "simple_random_selector" => {
            let list: &[Value] = def["features"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
            if list.is_empty() {
                return false;
            }
            let i = r.next_int_bounded(list.len() as i32) as usize;
            place_placed(&list[i], reg, r, pos, ctx, depth + 1)
        }
        "weighted_random_selector" => {
            let list: &[Value] = def["features"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
            match place::weighted(list, r) {
                Some(e) => place_placed(&e["data"], reg, r, pos, ctx, depth + 1),
                None => false,
            }
        }
        "random_boolean_selector" => {
            let key = if next_bool(r) { "feature_true" } else { "feature_false" };
            place_placed(&def[key], reg, r, pos, ctx, depth + 1)
        }
        "sequence" | "overlay" => {
            let mut any = false;
            for f in def["features"].as_array().into_iter().flatten() {
                any |= place_placed(f, reg, r, pos, ctx, depth + 1);
            }
            any
        }
        "ore" => ore(&def, reg, r, pos),
        "scattered_ore" => scattered_ore(&def, reg, r, pos),
        "disk" => disk(&def, reg, r, pos),
        "block_column" => block_column(&def, reg, r, pos),
        "block_pile" => block_pile(&def, reg, r, pos),
        "block_blob" => block_blob(&def, reg, r, pos),
        "replace_single_block" => {
            let state = reg.state(pos[0], pos[1], pos[2]);
            for t in def["targets"].as_array().into_iter().flatten() {
                if place::rule_test(&t["target"], &state, reg, r, pos[1]) {
                    let s = BlockState::from_json(&t["state"]);
                    return reg.set_state(pos[0], pos[1], pos[2], &s);
                }
            }
            false
        }
        "netherrack_replace_blobs" => replace_blobs(&def, reg, r, pos),
        "spring_feature" => spring(&def, reg, pos),
        "freeze_top_layer" => freeze_top_layer(reg),
        "vegetation_patch" | "waterlogged_vegetation_patch" => vegetation_patch(&def, reg, r, pos, ctx, depth, ty == "waterlogged_vegetation_patch"),
        "multiface_growth" => multiface(&def, reg, r, pos),
        "random_neighbor_spread" => neighbor_spread(&def, reg, r, pos),
        "single_block_pillar" | "stepped_column_cluster" => pillar(&def, reg, r, pos, ctx, depth),
        "projected_random_patchy_square" => patchy_square(&def, reg, r, pos),
        "huge_brown_mushroom" | "huge_red_mushroom" => huge_mushroom(&def, reg, r, pos, ty == "huge_red_mushroom"),
        "huge_fungus" => huge_fungus(&def, reg, r, pos),
        "spike" => spike(&def, reg, r, pos),
        "monster_room" => monster_room(reg, r, pos),
        "lake" => lake(&def, reg, r, pos),
        "underwater_magma" => underwater_magma(&def, reg, r, pos),
        "delta_feature" => delta(&def, reg, r, pos),
        "tree" => super::tree::tree(&def, reg, r, pos),
        "fallen_tree" => super::tree::fallen_tree(&def, reg, r, pos),
        "vines" => vines(reg, pos),
        "bamboo" => bamboo(&def, reg, r, pos),
        "blue_ice" => blue_ice(reg, r, pos),
        "geode" => super::underground::geode(def, reg, r, pos),
        "speleothem" | "pointed_dripstone" => super::underground::speleothem(def, reg, r, pos),
        "speleothem_cluster" | "dripstone_cluster" => super::underground::speleothem_cluster(def, reg, r, pos),
        "large_dripstone" => super::underground::large_dripstone(def, reg, r, pos),
        "root_system" => super::underground::root_system(def, reg, r, pos, ctx, depth),
        "sculk_patch" => super::underground::sculk_patch(def, reg, r, pos),
        "fossil" => super::underground::fossil(def, reg, r, pos),
        "coral_tree" => super::ocean::coral_tree(def, reg, r, pos, ctx, depth),
        "coral_claw" => super::ocean::coral_claw(def, reg, r, pos, ctx, depth),
        "iceberg" => super::ocean::iceberg(def, reg, r, pos),
        "chorus_plant" => chorus_plant(reg, r, pos),
        _ => false,
    }
}

/// A placed feature ({feature, placement} or an id in `worldgen/placed_feature`) at `pos`.
pub fn place_placed(v: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos, ctx: &Placing, depth: u32) -> bool {
    if depth > 16 {
        return false;
    }
    let registry = reg.registry;
    let def: &Value = match v {
        Value::String(id) => match registry.get("worldgen/placed_feature", id) {
            Some(d) => d,
            None => return false,
        },
        other => other,
    };
    let mods: &[Value] = def["placement"].as_array().map(|a| a.as_slice()).unwrap_or(&[]);
    let mut any = false;
    let feature = &def["feature"];
    place::each_position(mods, reg, r, pos, ctx, &mut |reg, r, p| any |= place_feature(feature, reg, r, p, ctx, depth + 1));
    any
}

/// As vanilla's ChorusFlowerBlock.generatePlant: a stem of 1 to 4 that branches up to four times.
fn chorus_plant(reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    if !is_air(reg, pos) || reg.state(pos[0], pos[1] - 1, pos[2]).name != "minecraft:end_stone" {
        return false;
    }
    let plant = BlockState::new("minecraft:chorus_plant");
    let mut flower = BlockState::new("minecraft:chorus_flower");
    place::set_prop(&mut flower, "age", "5");
    reg.set_state(pos[0], pos[1], pos[2], &plant);
    chorus_branch(reg, r, pos, pos, 0, &plant, &flower);
    true
}

/// Air on the four sides, without looking at the one it came from.
fn alone(reg: &mut Region, p: Pos, except: Option<Pos>) -> bool {
    HORIZONTAL.iter().all(|(_, d)| Some(*d) == except || is_air(reg, add(p, *d)))
}

fn chorus_branch(reg: &mut Region, r: &mut AnyRandom, at: Pos, start: Pos, depth: i32, plant: &BlockState, flower: &BlockState) {
    let mut height = r.next_int_bounded(4) + 1;
    if depth == 0 {
        height += 1;
    }
    for i in 1..=height {
        let p = [at[0], at[1] + i, at[2]];
        if !alone(reg, p, None) {
            return;
        }
        reg.set_state(p[0], p[1], p[2], plant);
    }
    let top = [at[0], at[1] + height, at[2]];
    let mut branched = false;
    if depth < 4 {
        let n = r.next_int_bounded(4) + (depth == 0) as i32;
        for _ in 0..n {
            let d = HORIZONTAL[r.next_int_bounded(4) as usize].1;
            let p = add(top, d);
            let near = (p[0] - start[0]).abs() < 8 && (p[2] - start[2]).abs() < 8;
            if near && is_air(reg, p) && is_air(reg, [p[0], p[1] - 1, p[2]]) && alone(reg, p, Some([-d[0], 0, -d[2]])) {
                branched = true;
                reg.set_state(p[0], p[1], p[2], plant);
                chorus_branch(reg, r, p, start, depth + 1, plant, flower);
            }
        }
    }
    if !branched {
        reg.set_state(top[0], top[1], top[2], flower);
    }
}

fn is_air(reg: &mut Region, p: Pos) -> bool {
    reg.is_air(p[0], p[1], p[2])
}

fn replaceable(reg: &mut Region, p: Pos) -> bool {
    reg.get(p[0], p[1], p[2]) == AIR || reg.flags(p[0], p[1], p[2]).0 & REPLACEABLE != 0
}

fn solid(reg: &mut Region, p: Pos) -> bool {
    reg.flags(p[0], p[1], p[2]).0 & SOLID != 0
}

fn simple_block(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let Some(s) = provide(&def["to_place"], reg, r, pos) else { return false };
    if !place::would_survive(&s, reg, pos) {
        return false;
    }
    // two-block plants get their upper half
    if s.prop("half") == Some("lower") {
        if !is_air(reg, [pos[0], pos[1] + 1, pos[2]]) {
            return false;
        }
        let mut upper = s.clone();
        place::set_prop(&mut upper, "half", "upper");
        reg.set_state(pos[0], pos[1], pos[2], &s);
        reg.set_state(pos[0], pos[1] + 1, pos[2], &upper);
        return true;
    }
    reg.set_state(pos[0], pos[1], pos[2], &s)
}

struct OreTarget<'v> {
    rule: &'v Value,
    /// the rule's answer depends only on the block (no randomness, no height)
    fixed: bool,
    ore: u16,
}

fn ore_targets<'v>(def: &'v Value, reg: &Region) -> Vec<OreTarget<'v>> {
    fn fixed(v: &Value) -> bool {
        match v {
            Value::Object(o) => !o.get("predicate_type").and_then(|t| t.as_str()).is_some_and(|t| t.contains("random") || t.contains("height")) && o.values().all(fixed),
            Value::Array(a) => a.iter().all(fixed),
            _ => true,
        }
    }
    def["targets"].as_array().into_iter().flatten().map(|t| OreTarget { rule: &t["target"], fixed: fixed(&t["target"]), ore: reg.id_of(&BlockState::from_json(&t["state"])) }).collect()
}

thread_local! {
    /// (palette address, rule address, block id) -> does the rule match: rules live in the registry for the whole run
    static RULE_CACHE: std::cell::RefCell<HashMap<(usize, usize, u16), bool>> = std::cell::RefCell::new(HashMap::new());
}

/// Places the first matching target's ore, unless exposed to air and discarded.
fn try_ore(targets: &[OreTarget], discard: f32, reg: &mut Region, r: &mut AnyRandom, p: Pos) -> bool {
    if !reg.in_region(p[0], p[1], p[2]) {
        return false;
    }
    let id = reg.get(p[0], p[1], p[2]);
    let mut state = None;
    for t in targets {
        let key = (&reg.dim.palette as *const _ as usize, t.rule as *const Value as usize, id);
        let cached = if t.fixed { RULE_CACHE.with(|c| c.borrow().get(&key).copied()) } else { None };
        let hit = match cached {
            Some(h) => h,
            None => {
                let st = state.get_or_insert_with(|| reg.dim.palette.get(id)).clone();
                let h = place::rule_test(t.rule, &st, reg, r, p[1]);
                if t.fixed {
                    RULE_CACHE.with(|c| c.borrow_mut().insert(key, h));
                }
                h
            }
        };
        if hit {
            if discard > 0.0 && r.next_float() < discard {
                let exposed = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]].iter().any(|d| is_air(reg, add(p, *d)));
                if exposed {
                    return false;
                }
            }
            reg.set(p[0], p[1], p[2], t.ore);
            return true;
        }
    }
    false
}

/// OreFeature: a line of spheres along a random direction.
fn ore(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let size = def["size"].as_i64().unwrap_or(8) as i32;
    let discard = def["discard_chance_on_air_exposure"].as_f64().unwrap_or(0.0) as f32;
    let targets = ore_targets(def, reg);
    let mut seen: HashSet<Pos> = HashSet::new();
    let f = r.next_float() * std::f32::consts::PI;
    let g = size as f32 / 8.0;
    let (sx, sz) = (f.sin() * g, f.cos() * g);
    let (x0, x1) = (pos[0] as f64 + sx as f64, pos[0] as f64 - sx as f64);
    let (z0, z1) = (pos[2] as f64 + sz as f64, pos[2] as f64 - sz as f64);
    let y0 = (pos[1] + r.next_int_bounded(3) - 2) as f64;
    let y1 = (pos[1] + r.next_int_bounded(3) - 2) as f64;
    let mut placed = false;
    for s in 0..size {
        let t = s as f64 / size as f64;
        let cx = x0 + (x1 - x0) * t;
        let cy = y0 + (y1 - y0) * t;
        let cz = z0 + (z1 - z0) * t;
        let h = r.next_double() * size as f64 / 16.0;
        let rad = (((std::f64::consts::PI * t).sin() + 1.0) * h + 1.0) / 2.0;
        let (lx, hx) = ((cx - rad).floor() as i32, (cx + rad).floor() as i32);
        let (ly, hy) = ((cy - rad).floor() as i32, (cy + rad).floor() as i32);
        let (lz, hz) = ((cz - rad).floor() as i32, (cz + rad).floor() as i32);
        for x in lx..=hx {
            let dx = (x as f64 + 0.5 - cx) / rad;
            if dx * dx >= 1.0 {
                continue;
            }
            for y in ly..=hy {
                let dy = (y as f64 + 0.5 - cy) / rad;
                if dx * dx + dy * dy >= 1.0 {
                    continue;
                }
                for z in lz..=hz {
                    let dz = (z as f64 + 0.5 - cz) / rad;
                    // each block once, as vanilla's BitSet
                    if dx * dx + dy * dy + dz * dz < 1.0 && seen.insert([x, y, z]) {
                        placed |= try_ore(&targets, discard, reg, r, [x, y, z]);
                    }
                }
            }
        }
    }
    placed
}

fn scattered_ore(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let size = def["size"].as_i64().unwrap_or(3) as i32;
    let discard = def["discard_chance_on_air_exposure"].as_f64().unwrap_or(0.0) as f32;
    let targets = ore_targets(def, reg);
    let mut placed = false;
    for _ in 0..r.next_int_bounded(size + 1) {
        let spread = size.min(7) as f32;
        let mut off = || ((r.next_float() - r.next_float()) * spread).round() as i32;
        let p = [pos[0] + off(), pos[1] + off(), pos[2] + off()];
        placed |= try_ore(&targets, discard, reg, r, p);
    }
    placed
}

fn disk(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let radius = int(&def["radius"], r);
    let half = def["half_height"].as_i64().unwrap_or(1) as i32;
    let mut placed = false;
    for x in pos[0] - radius..=pos[0] + radius {
        for z in pos[2] - radius..=pos[2] + radius {
            let (dx, dz) = (x - pos[0], z - pos[2]);
            if dx * dx + dz * dz > radius * radius {
                continue;
            }
            for y in (pos[1] - half..=pos[1] + half).rev() {
                let p = [x, y, z];
                if test(&def["target"], reg, r, p) {
                    if let Some(s) = provide(&def["state_provider"], reg, r, p) {
                        reg.set_state(x, y, z, &s);
                        placed = true;
                    }
                }
            }
        }
    }
    placed
}

fn block_column(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let layers = def["layers"].as_array().cloned().unwrap_or_default();
    let mut heights: Vec<i32> = layers.iter().map(|l| int(&l["height"], r).max(0)).collect();
    let total: i32 = heights.iter().sum();
    if total == 0 {
        return false;
    }
    let dir = place::direction(def["direction"].as_str().unwrap_or("up"));
    let mut free = 0;
    let mut p = pos;
    while free < total {
        if !test(&def["allowed_placement"], reg, r, p) {
            break;
        }
        free += 1;
        p = add(p, dir);
    }
    // a shorter column takes its blocks off the bottom layers first (or the tip ones)
    let mut cut = total - free;
    let order: Vec<usize> = if def["prioritize_tip"].as_bool().unwrap_or(false) { (0..heights.len()).collect() } else { (0..heights.len()).rev().collect() };
    for i in order.into_iter().rev() {
        let take = cut.min(heights[i]);
        heights[i] -= take;
        cut -= take;
    }
    let mut p = pos;
    let mut placed = false;
    for (l, h) in layers.iter().zip(heights) {
        for _ in 0..h {
            if let Some(s) = provide(&l["provider"], reg, r, p) {
                placed |= reg.set_state(p[0], p[1], p[2], &s);
            }
            p = add(p, dir);
        }
    }
    placed
}

fn block_pile(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    if pos[1] < reg.min_y + 5 {
        return false;
    }
    let (rx, rz) = (2 + r.next_int_bounded(2), 2 + r.next_int_bounded(2));
    let mut placed = false;
    for x in -rx..=rx {
        for z in -rz..=rz {
            let (dx, dz) = (x.abs(), z.abs());
            let p = [pos[0] + x, pos[1] + 1, pos[2] + z];
            let chance = (dx * dx + dz * dz) as f32;
            if r.next_float() * 10.0 + chance > 10.0 {
                continue;
            }
            for y in [p[1] - 1, p[1]] {
                let q = [p[0], y, p[2]];
                if is_air(reg, q) && solid(reg, [q[0], q[1] - 1, q[2]]) {
                    if let Some(s) = provide(&def["state_provider"], reg, r, q) {
                        placed |= reg.set_state(q[0], q[1], q[2], &s);
                    }
                    break;
                }
            }
        }
    }
    placed
}

/// Forest rocks: a few blobs of a block, dropped to the ground.
fn block_blob(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let mut p = pos;
    while p[1] > reg.min_y + 3 {
        if !is_air(reg, [p[0], p[1] - 1, p[2]]) && test(&def["can_place_on"], reg, r, [p[0], p[1] - 1, p[2]]) {
            break;
        }
        p[1] -= 1;
    }
    if p[1] <= reg.min_y + 3 {
        return false;
    }
    let s = BlockState::from_json(&def["state"]);
    for _ in 0..3 {
        let (a, b, c) = (r.next_int_bounded(2), r.next_int_bounded(2), r.next_int_bounded(2));
        let rad = (a + b + c) as f32 * 0.333 + 0.5;
        let ri = rad.ceil() as i32;
        for x in -ri..=ri {
            for y in -ri..=ri {
                for z in -ri..=ri {
                    if (x * x + y * y + z * z) as f32 <= rad * rad {
                        reg.set_state(p[0] + x, p[1] + y, p[2] + z, &s);
                    }
                }
            }
        }
        p = [p[0] - 1 + r.next_int_bounded(2), p[1] - r.next_int_bounded(2), p[2] - 1 + r.next_int_bounded(2)];
    }
    true
}

fn replace_blobs(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let target = BlockState::from_json(&def["target"]).name;
    let s = BlockState::from_json(&def["state"]);
    let mut p = pos;
    while p[1] > reg.min_y + 1 && reg.state(p[0], p[1], p[2]).name != target {
        p[1] -= 1;
    }
    if reg.state(p[0], p[1], p[2]).name != target {
        return false;
    }
    let rad = int(&def["radius"], r);
    let (rx, ry, rz) = (rad, rad, rad);
    let max = rx.max(ry).max(rz);
    let mut placed = false;
    for x in -rx..=rx {
        for y in -ry..=ry {
            for z in -rz..=rz {
                if x.abs() + y.abs() + z.abs() > max {
                    continue;
                }
                let q = [p[0] + x, p[1] + y, p[2] + z];
                if reg.state(q[0], q[1], q[2]).name == target {
                    placed |= reg.set_state(q[0], q[1], q[2], &s);
                }
            }
        }
    }
    placed
}

fn spring(def: &Value, reg: &mut Region, pos: Pos) -> bool {
    let valid: Vec<String> = def["valid_blocks"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(full_id).collect()).unwrap_or_default();
    let ok = |reg: &mut Region, p: Pos| valid.contains(&reg.state(p[0], p[1], p[2]).name);
    if !ok(reg, [pos[0], pos[1] + 1, pos[2]]) {
        return false;
    }
    if def["requires_block_below"].as_bool().unwrap_or(true) && !ok(reg, [pos[0], pos[1] - 1, pos[2]]) {
        return false;
    }
    let here = reg.state(pos[0], pos[1], pos[2]);
    if !here.is_air() && !valid.contains(&here.name) {
        return false;
    }
    let (mut rock, mut hole) = (0, 0);
    for (_, d) in HORIZONTAL.iter().chain([("down", [0, -1, 0])].iter()) {
        let q = add(pos, *d);
        if ok(reg, q) {
            rock += 1;
        }
        if is_air(reg, q) {
            hole += 1;
        }
    }
    if rock == def["rock_count"].as_i64().unwrap_or(4) as i32 && hole == def["hole_count"].as_i64().unwrap_or(1) as i32 {
        let s = BlockState::from_json(&def["state"]);
        if reg.set_state(pos[0], pos[1], pos[2], &s) {
            reg.schedule_fluid(pos);
            return true;
        }
        return false;
    }
    false
}

/// Ice on cold water and snow on cold ground, in the centre chunk.
fn freeze_top_layer(reg: &mut Region) -> bool {
    let ice = BlockState::new("minecraft:ice");
    let snow = BlockState::parse("minecraft:snow[layers=1]");
    let (bx, bz) = (reg.cx * 16, reg.cz * 16);
    let sea = reg.sea_level();
    for x in bx..bx + 16 {
        for z in bz..bz + 16 {
            let y = reg.height(Heightmap::MotionBlocking, x, z);
            let b = reg.biome(x, y, z);
            let base = reg.dim.temperatures.get(b as usize).copied().unwrap_or(0.8);
            let t = if y > sea + 17 { base - (y - (sea + 17)) as f32 * 0.05 / 40.0 } else { base };
            if t >= 0.15 {
                continue;
            }
            let below = reg.state(x, y - 1, z);
            if below.name == "minecraft:water" && below.prop("level").is_none_or(|l| l == "0") {
                reg.set_state(x, y - 1, z, &ice);
            } else if is_air(reg, [x, y, z]) && solid(reg, [x, y - 1, z]) && !below.name.ends_with("ice") {
                reg.set_state(x, y, z, &snow);
            }
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn vegetation_patch(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos, ctx: &Placing, depth: u32, water: bool) -> bool {
    let radius_x = int(&def["xz_radius"], r) + 1;
    let radius_z = int(&def["xz_radius"], r) + 1;
    let ceiling = def["surface"].as_str() == Some("ceiling");
    let vrange = def["vertical_range"].as_i64().unwrap_or(2) as i32;
    let replaceable_tag = def["replaceable"].as_str().unwrap_or("#minecraft:moss_replaceable").trim_start_matches('#').to_string();
    let edge_chance = def["extra_edge_column_chance"].as_f64().unwrap_or(0.0) as f32;
    let bottom_chance = def["extra_bottom_block_chance"].as_f64().unwrap_or(0.0) as f32;
    let veg_chance = def["vegetation_chance"].as_f64().unwrap_or(0.0) as f32;
    let dir: i32 = if ceiling { 1 } else { -1 };
    let mut ground_positions = Vec::new();
    for x in -radius_x..=radius_x {
        let x_edge = x.abs() == radius_x;
        for z in -radius_z..=radius_z {
            let z_edge = z.abs() == radius_z;
            let corner = x_edge && z_edge;
            let edge = x_edge || z_edge;
            if corner || (edge && (edge_chance == 0.0 || r.next_float() > edge_chance)) {
                continue;
            }
            // the surface within the vertical range
            let mut p = [pos[0] + x, pos[1], pos[2] + z];
            let mut found = false;
            for _ in 0..vrange {
                let next = [p[0], p[1] + dir, p[2]];
                if is_air(reg, p) && !is_air(reg, next) {
                    found = true;
                    break;
                }
                p = next;
            }
            if !found {
                // also look the other way
                p = [pos[0] + x, pos[1], pos[2] + z];
                for _ in 0..vrange {
                    let next = [p[0], p[1] - dir, p[2]];
                    if !is_air(reg, p) && is_air(reg, next) {
                        p = next;
                        found = true;
                        break;
                    }
                    p = next;
                }
            }
            if !found {
                continue;
            }
            let ground = [p[0], p[1] + dir, p[2]];
            let gname = reg.state(ground[0], ground[1], ground[2]).name;
            if !reg.name_has_tag(&gname, &replaceable_tag) {
                continue;
            }
            let mut d = int(&def["depth"], r);
            if bottom_chance > 0.0 && r.next_float() < bottom_chance {
                d += 1;
            }
            let mut g = ground;
            for _ in 0..d {
                let n = reg.state(g[0], g[1], g[2]).name;
                if !reg.name_has_tag(&n, &replaceable_tag) {
                    break;
                }
                if let Some(s) = provide(&def["ground_state"], reg, r, g) {
                    reg.set_state(g[0], g[1], g[2], &s);
                }
                g[1] += dir;
            }
            if water && !edge {
                let w = BlockState::parse("minecraft:water[level=0]");
                reg.set_state(ground[0], ground[1], ground[2], &w);
                ground_positions.push(ground);
            } else {
                ground_positions.push(p);
            }
        }
    }
    for p in ground_positions {
        if veg_chance > 0.0 && r.next_float() < veg_chance {
            place_placed(&def["vegetation_feature"], reg, r, p, ctx, depth + 1);
        }
    }
    true
}

fn multiface(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let block = full_id(def["block"].as_str().unwrap_or("minecraft:glow_lichen"));
    let on: Vec<String> = match &def["can_be_placed_on"] {
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(full_id).collect(),
        Value::String(s) => vec![full_id(s)],
        _ => Vec::new(),
    };
    let floor = def["can_place_on_floor"].as_bool().unwrap_or(false);
    let ceiling = def["can_place_on_ceiling"].as_bool().unwrap_or(false);
    let wall = def["can_place_on_wall"].as_bool().unwrap_or(false);
    if !is_air(reg, pos) {
        return false;
    }
    let mut faces: Vec<&str> = Vec::new();
    let mut check = |reg: &mut Region, name: &'static str, d: Pos| {
        let q = add(pos, d);
        if on.contains(&reg.state(q[0], q[1], q[2]).name) {
            faces.push(name);
        }
    };
    if ceiling {
        check(reg, "up", [0, 1, 0]);
    }
    if floor {
        check(reg, "down", [0, -1, 0]);
    }
    if wall {
        for (n, d) in HORIZONTAL {
            check(reg, n, d);
        }
    }
    if faces.is_empty() {
        return false;
    }
    let face = faces[r.next_int_bounded(faces.len() as i32) as usize];
    let mut s = BlockState::new(&block);
    for f in ["down", "up", "north", "south", "west", "east"] {
        place::set_prop(&mut s, f, if f == face { "true" } else { "false" });
    }
    place::set_prop(&mut s, "waterlogged", "false");
    reg.set_state(pos[0], pos[1], pos[2], &s)
}

fn neighbor_spread(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let accepted: Vec<String> = match &def["accepted_neighbors"] {
        Value::String(s) => vec![full_id(s)],
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(full_id).collect(),
        _ => Vec::new(),
    };
    let attempts = def["attempts"].as_i64().unwrap_or(64) as i32;
    let mut placed = false;
    for _ in 0..attempts {
        let p = [pos[0] + int(&def["xz_offset"], r), pos[1] + int(&def["y_offset"], r), pos[2] + int(&def["xz_offset"], r)];
        if !test(&def["can_replace"], reg, r, p) {
            continue;
        }
        let near = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]].iter().filter(|d| {
            let q = add(p, **d);
            accepted.contains(&reg.state(q[0], q[1], q[2]).name)
        }).count();
        if near == 1 {
            if let Some(s) = provide(&def["block"], reg, r, p) {
                placed |= reg.set_state(p[0], p[1], p[2], &s);
            }
        }
    }
    placed
}

/// Basalt pillars and column clusters (simplified): a column up from the floor.
fn pillar(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos, ctx: &Placing, depth: u32) -> bool {
    let Some(s) = provide(&def["block"], reg, r, pos) else { return false };
    let mut p = pos;
    let mut placed = false;
    let max = def["column_count"].as_i64().map(|c| (c as i32).min(12)).unwrap_or(8 + r.next_int_bounded(8));
    for _ in 0..max {
        if !test(&def["can_replace"], reg, r, p) {
            break;
        }
        placed |= reg.set_state(p[0], p[1], p[2], &s);
        p[1] += 1;
    }
    if placed && !def["cap_feature"].is_null() {
        place_placed(&def["cap_feature"], reg, r, p, ctx, depth + 1);
    }
    placed
}

fn patchy_square(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let size = def["size"].as_i64().map(|s| s as i32).unwrap_or(2);
    let max_proj = def["max_projection_height"].as_i64().unwrap_or(3) as i32;
    let mut placed = false;
    for x in -size..=size {
        for z in -size..=size {
            if next_bool(r) {
                continue;
            }
            let mut p = [pos[0] + x, pos[1], pos[2] + z];
            for _ in 0..max_proj {
                if !test(&def["project_through"], reg, r, p) {
                    break;
                }
                p[1] -= 1;
            }
            if let Some(s) = provide(&def["block"], reg, r, p) {
                placed |= reg.set_state(p[0], p[1], p[2], &s);
            }
        }
    }
    placed
}

fn huge_mushroom(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos, red: bool) -> bool {
    let mut height = r.next_int_bounded(3) + 4;
    if r.next_int_bounded(12) == 0 {
        height *= 2;
    }
    if !test(&def["can_place_on"], reg, r, [pos[0], pos[1] - 1, pos[2]]) || pos[1] + height + 1 > reg.max_y {
        return false;
    }
    let radius = def["foliage_radius"].as_i64().unwrap_or(2) as i32;
    for y in 0..height {
        let p = [pos[0], pos[1] + y, pos[2]];
        if !replaceable(reg, p) {
            return false;
        }
    }
    let stem = provide(&def["stem_provider"], reg, r, pos);
    for y in 0..height {
        if let Some(s) = &stem {
            reg.set_state(pos[0], pos[1] + y, pos[2], s);
        }
    }
    let top = pos[1] + height;
    let cap = provide(&def["cap_provider"], reg, r, pos);
    let Some(cap) = cap else { return true };
    if red {
        for y in top - 3..=top {
            let rr = if y < top { radius } else { radius - 1 };
            for x in -rr..=rr {
                for z in -rr..=rr {
                    let (ex, ez) = (x.abs() == rr, z.abs() == rr);
                    if y < top && !(ex || ez) {
                        continue;
                    }
                    if ex && ez && y < top {
                        continue;
                    }
                    let p = [pos[0] + x, y, pos[2] + z];
                    if replaceable(reg, p) {
                        reg.set_state(p[0], p[1], p[2], &cap);
                    }
                }
            }
        }
    } else {
        for x in -radius..=radius {
            for z in -radius..=radius {
                if x.abs() == radius && z.abs() == radius {
                    continue;
                }
                let p = [pos[0] + x, top, pos[2] + z];
                if replaceable(reg, p) {
                    reg.set_state(p[0], p[1], p[2], &cap);
                }
            }
        }
    }
    true
}

fn huge_fungus(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let valid_base = BlockState::from_json(&def["valid_base_block"]).name;
    let below = reg.state(pos[0], pos[1] - 1, pos[2]).name;
    if !def["valid_base_block"].is_null() && below != valid_base {
        return false;
    }
    let mut height = r.next_int_bounded(9) + 4;
    if r.next_int_bounded(12) == 0 {
        height *= 2;
    }
    if pos[1] + height + 1 > reg.max_y {
        return false;
    }
    let stem = BlockState::from_json(&def["stem_state"]);
    let hat = BlockState::from_json(&def["hat_state"]);
    let decor = BlockState::from_json(&def["decor_state"]);
    let thick = height >= 8 && def["planted"].as_bool() != Some(true) && r.next_float() < 0.06;
    let s = if thick { 1 } else { 0 };
    for x in -s..=s {
        for z in -s..=s {
            for y in 0..height {
                let p = [pos[0] + x, pos[1] + y, pos[2] + z];
                if replaceable(reg, p) || test(&def["replaceable_blocks"], reg, r, p) {
                    reg.set_state(p[0], p[1], p[2], &stem);
                }
            }
        }
    }
    let hat_h = (r.next_int_bounded(((height / 3) + 1).max(1)) + 2).min(height);
    let top = pos[1] + height;
    for y in top - hat_h..=top {
        let rad = if y >= top - 1 { 1 + s } else { 2 + s + if y < top - hat_h + 2 { 1 } else { 0 } };
        for x in -rad..=rad {
            for z in -rad..=rad {
                let p = [pos[0] + x, y, pos[2] + z];
                if !replaceable(reg, p) {
                    continue;
                }
                let edge = x.abs() == rad || z.abs() == rad;
                if edge && r.next_float() < 0.1 && y < top {
                    continue;
                }
                if r.next_float() < 0.07 && edge {
                    reg.set_state(p[0], p[1], p[2], &decor);
                } else {
                    reg.set_state(p[0], p[1], p[2], &hat);
                }
            }
        }
    }
    true
}

fn spike(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let mut p = pos;
    while is_air(reg, p) && p[1] > reg.min_y + 2 {
        p[1] -= 1;
    }
    if !test(&def["can_place_on"], reg, r, p) {
        return false;
    }
    let s = BlockState::from_json(&def["state"]);
    p[1] += r.next_int_bounded(4);
    let height = r.next_int_bounded(4) + 7;
    let width = height / 4 + r.next_int_bounded(2);
    for y in 0..height {
        let rad = ((1.0 - y as f32 / height as f32) * width as f32) as i32;
        for x in -rad..=rad {
            for z in -rad..=rad {
                if (x * x + z * z) > rad * rad + 1 {
                    continue;
                }
                let q = [p[0] + x, p[1] + y, p[2] + z];
                if is_air(reg, q) || test(&def["can_replace"], reg, r, q) {
                    reg.set_state(q[0], q[1], q[2], &s);
                }
            }
        }
    }
    true
}

/// Dungeon: a mossy cobblestone room with a spawner and up to two chests.
fn monster_room(reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let (rx, rz) = (r.next_int_bounded(2) + 2, r.next_int_bounded(2) + 2);
    let mut openings = 0;
    for x in -rx - 1..=rx + 1 {
        for y in -1..=4 {
            for z in -rz - 1..=rz + 1 {
                let p = [pos[0] + x, pos[1] + y, pos[2] + z];
                let s = solid(reg, p);
                if (y == -1 || y == 4) && !s {
                    return false;
                }
                if (x.abs() == rx + 1 || z.abs() == rz + 1) && y == 0 && is_air(reg, p) && is_air(reg, [p[0], p[1] + 1, p[2]]) {
                    openings += 1;
                }
            }
        }
    }
    if !(1..=5).contains(&openings) {
        return false;
    }
    let cobble = BlockState::new("minecraft:cobblestone");
    let mossy = BlockState::new("minecraft:mossy_cobblestone");
    let air = BlockState::new("minecraft:cave_air");
    for x in -rx - 1..=rx + 1 {
        for y in (-1..=4).rev() {
            for z in -rz - 1..=rz + 1 {
                let p = [pos[0] + x, pos[1] + y, pos[2] + z];
                let wall = x.abs() == rx + 1 || y == -1 || z.abs() == rz + 1 || y == 4;
                if !wall {
                    if !reg.state(p[0], p[1], p[2]).name.ends_with("chest") && reg.state(p[0], p[1], p[2]).name != "minecraft:spawner" {
                        reg.set_state(p[0], p[1], p[2], &air);
                    }
                } else if p[1] >= reg.min_y && !solid(reg, [p[0], p[1] - 1, p[2]]) {
                    reg.set_state(p[0], p[1], p[2], &air);
                } else if solid(reg, p) && !reg.state(p[0], p[1], p[2]).name.ends_with("chest") {
                    if y == -1 && r.next_int_bounded(4) != 0 {
                        reg.set_state(p[0], p[1], p[2], &mossy);
                    } else {
                        reg.set_state(p[0], p[1], p[2], &cobble);
                    }
                }
            }
        }
    }
    // chests against a wall
    for _ in 0..2 {
        for _ in 0..3 {
            let p = [pos[0] + r.next_int_bounded(rx * 2 + 1) - rx, pos[1], pos[2] + r.next_int_bounded(rz * 2 + 1) - rz];
            if !is_air(reg, p) {
                continue;
            }
            let walls = HORIZONTAL.iter().filter(|(_, d)| solid(reg, add(p, *d))).count();
            if walls == 1 {
                let chest = BlockState::parse("minecraft:chest[facing=north,type=single,waterlogged=false]");
                reg.set_state(p[0], p[1], p[2], &chest);
                reg.mark_loot(p, "minecraft:chests/simple_dungeon");
                break;
            }
        }
    }
    let spawner = BlockState::new("minecraft:spawner");
    reg.set_state(pos[0], pos[1], pos[2], &spawner);
    let mob = ["minecraft:skeleton", "minecraft:zombie", "minecraft:zombie", "minecraft:spider"][r.next_int_bounded(4) as usize];
    reg.mark_spawner(pos, mob);
    true
}

/// Lakes: a few overlapping blobs, fluid below the middle, air above, a barrier around.
fn lake(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    if pos[1] <= reg.min_y + 4 {
        return false;
    }
    let origin = [pos[0] - 8, pos[1] - 4, pos[2] - 8];
    let mut grid = vec![false; 16 * 16 * 8];
    let idx = |x: i32, y: i32, z: i32| ((x * 16 + z) * 8 + y) as usize;
    for _ in 0..r.next_int_bounded(4) + 4 {
        let (sx, sy, sz) = (r.next_double() * 6.0 + 3.0, r.next_double() * 4.0 + 2.0, r.next_double() * 6.0 + 3.0);
        let (cx, cy, cz) = (r.next_double() * (16.0 - sx - 2.0) + 1.0 + sx / 2.0, r.next_double() * (8.0 - sy - 4.0) + 2.0 + sy / 2.0, r.next_double() * (16.0 - sz - 2.0) + 1.0 + sz / 2.0);
        for x in 1..15 {
            for z in 1..15 {
                for y in 1..7 {
                    let (dx, dy, dz) = ((x as f64 - cx) / (sx / 2.0), (y as f64 - cy) / (sy / 2.0), (z as f64 - cz) / (sz / 2.0));
                    if dx * dx + dy * dy + dz * dz < 1.0 {
                        grid[idx(x, y, z)] = true;
                    }
                }
            }
        }
    }
    let fluid = provide(&def["fluid"], reg, r, pos).unwrap_or_else(|| BlockState::parse("minecraft:water[level=0]"));
    let is_lava = fluid.name == "minecraft:lava";
    // no lakes that would spill
    for x in 0..16 {
        for z in 0..16 {
            for y in 0..8 {
                if grid[idx(x, y, z)] {
                    continue;
                }
                let near = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)].iter().any(|(a, b, c)| {
                    let (nx, ny, nz) = (x + a, y + b, z + c);
                    (0..16).contains(&nx) && (0..8).contains(&ny) && (0..16).contains(&nz) && grid[idx(nx, ny, nz)]
                });
                if !near {
                    continue;
                }
                let p = [origin[0] + x, origin[1] + y, origin[2] + z];
                let f = reg.flags(p[0], p[1], p[2]).0;
                if y >= 4 && f & LIQUID != 0 {
                    return false;
                }
                if y < 4 && !solid(reg, p) && reg.state(p[0], p[1], p[2]).name != fluid.name {
                    return false;
                }
            }
        }
    }
    let air = BlockState::new("minecraft:air");
    for x in 0..16 {
        for z in 0..16 {
            for y in 0..8 {
                if !grid[idx(x, y, z)] {
                    continue;
                }
                let p = [origin[0] + x, origin[1] + y, origin[2] + z];
                if !test(&def["can_replace_with_air_or_fluid"], reg, r, p) && !def["can_replace_with_air_or_fluid"].is_null() {
                    continue;
                }
                reg.set_state(p[0], p[1], p[2], if y >= 4 { &air } else { &fluid });
            }
        }
    }
    if is_lava {
        if let Some(barrier) = provide(&def["barrier"], reg, r, pos) {
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..8 {
                        if grid[idx(x, y, z)] {
                            continue;
                        }
                        let near = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)].iter().any(|(a, b, c)| {
                            let (nx, ny, nz) = (x + a, y + b, z + c);
                            (0..16).contains(&nx) && (0..8).contains(&ny) && (0..16).contains(&nz) && grid[idx(nx, ny, nz)]
                        });
                        // as vanilla: the coin only for the cells above the fluid next to the lake
                        if !near || y >= 4 && r.next_int_bounded(2) == 0 {
                            continue;
                        }
                        let p = [origin[0] + x, origin[1] + y, origin[2] + z];
                        let allowed = &def["can_replace_with_barrier"];
                        let allowed = if allowed.is_null() { !reg.has_tag(p[0], p[1], p[2], "minecraft:lava_pool_stone_cannot_replace") } else { test(allowed, reg, r, p) };
                        if solid(reg, p) && allowed {
                            reg.set_state(p[0], p[1], p[2], &barrier);
                        }
                    }
                }
            }
        }
    }
    true
}

fn underwater_magma(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let range = def["floor_search_range"].as_i64().unwrap_or(5) as i32;
    let radius = def["placement_radius_around_floor"].as_i64().unwrap_or(1) as i32;
    let chance = def["placement_probability_per_valid_position"].as_f64().unwrap_or(0.5) as f32;
    let mut p = pos;
    let mut found = false;
    for _ in 0..range {
        if solid(reg, [p[0], p[1] - 1, p[2]]) {
            found = true;
            break;
        }
        p[1] -= 1;
    }
    if !found {
        return false;
    }
    let magma = BlockState::new("minecraft:magma_block");
    let mut placed = false;
    for x in -radius..=radius {
        for z in -radius..=radius {
            let q = [p[0] + x, p[1] - 1, p[2] + z];
            if r.next_float() < chance && solid(reg, q) && reg.state(q[0], q[1] + 1, q[2]).name == "minecraft:water" {
                placed |= reg.set_state(q[0], q[1], q[2], &magma);
            }
        }
    }
    placed
}

fn delta(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let contents = BlockState::from_json(&def["contents"]);
    let rim = BlockState::from_json(&def["rim"]);
    let size = int(&def["size"], r);
    let rim_size = int(&def["rim_size"], r);
    let mut placed = false;
    for x in -size - rim_size..=size + rim_size {
        for z in -size - rim_size..=size + rim_size {
            let d2 = x * x + z * z;
            let p = [pos[0] + x, pos[1], pos[2] + z];
            if !solid(reg, p) || !is_air(reg, [p[0], p[1] + 1, p[2]]) {
                continue;
            }
            if d2 <= size * size {
                placed |= reg.set_state(p[0], p[1], p[2], &contents);
            } else if d2 <= (size + rim_size) * (size + rim_size) {
                placed |= reg.set_state(p[0], p[1], p[2], &rim);
            }
        }
    }
    placed
}

fn vines(reg: &mut Region, pos: Pos) -> bool {
    if !is_air(reg, pos) {
        return false;
    }
    for (name, d) in HORIZONTAL {
        let q = add(pos, d);
        if solid(reg, q) {
            let mut s = BlockState::new("minecraft:vine");
            for f in ["north", "south", "west", "east", "up"] {
                place::set_prop(&mut s, f, if f == name { "true" } else { "false" });
            }
            return reg.set_state(pos[0], pos[1], pos[2], &s);
        }
    }
    false
}

fn bamboo(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    if !is_air(reg, pos) {
        return false;
    }
    let below = reg.state(pos[0], pos[1] - 1, pos[2]).name;
    if !reg.name_has_tag(&below, "minecraft:bamboo_plantable_on") && !reg.name_has_tag(&below, "minecraft:dirt") && below != "minecraft:grass_block" {
        return false;
    }
    let height = r.next_int_bounded(12) + 5;
    if r.next_float() < def["probability"].as_f64().unwrap_or(0.0) as f32 {
        let podzol = BlockState::parse("minecraft:podzol[snowy=false]");
        let rad = r.next_int_bounded(4) + 1;
        for x in -rad..=rad {
            for z in -rad..=rad {
                if x * x + z * z <= rad * rad {
                    let y = reg.height(Heightmap::WorldSurface, pos[0] + x, pos[2] + z) - 1;
                    let n = reg.state(pos[0] + x, y, pos[2] + z).name;
                    if reg.name_has_tag(&n, "minecraft:dirt") || n == "minecraft:grass_block" {
                        reg.set_state(pos[0] + x, y, pos[2] + z, &podzol);
                    }
                }
            }
        }
    }
    let stalk = BlockState::parse("minecraft:bamboo[age=1,leaves=none,stage=0]");
    let mut top = pos[1];
    for y in 0..height {
        if !is_air(reg, [pos[0], pos[1] + y, pos[2]]) {
            break;
        }
        reg.set_state(pos[0], pos[1] + y, pos[2], &stalk);
        top = pos[1] + y;
    }
    if top - pos[1] >= 2 {
        let large = BlockState::parse("minecraft:bamboo[age=1,leaves=large,stage=0]");
        let small = BlockState::parse("minecraft:bamboo[age=1,leaves=small,stage=0]");
        reg.set_state(pos[0], top, pos[2], &large);
        reg.set_state(pos[0], top - 1, pos[2], &large);
        reg.set_state(pos[0], top - 2, pos[2], &small);
    }
    true
}

fn blue_ice(reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let blue = BlockState::new("minecraft:blue_ice");
    let mut placed = false;
    for _ in 0..200 {
        let p = [pos[0] + r.next_int_bounded(8) - r.next_int_bounded(8), pos[1] - r.next_int_bounded(4), pos[2] + r.next_int_bounded(8) - r.next_int_bounded(8)];
        let n = reg.state(p[0], p[1], p[2]).name;
        if n == "minecraft:packed_ice" || n == "minecraft:water" || n == "minecraft:ice" {
            placed |= reg.set_state(p[0], p[1], p[2], &blue);
        }
    }
    placed
}

#[allow(dead_code)]
fn unused(_: &BlockState) -> u16 {
    AIR
}
