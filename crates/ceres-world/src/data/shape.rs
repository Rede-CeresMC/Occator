//! Blocks whose look depends on their neighbours. In Bedrock the server works it out and sends it
//! as block states, so without this they stand alone (logic of df-mc/dragonfly's fence, pane, wall
//! and stairs models, MIT, and PowerNukkitX's redstone dust):
//! - a fence joins fences of its family (wooden ones together, nether brick ones together),
//!   fence gates and solid blocks;
//! - a pane or bars join panes, bars, walls and solid blocks;
//! - a wall joins walls, panes, bars, fence gates and solid blocks; a side is "tall" when a
//!   block sits on top of the wall, and the post shows unless the wall runs straight through;
//! - stairs turn a corner when the stairs in front or behind face sideways;
//! - a chorus plant joins its own kind, and end stone below;
//! - fire with nothing under it clings to the solid blocks around;
//! - redstone dust points at dust, and at what gives power.
//!
//! Used when a block changes, and for saved blocks without these states or that join nothing.

use super::*;

/// The block at an offset (x, y, z) from the one being worked out.
pub type Around<'a> = dyn FnMut([i32; 3]) -> i32 + 'a;

#[derive(PartialEq, Clone, Copy)]
enum Kind {
    WoodFence,
    NetherFence,
    Pane,
    Wall,
    Stairs,
    Chorus,
    Fire,
    Dust,
}

fn kind_of(name: &str) -> Option<Kind> {
    let n = name.strip_prefix("minecraft:")?;
    Some(match n {
        "nether_brick_fence" => Kind::NetherFence,
        "chorus_plant" => Kind::Chorus,
        "fire" => Kind::Fire,
        "redstone_wire" => Kind::Dust,
        _ if n.ends_with("_fence") || n == "fence" => Kind::WoodFence,
        _ if n.ends_with("glass_pane") || n.ends_with("_bars") => Kind::Pane,
        _ if n.ends_with("_wall") => Kind::Wall,
        _ if n.ends_with("_stairs") => Kind::Stairs,
        _ => return None,
    })
}

/// Whether a state is one that says which sides a block joins.
pub(super) fn from_neighbours(state: &str) -> bool {
    ["minecraft:connection_", "wall_connection_type_", "redstone_"].iter().any(|p| state.starts_with(p) && state != "redstone_signal") || state == "minecraft:corner"
}

fn is_gate(name: &str) -> bool {
    name.ends_with("fence_gate")
}

/// Blocks that give power (dust connects to them).
pub fn is_power_source(name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(n, "lever" | "redstone_torch" | "redstone_block" | "redstone_wire" | "observer" | "detector_rail" | "daylight_detector" | "daylight_detector_inverted")
        || matches!(n, "unpowered_repeater" | "powered_repeater" | "unpowered_comparator" | "powered_comparator")
        || n.ends_with("_pressure_plate")
        || n.ends_with("_button")
}

const SIDES: [([i32; 3], &str); 4] = [([0, 0, -1], "north"), ([1, 0, 0], "east"), ([0, 0, 1], "south"), ([-1, 0, 0], "west")];

fn flag(b: bool) -> Tag {
    Tag::Byte(b as i8)
}

impl GameData {
    /// Whether `id` is a block whose look depends on its neighbours.
    pub fn has_shape(&self, id: i32) -> bool {
        kind_of(self.block_name(id)).is_some()
    }

    /// `id` with the states its neighbours give it.
    pub fn shaped(&self, id: i32, at: &mut Around) -> i32 {
        let Some(kind) = kind_of(self.block_name(id)) else { return id };
        let states = match kind {
            Kind::Stairs => self.stairs_shape(id, at),
            Kind::Dust => self.dust_shape(at),
            Kind::Chorus => {
                let mut joins = |d: [i32; 3]| matches!(self.block_name(at(d)), "minecraft:chorus_plant" | "minecraft:chorus_flower") || (d[1] < 0 && self.block_name(at(d)) == "minecraft:end_stone");
                let mut s: Vec<_> = SIDES.iter().map(|(d, side)| (format!("minecraft:connection_{side}"), flag(joins(*d)))).collect();
                s.push(("minecraft:connection_up".into(), flag(joins([0, 1, 0]))));
                s.push(("minecraft:connection_down".into(), flag(joins([0, -1, 0]))));
                s
            }
            Kind::Fire => {
                let floor = self.is_solid(at([0, -1, 0]));
                let mut joins = |d: [i32; 3]| !floor && self.is_solid(at(d));
                let mut s: Vec<_> = SIDES.iter().map(|(d, side)| (format!("minecraft:connection_{side}"), flag(joins(*d)))).collect();
                s.push(("minecraft:connection_up".into(), flag(joins([0, 1, 0]))));
                s
            }
            _ => self.joined_shape(kind, at),
        };
        let states: Vec<(&str, Tag)> = states.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
        self.with_states(id, &states).unwrap_or(id)
    }

    /// Fences, panes and walls.
    fn joined_shape(&self, kind: Kind, at: &mut Around) -> Vec<(String, Tag)> {
        let joined = SIDES.map(|(d, _)| {
            let id = at(d);
            let name = self.block_name(id);
            let other = kind_of(name).filter(|k| !matches!(k, Kind::Stairs));
            let solid = self.is_solid(id) && other.is_none() && !is_gate(name);
            solid
                || match kind {
                    Kind::WoodFence | Kind::NetherFence => other == Some(kind) || is_gate(name),
                    Kind::Wall => matches!(other, Some(Kind::Pane | Kind::Wall)) || is_gate(name),
                    _ => matches!(other, Some(Kind::Pane | Kind::Wall)),
                }
        });
        if kind != Kind::Wall {
            return SIDES.iter().zip(joined).map(|((_, side), j)| (format!("minecraft:connection_{side}"), flag(j))).collect();
        }
        let tall = self.is_solid(at([0, 1, 0]));
        let side_type = |j: bool| if !j { "none" } else if tall { "tall" } else { "short" };
        let mut s: Vec<_> = SIDES.iter().zip(joined).map(|((_, side), j)| (format!("wall_connection_type_{side}"), Tag::String(side_type(j).into()))).collect();
        let straight = joined == [true, false, true, false] || joined == [false, true, false, true];
        s.push(("wall_post_bit".into(), flag(!straight || tall)));
        s
    }

    fn stairs_shape(&self, id: i32, at: &mut Around) -> Vec<(String, Tag)> {
        // (side of the high half as an index of SIDES, upside down)
        let stairs = |id: i32| {
            let b = self.block_states.get(&id).filter(|b| kind_of(&b.name) == Some(Kind::Stairs))?;
            let high = [1, 3, 2, 0].get(b.states.get("weirdo_direction")?.as_i64()? as usize).copied()?;
            Some((high, b.states.get("upside_down_bit")?.as_i64()?))
        };
        let Some(me) = stairs(id) else { return Vec::new() };
        let (left, right, back) = ((me.0 + 3) % 4, (me.0 + 1) % 4, (me.0 + 2) % 4);
        let mut near = |side: usize| stairs(at(SIDES[side].0));
        // the same stairs going on to that side: no corner there
        let (on_left, on_right) = (near(left) == Some(me), near(right) == Some(me));
        let turned = |s: Option<(usize, i64)>| s.filter(|s| s.1 == me.1).map(|s| s.0);
        let front = turned(near(me.0));
        let behind = turned(near(back));
        let corner = if front == Some(left) && !on_right {
            "outer_left"
        } else if front == Some(right) && !on_left {
            "outer_right"
        } else if behind == Some(left) && !on_left {
            "inner_left"
        } else if behind == Some(right) && !on_right {
            "inner_right"
        } else {
            "none"
        };
        vec![("minecraft:corner".into(), Tag::String(corner.into()))]
    }

    /// Each side `none`, `side` or `up`; a lone line stretches across, a dot with no neighbours
    /// is a cross.
    fn dust_shape(&self, at: &mut Around) -> Vec<(String, Tag)> {
        let full = |id: i32| !is_power_source(self.block_name(id)) && self.is_opaque_cube(id);
        let dust = |id: i32| self.block_name(id) == "minecraft:redstone_wire";
        let covered = full(at([0, 1, 0]));
        let mut out = SIDES.map(|(d, side)| {
            let id = at(d);
            let name = self.block_name(id);
            let joins = if name.ends_with("powered_repeater") || name.ends_with("powered_comparator") {
                let dir = self.block_states[&id].states.get("minecraft:cardinal_direction").and_then(|t| t.as_str()).unwrap_or("");
                matches!(dir, "north" | "south") == matches!(side, "north" | "south")
            } else {
                is_power_source(name)
            };
            if !covered && full(id) && dust(at([d[0], 1, d[2]])) {
                "up"
            } else if joins || (!full(id) && dust(at([d[0], -1, d[2]]))) {
                "side"
            } else {
                "none"
            }
        });
        let alone = [out[1] == "none" && out[3] == "none", out[0] == "none" && out[2] == "none"];
        for (i, s) in out.iter_mut().enumerate() {
            if *s == "none" && alone[i % 2] {
                *s = "side";
            }
        }
        SIDES.iter().zip(out).map(|((_, side), s)| (format!("redstone_{side}"), Tag::String(s.into()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> GameData {
        GameData::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")).expect("load vanilla data")
    }

    fn block(gd: &GameData, name: &str, states: &[(&str, Tag)]) -> i32 {
        gd.with_states(gd.default_block(&format!("minecraft:{name}")).unwrap(), states).unwrap()
    }

    /// The states a block gets with these neighbours.
    fn shape(gd: &GameData, id: i32, around: &[([i32; 3], i32)]) -> Tag {
        let now = gd.shaped(id, &mut |d| around.iter().find(|(p, _)| *p == d).map_or(gd.air_id, |(_, id)| *id));
        gd.block_states[&now].states.clone()
    }

    fn on(t: &Tag, side: &str) -> bool {
        t.get(&format!("minecraft:connection_{side}")).and_then(|t| t.as_i64()) == Some(1)
    }

    #[test]
    fn fences_join_their_family_and_solid_blocks() {
        let gd = data();
        let (oak, birch, nether) = (block(&gd, "oak_fence", &[]), block(&gd, "birch_fence", &[]), block(&gd, "nether_brick_fence", &[]));
        let s = shape(&gd, oak, &[([0, 0, -1], birch), ([1, 0, 0], nether), ([0, 0, 1], block(&gd, "stone", &[]))]);
        assert!(on(&s, "north") && !on(&s, "east") && on(&s, "south") && !on(&s, "west"));
    }

    #[test]
    fn saved_blocks_that_join_nothing_are_worked_out_again() {
        let gd = data();
        let lacks = |id: i32| gd.lacks_shape(&Tag::Compound(vec![("states".into(), gd.block_states[&id].states.clone())]), id);
        for name in ["iron_bars", "glass_pane", "oak_fence", "cobblestone_wall", "oak_stairs"] {
            assert!(lacks(block(&gd, name, &[])), "{name}");
        }
        assert!(!lacks(block(&gd, "iron_bars", &[("minecraft:connection_east", flag(true))])));
        assert!(!lacks(block(&gd, "stone", &[])));
        let bars = block(&gd, "iron_bars", &[]);
        assert!(on(&shape(&gd, bars, &[([1, 0, 0], bars)]), "east"));
    }

    #[test]
    fn walls_hide_the_post_in_a_straight_line() {
        let gd = data();
        let w = block(&gd, "cobblestone_wall", &[]);
        let post = |t: &Tag| t.get("wall_post_bit").and_then(|t| t.as_i64());
        assert_eq!(post(&shape(&gd, w, &[([0, 0, -1], w), ([0, 0, 1], w)])), Some(0));
        assert_eq!(post(&shape(&gd, w, &[([0, 0, -1], w), ([1, 0, 0], w)])), Some(1));
    }
}
