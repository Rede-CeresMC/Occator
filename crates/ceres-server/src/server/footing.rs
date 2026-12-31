//! The ground under a player: whether their feet really rest on the face of a block that looks up.
//! Asked once per input, so that a foot that touches the ground between two ticks counts, and with
//! the whole width of the body, so that whoever stands on the edge of a block stands on it. A wall
//! touched on the side or a ceiling hit with the head is not ground.

use super::*;
use ceres_world::GameData;

/// Half the width of a body, a hair less: one pressed against a wall is not over it.
const HALF: f32 = 0.299;
/// How far from the face of a block feet that rest on it may be said to be.
const NEAR: f32 = 0.02;

/// Where a block can be stood on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Top {
    /// bodies go through it
    Nowhere,
    /// at these heights, from the bottom of its cell
    At([f32; 2]),
    /// somewhere in its cell: chests, trapdoors, anvils and all the others with a shape of their own
    Somewhere,
}

pub(crate) type Tops = std::collections::HashMap<i32, Top>;

/// Plants and the like, that `is_solid` takes for solid.
fn soft(n: &str) -> bool {
    const ENDS: [&str; 15] = [
        "_sign", "_button", "_pressure_plate", "_sapling", "_torch", "_banner", "_fungus", "_roots", "_vines", "_bush", "_coral", "_fan", "_tulip",
        "_grass", "_flower",
    ];
    const NAMES: [&str; 47] = [
        "web", "powder_snow", "kelp", "seagrass", "nether_sprouts", "nether_wart", "bush", "peony", "lilac", "sunflower", "rose_bush",
        "large_fern", "pitcher_plant", "pitcher_crop", "torchflower", "torchflower_crop", "wither_rose", "melon_stem", "pumpkin_stem",
        "trip_wire", "tripwire_hook", "redstone_wire", "hanging_roots", "pale_hanging_moss", "spore_blossom", "pink_petals", "wildflowers",
        "leaf_litter", "resin_clump", "sculk_vein", "frog_spawn", "cave_vines_body_with_berries", "cave_vines_head_with_berries",
        "golden_dandelion", "red_shrub", "shelf_mushroom", "mangrove_propagule", "end_gateway", "bubble_column", "frame", "glow_frame",
        "fire", "soul_fire", "structure_void", "small_dripleaf_block", "reeds", "ladder",
    ];
    ENDS.iter().any(|e| n.ends_with(e)) && !n.ends_with("_mangrove_roots") || NAMES.contains(&n) || n.contains("_double_plant")
}

fn top_of(gd: &GameData, id: i32) -> Top {
    let name = gd.block_name(id);
    if let Some(b) = ceres_world::mods::block(name) {
        return if b.solid { Top::Somewhere } else { Top::Nowhere };
    }
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    let state = |k: &str| gd.block_states.get(&id).and_then(|s| s.states.get(k));
    if gd.is_replaceable(id) {
        return Top::Nowhere;
    }
    if n.ends_with("_carpet") {
        return Top::At([0.0625; 2]);
    }
    if n == "scaffolding" {
        return Top::Somewhere;
    }
    if soft(n) || !gd.is_solid(id) {
        return Top::Nowhere;
    }
    if n.ends_with("fence_gate") {
        let open = state("open_bit").and_then(|t| t.as_i64()) == Some(1);
        return if open { Top::Nowhere } else { Top::At([1.5; 2]) };
    }
    if n.ends_with("fence") || n.ends_with("_wall") {
        return Top::At([1.5; 2]);
    }
    if n.ends_with("_slab") && !n.contains("double") {
        let up = state("minecraft:vertical_half").and_then(|t| t.as_str()) == Some("top");
        return Top::At([if up { 1.0 } else { 0.5 }; 2]);
    }
    if n.ends_with("_stairs") {
        return Top::At([0.5, 1.0]);
    }
    // these are a little lower than they look, or were in some version
    let sunk = matches!(n, "soul_sand" | "mud" | "farmland" | "grass_path" | "honey_block");
    let whole = gd.suffocates(id)
        || n.ends_with("glass")
        || n.ends_with("_leaves")
        || matches!(n, "slime" | "ice" | "packed_ice" | "blue_ice" | "frosted_ice" | "glowstone" | "sea_lantern" | "beacon" | "barrier" | "grass_block");
    if whole && !sunk { Top::At([1.0; 2]) } else { Top::Somewhere }
}

impl Server {
    fn top_at(&mut self, world: usize, at: [i32; 3]) -> Top {
        // (what is still on its way from the disk is not there yet)
        if !self.worlds.worlds[world].is_loaded(at) {
            return Top::Nowhere;
        }
        let id = self.worlds.worlds[world].get_block(at, &self.gd);
        let gd = &self.gd;
        *self.tops.entry(id).or_insert_with(|| top_of(gd, id))
    }

    /// The block that feet at `feet` rest on. `fell`: they did not go up in this input.
    fn stands_on(&mut self, world: usize, feet: [f32; 3], fell: bool) -> Option<[i32; 3]> {
        let cell = |v: f32| v.floor() as i32;
        let low = cell(feet[1] - NEAR);
        for x in cell(feet[0] - HALF)..=cell(feet[0] + HALF) {
            for z in cell(feet[2] - HALF)..=cell(feet[2] + HALF) {
                // (fences and walls are a block and a half tall)
                for y in [low, low - 1] {
                    let rests = match self.top_at(world, [x, y, z]) {
                        Top::Nowhere => false,
                        Top::At(tops) => tops.iter().any(|t| (feet[1] - y as f32 - t).abs() <= NEAR),
                        Top::Somewhere => fell && y == low,
                    };
                    if rests {
                        return Some([x, y, z]);
                    }
                }
            }
        }
        None
    }

    /// After each input that moved the player (`from`: their feet before it). `stopped`: whether their
    /// game says that something stopped them on the way up or down; None when it says nothing (a bot).
    pub(crate) fn feel_ground(&mut self, sid: SessionId, from: [f32; 3], stopped: Option<bool>) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        p.ext.tells_ground |= stopped == Some(true);
        // a game that told once always tells
        let stopped = stopped.unwrap_or(!p.ext.tells_ground);
        let (world, feet, was) = (p.world, p.feet(), p.ext.on_ground);
        let fell = feet[1] <= from[1] + 0.001;
        let mut on = None;
        if stopped {
            on = self.stands_on(world, feet, fell);
            // the game falls first and goes sideways after: who touched an edge may be past it already
            let aside = (feet[0] - from[0]).abs().max((feet[2] - from[2]).abs());
            if on.is_none() && fell && aside > 0.0 && aside < 1.0 {
                on = self.stands_on(world, [from[0], feet[1], from[2]], fell);
            }
        }
        let Some(p) = self.players.get_mut(&sid) else { return };
        p.ext.on_ground = on.is_some();
        if let Some(block) = on.filter(|_| !was) {
            p.ext.landings = p.ext.landings.wrapping_add(1);
            p.ext.landed = Some((block, feet[1]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_are_stood_on_where_they_end() {
        let gd = GameData::load(std::path::Path::new("../../data")).unwrap();
        let top = |n: &str| top_of(&gd, gd.default_block(n).unwrap_or_else(|| panic!("{n}")));
        for n in ["stone", "oak_planks", "glass", "slime", "grass_block", "oak_leaves", "white_wool", "sponge"] {
            assert_eq!(top(n), Top::At([1.0; 2]), "{n}");
        }
        for n in ["air", "water", "oak_sapling", "stone_pressure_plate", "torch", "web", "ladder", "rail", "poppy", "kelp", "vine", "peony", "short_grass"] {
            assert_eq!(top(n), Top::Nowhere, "{n}");
        }
        for n in ["chest", "anvil", "trapdoor", "bed", "enchanting_table", "soul_sand", "cactus", "waterlily", "iron_bars", "muddy_mangrove_roots", "moss_block"] {
            assert_ne!(top(n), Top::Nowhere, "{n}");
        }
        assert_eq!(top("oak_fence"), Top::At([1.5; 2]));
        assert_eq!(top("cobblestone_wall"), Top::At([1.5; 2]));
        assert_eq!(top("oak_stairs"), Top::At([0.5, 1.0]));
        assert_eq!(top("oak_slab"), Top::At([0.5; 2]));
        assert_eq!(top("white_carpet"), Top::At([0.0625; 2]));
    }
}
