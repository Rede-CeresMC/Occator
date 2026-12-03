//! Trees (`minecraft:tree`) and fallen trees: trunk placers, foliage placers and decorators,
//! translated from Pumpkin (GPL-3.0, https://github.com/Pumpkin-MC/Pumpkin), which follows
//! vanilla's TreeFeature.

use super::place::{self, HORIZONTAL, Pos, add, int, next_bool, provide};
use super::blocks::SOLID;
use super::region::Region;
use crate::block::{AIR, BlockState};
use crate::random::{AnyRandom, Random};
use serde_json::Value;

struct Node {
    center: Pos,
    foliage_radius: i32,
    giant: bool,
}

fn up(p: Pos, n: i32) -> Pos {
    [p[0], p[1] + n, p[2]]
}

fn can_replace(reg: &mut Region, p: Pos) -> bool {
    if reg.get(p[0], p[1], p[2]) == AIR {
        return true;
    }
    let name = reg.state(p[0], p[1], p[2]).name;
    reg.is_air(p[0], p[1], p[2]) || reg.name_has_tag(&name, "minecraft:replaceable_by_trees")
}

fn can_replace_or_log(reg: &mut Region, p: Pos) -> bool {
    can_replace(reg, p) || {
        let name = reg.state(p[0], p[1], p[2]).name;
        reg.name_has_tag(&name, "minecraft:logs")
    }
}

fn is_air_or_leaves(reg: &mut Region, p: Pos) -> bool {
    reg.is_air(p[0], p[1], p[2]) || {
        let name = reg.state(p[0], p[1], p[2]).name;
        reg.name_has_tag(&name, "minecraft:leaves")
    }
}

/// Places a log if the spot can be replaced.
fn place_log(reg: &mut Region, p: Pos, s: &BlockState, logs: &mut Vec<Pos>) -> bool {
    if can_replace(reg, p) && reg.set_state(p[0], p[1], p[2], s) {
        logs.push(p);
        return true;
    }
    false
}

fn try_place_log(reg: &mut Region, p: Pos, s: &BlockState, logs: &mut Vec<Pos>) -> bool {
    can_replace_or_log(reg, p) && place_log(reg, p, s, logs)
}

fn set_dirt(reg: &mut Region, r: &mut AnyRandom, p: Pos, below: &Value, logs: &mut Vec<Pos>) {
    if below.is_null() {
        // vanilla default: dirt, unless the ground already is dirt-like
        let n = reg.state(p[0], p[1], p[2]).name;
        if n == "minecraft:grass_block" || n == "minecraft:podzol" || n == "minecraft:mycelium" || n == "minecraft:farmland" {
            reg.set_state(p[0], p[1], p[2], &BlockState::new("minecraft:dirt"));
        }
        return;
    }
    if let Some(s) = provide(below, reg, r, p) {
        if reg.set_state(p[0], p[1], p[2], &s) {
            logs.push(p);
        }
    }
}

fn with_axis(s: &BlockState, axis: &str) -> BlockState {
    let mut s = s.clone();
    if s.prop("axis").is_some() || s.name.ends_with("_log") || s.name.ends_with("_wood") || s.name.ends_with("_stem") {
        place::set_prop(&mut s, "axis", axis);
    }
    s
}

fn random_horizontal(r: &mut AnyRandom) -> Pos {
    HORIZONTAL[r.next_int_bounded(4) as usize].1
}

// ---------------------------------------------------------------- trunks

#[allow(clippy::too_many_arguments)]
fn trunk(t: &Value, reg: &mut Region, r: &mut AnyRandom, height: i32, start: Pos, below: &Value, log: &BlockState, logs: &mut Vec<Pos>) -> Vec<Node> {
    let ty = t["type"].as_str().unwrap_or("").trim_start_matches("minecraft:");
    let down = up(start, -1);
    let node = |c: Pos, fr: i32, giant: bool| Node { center: c, foliage_radius: fr, giant };
    match ty {
        "forking_trunk_placer" => {
            set_dirt(reg, r, down, below, logs);
            let mut nodes = Vec::new();
            let lean = random_horizontal(r);
            let lean_height = height - r.next_int_bounded(4) - 1;
            let mut lean_steps = 3 - r.next_int_bounded(3);
            let (mut tx, mut tz) = (start[0], start[2]);
            let mut last = None;
            for yo in 0..height {
                let yy = start[1] + yo;
                if yo >= lean_height && lean_steps > 0 {
                    tx += lean[0];
                    tz += lean[2];
                    lean_steps -= 1;
                }
                if place_log(reg, [tx, yy, tz], log, logs) {
                    last = Some(yy + 1);
                }
            }
            if let Some(ey) = last {
                nodes.push(node([tx, ey, tz], 1, false));
            }
            let (mut bx, mut bz) = (start[0], start[2]);
            let branch = random_horizontal(r);
            if branch != lean {
                let branch_pos = lean_height - r.next_int_bounded(2) - 1;
                let mut steps = 1 + r.next_int_bounded(3);
                let mut blast = None;
                let mut yo = branch_pos;
                while yo < height && steps > 0 {
                    if yo >= 1 {
                        let yy = start[1] + yo;
                        bx += branch[0];
                        bz += branch[2];
                        if place_log(reg, [bx, yy, bz], log, logs) {
                            blast = Some(yy + 1);
                        }
                    }
                    yo += 1;
                    steps -= 1;
                }
                if let Some(ey) = blast {
                    nodes.push(node([bx, ey, bz], 0, false));
                }
            }
            nodes
        }
        "giant_trunk_placer" | "mega_jungle_trunk_placer" => {
            for d in [[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 0, 1]] {
                set_dirt(reg, r, add(down, d), below, logs);
            }
            for y in 0..height {
                try_place_log(reg, up(start, y), log, logs);
                if y < height - 1 {
                    try_place_log(reg, add(up(start, y), [1, 0, 0]), log, logs);
                    try_place_log(reg, add(up(start, y), [1, 0, 1]), log, logs);
                    try_place_log(reg, add(up(start, y), [0, 0, 1]), log, logs);
                }
            }
            let mut nodes = vec![node(up(start, height), 0, true)];
            if ty == "mega_jungle_trunk_placer" {
                let mut i = height - 2 - r.next_int_bounded(4);
                while i > height / 2 {
                    let f = r.next_float() * std::f32::consts::TAU;
                    let (mut j, mut k) = (0, 0);
                    for l in 0..5 {
                        j = (1.5 + f.cos() * l as f32) as i32;
                        k = (1.5 + f.sin() * l as f32) as i32;
                        place_log(reg, add(start, [j, i - 3 + l / 2, k]), log, logs);
                    }
                    nodes.push(node(add(start, [j, i, k]), -2, false));
                    i -= 2 + r.next_int_bounded(4);
                }
            }
            nodes
        }
        "dark_oak_trunk_placer" => {
            for d in [[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 0, 1]] {
                set_dirt(reg, r, add(down, d), below, logs);
            }
            let lean = random_horizontal(r);
            let lean_height = height - r.next_int_bounded(4);
            let mut lean_steps = 2 - r.next_int_bounded(3);
            let (mut tx, mut tz) = (start[0], start[2]);
            let ey = start[1] + height - 1;
            for dy in 0..height {
                if dy >= lean_height && lean_steps > 0 {
                    tx += lean[0];
                    tz += lean[2];
                    lean_steps -= 1;
                }
                let p = [tx, start[1] + dy, tz];
                if is_air_or_leaves(reg, p) {
                    for d in [[0, 0, 0], [1, 0, 0], [0, 0, 1], [1, 0, 1]] {
                        try_place_log(reg, add(p, d), log, logs);
                    }
                }
            }
            let mut nodes = vec![node([tx, ey, tz], 0, true)];
            for ox in -1..=2 {
                for oz in -1..=2 {
                    if (!(0..=1).contains(&ox) || !(0..=1).contains(&oz)) && r.next_int_bounded(3) <= 0 {
                        let length = r.next_int_bounded(3) + 2;
                        for by in 0..length {
                            try_place_log(reg, [start[0] + ox, ey - by - 1, start[2] + oz], log, logs);
                        }
                        nodes.push(node([start[0] + ox, ey, start[2] + oz], 0, false));
                    }
                }
            }
            nodes
        }
        "fancy_trunk_placer" => fancy_trunk(reg, r, height, start, below, log, logs),
        "bending_trunk_placer" => {
            let dir = random_horizontal(r);
            let log_height = height - 1;
            let mut p = start;
            let mut nodes = Vec::new();
            set_dirt(reg, r, down, below, logs);
            let min_leaves = t["min_height_for_leaves"].as_i64().unwrap_or(1) as i32;
            for i in 0..=log_height {
                if i + 1 >= log_height + r.next_int_bounded(2) {
                    p = add(p, dir);
                }
                place_log(reg, p, log, logs);
                if i >= min_leaves {
                    nodes.push(node(p, 0, false));
                }
                p = up(p, 1);
            }
            let len = int(&t["bend_length"], r);
            for _ in 0..=len {
                place_log(reg, p, log, logs);
                nodes.push(node(p, 0, false));
                p = add(p, dir);
            }
            nodes
        }
        "upwards_branching_trunk_placer" => {
            let prob = t["place_branch_per_log_probability"].as_f64().unwrap_or(0.5) as f32;
            let mut nodes = Vec::new();
            for h in 0..height {
                let cur = up(start, h);
                if place_log(reg, cur, log, logs) && h < height - 1 && r.next_float() < prob {
                    let dir = random_horizontal(r);
                    let len = int(&t["extra_branch_length"], r);
                    let branch_pos = (len - int(&t["extra_branch_length"], r) - 1).max(0);
                    let mut steps = int(&t["extra_branch_steps"], r);
                    let (mut lx, mut lz) = (cur[0], cur[2]);
                    let mut along = cur[1] + branch_pos;
                    let mut i = branch_pos;
                    while i < height && steps > 0 {
                        if i >= 1 {
                            let py = cur[1] + i;
                            lx += dir[0];
                            lz += dir[2];
                            along = py;
                            if place_log(reg, [lx, py, lz], log, logs) {
                                along = py + 1;
                            }
                            nodes.push(node([lx, py, lz], 0, false));
                        }
                        i += 1;
                        steps -= 1;
                    }
                    if along - cur[1] > 1 {
                        nodes.push(node([lx, along, lz], 0, false));
                        nodes.push(node([lx, along - 2, lz], 0, false));
                    }
                }
                if h == height - 1 {
                    nodes.push(node(up(cur, 1), 0, false));
                }
            }
            nodes
        }
        "cherry_trunk_placer" => cherry_trunk(t, reg, r, height, start, below, log, logs),
        "poplar_trunk_placer" => {
            set_dirt(reg, r, down, below, logs);
            let branch_height = height - int(&t["trunk_height_above_branches"], r);
            for y in 0..height {
                place_log(reg, up(start, y), log, logs);
                if y == branch_height - 1 {
                    let count = int(&t["branch_amount"], r).clamp(0, 4) as usize;
                    let mut dirs = HORIZONTAL;
                    for i in (1..4).rev() {
                        dirs.swap(i, r.next_int_bounded(i as i32 + 1) as usize);
                    }
                    for (name, d) in dirs.iter().take(count) {
                        let axis = if *name == "north" || *name == "south" { "z" } else { "x" };
                        place_log(reg, add(up(start, y), *d), &with_axis(log, axis), logs);
                    }
                }
            }
            vec![node(up(start, branch_height), 0, false)]
        }
        // straight_trunk_placer and anything unknown
        _ => {
            set_dirt(reg, r, down, below, logs);
            for i in 0..height {
                place_log(reg, up(start, i), log, logs);
            }
            vec![node(up(start, height), 0, false)]
        }
    }
}

fn fancy_trunk(reg: &mut Region, r: &mut AnyRandom, height: i32, start: Pos, below: &Value, log: &BlockState, logs: &mut Vec<Pos>) -> Vec<Node> {
    let j = height + 2;
    let k = (j as f64 * 0.618).floor() as i32;
    set_dirt(reg, r, up(start, -1), below, logs);
    let l = ((1.382 + (j as f64 / 13.0).powi(2)).floor() as i32).min(1);
    let m = start[1] + k;
    let mut branches: Vec<(Pos, i32)> = vec![(up(start, j - 5), m)];
    let should = |n: i32| -> f32 {
        if (n as f32) < j as f32 * 0.3 {
            return -1.0;
        }
        let f = j as f32 / 2.0;
        let g = f - n as f32;
        let mut h = (f * f - g * g).sqrt();
        if g == 0.0 {
            h = f;
        } else if g.abs() >= f {
            return 0.0;
        }
        h * 0.5
    };
    for n in (0..=(j - 5)).rev() {
        let f = should(n);
        if f < 0.0 {
            continue;
        }
        for _ in 0..l {
            let g = f as f64 * (r.next_float() as f64 + 0.328);
            let h = (r.next_float() * 2.0) as f64 * std::f64::consts::PI;
            let bp = add(start, [(g * h.sin() + 0.5).floor() as i32, n - 1, (g * h.cos() + 0.5).floor() as i32]);
            if !branch(reg, bp, up(bp, 5), log, false, logs) {
                continue;
            }
            let (rx, rz) = (start[0] - bp[0], start[2] - bp[2]);
            let t = bp[1] as f64 - ((rx * rx + rz * rz) as f64).sqrt() * 0.381;
            let u = if t > m as f64 { m } else { t as i32 };
            let b3 = [start[0], u, start[2]];
            if !branch(reg, b3, bp, log, false, logs) {
                continue;
            }
            branches.push((bp, u));
        }
    }
    branch(reg, start, up(start, k), log, true, logs);
    let high_enough = |h: i32| h as f64 >= j as f64 * 0.2;
    for (c, end_y) in &branches {
        let base = [start[0], *end_y, start[2]];
        if base != *c && high_enough(end_y - start[1]) {
            branch(reg, base, *c, log, true, logs);
        }
    }
    branches
        .into_iter()
        .filter(|(_, end_y)| high_enough(end_y - start[1]))
        .map(|(c, _)| Node { center: c, foliage_radius: 0, giant: false })
        .collect()
}

/// A straight run of logs (made) or a check that one would fit (not made).
fn branch(reg: &mut Region, from: Pos, to: Pos, log: &BlockState, make: bool, logs: &mut Vec<Pos>) -> bool {
    if !make && from == to {
        return true;
    }
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let i = d[0].abs().max(d[1].abs()).max(d[2].abs()).max(1);
    let (f, g, h) = (d[0] as f32 / i as f32, d[1] as f32 / i as f32, d[2] as f32 / i as f32);
    for s in 0..=i {
        let p = add(from, [(0.5 + s as f32 * f).floor() as i32, (0.5 + s as f32 * g).floor() as i32, (0.5 + s as f32 * h).floor() as i32]);
        if make {
            if can_replace(reg, p) {
                let (ax, az) = ((p[0] - from[0]).abs(), (p[2] - from[2]).abs());
                let axis = if ax.max(az) > 0 { if ax >= az { "x" } else { "z" } } else { "y" };
                let s = with_axis(log, axis);
                if reg.set_state(p[0], p[1], p[2], &s) {
                    logs.push(p);
                }
            }
        } else if !can_replace_or_log(reg, p) {
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn cherry_trunk(t: &Value, reg: &mut Region, r: &mut AnyRandom, height: i32, start: Pos, below: &Value, log: &BlockState, logs: &mut Vec<Pos>) -> Vec<Node> {
    set_dirt(reg, r, up(start, -1), below, logs);
    let so = &t["branch_start_offset_from_top"];
    let (smin, smax) = (so["min_inclusive"].as_i64().unwrap_or(-4) as i32, so["max_inclusive"].as_i64().unwrap_or(-3) as i32);
    let first = (height - 1 + smin + r.next_int_bounded((smax - smin + 1).max(1))).max(0);
    let mut second = (height - 1 + smin + r.next_int_bounded((smax - 1 - smin + 1).max(1))).max(0);
    if second >= first {
        second += 1;
    }
    let count = int(&t["branch_count"], r);
    let middle = count == 3;
    let both = count >= 2;
    let trunk_height = if middle { height } else if both { first.max(second) + 1 } else { first + 1 };
    for y in 0..trunk_height {
        place_log(reg, up(start, y), log, logs);
    }
    let mut nodes = Vec::new();
    if middle {
        nodes.push(Node { center: up(start, trunk_height), foliage_radius: 0, giant: false });
    }
    let dir = HORIZONTAL[r.next_int_bounded(4) as usize].1;
    let make = |reg: &mut Region, r: &mut AnyRandom, d: Pos, offset: i32, logs: &mut Vec<Pos>| {
        let continues = offset < trunk_height - 1;
        let mut lp = up(start, offset);
        let end_off = height - 1 + int(&t["branch_end_offset_from_top"], r);
        let away = continues || end_off < offset;
        let dist = int(&t["branch_horizontal_length"], r) + away as i32;
        let end = up(add(start, [d[0] * dist, 0, d[2] * dist]), end_off);
        let axis = if d[0] != 0 { "x" } else { "z" };
        let side = with_axis(log, axis);
        for _ in 0..if away { 2 } else { 1 } {
            lp = add(lp, d);
            place_log(reg, lp, &side, logs);
        }
        let vdir = if end[1] > lp[1] { 1 } else { -1 };
        for _ in 0..64 {
            let dist = (end[0] - lp[0]).abs() + (end[1] - lp[1]).abs() + (end[2] - lp[2]).abs();
            if dist == 0 {
                break;
            }
            let chance = (end[1] - lp[1]).abs() as f32 / dist as f32;
            if r.next_float() < chance {
                lp = up(lp, vdir);
                place_log(reg, lp, log, logs);
            } else {
                lp = add(lp, d);
                place_log(reg, lp, &side, logs);
            }
        }
        Node { center: up(end, 1), foliage_radius: 0, giant: false }
    };
    nodes.push(make(reg, r, dir, first, logs));
    if both {
        nodes.push(make(reg, r, [-dir[0], 0, -dir[2]], second, logs));
    }
    nodes
}

// ---------------------------------------------------------------- foliage

struct Foliage<'a> {
    provider: &'a Value,
    out: Vec<Pos>,
}

impl Foliage<'_> {
    fn place(&mut self, reg: &mut Region, r: &mut AnyRandom, p: Pos) -> bool {
        if !can_replace(reg, p) {
            return false;
        }
        let existing = reg.state(p[0], p[1], p[2]);
        if existing.prop("persistent") == Some("true") {
            return false;
        }
        let Some(mut s) = provide(self.provider, reg, r, p) else { return false };
        if existing.name == "minecraft:water" && s.prop("waterlogged").is_some() {
            place::set_prop(&mut s, "waterlogged", "true");
        }
        if reg.set_state(p[0], p[1], p[2], &s) {
            self.out.push(p);
            return true;
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn square(&mut self, reg: &mut Region, r: &mut AnyRandom, center: Pos, radius: i32, y: i32, giant: bool, invalid: &mut dyn FnMut(&mut AnyRandom, i32, i32, i32, i32, bool) -> bool) {
        let i = giant as i32;
        for x in -radius..=radius + i {
            for z in -radius..=radius + i {
                let (dx, dz) = if giant { (x.abs().min((x - 1).abs()), z.abs().min((z - 1).abs())) } else { (x.abs(), z.abs()) };
                if invalid(r, dx, y, dz, radius, giant) {
                    continue;
                }
                self.place(reg, r, add(center, [x, y, z]));
            }
        }
    }
}

/// (foliage height, radius) the placer picks for a tree of this trunk height.
fn foliage_size(f: &Value, r: &mut AnyRandom, height: i32) -> (i32, i32) {
    let ty = f["type"].as_str().unwrap_or("").trim_start_matches("minecraft:");
    let fh = match ty {
        "spruce_foliage_placer" => (height - int(&f["trunk_height"], r)).max(4),
        "pine_foliage_placer" => int(&f["height"], r),
        "acacia_foliage_placer" => 0,
        "dark_oak_foliage_placer" => 4,
        "mega_pine_foliage_placer" => int(&f["crown_height"], r),
        "random_spread_foliage_placer" => int(&f["foliage_height"], r),
        "cherry_foliage_placer" | "poplar_foliage_placer" => int(&f["height"], r),
        _ => f["height"].as_i64().unwrap_or(3) as i32,
    };
    let trunk = height - fh;
    let radius = if ty == "pine_foliage_placer" { int(&f["radius"], r) + r.next_int_bounded((trunk + 1).max(1)) } else { int(&f["radius"], r) };
    (fh, radius)
}

#[allow(clippy::too_many_arguments)]
fn foliage(f: &Value, reg: &mut Region, r: &mut AnyRandom, node: &Node, fh: i32, radius: i32, out: &mut Foliage) {
    let ty = f["type"].as_str().unwrap_or("").trim_start_matches("minecraft:");
    let offset = int(&f["offset"], r);
    let c = node.center;
    let g = node.giant;
    match ty {
        "spruce_foliage_placer" => {
            let mut rad = r.next_int_bounded(2);
            let (mut max, mut next) = (1, 0);
            for y in (-fh..=offset).rev() {
                out.square(reg, r, c, rad, y, g, &mut |_, dx, _, dz, rr, _| dx == rr && dz == rr && rr > 0);
                if rad >= max {
                    rad = next;
                    next = 1;
                    max = (radius + node.foliage_radius).min(max + 1);
                } else {
                    rad += 1;
                }
            }
        }
        "pine_foliage_placer" => {
            let mut rad = 0;
            for y in (offset - fh..=offset).rev() {
                out.square(reg, r, c, rad, y, g, &mut |_, dx, _, dz, rr, _| dx == rr && dz == rr && rr > 0);
                if rad >= 1 && y == offset - fh + 1 {
                    rad -= 1;
                } else if rad < radius + node.foliage_radius {
                    rad += 1;
                }
            }
        }
        "acacia_foliage_placer" => {
            let mut v = |_: &mut AnyRandom, dx: i32, y: i32, dz: i32, rr: i32, _: bool| if y == 0 { (dx > 1 || dz > 1) && dx != 0 && dz != 0 } else { dx == rr && dz == rr && rr > 0 };
            out.square(reg, r, c, radius + node.foliage_radius, -1, g, &mut v);
            out.square(reg, r, c, radius - 1, -fh, g, &mut v);
            out.square(reg, r, c, radius + node.foliage_radius - 1, 0, g, &mut v);
        }
        "bush_foliage_placer" => {
            for y in (offset - fh..=offset).rev() {
                let rr = radius + node.foliage_radius - 1 - y;
                out.square(reg, r, c, rr, y, g, &mut |r, dx, _, dz, rr, _| dx == rr && dz == rr && r.next_int_bounded(2) == 0);
            }
        }
        "fancy_foliage_placer" => {
            for y in (offset - fh..=offset).rev() {
                let rr = radius + if y == offset || y == offset - fh { 0 } else { 1 };
                out.square(reg, r, c, rr, y, g, &mut |_, dx, _, dz, rr, _| (dx as f32 + 0.5).powi(2) + (dz as f32 + 0.5).powi(2) > (rr * rr) as f32);
            }
        }
        "jungle_foliage_placer" => {
            let h = if g { fh } else { 1 + r.next_int_bounded(2) };
            for y in (offset - h..=offset).rev() {
                let rr = radius + node.foliage_radius + 1 - y;
                out.square(reg, r, c, rr, y, g, &mut |_, dx, _, dz, rr, _| dx + dz >= 7 || dx * dx + dz * dz > rr * rr);
            }
        }
        "mega_pine_foliage_placer" => {
            let mut current = 0;
            for y in (c[1] - fh + offset)..=(c[1] + offset) {
                let delta = c[1] - y;
                let computed = radius + node.foliage_radius + ((delta as f32 / fh.max(1) as f32) * 3.5).floor() as i32;
                let rr = if delta > 0 && computed == current && (y & 1) == 0 { computed + 1 } else { computed };
                out.square(reg, r, [c[0], y, c[2]], rr, 0, g, &mut |_, dx, _, dz, rr, _| dx + dz >= 7 || dx * dx + dz * dz > rr * rr);
                current = computed;
            }
        }
        "random_spread_foliage_placer" => {
            let attempts = f["leaf_placement_attempts"].as_i64().unwrap_or(128) as i32;
            for _ in 0..attempts {
                let p = add(c, [r.next_int_bounded(radius.max(1)) - r.next_int_bounded(radius.max(1)), r.next_int_bounded(fh.max(1)) - r.next_int_bounded(fh.max(1)), r.next_int_bounded(radius.max(1)) - r.next_int_bounded(radius.max(1))]);
                out.place(reg, r, p);
            }
        }
        "dark_oak_foliage_placer" => {
            let p = up(c, offset);
            let mut v = |_: &mut AnyRandom, dx: i32, y: i32, dz: i32, rr: i32, giant: bool| {
                if y == -1 && !giant {
                    return dx == rr && dz == rr;
                }
                if y == 1 {
                    return dx + dz > rr * 2 - 2;
                }
                false
            };
            out.square(reg, r, p, radius + 2, -1, g, &mut v);
            if g {
                out.square(reg, r, p, radius + 3, 0, g, &mut v);
                out.square(reg, r, p, radius + 2, 1, g, &mut v);
                if next_bool(r) {
                    out.square(reg, r, p, radius, 2, g, &mut v);
                }
            } else {
                out.square(reg, r, p, radius + 1, 0, g, &mut v);
            }
        }
        "cherry_foliage_placer" | "poplar_foliage_placer" => {
            let p = up(c, offset);
            let cr = radius + node.foliage_radius - 1;
            let hole = f["corner_hole_chance"].as_f64().unwrap_or(0.25) as f32;
            let mut v = |r: &mut AnyRandom, dx: i32, _y: i32, dz: i32, rr: i32, _: bool| {
                let corner = dx == rr && dz == rr;
                if rr > 2 { corner || dx + dz > rr * 2 - 2 && r.next_float() < hole } else { corner && r.next_float() < hole }
            };
            out.square(reg, r, p, cr - 2, fh - 3, g, &mut v);
            out.square(reg, r, p, cr - 1, fh - 4, g, &mut v);
            for y in (0..=fh - 5).rev() {
                out.square(reg, r, p, cr, y, g, &mut v);
            }
            out.square(reg, r, p, cr, -1, g, &mut v);
            out.square(reg, r, p, cr - 1, -2, g, &mut v);
        }
        // blob_foliage_placer and unknown ones
        _ => {
            for y in (offset - fh..=offset).rev() {
                let rr = (radius + node.foliage_radius - 1 - y / 2).max(0);
                out.square(reg, r, c, rr, y, g, &mut |r, dx, y, dz, rr, _| dx == rr && dz == rr && (r.next_int_bounded(2) == 0 || y == 0));
            }
        }
    }
}

// ---------------------------------------------------------------- the tree

/// Room for the tree: the height it can grow to (vanilla's getMaxFreeTreeHeight).
fn free_height(def: &Value, reg: &mut Region, height: i32, start: Pos) -> i32 {
    let size = &def["minimum_size"];
    let three = size["type"].as_str().is_some_and(|t| t.ends_with("three_layers_feature_size"));
    let g = |k: &str, d: i64| size[k].as_i64().unwrap_or(d) as i32;
    for y in 0..=height + 1 {
        let rad = if three {
            if y < g("lower_size", 0) { g("limit", 1) } else if y >= height - g("upper_limit", 1) { g("upper_size", 1) } else { g("middle_size", 1) }
        } else if y < g("limit", 1) {
            g("lower_size", 0)
        } else {
            g("upper_size", 1)
        };
        for x in -rad..=rad {
            for z in -rad..=rad {
                let p = add(start, [x, y, z]);
                if !can_replace_or_log(reg, p) || (!def["ignore_vines"].as_bool().unwrap_or(false) && reg.state(p[0], p[1], p[2]).name == "minecraft:vine") {
                    return y - 2;
                }
            }
        }
    }
    height
}

pub fn tree(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let t = &def["trunk_placer"];
    let height = t["base_height"].as_i64().unwrap_or(4) as i32 + r.next_int_bounded(t["height_rand_a"].as_i64().unwrap_or(0) as i32 + 1) + r.next_int_bounded(t["height_rand_b"].as_i64().unwrap_or(0) as i32 + 1);
    let f = &def["foliage_placer"];
    let (fh, radius) = foliage_size(f, r, height);
    if pos[1] < reg.min_y + 1 || pos[1] + height + 1 > reg.max_y {
        return false;
    }
    let free = free_height(def, reg, height, pos);
    let min_clipped = def["minimum_size"]["min_clipped_height"].as_i64().map(|v| v as i32);
    if free < height && min_clipped.is_none_or(|m| free < m) {
        return false;
    }
    let Some(log) = provide(&def["trunk_provider"], reg, r, pos) else { return false };
    let mut logs = Vec::new();
    let nodes = trunk(t, reg, r, free, pos, &def["below_trunk_provider"], &log, &mut logs);
    let mut leaves = Foliage { provider: &def["foliage_provider"], out: Vec::new() };
    for n in &nodes {
        foliage(f, reg, r, n, fh, radius, &mut leaves);
    }
    if logs.is_empty() && leaves.out.is_empty() {
        return false;
    }
    let mut decorations = Vec::new();
    let leaves_pos = leaves.out;
    for d in def["decorators"].as_array().into_iter().flatten() {
        decorate(d, reg, r, &logs, &leaves_pos, &mut decorations);
    }
    true
}

fn vine_state(face: &str) -> BlockState {
    let mut s = BlockState::new("minecraft:vine");
    for f in ["north", "south", "west", "east", "up"] {
        place::set_prop(&mut s, f, if f == face { "true" } else { "false" });
    }
    s
}

fn opposite(name: &str) -> &'static str {
    match name {
        "north" => "south",
        "south" => "north",
        "west" => "east",
        _ => "west",
    }
}

fn decorate(d: &Value, reg: &mut Region, r: &mut AnyRandom, logs: &[Pos], leaves: &[Pos], out: &mut Vec<Pos>) {
    let ty = d["type"].as_str().unwrap_or("").trim_start_matches("minecraft:");
    let prob = d["probability"].as_f64().unwrap_or(1.0) as f32;
    let base_y = logs.iter().map(|p| p[1]).min().unwrap_or(0);
    match ty {
        "leave_vine" => {
            for p in leaves {
                for (name, dir) in HORIZONTAL {
                    if r.next_float() < prob {
                        let mut q = add(*p, dir);
                        if reg.is_air(q[0], q[1], q[2]) {
                            let s = vine_state(opposite(name));
                            for _ in 0..5 {
                                if !reg.is_air(q[0], q[1], q[2]) {
                                    break;
                                }
                                reg.set_state(q[0], q[1], q[2], &s);
                                out.push(q);
                                q[1] -= 1;
                            }
                        }
                    }
                }
            }
        }
        "trunk_vine" => {
            for p in logs {
                for (name, dir) in HORIZONTAL {
                    if r.next_int_bounded(3) > 0 {
                        let q = add(*p, dir);
                        if reg.is_air(q[0], q[1], q[2]) {
                            reg.set_state(q[0], q[1], q[2], &vine_state(opposite(name)));
                            out.push(q);
                        }
                    }
                }
            }
        }
        "cocoa" => {
            if r.next_float() >= prob {
                return;
            }
            for p in logs.iter().filter(|p| p[1] - base_y <= 2 && p[1] - base_y >= 0) {
                for (name, dir) in HORIZONTAL {
                    if r.next_float() <= 0.25 {
                        let q = add(*p, dir);
                        if reg.is_air(q[0], q[1], q[2]) {
                            let mut s = BlockState::new("minecraft:cocoa");
                            place::set_prop(&mut s, "facing", opposite(name));
                            place::set_prop(&mut s, "age", &r.next_int_bounded(3).to_string());
                            reg.set_state(q[0], q[1], q[2], &s);
                        }
                    }
                }
            }
        }
        "beehive" => {
            if r.next_float() >= prob {
                return;
            }
            let candidates: Vec<Pos> = logs.iter().filter(|p| p[1] - base_y >= 1).map(|p| add(*p, [0, 0, 1])).filter(|q| reg.is_air(q[0], q[1], q[2])).collect();
            if let Some(q) = candidates.first() {
                let s = BlockState::parse("minecraft:bee_nest[facing=south,honey_level=0]");
                reg.set_state(q[0], q[1], q[2], &s);
            }
        }
        "alter_ground" => {
            let bottom: Vec<Pos> = logs.iter().filter(|p| p[1] == base_y).copied().collect();
            for p in bottom {
                for dx in -2..=2i32 {
                    for dz in -2..=2i32 {
                        if dx.abs() == 2 && dz.abs() == 2 && r.next_int_bounded(5) != 0 {
                            continue;
                        }
                        for dy in (-3..=2).rev() {
                            let q = add(p, [dx, dy, dz]);
                            let n = reg.state(q[0], q[1], q[2]).name;
                            if reg.name_has_tag(&n, "minecraft:dirt") || n == "minecraft:grass_block" {
                                if let Some(s) = provide(&d["provider"], reg, r, q) {
                                    reg.set_state(q[0], q[1], q[2], &s);
                                }
                                break;
                            }
                            if !reg.is_air(q[0], q[1], q[2]) && dy < 0 {
                                break;
                            }
                        }
                    }
                }
            }
        }
        "attached_to_logs" | "attached_to_leaves" => {
            let list = if ty == "attached_to_logs" { logs } else { leaves };
            let dirs: Vec<Pos> = d["directions"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).map(place::direction).collect();
            for p in list {
                if dirs.is_empty() || r.next_float() >= prob {
                    continue;
                }
                let dir = dirs[r.next_int_bounded(dirs.len() as i32) as usize];
                let q = add(*p, dir);
                let need = d["required_empty_blocks"].as_i64().unwrap_or(1) as i32;
                let free = (0..need).all(|i| {
                    let w = add(*p, [dir[0] * (i + 1), dir[1] * (i + 1), dir[2] * (i + 1)]);
                    reg.is_air(w[0], w[1], w[2])
                });
                if free {
                    if let Some(s) = provide(&d["block_provider"], reg, r, q) {
                        reg.set_state(q[0], q[1], q[2], &s);
                        out.push(q);
                    }
                }
            }
        }
        "place_on_ground" => {
            let tries = d["tries"].as_i64().unwrap_or(128) as i32;
            let rad = d["radius"].as_i64().unwrap_or(2) as i32;
            let h = d["height"].as_i64().unwrap_or(1) as i32;
            let Some(base) = logs.iter().min_by_key(|p| p[1]).copied() else { return };
            for _ in 0..tries {
                let q = add(base, [r.next_int_bounded(rad * 2 + 1) - rad, r.next_int_bounded(h * 2 + 1) - h, r.next_int_bounded(rad * 2 + 1) - rad]);
                if reg.is_air(q[0], q[1], q[2]) && reg.flags(q[0], q[1] - 1, q[2]).0 & SOLID != 0 {
                    if let Some(s) = provide(&d["block_provider"], reg, r, q) {
                        reg.set_state(q[0], q[1], q[2], &s);
                    }
                }
            }
        }
        "pale_moss" => {
            if r.next_float() < d["trunk_probability"].as_f64().unwrap_or(0.0) as f32 {
                if let Some(base) = logs.iter().min_by_key(|p| p[1]).copied() {
                    let carpet = BlockState::new("minecraft:pale_moss_carpet");
                    for (_, dir) in HORIZONTAL {
                        let q = add(base, dir);
                        if reg.is_air(q[0], q[1], q[2]) {
                            reg.set_state(q[0], q[1], q[2], &carpet);
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

/// A log lying on the ground next to a one-block stump.
pub fn fallen_tree(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let Some(log) = provide(&def["trunk_provider"], reg, r, pos) else { return false };
    let len = int(&def["log_length"], r).max(1);
    let (name, dir) = HORIZONTAL[r.next_int_bounded(4) as usize];
    let axis = if name == "north" || name == "south" { "z" } else { "x" };
    let start = add(pos, [dir[0] * 2, 0, dir[2] * 2]);
    for i in 0..len {
        let q = add(start, [dir[0] * i, 0, dir[2] * i]);
        if !can_replace(reg, q) || reg.flags(q[0], q[1] - 1, q[2]).0 & SOLID == 0 {
            return false;
        }
    }
    if !can_replace(reg, pos) {
        return false;
    }
    let mut logs = vec![pos];
    reg.set_state(pos[0], pos[1], pos[2], &log);
    let side = with_axis(&log, axis);
    for i in 0..len {
        let q = add(start, [dir[0] * i, 0, dir[2] * i]);
        reg.set_state(q[0], q[1], q[2], &side);
        logs.push(q);
    }
    let mut out = Vec::new();
    for d in def["log_decorators"].as_array().into_iter().flatten() {
        decorate(d, reg, r, &logs[1..], &[], &mut out);
    }
    for d in def["stump_decorators"].as_array().into_iter().flatten() {
        decorate(d, reg, r, &logs[..1], &[], &mut out);
    }
    true
}
