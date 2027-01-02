//! `.mcstructure` files (what the structure block of the game exports): a box of blocks cut out of
//! a world and put somewhere else, turned if asked. Blocks keep their states and what they hold.

use ceres_codec::binary::R;
use ceres_codec::nbt::{self, Flavor, Tag};
use ceres_world::GameData;

/// Blocks of one structure.
pub(crate) const MAX_BLOCKS: i64 = 2_000_000;

pub(crate) struct Structure {
    pub size: [i32; 3],
    /// block ids by x, then y, then z; `None`: leave what is there. Second layer: water in the block
    pub blocks: [Vec<Option<i32>>; 2],
    /// place in `blocks` and data (chests, signs...)
    pub tiles: Vec<(usize, Tag)>,
}

/// Number of blocks of a box, if it can be a structure.
pub(crate) fn volume(size: [i32; 3]) -> Option<usize> {
    let n = size.iter().try_fold(1i64, |t, s| t.checked_mul(*s as i64).filter(|_| *s > 0))?;
    (n <= MAX_BLOCKS).then_some(n as usize)
}

impl Structure {
    pub fn index(&self, x: i32, y: i32, z: i32) -> usize {
        ((x * self.size[1] + y) * self.size[2] + z) as usize
    }

    /// Where a block of the structure ends up after `turn` quarter turns clockwise (seen from above).
    pub fn turned(&self, [x, y, z]: [i32; 3], turn: u8) -> [i32; 3] {
        let [sx, _, sz] = self.size;
        match turn % 4 {
            0 => [x, y, z],
            1 => [sz - 1 - z, y, x],
            2 => [sx - 1 - x, y, sz - 1 - z],
            _ => [z, y, sx - 1 - x],
        }
    }

    pub fn write(&self, origin: [i32; 3], gd: &GameData) -> Vec<u8> {
        let ints = |v: &[i32]| Tag::List(3, v.iter().map(|i| Tag::Int(*i)).collect());
        let mut palette: Vec<i32> = Vec::new();
        let mut places = std::collections::HashMap::new();
        let layers = self.blocks.iter().map(|l| {
            let list: Vec<i32> = l
                .iter()
                .map(|b| {
                    b.map_or(-1, |id| {
                        *places.entry(id).or_insert_with(|| {
                            palette.push(id);
                            palette.len() as i32 - 1
                        })
                    })
                })
                .collect();
            ints(&list)
        });
        let layers = Tag::List(9, layers.collect());
        let palette = palette.iter().filter_map(|id| nbt::read_root(&mut R::new(gd.state_nbt.get(id)?), Flavor::LittleEndian).ok()).map(|(_, t)| t).collect();
        let tiles = self.tiles.iter().map(|(i, t)| (i.to_string(), Tag::Compound(vec![("block_entity_data".into(), t.clone())]))).collect();
        let part = |list: Vec<(&str, Tag)>| Tag::Compound(list.into_iter().map(|(k, v)| (k.to_string(), v)).collect());
        let default = part(vec![("block_palette", Tag::List(10, palette)), ("block_position_data", Tag::Compound(tiles))]);
        let structure = part(vec![("block_indices", layers), ("entities", Tag::List(10, vec![])), ("palette", part(vec![("default", default)]))]);
        nbt::to_le(&part(vec![
            ("format_version", Tag::Int(1)),
            ("size", ints(&self.size)),
            ("structure", structure),
            ("structure_world_origin", ints(&origin)),
        ]))
    }

    pub fn read(bytes: &[u8], gd: &GameData) -> Result<Structure, String> {
        let (_, root) = nbt::read_root(&mut R::new(bytes), Flavor::LittleEndian).map_err(|e| e.to_string())?;
        let size: Vec<i32> = root.get("size").and_then(Tag::as_list).unwrap_or(&[]).iter().filter_map(Tag::as_i64).map(|v| v as i32).collect();
        let size: [i32; 3] = size.try_into().map_err(|_| "no size: not a .mcstructure")?;
        let total = volume(size).ok_or("too big, or empty")?;
        let inside = root.get("structure").ok_or("no structure")?;
        let default = inside.get("palette").and_then(|p| p.get("default")).ok_or("no palette")?;
        let palette: Vec<i32> = default.get("block_palette").and_then(Tag::as_list).unwrap_or(&[]).iter().map(|b| gd.lookup_block(b)).collect();
        let layers = inside.get("block_indices").and_then(Tag::as_list).ok_or("no blocks")?;
        let layer = |i: usize| -> Vec<Option<i32>> {
            let list = layers.get(i).and_then(Tag::as_list).unwrap_or(&[]);
            (0..total).map(|k| list.get(k).and_then(Tag::as_i64).and_then(|n| usize::try_from(n).ok()).and_then(|n| palette.get(n).copied())).collect()
        };
        let tiles = default.get("block_position_data").and_then(Tag::as_compound).unwrap_or(&[]).iter();
        let tiles = tiles.filter_map(|(k, t)| Some((k.parse::<usize>().ok().filter(|k| *k < total)?, t.get("block_entity_data")?.clone()))).collect();
        Ok(Structure { size, blocks: [layer(0), layer(1)], tiles })
    }
}

/// One quarter turn clockwise: north looks east.
fn turn_word(w: &str) -> Option<&'static str> {
    Some(match w {
        "north" => "east",
        "east" => "south",
        "south" => "west",
        "west" => "north",
        _ => return None,
    })
}

/// The state of a block after one quarter turn clockwise; `None`: this one does not turn.
fn turn_state(block: &str, key: &str, value: &Tag) -> Option<(String, Tag)> {
    if let Some(side) = key.strip_prefix("wall_connection_type_") {
        return Some((format!("wall_connection_type_{}", turn_word(side)?), value.clone()));
    }
    if let Tag::String(s) = value {
        let new = match (key, s.as_str()) {
            ("pillar_axis" | "portal_axis", "x") => "z".to_string(),
            ("pillar_axis" | "portal_axis", "z") => "x".to_string(),
            // levers: along which axis
            (_, s) if s.ends_with("east_west") => s.replace("east_west", "north_south"),
            (_, s) if s.ends_with("north_south") => s.replace("north_south", "east_west"),
            (_, s) => s.split('_').map(|w| turn_word(w).unwrap_or(w)).collect::<Vec<_>>().join("_"),
        };
        return (new != *s).then(|| (key.to_string(), Tag::String(new)));
    }
    let v = value.as_i64()? as usize;
    let of = |list: &[i32]| list.get(v).copied();
    let new = match key {
        "facing_direction" => of(&[0, 1, 5, 4, 2, 3])?,
        "weirdo_direction" => of(&[2, 3, 1, 0])?,
        // trapdoors count like stairs, everything else from the south on
        "direction" if block.ends_with("trapdoor") => of(&[2, 3, 1, 0])?,
        "direction" => of(&[1, 2, 3, 0])?,
        "coral_direction" => of(&[2, 3, 1, 0])?,
        "coral_fan_direction" => of(&[1, 0])?,
        "ground_sign_direction" => (v as i32 + 4) % 16,
        "rail_direction" => of(&[1, 0, 5, 4, 2, 3, 7, 8, 9, 6])?,
        "vine_direction_bits" => ((v << 1 | v >> 3) & 15) as i32,
        // down, up, south, west, north, east
        "multi_face_direction_bits" => ((v & 3) | ((v >> 2) << 1 | (v >> 2) >> 3) << 2 & 60) as i32,
        _ => return None,
    };
    Some((key.to_string(), if matches!(value, Tag::Byte(_)) { Tag::Byte(new as i8) } else { Tag::Int(new) }))
}

/// The block turned `turn` quarter turns clockwise.
pub(crate) fn turn_block(id: i32, turn: u8, gd: &GameData) -> i32 {
    let mut id = id;
    for _ in 0..turn % 4 {
        let Some(info) = gd.block_states.get(&id) else { return id };
        let changes: Vec<(String, Tag)> = info.states.as_compound().unwrap_or(&[]).iter().filter_map(|(k, v)| turn_state(&info.name, k, v)).collect();
        if changes.is_empty() {
            return id;
        }
        let changes: Vec<(&str, Tag)> = changes.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        id = gd.with_states(id, &changes).unwrap_or(id);
    }
    id
}

/// Sides as the game counts them: down, up, north, south, west, east.
pub(crate) const SAME: [u8; 6] = [0, 1, 2, 3, 4, 5];
const SIDE_WORDS: [&str; 6] = ["down", "up", "north", "south", "west", "east"];
const SIDE_STEPS: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];

/// Where a step ends up when each side goes to `sides`.
fn carry(d: [i32; 3], sides: [u8; 6]) -> [i32; 3] {
    let mut out = [0; 3];
    for (axis, (minus, plus)) in [(4, 5), (0, 1), (2, 3)].into_iter().enumerate() {
        let to = SIDE_STEPS[sides[if d[axis] < 0 { minus } else { plus }] as usize];
        (0..3).for_each(|i| out[i] += to[i] * d[axis].abs());
    }
    out
}

/// A mirror, not a turn.
fn mirrors(sides: [u8; 6]) -> bool {
    let [e, u, s] = [5, 1, 3].map(|i| SIDE_STEPS[sides[i] as usize]);
    e[0] * (u[1] * s[2] - u[2] * s[1]) - e[1] * (u[0] * s[2] - u[2] * s[0]) + e[2] * (u[0] * s[1] - u[1] * s[0]) < 0
}

/// Sixteenths of a turn from the south, clockwise: signs, skulls and banners on the ground.
fn carry_angle(sixteenths: f32, sides: [u8; 6]) -> Option<f32> {
    let (sin, cos) = (sixteenths * std::f32::consts::PI / 8.0).sin_cos();
    let (s, w) = (SIDE_STEPS[sides[3] as usize], SIDE_STEPS[sides[4] as usize]);
    if s[1] != 0 || w[1] != 0 {
        return None; // lying down
    }
    let (x, z) = (s[0] as f32 * cos + w[0] as f32 * sin, s[2] as f32 * cos + w[2] as f32 * sin);
    Some(((-x).atan2(z) * 8.0 / std::f32::consts::PI).rem_euclid(16.0))
}

/// The state of a block when each side of the space goes to `sides`; `None`: this one stays.
fn carry_state(block: &str, key: &str, value: &Tag, sides: [u8; 6]) -> Option<(String, Tag)> {
    let to = |side: usize| sides[side] as usize;
    let word = |w: &str| SIDE_WORDS.iter().position(|s| *s == w).map(|i| SIDE_WORDS[to(i)]);
    let upside_down = to(1) == 0;
    if let Some(side) = key.strip_prefix("wall_connection_type_") {
        let new = word(side).filter(|w| !matches!(*w, "up" | "down"))?;
        return Some((format!("wall_connection_type_{new}"), value.clone()));
    }
    if let Tag::String(s) = value {
        let axis = |side: usize| ["y", "z", "x"][to(side) / 2];
        let along = |s: &str| if (to(if s == "east_west" { 5 } else { 3 }) / 2) == 2 { "east_west" } else { "north_south" };
        let new = match (key, s.as_str()) {
            ("pillar_axis" | "portal_axis", "x") => axis(5).to_string(),
            ("pillar_axis", "y") => axis(1).to_string(),
            ("pillar_axis" | "portal_axis", "z") => axis(3).to_string(),
            ("minecraft:vertical_half", "top") if upside_down => "bottom".to_string(),
            ("minecraft:vertical_half", "bottom") if upside_down => "top".to_string(),
            // levers on the floor and the ceiling: along which axis
            (_, s) if s.ends_with("east_west") || s.ends_with("north_south") => {
                let (face, line) = s.split_at(s.len() - if s.ends_with("east_west") { 9 } else { 11 });
                format!("{}_{}", word(face.trim_end_matches('_'))?, along(line))
            }
            (_, s) => s.split('_').map(|w| word(w).unwrap_or(w)).collect::<Vec<_>>().join("_"),
        };
        return (new != *s).then(|| (key.to_string(), Tag::String(new)));
    }
    let v = value.as_i64()? as usize;
    // the sides a state counts, in its order
    let of = |list: &[usize]| list.iter().position(|s| *s == to(list[v])).map(|i| i as i32);
    // a side it would have and cannot (a vine on the ceiling): it stays as it was
    let bits = |list: &[(usize, usize)]| {
        let mine = list.iter().filter(|(bit, _)| v & bit != 0);
        mine.map(|(_, side)| list.iter().find(|(_, s)| *s == to(*side)).map(|(bit, _)| *bit as i32)).sum::<Option<i32>>()
    };
    let (d, u, n, s, w, e) = (0, 1, 2, 3, 4, 5);
    let new = match key {
        "facing_direction" if v < 6 => to(v) as i32,
        "weirdo_direction" if v < 4 => of(&[e, w, s, n])?,
        "direction" if v < 4 && block.ends_with("trapdoor") => of(&[e, w, s, n])?,
        "direction" if v < 4 => of(&[s, w, n, e])?,
        "coral_direction" if v < 4 => of(&[w, e, n, s])?,
        "coral_fan_direction" if v < 2 => (if to(e) / 2 == 2 { v } else { 1 - v }) as i32,
        "ground_sign_direction" => carry_angle(v as f32, sides)?.round() as i32 % 16,
        "upside_down_bit" | "top_slot_bit" | "upper_block_bit" if upside_down && !block.ends_with("_door") => 1 - v as i32,
        "door_hinge_bit" if mirrors(sides) && to(u) == u => 1 - v as i32,
        "rail_direction" if v < 10 => {
            const RAILS: [(usize, usize); 10] = [(2, 3), (4, 5), (5, 5), (4, 4), (2, 2), (3, 3), (3, 5), (3, 4), (2, 4), (2, 5)];
            let (a, b) = (to(RAILS[v].0), to(RAILS[v].1));
            RAILS.iter().position(|r| *r == (a, b) || *r == (b, a))? as i32
        }
        "vine_direction_bits" => bits(&[(1, s), (2, w), (4, n), (8, e)])?,
        "multi_face_direction_bits" => bits(&[(1, d), (2, u), (4, s), (8, w), (16, n), (32, e)])?,
        _ => return None,
    };
    Some((key.to_string(), if matches!(value, Tag::Byte(_)) { Tag::Byte(new as i8) } else { Tag::Int(new) }))
}

/// The block when each side of the space goes to `sides`: any turn and any mirror. What a block cannot
/// do (a sign lying down) stays as it was.
pub(crate) fn reorient(id: i32, sides: [u8; 6], gd: &GameData) -> i32 {
    let Some(info) = gd.block_states.get(&id).filter(|_| sides != SAME) else { return id };
    let states = info.states.as_compound().unwrap_or(&[]);
    let changes: Vec<(String, Tag)> = states.iter().filter_map(|(k, v)| carry_state(&info.name, k, v, sides)).collect();
    let changes: Vec<(&str, Tag)> = changes.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    if changes.is_empty() { id } else { gd.with_states(id, &changes).unwrap_or(id) }
}

/// `move_tile`, for any turn and mirror.
pub(crate) fn carry_tile(tag: &mut Tag, to: [i32; 3], sides: [u8; 6]) {
    let int = |t: &Tag, k: &str| t.get(k).and_then(Tag::as_i64).map(|v| v as i32);
    if let (Some(px), Some(pz), Some(x), Some(z)) = (int(tag, "pairx"), int(tag, "pairz"), int(tag, "x"), int(tag, "z")) {
        let d = carry([px - x, 0, pz - z], sides);
        tag.set("pairx", Tag::Int(to[0] + d[0]));
        tag.set("pairz", Tag::Int(to[2] + d[2]));
    }
    if let Some(Tag::Float(r)) = tag.get("Rotation") {
        if let Some(r) = carry_angle((r + 180.0) / 22.5 + 8.0, sides) {
            tag.set("Rotation", Tag::Float((r * 22.5).rem_euclid(360.0) - if r * 22.5 >= 180.0 { 360.0 } else { 0.0 }));
        }
    }
    for (k, v) in ["x", "y", "z"].iter().zip(to) {
        tag.set(k, Tag::Int(v));
    }
}

/// What a block holds, moved from the structure to the world: the other half of a double chest and
/// the turn of a skull go along.
pub(crate) fn move_tile(tag: &mut Tag, to: [i32; 3], turn: u8) {
    let int = |t: &Tag, k: &str| t.get(k).and_then(Tag::as_i64).map(|v| v as i32);
    if let (Some(px), Some(pz), Some(x), Some(z)) = (int(tag, "pairx"), int(tag, "pairz"), int(tag, "x"), int(tag, "z")) {
        let (mut dx, mut dz) = (px - x, pz - z);
        for _ in 0..turn % 4 {
            (dx, dz) = (-dz, dx);
        }
        tag.set("pairx", Tag::Int(to[0] + dx));
        tag.set("pairz", Tag::Int(to[2] + dz));
    }
    if let Some(Tag::Float(r)) = tag.get("Rotation") {
        let r = (r + 90.0 * turn as f32 + 180.0).rem_euclid(360.0) - 180.0;
        tag.set("Rotation", Tag::Float(r));
    }
    for (k, v) in ["x", "y", "z"].iter().zip(to) {
        tag.set(k, Tag::Int(v));
    }
}

/// `stone`, or with states: `oak_stairs[weirdo_direction=2,upside_down_bit=true]`.
pub(crate) fn block_text(id: i32, gd: &GameData) -> String {
    let Some(info) = gd.block_states.get(&id) else { return "minecraft:air".into() };
    let states: Vec<String> = info.states.as_compound().unwrap_or(&[]).iter().map(|(k, v)| match v {
        Tag::String(s) => format!("{k}={s}"),
        Tag::Byte(b) => format!("{k}={}", if *b != 0 { "true" } else { "false" }),
        v => format!("{k}={}", v.as_i64().unwrap_or(0)),
    }).collect();
    if states.is_empty() { info.name.clone() } else { format!("{}[{}]", info.name, states.join(",")) }
}

/// The states between the brackets of `block_text`, as they are saved.
pub(crate) fn read_states(text: &str) -> Vec<(&str, Tag)> {
    let value = |v: &str| match v {
        "true" => Tag::Byte(1),
        "false" => Tag::Byte(0),
        v => v.parse().map_or_else(|_| Tag::String(v.to_string()), Tag::Int),
    };
    text.split(',').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim(), value(v.trim()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn four_turns_are_none() {
        let words = ["north", "down_east_west", "up_north_south", "west_up", "x"];
        for (k, v) in words.map(|w| (if w == "x" { "pillar_axis" } else { "any" }, Tag::String(w.into()))) {
            let mut now = (k.to_string(), v.clone());
            for _ in 0..4 {
                now = turn_state("b", &now.0, &now.1).unwrap();
            }
            assert_eq!(format!("{:?}", now.1), format!("{v:?}"));
        }
        let ranges = [("facing_direction", 2..6), ("weirdo_direction", 0..4), ("direction", 0..4), ("coral_direction", 0..4), ("ground_sign_direction", 0..16),
            ("rail_direction", 0..10), ("vine_direction_bits", 0..16), ("multi_face_direction_bits", 0..64)];
        for (k, range) in ranges {
            for block in ["oak_trapdoor", "bed"] {
                for n in range.clone() {
                    let mut v = Tag::Int(n);
                    for _ in 0..4 {
                        v = turn_state(block, k, &v).unwrap().1;
                    }
                    assert_eq!(v.as_i64(), Some(n as i64), "{k} {n}");
                }
            }
        }
        // south alone goes to west
        assert_eq!(turn_state("b", "vine_direction_bits", &Tag::Int(1)).unwrap().1.as_i64(), Some(2));
        assert_eq!(turn_state("b", "multi_face_direction_bits", &Tag::Int(4)).unwrap().1.as_i64(), Some(8));
        assert_eq!(turn_state("b", "wall_connection_type_east", &Tag::String("tall".into())).unwrap().0, "wall_connection_type_south");
    }

    #[test]
    fn a_quarter_turn_is_one_of_the_turns_of_space() {
        let gd = GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")).unwrap();
        // north looks east
        let quarter = [0, 1, 5, 4, 2, 3];
        let wrong: Vec<String> = (gd.block_states.keys().filter(|id| turn_block(**id, 1, &gd) != reorient(**id, quarter, &gd)))
            .map(|id| format!("{}: {} or {}", block_text(*id, &gd), block_text(turn_block(*id, 1, &gd), &gd), block_text(reorient(*id, quarter, &gd), &gd)))
            .collect();
        assert!(wrong.is_empty(), "{} blocks: {:#?}", wrong.len(), &wrong[..wrong.len().min(8)]);
        // the mirrors, and a tumble forward and back
        for (sides, back) in [([0, 1, 2, 3, 5, 4], [0, 1, 2, 3, 5, 4]), ([0, 1, 3, 2, 4, 5], [0, 1, 3, 2, 4, 5]), ([1, 0, 2, 3, 4, 5], [1, 0, 2, 3, 4, 5]), ([2, 3, 1, 0, 4, 5], [3, 2, 0, 1, 4, 5])] {
            let odd: Vec<String> = (gd.block_states.keys().filter(|id| {
                let there = reorient(**id, sides, &gd);
                there != **id && reorient(there, back, &gd) != **id
            }))
            .map(|id| format!("{} -> {} -> {}", block_text(*id, &gd), block_text(reorient(*id, sides, &gd), &gd), block_text(reorient(reorient(*id, sides, &gd), back, &gd), &gd)))
            .collect();
            assert!(odd.is_empty(), "{sides:?} {} blocks: {:#?}", odd.len(), &odd[..odd.len().min(8)]);
        }
        let to = |t: &str, sides| {
            let id = gd.default_block(t.split('[').next().unwrap()).unwrap();
            let states = t.trim_end_matches(']').split_once('[').map_or("", |s| s.1);
            block_text(reorient(gd.with_states(id, &read_states(states)).unwrap(), sides, &gd), &gd)
        };
        assert!(to("oak_stairs[weirdo_direction=0]", [0, 1, 2, 3, 5, 4]).contains("weirdo_direction=1"));
        assert!(to("oak_stairs[upside_down_bit=false]", [1, 0, 2, 3, 4, 5]).contains("upside_down_bit=true"));
        assert!(to("oak_log[pillar_axis=y]", [2, 3, 1, 0, 4, 5]).contains("pillar_axis=z"));
        assert!(to("standing_sign[ground_sign_direction=3]", [0, 1, 2, 3, 5, 4]).contains("ground_sign_direction=13"));
        assert!(to("rail[rail_direction=6]", [0, 1, 2, 3, 5, 4]).contains("rail_direction=7"));
    }

    #[test]
    fn places_turn_inside_the_box() {
        let s = Structure { size: [3, 1, 5], blocks: [vec![], vec![]], tiles: vec![] };
        assert_eq!(s.turned([0, 0, 0], 1), [4, 0, 0]);
        assert_eq!(s.turned([2, 0, 4], 2), [0, 0, 0]);
        assert_eq!(s.turned([0, 0, 0], 3), [0, 0, 2]);
    }
}
