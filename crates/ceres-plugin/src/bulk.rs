//! Blocks by the million, by number: for tools that build, like a world editor. One request carries a
//! whole section of 16x16x16 between the world and the plugin, with no text in between: reading and
//! writing a million blocks takes some milliseconds.
//!
//! ```ignore
//! let world = World::new("Lobby");
//! let stone = blocks::find(&["stone"])[0].unwrap();
//! let mut cells = [0; 4096];
//! if world.read_section([0, 4, 0], &mut cells).is_some() {
//!     cells[cell_index(3, 70, 5)] = stone;
//!     world.write_section([0, 4, 0], &cells);
//! }
//! ```
//!
//! A section is called by its position divided by 16. The number of a block stands for it with its
//! states and is the same after a restart.

use crate::{Player, Value, World, call, host, json, try_call};

/// The 4096 numbers of a section; see [`cell_index`].
pub type Cells = [i32; 4096];

/// Place of a block in [`Cells`]: up each column first, then z, then x.
pub fn cell_index(x: i32, y: i32, z: i32) -> usize {
    ((x & 15) << 8 | (z & 15) << 4 | (y & 15)) as usize
}

/// What came with [`World::read_section`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SectionExtras {
    /// some block there is in water (see [`World::read_second`])
    pub second: bool,
    /// some block there holds data: a chest, a sign... (see [`World::tiles`])
    pub data: bool,
}

/// What a block holds (items, text...), as the game saves it: to be put back or copied, not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    pub at: [i32; 3],
    /// NBT, in base64
    pub nbt: String,
}

/// A block a tree or a structure is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Planted {
    pub at: [i32; 3],
    /// its number
    pub id: i32,
    /// it stands in water
    pub wet: bool,
}

fn planted(v: &Value) -> Vec<Planted> {
    let n = |v: &Value| v.as_i64().unwrap_or(0) as i32;
    v["blocks"].as_array().into_iter().flatten().map(|b| Planted { at: [n(&b[0]), n(&b[1]), n(&b[2])], id: n(&b[3]), wet: b[4] == true }).collect()
}

/// A line or a box only one player sees, through the blocks too ([`Player::draw`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Line { from: [f64; 3], to: [f64; 3], color: u32 },
    /// from the lowest corner
    Box { at: [f64; 3], size: [f64; 3], color: u32 },
    /// takes away the one with that number
    Gone,
}

const READ: u32 = 0;
const READ_SECOND: u32 = 1;
const WRITE: u32 = 2;
const WRITE_SECOND: u32 = 3;
const READ_BIOMES: u32 = 4;
const WRITE_BIOMES: u32 = 5;
const READY: u32 = 6;
const FRESH: u32 = 7;
const FRESH_SECOND: u32 = 8;
const FRESH_BIOMES: u32 = 9;
const FRESH_READY: u32 = 10;
const RAW: u32 = 16;
const PREVIEW: u32 = 11;

impl World {
    /// The blocks of a section. None: the world is not loaded, or that is above or below it.
    pub fn read_section(&self, at: [i32; 3], cells: &mut Cells) -> Option<SectionExtras> {
        let n = host::section(READ, &self.name, at, cells);
        (n > 0).then_some(SectionExtras { second: n & 2 != 0, data: n & 4 != 0 })
    }

    /// The second layer of a section: water, where a block is in it, and air in the rest.
    pub fn read_second(&self, at: [i32; 3], cells: &mut Cells) -> bool {
        host::section(READ_SECOND, &self.name, at, cells) >= 0
    }

    /// Puts blocks in a section, with no liquids or redstone set off, and returns how many changed. The
    /// players see it at the end of the tick, and fences, walls, panes and stairs join what is around.
    pub fn write_section(&self, at: [i32; 3], cells: &Cells) -> u32 {
        host::section(WRITE, &self.name, at, &mut cells.clone()).max(0) as u32
    }

    /// The same, with the blocks exactly as they come: fences do not look around.
    pub fn write_section_raw(&self, at: [i32; 3], cells: &Cells) -> u32 {
        host::section(WRITE | RAW, &self.name, at, &mut cells.clone()).max(0) as u32
    }

    pub fn write_second(&self, at: [i32; 3], cells: &Cells) -> u32 {
        host::section(WRITE_SECOND, &self.name, at, &mut cells.clone()).max(0) as u32
    }

    /// The biomes of a section, one for each block, by number (see [`blocks::biomes`]).
    pub fn read_biomes(&self, at: [i32; 3], cells: &mut Cells) -> bool {
        host::section(READ_BIOMES, &self.name, at, cells) > 0
    }

    /// Returns whether anything changed.
    pub fn write_biomes(&self, at: [i32; 3], cells: &Cells) -> bool {
        host::section(WRITE_BIOMES, &self.name, at, &mut cells.clone()) > 0
    }

    /// Whether a chunk is in memory. When it is not it is asked for, and another thread brings it: a
    /// plugin that waits for it never holds the server.
    pub fn chunk_ready(&self, x: i32, z: i32) -> bool {
        host::section(READY, &self.name, [x, 0, z], &mut [0; 4096]) > 0
    }

    /// Chooses what the `read_fresh_*` read: the world as its generator makes it, from this seed (None:
    /// its own).
    pub fn set_fresh(&self, seed: Option<i64>) -> Result<(), String> {
        try_call(json!({"op": "world.fresh", "world": self.name, "seed": seed})).map(|_| ())
    }

    /// Whether the `read_fresh_*` have this chunk at hand. One that takes time to make is asked for, and
    /// another thread makes it: read only after this is true and the server never waits. Some dozens may be
    /// asked for at once.
    pub fn fresh_ready(&self, x: i32, z: i32) -> bool {
        host::section(FRESH_READY, &self.name, [x, 0, z], &mut [0; 4096]) > 0
    }

    /// The blocks a section had when the world was made. Nothing changes.
    pub fn read_fresh_section(&self, at: [i32; 3], cells: &mut Cells) -> bool {
        host::section(FRESH, &self.name, at, cells) >= 0
    }

    pub fn read_fresh_second(&self, at: [i32; 3], cells: &mut Cells) -> bool {
        host::section(FRESH_SECOND, &self.name, at, cells) >= 0
    }

    pub fn read_fresh_biomes(&self, at: [i32; 3], cells: &mut Cells) -> bool {
        host::section(FRESH_BIOMES, &self.name, at, cells) > 0
    }

    /// Chests, signs and everything that holds data in a box, both corners included.
    pub fn tiles(&self, from: [i32; 3], to: [i32; 3]) -> Result<Vec<Tile>, String> {
        let p = |p: [i32; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
        let v = try_call(json!({"op": "block.tiles", "world": self.name, "from": p(from), "to": p(to)}))?;
        let read = |t: &Value| Tile { at: [0, 1, 2].map(|i| t[i].as_i64().unwrap_or(0) as i32), nbt: t[3].as_str().unwrap_or_default().into() };
        Ok(v["tiles"].as_array().into_iter().flatten().map(read).collect())
    }

    /// Gives blocks that are already there what they hold. `sides`: see [`blocks::turn`].
    pub fn put_tiles(&self, tiles: &[Tile], sides: [u8; 6]) -> Result<(), String> {
        let list: Vec<Value> = tiles.iter().map(|t| json!([t.at[0], t.at[1], t.at[2], t.nbt])).collect();
        try_call(json!({"op": "block.put_tiles", "world": self.name, "tiles": list, "sides": sides})).map(|_| ())
    }

    /// What a tree, a mushroom, a vein of ore... would change if it grew at each of these positions, up to
    /// 256 and all of the same chunk, and how many of them took. Nothing is put in the world.
    ///
    /// `feature`: a definition as the data packs of Java write it (`{"type": "tree", ...}`), or the name of
    /// one the server has ([`blocks::features`]).
    pub fn grow(&self, feature: &Value, at: &[[i32; 3]]) -> Result<(Vec<Planted>, usize), String> {
        let v = try_call(json!({"op": "block.grow", "world": self.name, "feature": feature, "at": at}))?;
        Ok((planted(&v), v["took"].as_u64().unwrap_or(0) as usize))
    }

    /// Backups of the server that have this world, oldest first ("2026-11-29_14-30-05Z").
    pub fn backups(&self) -> Vec<String> {
        let v = call(json!({"op": "world.backups", "world": self.name}));
        v["backups"].as_array().into_iter().flatten().filter_map(|b| b.as_str().map(String::from)).collect()
    }

    /// Opens this world as it was in a backup, as another world that is never saved. Unload and delete it
    /// when done.
    pub fn open_backup(&self, backup: &str, name: &str) -> Result<World, String> {
        try_call(json!({"op": "world.open_backup", "world": self.name, "backup": backup, "to": name}))?;
        Ok(World::new(name))
    }
}

impl Player {
    /// Draws lines and boxes on the screen of this player, each with a number: the same number again
    /// replaces it. `seconds`: how long they stay (None: until they are taken away).
    pub fn draw(&self, shapes: &[(u64, Shape)], seconds: Option<f64>) {
        let list: Vec<Value> = shapes
            .iter()
            .map(|(id, s)| match s {
                Shape::Line { from, to, color } => json!({"id": id, "line": from, "to": to, "color": color, "seconds": seconds}),
                Shape::Box { at, size, color } => json!({"id": id, "box": at, "size": size, "color": color, "seconds": seconds}),
                Shape::Gone => json!({"id": id}),
            })
            .collect();
        for part in list.chunks(4096) {
            call(json!({"op": "player.shapes", "player": self.name, "shapes": part}));
        }
    }
}

impl Player {
    /// Gives a section of a building to be shown only to this player, before it is in the world. `at`: its
    /// place in the building, divided by 16, from 0. [`blocks::NOTHING`] is where the building has nothing. The
    /// server keeps the sections, and shows them at the next [`Player::show_preview`]. False: no such player,
    /// or too much (8192 sections).
    pub fn preview_section(&self, at: [i32; 3], cells: &Cells) -> bool {
        host::section(PREVIEW, &self.name, at, &mut cells.clone()) > 0
    }

    /// Shows the sections given since the last time, in place of what was being shown, with the lowest corner
    /// of the building at this block. With no new ones, moves what is there: millions of blocks go from one
    /// place to another with this alone. Only this player sees them, goes through them, and nothing of the
    /// world changes. In another world it ends.
    pub fn show_preview(&self, at: [i32; 3]) {
        call(json!({"op": "player.preview", "player": self.name, "x": at[0], "y": at[1], "z": at[2]}));
    }

    /// Takes it away, and the sections that were waiting.
    pub fn hide_preview(&self) {
        call(json!({"op": "player.preview", "player": self.name}));
    }
}

/// What the numbers of the blocks mean.
pub mod blocks {
    use super::*;

    /// In the sections of a preview: nothing of it is there, and the world is seen ([`Player::preview_section`]).
    pub const NOTHING: i32 = -1;

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    pub struct About {
        /// "minecraft:oak_stairs[upside_down_bit=false,weirdo_direction=0]"
        pub text: String,
        /// it holds a player
        pub solid: bool,
        /// a whole block nobody sees through
        pub cube: bool,
        /// a block put there takes its place: air, water, grass...
        pub replaceable: bool,
    }

    fn numbers(v: &Value) -> Vec<i32> {
        v.as_array().into_iter().flatten().map(|n| n.as_i64().unwrap_or(0) as i32).collect()
    }

    fn texts(v: &Value) -> Vec<String> {
        v.as_array().into_iter().flatten().map(|n| n.as_str().unwrap_or_default().to_string()).collect()
    }

    /// The numbers of these blocks, with or without states ("stone", "wool[...]"); None: no such block.
    pub fn find<T: AsRef<str>>(list: &[T]) -> Vec<Option<i32>> {
        let list: Vec<&str> = list.iter().map(AsRef::as_ref).collect();
        let v = call(json!({"op": "blocks.find", "blocks": list}));
        let found = v["ids"].as_array().into_iter().flatten().map(|n| n.as_i64().map(|n| n as i32));
        found.chain(std::iter::repeat(None)).take(list.len()).collect()
    }

    pub fn about(ids: &[i32]) -> Vec<About> {
        let v = call(json!({"op": "blocks.about", "ids": ids}));
        let read = |b: &Value| About { text: b[0].as_str().unwrap_or_default().into(), solid: b[1] == true, cube: b[2] == true, replaceable: b[3] == true };
        v["blocks"].as_array().into_iter().flatten().map(read).collect()
    }

    /// The name of every block.
    pub fn names() -> Vec<String> {
        texts(&call(json!({"op": "blocks.list"}))["names"])
    }

    /// The name of every item.
    pub fn item_names() -> Vec<String> {
        texts(&call(json!({"op": "blocks.list", "items": true}))["names"])
    }

    /// Every state of a block.
    pub fn states(name: &str) -> Vec<i32> {
        numbers(&call(json!({"op": "blocks.states", "block": name}))["ids"])
    }

    /// The same blocks when each side of the space goes to another. `sides`: where down, up, north, south,
    /// west and east go, by their place in that list; a quarter turn is `[0, 1, 5, 4, 2, 3]` and a mirror
    /// from east to west `[0, 1, 2, 3, 5, 4]`.
    pub fn turn(ids: &[i32], sides: [u8; 6]) -> Vec<i32> {
        numbers(&call(json!({"op": "blocks.turn", "ids": ids, "sides": sides}))["ids"])
    }

    /// The names of the blocks with a tag of the game ("minecraft:logs").
    pub fn tagged(tag: &str) -> Vec<String> {
        texts(&call(json!({"op": "blocks.tagged", "tag": tag}))["names"])
    }

    /// Blocks as Java writes them, for its files: "minecraft:oak_stairs[facing=east]". The ones Bedrock
    /// does not have become the closest, or stone. None: Java has no block with that name.
    pub fn from_java<T: AsRef<str>>(list: &[T]) -> Vec<Option<i32>> {
        let list: Vec<&str> = list.iter().map(AsRef::as_ref).collect();
        let v = call(json!({"op": "blocks.java", "java": list}));
        let found = v["ids"].as_array().into_iter().flatten().map(|n| n.as_i64().map(|n| n as i32));
        found.chain(std::iter::repeat(None)).take(list.len()).collect()
    }

    pub fn to_java(ids: &[i32]) -> Vec<String> {
        texts(&call(json!({"op": "blocks.java", "ids": ids}))["java"])
    }

    /// The names [`World::grow`] and [`structure`] understand. Empty in a server without the vanilla data
    /// of Java (`data/worldgen/vanilla`), which cannot come with it.
    pub fn features() -> (Vec<String>, Vec<String>) {
        let v = call(json!({"op": "blocks.features"}));
        (texts(&v["features"]), texts(&v["structures"]))
    }

    /// The size and the blocks of a structure of the game ("igloo/top").
    pub fn structure(id: &str) -> Result<([i32; 3], Vec<Planted>), String> {
        let v = try_call(json!({"op": "blocks.structure", "id": id}))?;
        let size = numbers(&v["size"]);
        Ok(([0, 1, 2].map(|i| size.get(i).copied().unwrap_or(0)), planted(&v)))
    }

    /// Number and name of each biome.
    pub fn biomes() -> Vec<(i32, String)> {
        let v = call(json!({"op": "blocks.biomes"}));
        v["biomes"].as_array().into_iter().flatten().map(|b| (b[0].as_i64().unwrap_or(0) as i32, b[1].as_str().unwrap_or_default().to_string())).collect()
    }
}
