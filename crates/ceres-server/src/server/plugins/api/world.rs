//! `world.*` and `block.*`.

use super::*;
use crate::server::blocks::{ENCHANT_EFFICIENCY, enchant_level};
use crate::server::structures;
use ceres_codec::nbt::Tag;
use ceres_protocol::level_event;
use ceres_world::{Generator, Weather};

/// Blocks one `block.fill` may change.
const MAX_FILL: i64 = 2_000_000;
/// Above this many blocks the chunks are sent again instead of one packet per block.
const RESEND_ABOVE: usize = 2048;

pub(super) fn block_pos(v: &Value) -> Result<[i32; 3], String> {
    let c = |k: &str| v[k].as_f64().filter(|f| f.is_finite() && f.abs() < 3.0e7).map(|f| f.floor() as i32);
    match (c("x"), c("y"), c("z")) {
        (Some(x), Some(y), Some(z)) => Ok([x, y, z]),
        _ => Err("bad position".into()),
    }
}

/// The sounds of LevelEvent: name and number.
const SOUND_EFFECTS: [(&str, i32); 22] = [
    ("click", 1000), ("click_fail", 1001), ("shoot", 1002), ("door", 1003), ("fizz", 1004), ("fuse", 1005), ("ghast_warning", 1007),
    ("ghast_shoot", 1008), ("blaze_shoot", 1009), ("door_bump", 1010), ("door_crash", 1012), ("zombie_infected", 1016),
    ("zombie_converted", 1017), ("enderman_teleport", 1018), ("anvil_break", 1020), ("anvil_use", 1021), ("anvil_land", 1022),
    ("pop", 1030), ("portal", 1032), ("camera", 1050), ("orb", 1051), ("totem", 1052),
];

/// Particles one `world.particles` may show.
const MAX_PARTICLES: usize = 500;

/// A star of a firework rocket as its item keeps it: `{"shape": "ball", "large_ball", "star", "creeper" or
/// "burst", "colors": [dye, ...], "fade": [dye, ...], "flicker", "trail"}`.
fn star(v: &Value) -> Result<Tag, String> {
    const SHAPES: [&str; 5] = ["ball", "large_ball", "star", "creeper", "burst"];
    const DYES: [&str; 16] = [
        "black", "red", "green", "brown", "blue", "purple", "cyan", "light_gray", "gray", "pink", "lime", "yellow", "light_blue", "magenta", "orange", "white",
    ];
    let shape = v["shape"].as_str().unwrap_or("ball");
    let shape = SHAPES.iter().position(|s| *s == shape).ok_or_else(|| format!("unknown shape {shape:?} ({})", SHAPES.join(", ")))?;
    let dyes = |k: &str| {
        let dye = |d: &Value| DYES.iter().position(|n| d == n).map(|i| i as u8).ok_or_else(|| format!("{d} is not a dye"));
        v[k].as_array().into_iter().flatten().take(8).map(dye).collect::<Result<Vec<u8>, String>>()
    };
    Ok(Tag::Compound(vec![
        ("FireworkType".into(), Tag::Byte(shape as i8)),
        ("FireworkColor".into(), Tag::ByteArray(dyes("colors")?)),
        ("FireworkFade".into(), Tag::ByteArray(dyes("fade")?)),
        ("FireworkFlicker".into(), Tag::Byte((v["flicker"] == true) as i8)),
        ("FireworkTrail".into(), Tag::Byte((v["trail"] == true) as i8)),
    ]))
}

/// The particles of LevelEvent, that take a color or an amount: name and number.
const SIMPLE_PARTICLES: &[(&str, i32)] = &[
    ("bubble", 1), ("critical", 3), ("smoke", 5), ("explode", 6), ("evaporation", 7), ("flame", 8), ("candle_flame", 9),
    ("lava", 10), ("large_smoke", 11), ("redstone", 12), ("snowball", 15), ("huge_explosion", 16), ("huge_explosion_seed", 17),
    ("mob_flame", 19), ("heart", 20), ("portal", 23), ("splash", 25), ("drip_water", 28), ("drip_lava", 29), ("drip_honey", 30),
    ("dust", 33), ("spell", 34), ("ink", 37), ("slime", 38), ("rain_splash", 39), ("villager_angry", 40), ("villager_happy", 41),
    ("enchanting", 42), ("note", 44), ("witch", 45), ("end_rod", 48), ("dragon_breath", 49), ("totem", 51),
    ("firework_spark", 54), ("sparkler", 58), ("blue_flame", 72), ("soul", 73), ("snowflake", 76), ("wax", 81),
    ("electric_spark", 82), ("sculk_soul", 84), ("sonic_explosion", 85), ("cherry_leaves", 87), ("white_smoke", 89), ("green_flame", 98),
];

impl Server {
    /// One particle: from the packs ("minecraft:totem_particle"), a simple one ("dust", with a color)
    /// or the pieces of a block or of an item.
    fn particle_packet(&self, v: &Value, at: [f32; 3]) -> Result<Vec<u8>, String> {
        const PIECES_NO_SOUND: i32 = 2021;
        const ENDERMAN_TELEPORT: i32 = 2013;
        const SIMPLE: i32 = 0x4000;
        const ITEM_PIECE: i32 = 14;
        if !v["block"].is_null() {
            return Ok(protocol::level_event(PIECES_NO_SOUND, at, self.block_from(&v["block"])?));
        }
        if !v["item"].is_null() {
            let item = self.item_or_empty(&v["item"])?;
            return Ok(protocol::level_event(SIMPLE | ITEM_PIECE, at, (item.id as i32) << 16 | item.meta as i32));
        }
        let name = v["name"].as_str().unwrap_or_default();
        if name.contains(':') {
            return Ok(protocol::spawn_particle(name, at, None, None));
        }
        if name == "enderman_teleport" {
            return Ok(protocol::level_event(ENDERMAN_TELEPORT, at, 0));
        }
        let id = SIMPLE_PARTICLES.iter().find(|p| p.0 == name).ok_or_else(|| format!("unknown particle {name:?}"))?.1;
        // opaque ARGB, or how big the smoke is
        let data = v["color"].as_u64().map_or(v["size"].as_u64().unwrap_or(0).min(64) as i32, |c| (0xff00_0000 | c as u32 & 0xff_ffff) as i32);
        Ok(protocol::level_event(SIMPLE | id, at, data))
    }

    /// What `world.sound` and `player.sound` play: a `sound` by its name, with volume and pitch; an
    /// `event` of the game, that chooses the file, volume and pitch by itself (of an `entity`, with
    /// `data` or a `block`); or an `effect`, the sounds the game keeps under a number.
    pub(super) fn sound_packet(&self, a: &Value, at: [f32; 3]) -> Result<Vec<u8>, String> {
        if let Some(name) = a["effect"].as_str() {
            let id = SOUND_EFFECTS.iter().find(|e| e.0 == name).ok_or_else(|| {
                format!("unknown sound effect {name:?} ({})", SOUND_EFFECTS.map(|e| e.0).join(", "))
            })?;
            return Ok(protocol::level_event(id.1, at, 0));
        }
        if let Some(event) = a["event"].as_str() {
            let data = if a["block"].is_null() { a["data"].as_i64().unwrap_or(-1) as i32 } else { self.block_from(&a["block"])? };
            return Ok(match a["entity"].as_str() {
                Some(e) if e.contains(':') => protocol::actor_sound(event, at, e, data),
                Some(e) => protocol::actor_sound(event, at, &format!("minecraft:{e}"), data),
                None => protocol::level_sound_event(event, at, data),
            });
        }
        let f = |k: &str| a[k].as_f64().unwrap_or(1.0) as f32;
        Ok(protocol::play_sound(a["sound"].as_str().unwrap_or_default(), at, f("volume"), f("pitch")))
    }

    fn target_world(&self, a: &Value) -> Result<usize, String> {
        let name = a["world"].as_str().unwrap_or_default();
        self.world_index(name).ok_or_else(|| format!("world {name:?} is not loaded"))
    }

    /// `"stone"`, `"wool[facing_direction=2]"`, or `{"id": "wool", "states": {"facing_direction": 2}}`.
    pub(super) fn block_from(&self, v: &Value) -> Result<i32, String> {
        let name = v.as_str().or_else(|| v["id"].as_str()).unwrap_or_default();
        let (name, inside) = name.strip_suffix(']').and_then(|n| n.split_once('[')).unwrap_or((name, ""));
        let id = self.gd.default_block(name).ok_or_else(|| format!("unknown block {name:?}"))?;
        if !inside.is_empty() {
            return self.gd.with_states(id, &structures::read_states(inside)).ok_or_else(|| format!("{name} has no such states: {inside}"));
        }
        let Some(states) = v["states"].as_object().filter(|s| !s.is_empty()) else { return Ok(id) };
        let tags: Vec<(&str, Tag)> = states
            .iter()
            .filter_map(|(k, v)| {
                let tag = match v {
                    Value::Bool(b) => Tag::Byte(*b as i8),
                    Value::Number(n) => Tag::Int(n.as_i64()? as i32),
                    Value::String(s) => Tag::String(s.clone()),
                    _ => return None,
                };
                Some((k.as_str(), tag))
            })
            .collect();
        self.gd.with_states(id, &tags).ok_or_else(|| format!("{name} has no such states"))
    }

    pub(super) fn block_api(&mut self, plugin: &str, op: &str, a: &Value) -> Result<Value, String> {
        let world = self.target_world(a)?;
        match op {
            "block.frame" => self.frame_api(world, a),
            "block.ray" => self.ray(world, a),
            "block.save_area" => self.save_area(plugin, world, a),
            "block.tiles" => self.read_tiles(world, a),
            "block.grow" => self.grow(world, a),
            "block.put_tiles" => self.write_tiles(world, a),
            "block.place_area" => self.place_area(plugin, world, a),
            "block.get" => {
                let id = self.worlds.worlds[world].get_block(block_pos(a)?, &self.gd);
                Ok(json!({"block": self.gd.block_name(id), "state": structures::block_text(id, &self.gd), "solid": self.gd.is_solid(id), "replaceable": self.gd.is_replaceable(id)}))
            }
            // the highest block of a column that is not air (`solid`: that holds a player); the
            // chunk is loaded or generated when it is not there yet
            "block.top" => {
                let c = |k: &str| a[k].as_i64().map(|v| v as i32).ok_or("bad position");
                let (x, z, solid) = (c("x")?, c("z")?, a["solid"] == true);
                let from = a["below"].as_i64().map_or(ceres_world::MAX_Y, |v| (v as i32 - 1).clamp(ceres_world::MIN_Y, ceres_world::MAX_Y));
                let found = (ceres_world::MIN_Y..=from).rev().find_map(|y| {
                    let id = self.worlds.worlds[world].get_block([x, y, z], &self.gd);
                    (id != self.gd.air_id && (!solid || self.gd.is_solid(id))).then(|| (y, id))
                });
                Ok(found.map_or(json!({"y": null}), |(y, id)| json!({"y": y, "block": self.gd.block_name(id)})))
            }
            "block.set" => {
                let id = self.block_from(&a["block"])?;
                Ok(json!({"ok": self.change_block(world, block_pos(a)?, id)}))
            }
            // how long a player on the ground takes to break it: {"item": {...}} in hand
            "block.break_time" => {
                let id = self.worlds.worlds[world].get_block(block_pos(a)?, &self.gd);
                let held = self.item_or_empty(&a["item"])?;
                let seconds = self.gd.break_time(id, held.id, enchant_level(&held, ENCHANT_EFFICIENCY));
                Ok(json!({"seconds": seconds}))
            }
            // what is seen and heard of a block being worked on
            "block.effect" => {
                let pos = block_pos(a)?;
                let id = self.worlds.worlds[world].get_block(pos, &self.gd);
                let at = pos.map(|c| c as f32);
                let center = at.map(|c| c + 0.5);
                let ticks = a["ticks"].as_u64().unwrap_or(0).min(12_000) as i32;
                match a["effect"].as_str().unwrap_or_default() {
                    "placed" => self.tell_world(world, &protocol::level_sound_event("place", center, id)),
                    "broken" => self.tell_world(world, &protocol::level_event(level_event::PARTICLE_DESTROY, center, id)),
                    "hit" => {
                        self.tell_world(world, &protocol::level_event(level_event::PARTICLE_PUNCH_BLOCK_DOWN + 1, at, id));
                        self.tell_world(world, &protocol::level_sound_event("hit", center, id));
                    }
                    "cracks" if ticks == 0 => self.tell_world(world, &protocol::level_event(level_event::BLOCK_STOP_BREAK, at, 0)),
                    "cracks" => self.tell_world(world, &protocol::level_event(level_event::BLOCK_START_BREAK, at, 65535 / ticks)),
                    e => return Err(format!("bad effect {e:?} (placed, broken, hit, cracks)")),
                }
                Ok(json!({"ok": true}))
            }
            // many blocks at once, with no liquids or redstone set off: {"blocks": [[x, y, z, "stone"], ...]}
            "block.set_many" => {
                let mut list = Vec::new();
                for b in a["blocks"].as_array().into_iter().flatten() {
                    let c = |i: usize| b[i].as_i64().map(|v| v as i32).ok_or("bad position");
                    list.push(([c(0)?, c(1)?, c(2)?], self.block_from(&b[3])?));
                }
                Ok(json!({"changed": self.set_blocks(world, list)}))
            }
            // {"from": {x,y,z}, "to": {x,y,z}}: every block of a box, as a list of kinds and how many of
            // each come one after the other, up each column first, then z, then x
            "block.read" => {
                let (p, q) = (block_pos(&a["from"])?, block_pos(&a["to"])?);
                let lo: [i32; 3] = std::array::from_fn(|i| p[i].min(q[i]));
                let size: [i32; 3] = std::array::from_fn(|i| (p[i].max(q[i]) - lo[i]).saturating_add(1));
                structures::volume(size).ok_or_else(|| format!("more than {} blocks", structures::MAX_BLOCKS))?;
                let (mut kinds, mut runs): (Vec<i32>, Vec<u32>) = (Vec::new(), Vec::new());
                let mut last = None;
                let w = &mut self.worlds.worlds[world];
                for x in 0..size[0] {
                    for z in 0..size[2] {
                        for y in 0..size[1] {
                            let id = w.get_block([lo[0] + x, lo[1] + y, lo[2] + z], &self.gd);
                            if last == Some(id) {
                                *runs.last_mut().unwrap() += 1;
                                continue;
                            }
                            last = Some(id);
                            let kind = kinds.iter().position(|k| *k == id).unwrap_or_else(|| {
                                kinds.push(id);
                                kinds.len() - 1
                            });
                            runs.extend([kind as u32, 1]);
                        }
                    }
                }
                let kinds: Vec<Value> = kinds.iter().map(|id| json!([structures::block_text(*id, &self.gd), self.gd.is_solid(*id)])).collect();
                Ok(json!({"size": size, "kinds": kinds, "runs": runs}))
            }
            // {"from": {x,y,z}, "to": {x,y,z}, "block", "only": "air" (replace just these)}
            // or, instead of "block", "mix": [["stone", 80], ["coal_ore", 20]]: each block drawn by weight
            "block.fill" => {
                let (p, q) = (block_pos(&a["from"])?, block_pos(&a["to"])?);
                let mut mix: Vec<(i32, f64)> = Vec::new();
                for m in a["mix"].as_array().into_iter().flatten() {
                    let weight = m[1].as_f64().filter(|w| w.is_finite() && *w > 0.0).ok_or("bad weight in mix")?;
                    mix.push((self.block_from(&m[0])?, weight));
                }
                if mix.is_empty() {
                    mix.push((self.block_from(&a["block"])?, 1.0));
                }
                let total: f64 = mix.iter().map(|m| m.1).sum();
                let draw = || {
                    let mut at = if mix.len() == 1 { 0.0 } else { rand::random::<f64>() * total };
                    mix.iter().find(|m| { at -= m.1; at < 0.0 }).unwrap_or(&mix[0]).0
                };
                let only = a["only"].as_str().map(|n| if n.contains(':') { n.to_string() } else { format!("minecraft:{n}") });
                let lo: [i32; 3] = std::array::from_fn(|i| p[i].min(q[i]));
                let hi: [i32; 3] = std::array::from_fn(|i| p[i].max(q[i]));
                if (0..3).map(|i| (hi[i] - lo[i]) as i64 + 1).try_fold(1i64, |t, n| t.checked_mul(n)).is_none_or(|n| n > MAX_FILL) {
                    return Err(format!("more than {MAX_FILL} blocks"));
                }
                let mut list = Vec::new();
                for x in lo[0]..=hi[0] {
                    for z in lo[2]..=hi[2] {
                        for y in lo[1]..=hi[1] {
                            if let Some(only) = &only {
                                let old = self.worlds.worlds[world].get_block([x, y, z], &self.gd);
                                if self.gd.block_name(old) != only {
                                    continue;
                                }
                            }
                            list.push(([x, y, z], draw()));
                        }
                    }
                }
                Ok(json!({"changed": self.set_blocks(world, list)}))
            }
            // what a chest, barrel, furnace... holds (one half of a double chest at a time)
            "block.items" => {
                let pos = block_pos(a)?;
                let (_, _, items) = self.stored_items(world, pos).ok_or("that block holds no items")?;
                let list: Vec<Value> = items.iter().map(|i| self.item_view(i)).collect();
                Ok(json!({"items": list}))
            }
            // {"items": [item or null, ...]} from the first slot, or {"slots": {"3": item}} to change some
            "block.set_items" => {
                let pos = block_pos(a)?;
                let (ui, tile, mut items) = self.stored_items(world, pos).ok_or("that block holds no items")?;
                if let Some(list) = a["items"].as_array() {
                    for (i, slot) in items.iter_mut().enumerate() {
                        *slot = self.item_or_empty(list.get(i).unwrap_or(&Value::Null))?;
                    }
                }
                for (k, v) in a["slots"].as_object().into_iter().flatten() {
                    let slot = k.parse::<usize>().ok().and_then(|i| items.get_mut(i)).ok_or_else(|| format!("no slot {k}"))?;
                    *slot = self.item_or_empty(v)?;
                }
                self.store_items(world, pos, ui, tile, items);
                Ok(json!({"ok": true}))
            }
            // on top of what is there; what does not fit in the chest (both halves) is counted
            "block.add_item" => {
                let pos = block_pos(a)?;
                let mut item = self.item_or_empty(&a["item"])?;
                for at in [Some(pos), self.chest_pair(world, pos)].into_iter().flatten() {
                    let (ui, tile, mut items) = self.stored_items(world, at).ok_or("that block holds no items")?;
                    let before = item.count;
                    let slots = 0..items.len();
                    while item.count > 0 && self.insert_one(&mut items, slots.clone(), &item) {
                        item.count -= 1;
                    }
                    if item.count != before {
                        self.store_items(world, at, ui, tile, items);
                    }
                }
                Ok(json!({"left": item.count}))
            }
            // {"text": "a\nb", "back": false}; without text, reads it
            "block.sign" => {
                let pos = block_pos(a)?;
                let id = self.worlds.worlds[world].get_block(pos, &self.gd);
                if !self.gd.is_sign(id) {
                    return Err("that block is not a sign".into());
                }
                let mut sign = self.worlds.worlds[world].get_block_entity(pos, &self.gd).unwrap_or_else(|| blocks::default_sign_nbt(pos));
                let side = if a["back"] == true { "BackText" } else { "FrontText" };
                let Some(text) = a["text"].as_str() else {
                    let text = sign.get(side).and_then(|t| t.get("Text")).and_then(|t| t.as_str()).unwrap_or("");
                    return Ok(json!({"text": text}));
                };
                let mut written = sign.get(side).cloned().unwrap_or_else(Tag::empty_compound);
                written.set("Text", Tag::String(text.chars().take(512).collect()));
                if let Some(b) = a["glow"].as_bool() {
                    written.set("IgnoreLighting", Tag::Byte(b as i8));
                }
                sign.set(side, written);
                if let Some(b) = a["waxed"].as_bool() {
                    sign.set("IsWaxed", Tag::Byte(b as i8));
                }
                self.worlds.worlds[world].set_block_entity(pos, sign.clone(), &self.gd);
                self.tell_world(world, &protocol::block_actor_data(pos, &sign));
                Ok(json!({"ok": true}))
            }
            _ => Err(format!("unknown request {op}")),
        }
    }

    pub(super) fn set_blocks(&mut self, world: usize, list: Vec<([i32; 3], i32)>) -> usize {
        let w = &mut self.worlds.worlds[world];
        let changed: Vec<_> = list.into_iter().filter(|(pos, id)| w.get_block(*pos, &self.gd) != *id && w.set_block(*pos, *id, &self.gd)).collect();
        if changed.len() <= RESEND_ABOVE {
            for (pos, id) in &changed {
                self.tell_world(world, &protocol::update_block(*pos, *id));
            }
        } else {
            let chunks: HashSet<(i32, i32)> = changed.iter().map(|(p, _)| (p[0] >> 4, p[2] >> 4)).collect();
            for p in self.players.values_mut().filter(|p| p.world == world) {
                for c in &chunks {
                    if p.sent.remove(c) {
                        p.queue.push_front(*c);
                    }
                }
            }
        }
        changed.len()
    }

    pub(super) fn world_api(&mut self, op: &str, a: &Value) -> Result<Value, String> {
        let name = a["world"].as_str().unwrap_or_default().to_string();
        match op {
            "world.list" => {
                let l: Vec<&str> = self.worlds.worlds.iter().filter(|w| w.is_open()).map(|w| w.folder.as_str()).collect();
                return Ok(json!({"worlds": l, "default": self.worlds.worlds[self.worlds.default].folder}));
            }
            "world.create" => {
                let generator = match a["generator"].as_str().unwrap_or("void") {
                    "void" => Generator::None,
                    "flat" => Generator::Flat { layers: ceres_world::world::generator::default_flat_layers(), biome: 1, bottom: 0 },
                    "normal" => Generator::Normal { seed: a["seed"].as_i64().unwrap_or_else(rand::random) },
                    g => return Err(format!("unknown generator {g:?} (void, flat, normal)")),
                };
                self.worlds.create_world(&name, &generator, &self.gd)?;
                self.mark_temporary(&name);
                self.world_news(&name, true);
                return Ok(json!({"ok": true}));
            }
            "world.load" => {
                let known = self.world_index(&name).is_some();
                let i = self.worlds.load_world(&name)?;
                if let Some(b) = a["autosave"].as_bool() {
                    self.worlds.worlds[i].autosave = b;
                }
                if !known {
                    self.world_news(&name, true);
                }
                return Ok(json!({"ok": true}));
            }
            // another thread opens it: `world.load` then takes no time, or waits for what is left
            "world.prepare" => return self.worlds.open_aside(&name).map(|()| json!({"ok": true})),
            "world.copy" => {
                let to = a["to"].as_str().unwrap_or_default();
                self.disk.flush();
                self.worlds.copy_world(&name, to)?;
                self.mark_temporary(to);
                return Ok(json!({"ok": true}));
            }
            // the backups that have this world, oldest first
            "world.backups" => {
                let has = |p: &PathBuf| p.join("worlds").join(&name).join("level.dat").is_file();
                ceres_world::valid_folder(&name)?;
                let list: Vec<String> = backup::list().iter().filter(|p| has(p)).filter_map(|p| Some(p.file_name()?.to_string_lossy().into_owned())).collect();
                return Ok(json!({"backups": list}));
            }
            // {"backup", "to"}: a copy of the world as it was then, open under another name, that is never saved
            "world.open_backup" => {
                let to = a["to"].as_str().unwrap_or_default();
                ceres_world::valid_folder(&name)?;
                ceres_world::valid_folder(to)?;
                let when = a["backup"].as_str().unwrap_or_default();
                let from = backup::list().into_iter().find(|p| p.file_name().is_some_and(|n| n.to_string_lossy() == when)).ok_or("no such backup")?;
                let dir = self.worlds.root.join(to);
                if dir.exists() {
                    return Err(format!("there is already a world {to:?}"));
                }
                backup::copy_tree(&from.join("worlds").join(&name), &dir).map_err(|e| e.to_string())?;
                self.mark_temporary(to);
                let i = self.worlds.load_world(to)?;
                self.worlds.worlds[i].autosave = false;
                return Ok(json!({"ok": true}));
            }
            "world.delete" => return self.delete_world(&name).map(|()| json!({"ok": true})),
            _ => {}
        }
        let world = self.target_world(a)?;
        let pos = || combat::json_vec3(&json!([a["x"], a["y"], a["z"]])).ok_or("bad position");
        match op {
            "world.unload" => self.unload_world(world)?,
            // what the generator makes, for `ceres.section`: from another seed, or its own again
            "world.fresh" => self.worlds.worlds[world].set_fresh(a["seed"].as_i64()),
            "world.reset" => self.reset_world(world)?,
            // all of it, or with {"from": {x,y,z}, "to": {x,y,z}} only what is loose in that box
            "world.clear_entities" => match (block_pos(&a["from"]), block_pos(&a["to"])) {
                (Ok(p), Ok(q)) => {
                    let cleared = self.clear_loose(world, std::array::from_fn(|i| p[i].min(q[i])), std::array::from_fn(|i| p[i].max(q[i])), a["only"].as_str());
                    return Ok(json!({"cleared": cleared}));
                }
                _ if a["from"].is_null() && a["to"].is_null() => self.clear_entities(world),
                _ => return Err("bad box".into()),
            },
            "world.get" => {
                let w = &self.worlds.worlds[world];
                let players: Vec<&str> = self
                    .players
                    .values()
                    .filter(|p| p.world == world && p.state == State::Spawned)
                    .map(|p| p.name.as_str())
                    .collect();
                return Ok(json!({
                    "name": w.folder, "time": w.time, "daylight": w.do_daylight_cycle, "autosave": w.autosave,
                    "weather": match w.weather { Weather::Clear => "clear", Weather::Rain => "rain", Weather::Thunder => "thunder" },
                    "view_distance": w.view_distance,
                    "spawn": w.spawn, "origin": w.origin(), "players": players, "rules": self.rules(world).to_json(),
                }));
            }
            // where everyone in it is, in one answer: for who looks at all the players many times a second
            "world.bodies" => {
                let who = self.players.values().filter(|p| p.world == world && p.state == State::Spawned);
                let mut bodies: Vec<(Value, [f32; 3])> = who
                    .map(|p| {
                        let feet = p.feet();
                        let body = json!({
                            "player": p.name, "x": feet[0], "y": feet[1], "z": feet[2], "pitch": p.rot[0], "yaw": p.rot[1],
                            "on_ground": p.ext.on_ground, "landings": p.ext.landings, "health": p.health, "using": p.bow_since.is_some(), "sneaking": p.actor_state.sneaking,
                            "cps": p.cps(self.ticks), "ping": p.ping(),
                        });
                        (body, feet)
                    })
                    .collect();
                for (body, feet) in &mut bodies {
                    for (key, y) in [("in", feet[1] + 0.01), ("under", feet[1] - 0.1)] {
                        let block = self.worlds.worlds[world].get_block([feet[0].floor() as i32, y.floor() as i32, feet[2].floor() as i32], &self.gd);
                        body[key] = json!(self.gd.block_name(block).trim_start_matches("minecraft:"));
                    }
                }
                return Ok(json!({"bodies": bodies.into_iter().map(|b| b.0).collect::<Vec<_>>()}));
            }
            // what is in the world: the entities plugins put there and the animals and monsters
            "world.entities" => {
                let put = self.puppets.iter().filter(|p| p.world == world).map(|p| {
                    json!({"entity": p.eid, "type": p.kind(), "name": p.name, "plugin": p.plugin, "x": p.pos[0], "y": p.pos[1], "z": p.pos[2]})
                });
                let mobs = self.mobs.iter().filter(|m| m.world == world && m.alive()).map(|m| {
                    json!({"entity": m.entity_id, "type": m.def.id, "name": m.name_tag, "health": m.health, "tamed": m.owner.is_some() || m.t.tamed, "baby": m.t.baby, "x": m.pos[0], "y": m.pos[1], "z": m.pos[2]})
                });
                return Ok(json!({"entities": put.chain(mobs).collect::<Vec<_>>()}));
            }
            "world.set" => {
                let f = &a["fields"];
                let w = &mut self.worlds.worlds[world];
                if let Some(b) = f["daylight"].as_bool() {
                    w.do_daylight_cycle = b;
                }
                if let Some(b) = f["autosave"].as_bool() {
                    w.autosave = b;
                }
                if let Some(s) = combat::json_vec3(&f["spawn"]) {
                    w.spawn = s.map(|v| v.floor() as i32);
                }
                if let Some(v) = f.get("view_distance") {
                    w.view_distance = v.as_i64().map(|v| v.clamp(2, 32) as i32);
                    for sid in self.players.iter().filter(|(_, p)| p.world == world).map(|(s, _)| *s).collect::<Vec<_>>() {
                        self.fit_radius(sid, false);
                    }
                }
                let w = &mut self.worlds.worlds[world];
                if let Some(t) = f["time"].as_i64() {
                    w.time = t;
                }
                w.mark_level_dat_dirty();
                let (time, daylight) = (w.time as i32, w.do_daylight_cycle);
                if f["daylight"].is_boolean() {
                    self.tell_world(world, &protocol::daylight_cycle(daylight));
                }
                if f["daylight"].is_boolean() || f["time"].is_i64() {
                    self.tell_world(world, &protocol::set_time(time));
                }
            }
            "world.rules" => {
                let mut rules = *self.rules(world);
                let unknown = rules.apply(&a["rules"]);
                self.world_rules.insert(world, rules);
                let here: Vec<SessionId> = self.players.iter().filter(|(_, p)| p.world == world && p.state == State::Spawned).map(|(s, _)| *s).collect();
                for sid in here {
                    self.sync_recipes(sid);
                }
                return Ok(json!({"ok": true, "unknown": unknown}));
            }
            "world.explode" => {
                let f = |k: &str, d: f64| a[k].as_f64().filter(|v| v.is_finite()).unwrap_or(d).clamp(0.0, 100.0) as f32;
                let blast = mobs::fight::Blast {
                    power: f("power", 4.0).min(16.0),
                    fire: a["fire"].as_bool().unwrap_or(false),
                    breaks: a["breaks"].as_bool().unwrap_or(true),
                    source: None,
                    attacker: a["player"].as_str().and_then(|n| self.player_by_name(n)),
                    damage: f("damage", 1.0),
                    knockback: f("knockback", 1.0),
                    drops: a["drops"].as_f64().map(|d| d.clamp(0.0, 1.0) as f32),
                };
                self.explode_with(world, pos()?, &blast);
            }
            "world.summon" => {
                let kind = a["type"].as_str().ok_or("no type")?;
                let kind = if kind.contains(':') { kind.to_string() } else { format!("minecraft:{kind}") };
                let eid = self.spawn_entity(world, &kind, pos()?, None).ok_or("no such mob, too many of them, or a plugin refused it")?;
                return Ok(json!({"entity": eid}));
            }
            "world.drop_item" => {
                let item = self.item_or_empty(&a["item"])?;
                let motion = combat::json_vec3(&a["motion"]).unwrap_or_default();
                let delay = a["pickup_delay"].as_u64().unwrap_or(10).min(u16::MAX as u64) as u16;
                self.spawn_item(world, pos()?, motion, item, delay);
            }
            "world.sound" => {
                let pk = self.sound_packet(a, pos()?)?;
                self.tell_world(world, &pk);
            }
            "world.particle" => {
                let pk = protocol::spawn_particle(a["particle"].as_str().unwrap_or_default(), pos()?, None, None);
                self.tell_world(world, &pk);
            }
            // many at once: {"particles": [{"name", "x", "y", "z", "color": 0xRRGGBB, "block"}, ...], "range", "players"}
            "world.particles" => {
                let mut list: Vec<([f32; 3], Vec<u8>)> = Vec::new();
                for v in a["particles"].as_array().into_iter().flatten().take(MAX_PARTICLES) {
                    let at = combat::json_vec3(&json!([v["x"], v["y"], v["z"]])).ok_or("bad position")?;
                    list.push((at, self.particle_packet(v, at)?));
                }
                let range = a["range"].as_f64().unwrap_or(48.0).clamp(1.0, 256.0) as f32;
                let only: Option<Vec<&str>> = a["players"].as_array().map(|l| l.iter().filter_map(|n| n.as_str()).collect());
                for p in self.players.values_mut().filter(|p| p.state == State::Spawned && p.world == world) {
                    if only.as_ref().is_some_and(|l| !l.contains(&p.name.as_str())) {
                        continue;
                    }
                    let eye = p.pos;
                    let range = p.ext.sight.particles.map_or(range, |r| r.min(range));
                    let near = |at: &[f32; 3]| (0..3).map(|i| (at[i] - eye[i]).powi(2)).sum::<f32>() <= range * range;
                    p.out.extend(list.iter().filter(|(at, _)| near(at)).map(|(_, pk)| pk.clone()));
                }
            }
            // {"life": ticks, "stars": [{"shape", "colors", "fade", "flicker", "trail"}]}: only to be seen
            "world.firework" => {
                let stars = a["stars"].as_array().into_iter().flatten().take(16).map(star).collect::<Result<_, _>>()?;
                let life = a["life"].as_u64().unwrap_or(30).clamp(1, 200) as u32;
                let eid = self.show_firework(world, pos()?, life, stars);
                return Ok(json!({"entity": eid}));
            }
            "world.lightning" => self.strike_lightning(world, pos()?),
            _ => return Err(format!("unknown request {op}")),
        }
        Ok(json!({"ok": true}))
    }
}
