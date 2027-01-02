//! Blocks by the million: `ceres.section`, a host function of its own that carries a whole section
//! (16x16x16) between the world and the memory of a plugin, and `blocks.*`, what a plugin needs to know
//! about the block numbers it gets that way. What was written is sent to the players at the end of the
//! tick, once, whatever the number of requests.

use super::*;
use crate::server::structures;
use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use ceres_codec::binary::R;
use ceres_codec::nbt::{self, Flavor};
use ceres_world::world::{Cells, plant};
use std::collections::BTreeMap;

/// Above this many blocks in one chunk, the chunk is sent again instead of one packet per block.
const RESEND_ABOVE: usize = 400;
/// Above this many in the whole tick, every chunk is.
const RESEND_ALL: usize = 4096;
/// Box of `blocks.tiles`, in chunks.
const MAX_TILE_CHUNKS: i64 = 4096;

pub(crate) mod what {
    pub const READ: u32 = 0;
    pub const READ_SECOND: u32 = 1;
    pub const WRITE: u32 = 2;
    pub const WRITE_SECOND: u32 = 3;
    pub const READ_BIOMES: u32 = 4;
    pub const WRITE_BIOMES: u32 = 5;
    pub const READY: u32 = 6;
    pub const FRESH: u32 = 7;
    pub const FRESH_SECOND: u32 = 8;
    pub const FRESH_BIOMES: u32 = 9;
    pub const FRESH_READY: u32 = 10;
    /// added to WRITE: fences, walls... stay as they were given
    pub const RAW: u32 = 16;
    /// a piece of what a player is going to be shown (preview.rs): the name is theirs
    pub const PREVIEW: u32 = 11;
}

/// What plugins wrote this tick and nobody was told of yet.
#[derive(Default)]
pub(crate) struct Written {
    /// (world, chunk) -> what changed there
    chunks: BTreeMap<(usize, i32, i32), Chunk>,
    total: usize,
}

#[derive(Default)]
struct Chunk {
    blocks: Vec<([i32; 3], i32, u32)>,
    count: usize,
    /// biomes, or more blocks than it is worth counting
    whole: bool,
    /// heights of the sections whose fences, walls... have to look around
    shape: std::collections::BTreeSet<i32>,
}

impl Chunk {
    fn add(&mut self, changed: Vec<([i32; 3], i32)>, layer: u32) {
        self.count += changed.len();
        if self.count > RESEND_ABOVE {
            self.whole = true;
            self.blocks = Vec::new();
        } else if !self.whole {
            self.blocks.extend(changed.into_iter().map(|(p, id)| (p, id, layer)));
        }
    }
}

fn planted(b: &plant::Planted) -> Value {
    json!([b.at[0], b.at[1], b.at[2], b.id, b.wet])
}

impl Server {
    /// `ceres.section`. `at`: the position of the section, divided by 16, where the plugin knows it.
    /// Readings fill `cells` and answer 1, plus 2 when there is something in the second layer and 4 when
    /// something in it holds data; writings answer how many changed. -1: no such world or height.
    pub(crate) fn section_request(&mut self, op: u32, world: &str, at: [i32; 3], cells: &mut Cells) -> i32 {
        if op == what::PREVIEW {
            return self.preview_piece(world, at, cells);
        }
        let Some(world) = self.world_index(world) else { return -1 };
        if at.iter().any(|c| c.abs() > 1_875_000) {
            return -1;
        }
        let origin = self.worlds.worlds[world].origin();
        let at = [at[0] + origin[0] / 16, at[1], at[2] + origin[1] / 16];
        let (raw, op) = (op & what::RAW != 0, op & !what::RAW);
        let gd = self.gd.clone();
        let w = &mut self.worlds.worlds[world];
        let read = |r: Option<bool>| r.map_or(-1, |there| there as i32);
        match op {
            what::READ => match w.read_section(at, 0, cells, &gd) {
                Some(_) => {
                    let (second, data) = w.section_extras(at, &gd);
                    1 + 2 * second as i32 + 4 * data as i32
                }
                None => -1,
            },
            what::READ_SECOND => read(w.read_section(at, 1, cells, &gd)),
            what::FRESH => read(w.read_fresh(at, 0, cells, &gd)),
            what::FRESH_SECOND => read(w.read_fresh(at, 1, cells, &gd)),
            what::READ_BIOMES => read(w.read_biomes(at, cells, &gd).then_some(true)),
            what::FRESH_BIOMES => read(w.read_fresh_biomes(at, cells, &gd).then_some(true)),
            what::READY => w.chunk_ready(at[0], at[2], &gd) as i32,
            what::FRESH_READY => w.fresh_ready(at[0], at[2], &gd) as i32,
            what::WRITE | what::WRITE_SECOND => {
                let layer = (op - what::WRITE) as usize;
                let changed = w.write_section(at, layer, cells, &gd);
                let n = changed.len();
                // the same blocks again, not raw: the plugin wants fences, walls... to look around again
                if n > 0 || !raw && layer == 0 {
                    let chunk = self.written.chunks.entry((world, at[0], at[2])).or_default();
                    chunk.add(changed, layer as u32);
                    if !raw && layer == 0 {
                        chunk.shape.insert(at[1]);
                    }
                    self.written.total += n;
                }
                n as i32
            }
            what::WRITE_BIOMES => {
                let changed = w.write_biomes(at, cells, &gd);
                if changed {
                    self.written.chunks.entry((world, at[0], at[2])).or_default().whole = true;
                }
                changed as i32
            }
            _ => -1,
        }
    }

    /// End of the tick: joins what has to be joined and tells the players.
    pub(crate) fn tell_written(&mut self) {
        if self.written.chunks.is_empty() {
            return;
        }
        let Written { mut chunks, total } = std::mem::take(&mut self.written);
        let gd = self.gd.clone();
        let sections: Vec<(usize, [i32; 3])> = chunks.iter().flat_map(|((w, x, z), c)| c.shape.iter().map(move |y| (*w, [*x, *y, *z]))).collect();
        let written: HashSet<(usize, [i32; 3])> = sections.iter().copied().collect();
        for (world, at) in sections {
            if !self.worlds.worlds[world].is_open() {
                continue;
            }
            let mut look = |s: [i32; 3], side: Option<[i32; 3]>| {
                let changed = self.worlds.worlds[world].shape_section(s, side, &gd);
                if !changed.is_empty() {
                    chunks.entry((world, s[0], s[2])).or_default().add(changed, 0);
                }
            };
            look(at, None);
            for d in [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]] {
                let next = [at[0] + d[0], at[1] + d[1], at[2] + d[2]];
                if !written.contains(&(world, next)) {
                    look(next, Some(d.map(|v: i32| -v)));
                }
            }
        }
        let all = total > RESEND_ALL;
        for ((world, x, z), c) in chunks {
            if !self.worlds.worlds[world].is_open() {
                continue;
            }
            if all || c.whole {
                for p in self.players.values_mut().filter(|p| p.world == world) {
                    if p.sent.remove(&(x, z)) {
                        p.queue.push_front((x, z));
                    }
                }
                continue;
            }
            for (pos, id, layer) in c.blocks {
                self.tell_world(world, &protocol::update_block_layer(pos, id, layer));
                self.keep_previews(world, pos);
            }
        }
    }

    /// `blocks.*`
    pub(super) fn blocks_api(&mut self, op: &str, a: &Value) -> Result<Value, String> {
        let gd = self.gd.clone();
        let ids = |k: &str| -> Vec<i32> { a[k].as_array().into_iter().flatten().filter_map(|v| v.as_i64()).map(|v| v as i32).collect() };
        let texts = |k: &str| -> Vec<String> { a[k].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect() };
        Ok(match op {
            // {"blocks": ["stone", "oak_stairs[upside_down_bit=true]"]}: their numbers (null: no such block)
            "blocks.find" => json!({"ids": texts("blocks").iter().map(|t| self.block_from(&json!(t)).ok()).collect::<Vec<_>>()}),
            "blocks.about" => {
                let list: Vec<Value> = ids("ids")
                    .iter()
                    .map(|id| {
                        json!([
                            structures::block_text(*id, &gd), gd.is_solid(*id), gd.is_opaque_cube(*id), gd.is_replaceable(*id),
                        ])
                    })
                    .collect();
                json!({"blocks": list})
            }
            // every block, or with "items" every item
            "blocks.list" => {
                let mut names: Vec<&str> = match a["items"] == true {
                    true => gd.items_by_name.keys().map(String::as_str).collect(),
                    false => gd.default_blocks.keys().map(String::as_str).collect(),
                };
                names.sort_unstable();
                // whoever asks for all of them is going to work with blocks
                plant::warm_up();
                json!({"names": names})
            }
            // {"block": "oak_stairs"}: every state of it
            "blocks.states" => {
                let name = a["block"].as_str().unwrap_or_default();
                let id = gd.default_block(name).ok_or_else(|| format!("unknown block {name:?}"))?;
                let name = gd.block_name(id);
                let mut all: Vec<i32> = gd.block_states.iter().filter(|(_, s)| s.name == name).map(|(id, _)| *id).collect();
                all.sort_unstable();
                json!({"ids": all})
            }
            // {"ids", "sides": where down, up, north, south, west and east go (0 to 5)}
            "blocks.turn" => {
                let sides: [u8; 6] = ids("sides").iter().map(|v| (*v).clamp(0, 5) as u8).collect::<Vec<_>>().try_into().map_err(|_| "sides: six numbers")?;
                json!({"ids": ids("ids").iter().map(|id| structures::reorient(*id, sides, &gd)).collect::<Vec<_>>()})
            }
            // the blocks with a tag of the game ("minecraft:logs")
            "blocks.tagged" => {
                let tag = a["tag"].as_str().unwrap_or_default();
                let tag = if tag.contains(':') { tag.to_string() } else { format!("minecraft:{tag}") };
                let mut names: Vec<&String> = gd.item_tags.get(&tag).into_iter().flatten().filter(|n| gd.default_blocks.contains_key(*n)).collect();
                names.sort();
                json!({"names": names})
            }
            // blocks as Java names them, and back
            "blocks.java" => {
                let from: Vec<Option<i32>> = texts("java").iter().map(|t| ceres_world::world::java_gen::block_of_java(t, &gd)).collect();
                let to: Vec<String> = ids("ids").iter().map(|id| ceres_world::world::java_gen::java_of_block(*id, &gd)).collect();
                json!({"ids": from, "java": to})
            }
            // the features (`block.grow`) and structures this server knows by name: those of the vanilla
            // data, when it has them
            "blocks.features" => {
                let (features, structures) = plant::names();
                json!({"features": features, "structures": structures})
            }
            // {"id": "igloo/top"}: a structure, as [x, y, z, number, in water]
            "blocks.structure" => {
                let id = a["id"].as_str().unwrap_or_default();
                let s = plant::structure(id, &gd).ok_or_else(|| format!("unknown structure {id:?}"))?;
                json!({"size": s.size, "blocks": s.blocks.iter().map(planted).collect::<Vec<_>>()})
            }
            "blocks.biomes" => {
                let mut list: Vec<(i32, &str)> = gd.biomes.iter().map(|(id, b)| (*id, b.name.as_str())).collect();
                list.sort();
                json!({"biomes": list})
            }
            _ => return Err(format!("unknown request {op}")),
        })
    }

    /// {"feature": a name or a definition, as Java writes them, "at": [[x, y, z], ...], all in one chunk}:
    /// the blocks that tree, mushroom, ore... would change. The plugin is who puts them.
    pub(super) fn grow(&mut self, world: usize, a: &Value) -> Result<Value, String> {
        let mut at = Vec::new();
        for p in a["at"].as_array().into_iter().flatten().take(256) {
            let c = |i: usize| p[i].as_i64().map(|v| v as i32).ok_or("bad position");
            at.push([c(0)?, c(1)?, c(2)?]);
        }
        let gd = self.gd.clone();
        let (blocks, took) = self.worlds.worlds[world].grow(&a["feature"], &at, &gd)?;
        Ok(json!({"blocks": blocks.iter().map(planted).collect::<Vec<_>>(), "took": took}))
    }

    /// {"from", "to"}: what holds data in a box, as [x, y, z, nbt in base64]
    pub(super) fn read_tiles(&mut self, world: usize, a: &Value) -> Result<Value, String> {
        let (p, q) = (super::world::block_pos(&a["from"])?, super::world::block_pos(&a["to"])?);
        let lo: [i32; 3] = std::array::from_fn(|i| p[i].min(q[i]));
        let hi: [i32; 3] = std::array::from_fn(|i| p[i].max(q[i]));
        if ((hi[0] >> 4) - (lo[0] >> 4) + 1) as i64 * ((hi[2] >> 4) - (lo[2] >> 4) + 1) as i64 > MAX_TILE_CHUNKS {
            return Err("the box is too big".into());
        }
        let found = self.worlds.worlds[world].block_entities_in(lo, hi, &self.gd);
        let list: Vec<Value> = found.iter().map(|(p, t)| json!([p[0], p[1], p[2], B64.encode(nbt::to_le(t))])).collect();
        Ok(json!({"tiles": list}))
    }

    /// {"tiles": [[x, y, z, nbt], ...], "sides": see `blocks.turn`}
    pub(super) fn write_tiles(&mut self, world: usize, a: &Value) -> Result<Value, String> {
        let sides: [u8; 6] = match a["sides"].as_array() {
            Some(l) => l.iter().map(|v| v.as_u64().unwrap_or(0).min(5) as u8).collect::<Vec<_>>().try_into().map_err(|_| "sides: six numbers")?,
            None => structures::SAME,
        };
        for t in a["tiles"].as_array().into_iter().flatten() {
            let c = |i: usize| t[i].as_i64().map(|v| v as i32).ok_or("bad position");
            let pos = [c(0)?, c(1)?, c(2)?];
            let raw = B64.decode(t[3].as_str().unwrap_or_default()).map_err(|e| e.to_string())?;
            let (_, mut tag) = nbt::read_root(&mut R::new(&raw), Flavor::LittleEndian).map_err(|e| e.to_string())?;
            if tag.as_compound().is_none() {
                return Err("not a compound".into());
            }
            structures::carry_tile(&mut tag, pos, sides);
            self.worlds.worlds[world].set_block_entity(pos, tag.clone(), &self.gd);
            // the block itself goes at the end of the tick, and this after it
            self.tiles_to_tell.push((world, pos, tag));
        }
        Ok(json!({"ok": true}))
    }

    pub(crate) fn tell_tiles(&mut self) {
        for (world, pos, tag) in std::mem::take(&mut self.tiles_to_tell) {
            if self.worlds.worlds[world].is_open() {
                self.tell_world(world, &protocol::block_actor_data(pos, &tag));
            }
        }
    }

    /// {"shapes": [{"id", "line": [x, y, z], "to": [x, y, z], "color": 0xRRGGBB, "seconds"}, {"id", "box": corner,
    /// "size"}, {"id"} (takes it away)]}: lines only this player sees, through walls too.
    pub(super) fn show_shapes(&mut self, sid: SessionId, a: &Value) -> Result<Value, String> {
        let v3 = |v: &Value| combat::json_vec3(v).ok_or("bad position");
        let list: Vec<&Value> = a["shapes"].as_array().into_iter().flatten().take(4096).collect();
        let mut shapes = Vec::new();
        for s in list {
            let id = s["id"].as_u64().ok_or("a shape without id")?;
            let color = 0xff00_0000 | s["color"].as_u64().unwrap_or(0xff_ffff) as u32;
            let seconds = s["seconds"].as_f64().map(|v| v as f32);
            shapes.push(if !s["line"].is_null() {
                protocol::Shape { id, color, seconds, kind: protocol::ShapeKind::Line { from: v3(&s["line"])?, to: v3(&s["to"])? } }
            } else if !s["box"].is_null() {
                protocol::Shape { id, color, seconds, kind: protocol::ShapeKind::Box { at: v3(&s["box"])?, size: v3(&s["size"])? } }
            } else {
                protocol::Shape { id, color, seconds, kind: protocol::ShapeKind::Gone }
            });
        }
        if let Some(p) = self.players.get_mut(&sid).filter(|_| !shapes.is_empty()) {
            p.out.push(protocol::primitive_shapes(&shapes));
        }
        Ok(json!({"ok": true}))
    }
}
