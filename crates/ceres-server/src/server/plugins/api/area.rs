//! `block.ray`, `block.save_area` and `block.place_area`: what is in sight, and pieces of a world
//! kept in `.mcstructure` files.

use super::*;
use crate::server::structures::{self, Structure};
use super::world::block_pos;

const MAX_RAY: f32 = 256.0;

/// Where a line enters a box, as a part of `d` (0 to 1).
fn enter(from: [f32; 3], d: [f32; 3], lo: [f32; 3], hi: [f32; 3]) -> Option<f32> {
    let (mut near, mut far) = (0.0f32, 1.0f32);
    for i in 0..3 {
        if d[i].abs() < 1e-6 {
            if from[i] < lo[i] || from[i] > hi[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[i] - from[i]) / d[i], (hi[i] - from[i]) / d[i]);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far).then_some(near)
}

impl Server {
    /// {"x", "y", "z", "dir": [x, y, z], "max", "solid": only what holds a player, "skip": a player,
    /// "blocks_only"}: the first thing on the way.
    pub(super) fn ray(&mut self, world: usize, a: &Value) -> Result<Value, String> {
        let from = combat::json_vec3(&json!([a["x"], a["y"], a["z"]])).ok_or("bad position")?;
        let dir = combat::json_vec3(&a["dir"]).ok_or("bad direction")?;
        let len = dir.iter().map(|d| d * d).sum::<f32>().sqrt();
        if len < 1e-6 {
            return Err("bad direction".into());
        }
        let max = a["max"].as_f64().map_or(64.0, |m| m as f32).clamp(0.1, MAX_RAY);
        let d = dir.map(|v| v / len * max);
        // the first block, cell by cell
        let mut cell = from.map(|v| v.floor() as i32);
        let step = d.map(|v| if v > 0.0 { 1 } else { -1 });
        let every = d.map(|v| if v == 0.0 { f32::MAX } else { 1.0 / v.abs() });
        let mut next: [f32; 3] = std::array::from_fn(|i| if d[i] == 0.0 { f32::MAX } else { (cell[i] as f32 + (step[i] > 0) as i32 as f32 - from[i]) / d[i] });
        let (mut at, mut face, solid) = (0.0f32, Value::Null, a["solid"] == true);
        let mut block = None;
        while at <= 1.0 {
            let w = &mut self.worlds.worlds[world];
            if !w.is_loaded(cell) {
                break;
            }
            let id = w.get_block(cell, &self.gd);
            if if solid { self.gd.is_solid(id) } else { id != self.gd.air_id } {
                block = Some(id);
                break;
            }
            let i = (0..3).min_by(|i, j| next[*i].total_cmp(&next[*j])).unwrap_or(0);
            at = next[i];
            next[i] += every[i];
            cell[i] += step[i];
            // the side that was entered: down, up, north, south, west, east
            face = json!([[4, 5], [0, 1], [2, 3]][i][(step[i] < 0) as usize]);
        }
        // someone in front of it?
        let limit = if block.is_some() { at } else { 1.0 };
        let mut found: Option<(f32, Value)> = None;
        if a["blocks_only"] != true {
            let skip = a["skip"].as_str().unwrap_or_default();
            let mut look = |lo: [f32; 3], hi: [f32; 3], what: Value| {
                if let Some(t) = enter(from, d, lo, hi).filter(|t| *t <= limit && found.as_ref().is_none_or(|f| *t < f.0)) {
                    found = Some((t, what));
                }
            };
            let body = |p: [f32; 3], w: f32, h: f32| ([p[0] - w / 2.0, p[1], p[2] - w / 2.0], [p[0] + w / 2.0, p[1] + h, p[2] + w / 2.0]);
            for p in self.players.values().filter(|p| p.world == world && p.state == State::Spawned && !p.dead && !p.bodiless() && !p.name.eq_ignore_ascii_case(skip)) {
                let (lo, hi) = body([p.pos[0], p.pos[1] - EYE_HEIGHT, p.pos[2]], 0.6, 1.8);
                look(lo, hi, json!({"player": p.name}));
            }
            for p in self.puppets.iter().filter(|p| p.world == world && p.kind() != "text" && p.viewers.as_ref().is_none_or(|v| v.contains(&skip.to_ascii_lowercase()))) {
                let [w, h] = p.body();
                let (lo, hi) = body(p.pos, w, h);
                look(lo, hi, json!({"entity": p.eid}));
            }
            for m in self.mobs.iter().filter(|m| m.world == world && m.alive()) {
                let (lo, hi) = body(m.pos, m.t.width, m.t.height);
                look(lo, hi, json!({"entity": m.entity_id}));
            }
        }
        let (t, mut out) = match (found, block) {
            (Some(f), _) => f,
            (None, Some(id)) => (at, json!({"block": structures::block_text(id, &self.gd), "at": cell, "face": face})),
            _ => (1.0, json!({})),
        };
        out["pos"] = json!([from[0] + d[0] * t, from[1] + d[1] * t, from[2] + d[2] * t]);
        out["distance"] = json!(t * max);
        Ok(out)
    }

    pub(super) fn save_area(&mut self, plugin: &str, world: usize, a: &Value) -> Result<Value, String> {
        let path = storage::open_path(plugin, &structure_file(a)?, false)?;
        let (p, q) = (block_pos(&a["from"])?, block_pos(&a["to"])?);
        let lo: [i32; 3] = std::array::from_fn(|i| p[i].min(q[i]));
        let size: [i32; 3] = std::array::from_fn(|i| (p[i].max(q[i]) - lo[i]).saturating_add(1));
        let total = structures::volume(size).ok_or_else(|| format!("more than {} blocks", structures::MAX_BLOCKS))?;
        let mut s = Structure { size, blocks: [Vec::with_capacity(total), Vec::with_capacity(total)], tiles: vec![] };
        let w = &mut self.worlds.worlds[world];
        for x in 0..size[0] {
            for y in 0..size[1] {
                for z in 0..size[2] {
                    let at = [lo[0] + x, lo[1] + y, lo[2] + z];
                    s.blocks[0].push(Some(w.get_block(at, &self.gd)));
                    s.blocks[1].push(w.get_block_layer(at, 1, &self.gd).filter(|id| *id != self.gd.air_id));
                    if let Some(tile) = w.get_block_entity(at, &self.gd) {
                        s.tiles.push((s.index(x, y, z), tile));
                    }
                }
            }
        }
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, s.write(lo, &self.gd)).map_err(|e| e.to_string())?;
        Ok(json!({"size": size}))
    }

    /// {"file", "x", "y", "z": the lowest corner, "turn": quarter turns clockwise, "air": false leaves
    /// what is where the structure has air}
    pub(super) fn place_area(&mut self, plugin: &str, world: usize, a: &Value) -> Result<Value, String> {
        let file = structure_file(a)?;
        let bytes = std::fs::read(storage::open_path(plugin, &file, false)?).map_err(|e| format!("{file}: {e}"))?;
        let s = Structure::read(&bytes, &self.gd).map_err(|e| format!("{file}: {e}"))?;
        let (corner, turn) = (block_pos(a)?, a["turn"].as_i64().unwrap_or(0).rem_euclid(4) as u8);
        let mut turns = HashMap::new();
        let mut of = |id: i32| *turns.entry(id).or_insert_with(|| structures::turn_block(id, turn, &self.gd));
        let place = |p: [i32; 3]| {
            let t = s.turned(p, turn);
            [corner[0] + t[0], corner[1] + t[1], corner[2] + t[2]]
        };
        let (mut list, mut water) = (Vec::new(), Vec::new());
        for x in 0..s.size[0] {
            for y in 0..s.size[1] {
                for z in 0..s.size[2] {
                    let i = s.index(x, y, z);
                    let Some(id) = s.blocks[0][i].filter(|id| a["air"] != false || *id != self.gd.air_id) else { continue };
                    list.push((place([x, y, z]), of(id)));
                    water.push((place([x, y, z]), s.blocks[1][i].unwrap_or(self.gd.air_id)));
                }
            }
        }
        let w = &mut self.worlds.worlds[world];
        for (pos, id) in water {
            if w.get_block_layer(pos, 1, &self.gd).unwrap_or(self.gd.air_id) != id {
                w.set_block_layer(pos, 1, id, &self.gd);
            }
        }
        let changed = self.set_blocks(world, list);
        for (i, mut tile) in s.tiles.clone() {
            let i = i as i32;
            let pos = place([i / (s.size[1] * s.size[2]), i / s.size[2] % s.size[1], i % s.size[2]]);
            structures::move_tile(&mut tile, pos, turn);
            self.worlds.worlds[world].set_block_entity(pos, tile.clone(), &self.gd);
            self.broadcast(&protocol::block_actor_data(pos, &tile), |_, q| q.world == world);
        }
        let size = if turn % 2 == 1 { [s.size[2], s.size[1], s.size[0]] } else { s.size };
        Ok(json!({"size": size, "changed": changed}))
    }
}

fn structure_file(a: &Value) -> Result<String, String> {
    let file = a["file"].as_str().unwrap_or_default();
    if file.ends_with(".mcstructure") { Ok(file.into()) } else { Err(format!("{file:?}: the name must end in .mcstructure")) }
}
