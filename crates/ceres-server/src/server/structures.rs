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
    fn places_turn_inside_the_box() {
        let s = Structure { size: [3, 1, 5], blocks: [vec![], vec![]], tiles: vec![] };
        assert_eq!(s.turned([0, 0, 0], 1), [4, 0, 0]);
        assert_eq!(s.turned([2, 0, 4], 2), [0, 0, 0]);
        assert_eq!(s.turned([0, 0, 0], 3), [0, 0, 2]);
    }
}
