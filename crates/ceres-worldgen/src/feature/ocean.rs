//! Ocean features: coral trees and claws (26.x: every piece is a placed feature that checks for
//! water and puts the coral block with its decorations) and icebergs.

use super::features::place_placed;
use super::place::{Placing, Pos, add, next_bool};
use super::region::Region;
use crate::block::BlockState;
use crate::random::{AnyRandom, Random};
use serde_json::Value;

/// north, east, south, west (vanilla's horizontal plane order)
const NESW: [Pos; 4] = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];
const UP: Pos = [0, 1, 0];

/// Vanilla's Util.shuffle.
fn shuffle<T>(v: &mut [T], r: &mut AnyRandom) {
    for i in (1..v.len()).rev() {
        let j = r.next_int_bounded(i as i32 + 1) as usize;
        v.swap(i, j);
    }
}

fn neg(p: Pos) -> Pos {
    [-p[0], -p[1], -p[2]]
}

pub fn coral_tree(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos, ctx: &Placing, depth: u32) -> bool {
    let piece = &def["feature"];
    let mut p = pos;
    for _ in 0..r.next_int_bounded(3) + 1 {
        if !place_placed(piece, reg, r, p, ctx, depth + 1) {
            return true;
        }
        p = add(p, UP);
    }
    let top = p;
    let branches = r.next_int_bounded(3) + 2;
    let mut dirs = NESW;
    shuffle(&mut dirs, r);
    for &d in dirs.iter().take(branches as usize) {
        let mut b = add(top, d);
        let height = r.next_int_bounded(5) + 2;
        let mut segment = 0;
        for j in 0..height {
            if !place_placed(piece, reg, r, b, ctx, depth + 1) {
                break;
            }
            segment += 1;
            b = add(b, UP);
            if j == 0 || segment >= 2 && r.next_float() < 0.25 {
                b = add(b, d);
                segment = 0;
            }
        }
    }
    true
}

pub fn coral_claw(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos, ctx: &Placing, depth: u32) -> bool {
    let piece = &def["feature"];
    if !place_placed(piece, reg, r, pos, ctx, depth + 1) {
        return false;
    }
    let ci = r.next_int_bounded(4) as usize;
    let claw = NESW[ci];
    let branches = r.next_int_bounded(2) + 2;
    let mut dirs = [claw, NESW[(ci + 1) % 4], NESW[(ci + 3) % 4]];
    shuffle(&mut dirs, r);
    for &d in dirs.iter().take(branches as usize) {
        let mut p = add(pos, d);
        let sideways = r.next_int_bounded(2) + 1;
        let (segment, inward) = if d == claw {
            (claw, r.next_int_bounded(3) + 2)
        } else {
            p = add(p, UP);
            (if next_bool(r) { d } else { UP }, r.next_int_bounded(3) + 3)
        };
        for _ in 0..sideways {
            if !place_placed(piece, reg, r, p, ctx, depth + 1) {
                break;
            }
            p = add(p, segment);
        }
        p = add(add(p, neg(segment)), UP);
        for _ in 0..inward {
            p = add(p, claw);
            if !place_placed(piece, reg, r, p, ctx, depth + 1) {
                break;
            }
            if r.next_float() < 0.25 {
                p = add(p, UP);
            }
        }
    }
    true
}

// ---------------------------------------------------------------- icebergs

struct Ice {
    main: BlockState,
    snow: BlockState,
    air: BlockState,
    water: BlockState,
}

fn name(reg: &Region, p: Pos) -> String {
    reg.state(p[0], p[1], p[2]).name
}

fn is_iceberg(n: &str) -> bool {
    matches!(n, "minecraft:packed_ice" | "minecraft:snow_block" | "minecraft:blue_ice")
}

pub fn iceberg(def: &Value, reg: &mut Region, r: &mut AnyRandom, pos: Pos) -> bool {
    let ice = Ice {
        main: BlockState::from_json(&def["state"]),
        snow: BlockState::new("minecraft:snow_block"),
        air: BlockState::new("minecraft:air"),
        water: BlockState::new("minecraft:water"),
    };
    let origin = [pos[0], reg.sea_level(), pos[2]];
    let snow_on_top = r.next_double() > 0.7;
    let angle = r.next_double() * 2.0 * std::f64::consts::PI;
    let ellipse_a = 11 - r.next_int_bounded(5);
    let ellipse_c = 3 + r.next_int_bounded(3);
    let ellipse = r.next_double() > 0.7;
    let mut over = if ellipse { r.next_int_bounded(6) + 6 } else { r.next_int_bounded(15) + 3 };
    if !ellipse && r.next_double() > 0.9 {
        over += r.next_int_bounded(19) + 7;
    }
    let under = (over + r.next_int_bounded(11)).min(18);
    let width = (over + r.next_int_bounded(7) - r.next_int_bounded(5)).min(11);
    let a = if ellipse { ellipse_a } else { 11 };
    for xo in -a..a {
        for zo in -a..a {
            for y in 0..over {
                let radius = if ellipse { radius_ellipse(y, over, width) } else { radius_round(r, y, over, width) };
                if ellipse || xo < radius {
                    block(reg, r, &ice, origin, over, [xo, y, zo], radius, a, ellipse, ellipse_c, angle, snow_on_top);
                }
            }
        }
    }
    smooth(reg, &ice, origin, width, over, ellipse, ellipse_a);
    for xo in -a..a {
        for zo in -a..a {
            for yn in 1..under {
                let y = -yn;
                let na = if ellipse { (a as f32 * (1.0 - (y * y) as f32 / (under as f32 * 8.0))).ceil() as i32 } else { a };
                let radius = radius_steep(r, -y, under, width);
                if xo < radius {
                    block(reg, r, &ice, origin, under, [xo, y, zo], radius, na, ellipse, ellipse_c, angle, snow_on_top);
                }
            }
        }
    }
    let cut = if ellipse { r.next_double() > 0.1 } else { r.next_double() > 0.7 };
    if cut {
        cut_out(reg, r, &ice, width, over, origin, ellipse, ellipse_a, angle, ellipse_c);
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn cut_out(reg: &mut Region, r: &mut AnyRandom, ice: &Ice, width: i32, height: i32, origin: Pos, ellipse: bool, ellipse_a: i32, angle: f64, ellipse_c: i32) {
    let sx = if next_bool(r) { -1 } else { 1 };
    let sz = if next_bool(r) { -1 } else { 1 };
    let mut xo = if next_bool(r) { width / 2 + 1 - r.next_int_bounded((width - width / 2 - 1).max(1)) } else { r.next_int_bounded((width / 2 - 2).max(1)) };
    let mut zo = if next_bool(r) { width / 2 + 1 - r.next_int_bounded((width - width / 2 - 1).max(1)) } else { r.next_int_bounded((width / 2 - 2).max(1)) };
    if ellipse {
        let v = r.next_int_bounded((ellipse_a - 5).max(1));
        xo = v;
        zo = v;
    }
    let local = [sx * xo, 0, sz * zo];
    let angle = if ellipse { angle + std::f64::consts::FRAC_PI_2 } else { r.next_double() * 2.0 * std::f64::consts::PI };
    for y in 0..height - 3 {
        let radius = radius_round(r, y, height, width);
        carve(reg, ice, radius, y, origin, false, angle, local, ellipse_a, ellipse_c);
    }
    let mut y = -1;
    while y > -height + r.next_int_bounded(5) {
        let radius = radius_steep(r, -y, height, width);
        carve(reg, ice, radius, y, origin, true, angle, local, ellipse_a, ellipse_c);
        y -= 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn carve(reg: &mut Region, ice: &Ice, radius: i32, y: i32, origin: Pos, under_water: bool, angle: f64, local: Pos, ellipse_a: i32, ellipse_c: i32) {
    let a = radius + 1 + ellipse_a / 3;
    let c = (radius - 3).min(3) + ellipse_c / 2 - 1;
    for xo in -a..a {
        for zo in -a..a {
            if dist_ellipse(xo, zo, local[0], local[2], a, c, angle) < 0.0 {
                let p = add(origin, [xo, y, zo]);
                let n = name(reg, p);
                if is_iceberg(&n) || n == "minecraft:snow_block" {
                    if under_water {
                        reg.set_state(p[0], p[1], p[2], &ice.water);
                    } else {
                        reg.set_state(p[0], p[1], p[2], &ice.air);
                        if name(reg, add(p, UP)) == "minecraft:snow" {
                            reg.set_state(p[0], p[1] + 1, p[2], &ice.air);
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn block(reg: &mut Region, r: &mut AnyRandom, ice: &Ice, origin: Pos, height: i32, o: Pos, radius: i32, a: i32, ellipse: bool, ellipse_c: i32, angle: f64, snow_on_top: bool) {
    let d = if ellipse {
        let c = if o[1] > 0 && height - o[1] <= 3 { ellipse_c - (4 - (height - o[1])) } else { ellipse_c };
        dist_ellipse(o[0], o[2], 0, 0, a, c, angle)
    } else {
        let off = 10.0f32 * r.next_float().clamp(0.2, 0.8) / radius as f32;
        off as f64 + (o[0] as f64).powi(2) + (o[2] as f64).powi(2) - (radius as f64).powi(2)
    };
    if d >= 0.0 {
        return;
    }
    let p = add(origin, o);
    let compare = if ellipse { -0.5 } else { -6.0 - r.next_int_bounded(3) as f64 };
    if d > compare && r.next_double() > 0.9 {
        return;
    }
    let n = name(reg, p);
    if reg.is_air(p[0], p[1], p[2]) || n == "minecraft:snow_block" || n == "minecraft:ice" || n == "minecraft:water" {
        let random = !ellipse || r.next_double() > 0.05;
        let div = if ellipse { 3 } else { 2 };
        let threshold = r.next_int_bounded((height / div).max(1)) as f64 + height as f64 * 0.6;
        let s = if snow_on_top && n != "minecraft:water" && ((height - o[1]) as f64) <= threshold && random { &ice.snow } else { &ice.main };
        reg.set_state(p[0], p[1], p[2], s);
    }
}

fn smooth(reg: &mut Region, ice: &Ice, origin: Pos, width: i32, height: i32, ellipse: bool, ellipse_a: i32) {
    let a = if ellipse { ellipse_a } else { width / 2 };
    for x in -a..=a {
        for z in -a..=a {
            for y in 0..=height {
                let p = add(origin, [x, y, z]);
                let n = name(reg, p);
                if !is_iceberg(&n) && n != "minecraft:snow" {
                    continue;
                }
                if reg.is_air(p[0], p[1] - 1, p[2]) {
                    reg.set_state(p[0], p[1], p[2], &ice.air);
                    reg.set_state(p[0], p[1] + 1, p[2], &ice.air);
                } else if is_iceberg(&n) {
                    let open = [[-1, 0, 0], [1, 0, 0], [0, 0, -1], [0, 0, 1]].iter().filter(|d| !is_iceberg(&name(reg, add(p, **d)))).count();
                    if open >= 3 {
                        reg.set_state(p[0], p[1], p[2], &ice.air);
                    }
                }
            }
        }
    }
}

fn dist_ellipse(xo: i32, zo: i32, ox: i32, oz: i32, a: i32, c: i32, angle: f64) -> f64 {
    let (dx, dz) = ((xo - ox) as f64, (zo - oz) as f64);
    let (cos, sin) = (angle.cos(), angle.sin());
    ((dx * cos - dz * sin) / a as f64).powi(2) + ((dx * sin + dz * cos) / c as f64).powi(2) - 1.0
}

fn radius_round(r: &mut AnyRandom, y: i32, height: i32, width: i32) -> i32 {
    let k = 3.5f32 - r.next_float();
    let scale = if height > 15 + r.next_int_bounded(5) {
        let ty = if y < 3 + r.next_int_bounded(6) { y / 2 } else { y };
        (1.0 - ty as f32 / (height as f32 * k * 0.4)) * width as f32
    } else {
        (1.0 - (y * y) as f32 / (height as f32 * k)) * width as f32
    };
    (scale / 2.0).ceil() as i32
}

fn radius_ellipse(y: i32, height: i32, width: i32) -> i32 {
    ((1.0 - (y * y) as f32 / height as f32) * width as f32 / 2.0).ceil() as i32
}

fn radius_steep(r: &mut AnyRandom, y: i32, height: i32, width: i32) -> i32 {
    let k = 1.0 + r.next_float() / 2.0;
    ((1.0 - y as f32 / (height as f32 * k)) * width as f32 / 2.0).ceil() as i32
}
