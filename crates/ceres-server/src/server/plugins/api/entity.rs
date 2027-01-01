//! `entity.*`: entities of the plugin (see puppets.rs), and shooting projectiles.

use super::*;
use crate::server::projectiles::Kind;
use crate::server::puppets::{Look, Pose, Puppet, animation_over, animation_packet};
use crate::server::walkers::{Goal, JUMP, Walk};

fn num(v: &Value) -> Option<f32> {
    v.as_f64().filter(|f| f.is_finite() && f.abs() < 3.0e7).map(|f| f as f32)
}

fn int(v: &Value) -> Option<i32> {
    v.as_i64().and_then(|n| i32::try_from(n).ok())
}

fn names(v: &Value) -> Option<HashSet<String>> {
    v.as_array().map(|a| a.iter().filter_map(|n| n.as_str()).map(|n| n.to_ascii_lowercase()).collect())
}

/// A skin from the plugin's folder: `{"saved": file}` (player.save_skin), `{"png": file, "slim",
/// "geometry": file, "geometry_name"}`, or everything in the request: `{"width", "height", "pixels",
/// "cape", "geometry_json", "geometry_name"}` (pixels and cape: RGBA in base64, the cape 64x32).
pub(super) fn skin_of_files(plugin: &str, a: &Value) -> Result<Vec<u8>, String> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let read = |key: &str| -> Result<Vec<u8>, String> {
        let file = a[key].as_str().unwrap_or_default();
        crate::server::disk::disk().read(&storage::path_of(plugin, file, false)?).ok_or_else(|| format!("{file}: not found"))
    };
    if a["saved"].is_string() {
        return b64.decode(read("saved")?.trim_ascii()).map_err(|e| format!("not a saved skin: {e}"));
    }
    let (w, h, pixels) = match a["pixels"].as_str() {
        Some(p) => {
            let size = |k: &str| a[k].as_u64().unwrap_or(0).min(4096) as u32;
            (size("width"), size("height"), b64.decode(p).map_err(|e| format!("pixels: {e}"))?)
        }
        None => crate::server::png::decode(&read("png")?)?,
    };
    if pixels.len() != w as usize * h as usize * 4 {
        return Err(format!("{w}x{h} needs {} bytes of pixels, not {}", w * h * 4, pixels.len()));
    }
    let geometry = match a["geometry_json"].as_str() {
        Some(g) => g.as_bytes().to_vec(),
        None if a["geometry"].is_string() => read("geometry")?,
        None => Vec::new(),
    };
    let cape = a["cape"].as_str().filter(|c| !c.is_empty()).map(|c| b64.decode(c)).transpose().map_err(|e| format!("cape: {e}"))?.unwrap_or_default();
    if !cape.is_empty() && cape.len() != 64 * 32 * 4 {
        return Err("a cape is 64x32".into());
    }
    let slim = a["slim"] == true;
    let shape = a["geometry_name"].as_str().unwrap_or(if slim { "geometry.humanoid.customSlim" } else { "geometry.humanoid.custom" });
    // with a bigger one the client shows Steve, whatever the geometry says
    if !matches!((w, h), (64, 32) | (64, 64) | (128, 64) | (128, 128)) {
        return Err(format!("a skin is 64x32, 64x64 or 128x128, not {w}x{h} (for a bigger texture, use an entity of a mod)"));
    }
    Ok(crate::server::skin::encode(&json!({
        "SkinId": format!("plugin.{}", rand::random::<u64>()),
        "SkinResourcePatch": b64.encode(json!({"geometry": {"default": shape}}).to_string()),
        "SkinImageWidth": w, "SkinImageHeight": h, "SkinData": b64.encode(pixels),
        "CapeId": if cape.is_empty() { "" } else { "plugin" }, "CapeImageWidth": if cape.is_empty() { 0 } else { 64 },
        "CapeImageHeight": if cape.is_empty() { 0 } else { 32 }, "CapeData": b64.encode(cape),
        "SkinGeometryData": b64.encode(geometry), "SkinGeometryDataEngineVersion": b64.encode("0.0.0"),
        "ArmSize": if slim { "slim" } else { "wide" }, "TrustedSkin": true,
    })))
}

/// The id of an emote, as the game sends it: a UUID.
pub(super) fn emote_name(id: &str) -> Result<String, String> {
    let fine = id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-');
    if fine { Ok(id.to_string()) } else { Err("an emote is a UUID, as on_emote gives".into()) }
}

fn pose_of(v: &Value) -> Pose {
    let on = |k: &str| v[k] == true;
    Pose {
        sneaking: on("sneaking"),
        sprinting: on("sprinting"),
        using: on("using"),
        burning: on("burning"),
        invisible: on("invisible"),
        moving: on("moving"),
        swimming: on("swimming"),
        sitting: on("sitting"),
        sleeping: on("sleeping"),
        eating: on("eating"),
        baby: on("baby"),
        hopping: on("hopping"),
    }
}

/// `{"animation", "loop"}`: once, or over and over; no animation ends the one that repeats.
pub(super) fn animate(eid: i64, a: &Value, looping: &mut Option<String>) -> Option<Vec<u8>> {
    let old = looping.take();
    match a["animation"].as_str().filter(|n| !n.is_empty()) {
        Some(name) => {
            let again = a["loop"] == true;
            *looping = again.then(|| name.to_string());
            Some(animation_packet(eid, name, again))
        }
        None => old.map(|o| animation_over(eid, &o)),
    }
}

/// What everyone sees a body do for a moment.
pub(super) fn gesture(eid: i64, name: &str) -> Result<Vec<u8>, String> {
    Ok(match name {
        "swing" => protocol::animate_swing(eid),
        "hurt" => protocol::actor_event(eid, protocol::actor_event::HURT_ANIMATION, 0),
        "critical" => protocol::animate_hit(eid, false),
        "magic" => protocol::animate_hit(eid, true),
        "totem" => protocol::actor_event(eid, protocol::actor_event::CONSUME_TOTEM, 0),
        g => return Err(format!("unknown gesture {g:?} (swing, hurt, critical, magic, totem)")),
    })
}

impl Server {
    fn armor_of(&self, v: &Value) -> Result<[ItemDesc; 4], String> {
        let mut armor: [ItemDesc; 4] = Default::default();
        for (slot, v) in armor.iter_mut().zip(v.as_array().into_iter().flatten()) {
            *slot = self.item_or_empty(v)?;
        }
        Ok(armor)
    }

    pub(super) fn entity_api(&mut self, plugin: &str, op: &str, a: &Value) -> Result<Value, String> {
        let text = |k: &str| a[k].as_str().unwrap_or_default();
        match op {
            "entity.spawn" => {
                let world = self.world_index(text("world")).ok_or("world not loaded")?;
                let pos = combat::json_vec3(&json!([a["x"], a["y"], a["z"]])).ok_or("bad position")?;
                if self.puppets.len() >= 5000 {
                    return Err("too many entities".into());
                }
                let mut cape = None;
                let look = match text("look") {
                    "text" => Look::Text,
                    "item" => Look::Item(self.item_or_empty(&a["item"])?),
                    "block" => Look::Block(self.block_from(&a["block"])?),
                    "person" if a["skin"].is_object() => Look::Person(Box::new(protocol::PlayerInfo {
                        uuid: crate::server::skin::random_uuid(),
                        entity_id: 0,
                        name: "npc".into(),
                        xuid: String::new(),
                        device_id: String::new(),
                        build_platform: 0,
                        skin: std::rc::Rc::new(skin_of_files(plugin, &a["skin"])?),
                    })),
                    "person" => {
                        let of = self.player_by_name(text("skin_of")).ok_or("skin_of: not online")?;
                        // what the pack draws on them goes too
                        cape = Some(self.players[&of].ext.mark_variant).filter(|m| *m != 0);
                        let mut info = self.players[&of].info.clone().ok_or("skin_of: no skin")?;
                        info.uuid = crate::server::skin::random_uuid();
                        info.name = "npc".into();
                        info.xuid = String::new();
                        Look::Person(Box::new(info))
                    }
                    _ if text("type").contains(':') => Look::Entity(text("type").to_string()),
                    _ => return Err("look must be text, item, block, person or have a type".into()),
                };
                let armor = self.armor_of(&a["armor"])?;
                let own = a["size"].as_array().and_then(|s| Some([num(s.first()?)?.clamp(0.0, 64.0), num(s.get(1)?)?.clamp(0.0, 64.0)]));
                let size = match &look {
                    _ if own.is_some() => own,
                    Look::Entity(kind) => ceres_world::mods::entity(kind).and_then(|m| m.size),
                    // no one should bump into it, nor hit it instead of who stands behind
                    Look::Person(_) if a["lying"] == true => Some([0.1, 0.1]),
                    _ => None,
                };
                let pup = Puppet {
                    eid: 0,
                    plugin: plugin.to_string(),
                    world,
                    pos,
                    yaw: num(&a["yaw"]).unwrap_or(0.0),
                    pitch: num(&a["pitch"]).unwrap_or(0.0),
                    look,
                    name: text("name").to_string(),
                    name_near: a["name_near"] == true,
                    scale: num(&a["scale"]).unwrap_or(1.0).clamp(0.01, 50.0),
                    hand: self.item_or_empty(&a["hand"])?,
                    armor,
                    offhand: self.item_or_empty(&a["offhand"])?,
                    pose: pose_of(&a["pose"]),
                    hittable: a["hittable"] == true,
                    viewers: names(&a["viewers"]),
                    watches: num(&a["watches"]).unwrap_or(0.0).clamp(0.0, 64.0),
                    fuse: a["fuse"].as_i64().map(|f| f.clamp(0, 12_000) as i32),
                    variant: int(&a["variant"]),
                    mark_variant: int(&a["mark_variant"]).or(cape),
                    size,
                    riders: Vec::new(),
                    vehicle: a["vehicle"] == true,
                    lying: a["lying"] == true,
                    lay_again: Default::default(),
                    range: num(&a["range"]).map(|r| r.clamp(8.0, 512.0)),
                    walk: None,
                    gait: (false, false),
                    on_ground: true,
                    looping: None,
                };
                return Ok(json!({"entity": self.add_puppet(pup)}));
            }
            // an entity of the plugin shoots: {"entity", "dir", "projectile", "speed", "gravity", "power", "critical"}
            "entity.shoot" if a["entity"].is_i64() => {
                let i = self.puppet_index(plugin, a["entity"].as_i64().unwrap_or(0)).ok_or("that entity is gone")?;
                let kind = Kind::from_name(text("projectile")).ok_or("unknown projectile")?;
                let dir = combat::json_vec3(&a["dir"]).ok_or("bad direction")?;
                let speed = num(&a["speed"]).unwrap_or(1.5).clamp(0.05, 10.0);
                let shot = self.puppet_shoots(i, kind, dir, speed).ok_or("bad direction")?;
                if let Some(g) = num(&a["gravity"]) {
                    shot.gravity = g.clamp(-1.0, 1.0);
                }
                (shot.power, shot.critical) = (a["power"].as_u64().unwrap_or(0).min(10) as u8, a["critical"] == true);
                return Ok(json!({"entity": shot.eid()}));
            }
            // a projectile of the player, from its eyes or from a place: answers with its entity id
            "entity.shoot" => {
                let sid = self.target_player(a)?;
                let kind = Kind::from_name(text("projectile")).ok_or("unknown projectile")?;
                let speed = num(&a["speed"]).unwrap_or(1.5).clamp(0.05, 10.0);
                self.launch_rot(sid, kind, speed, num(&a["turn"]).unwrap_or(0.0), 0, 0, false, 0, None);
                if let (Some(g), Some(p)) = (num(&a["gravity"]), self.projectiles.last_mut()) {
                    p.gravity = g.clamp(-1.0, 1.0);
                }
                return Ok(json!({"entity": self.projectiles.last().map(|p| p.eid())}));
            }
            _ => {}
        }
        let eid = a["entity"].as_i64().ok_or("no entity")?;
        if op == "entity.get" {
            let puppet = self.puppets.iter().find(|p| p.eid == eid).map(|p| (p.world, p.pos));
            let shot = || self.projectiles.iter().find(|p| p.eid() == eid).map(|p| (p.world, p.at()));
            let mob = || self.mobs.iter().find(|m| m.entity_id == eid && m.alive()).map(|m| (m.world, m.pos));
            let (world, pos) = puppet.or_else(shot).or_else(mob).ok_or("that entity is gone")?;
            return Ok(json!({"world": self.worlds.worlds[world].folder, "x": pos[0], "y": pos[1], "z": pos[2]}));
        }
        if op == "entity.remove" {
            if let Some(i) = self.projectiles.iter().position(|p| p.eid() == eid) {
                self.projectiles.swap_remove(i);
                self.thing_goes(eid);
                return Ok(json!({"ok": true}));
            }
            if self.with_mob(eid, |_, m| m.gone = true).is_some() {
                return Ok(json!({"ok": true}));
            }
        }
        let i = self.puppet_index(plugin, eid).ok_or("that entity is gone")?;
        match op {
            "entity.remove" => self.remove_puppet(i),
            "entity.name" => {
                let name = text("name").to_string();
                if self.puppets[i].name != name {
                    // the client only takes a text that was empty from a fresh entity
                    let rebuild = self.puppets[i].name.is_empty() || name.is_empty();
                    self.change_puppet(i, rebuild, |p| p.name = name);
                }
            }
            "entity.variant" => {
                let p = &self.puppets[i];
                let new = (int(&a["variant"]).or(p.variant), int(&a["mark_variant"]).or(p.mark_variant));
                if new != (p.variant, p.mark_variant) {
                    self.change_puppet(i, false, |p| (p.variant, p.mark_variant) = new);
                }
            }
            "entity.viewers" => {
                let v = names(&a["viewers"]);
                self.change_viewers(i, v);
            }
            "entity.item" => {
                let item = self.item_or_empty(&a["item"])?;
                if let Look::Item(_) = self.puppets[i].look {
                    self.change_puppet(i, true, |p| p.look = Look::Item(item));
                } else if a["offhand"] == true {
                    self.puppets[i].offhand = item;
                    let pk = self.puppets[i].offhand_packet();
                    self.to_viewers(i, vec![pk]);
                } else {
                    self.puppets[i].hand = item;
                    let pk = self.puppets[i].hand_packet();
                    self.to_viewers(i, vec![pk]);
                }
            }
            // [helmet, chestplate, leggings, boots]
            "entity.armor" => {
                self.puppets[i].armor = self.armor_of(&a["armor"])?;
                let pk = self.puppets[i].armor_packet();
                self.to_viewers(i, vec![pk]);
            }
            "entity.pose" => {
                let pose = pose_of(a);
                if self.puppets[i].pose != pose {
                    self.change_puppet(i, false, |p| p.pose = pose);
                }
            }
            "entity.animate" => {
                if let Some(pk) = animate(eid, a, &mut self.puppets[i].looping) {
                    self.to_viewers(i, vec![pk]);
                }
            }
            // off the ground, if it stands on it
            "entity.jump" => {
                let p = &mut self.puppets[i];
                let w = p.walk.get_or_insert_with(|| Walk { on_ground: true, ..Walk::new(Goal::Nothing, 0.0, 0.0) });
                if w.on_ground {
                    (w.fall, w.on_ground, w.leaps) = (JUMP, false, true);
                }
            }
            // "seat": blocks to the left, up and to the front of the entity
            "entity.seat" => {
                let sid = self.target_player(a)?;
                let seat = combat::json_vec3(&a["seat"]).ok_or("bad seat")?;
                self.sit(sid, eid, seat)?;
            }
            "entity.emote" => {
                let pk = protocol::emote(eid, &emote_name(text("emote"))?, 0, "", "", 3);
                self.to_viewers(i, vec![pk]);
            }
            // "swing", "hurt", "critical" (stars), "magic" (sparks of an enchanted weapon) or "totem"
            "entity.gesture" => {
                let pk = gesture(eid, text("gesture"))?;
                self.to_viewers(i, vec![pk]);
            }
            // {"to": [x, y, z]} or {"player": name}, "speed" in blocks a second, "near": close enough; none: stop
            "entity.walk" => {
                let goal = match (combat::json_vec3(&a["to"]), a["player"].as_str()) {
                    (_, Some(name)) => Goal::Player(name.into()),
                    (Some(at), _) => Goal::Place(at),
                    _ => Goal::Nothing,
                };
                let speed = num(&a["speed"]).unwrap_or(4.3).clamp(0.1, 40.0) / 20.0;
                let near = num(&a["near"]).unwrap_or(if matches!(goal, Goal::Player(_)) { 1.5 } else { 0.0 }).clamp(0.0, 64.0);
                let fresh = Walk::new(goal, speed, near);
                let p = &mut self.puppets[i];
                p.walk = Some(match p.walk.take() {
                    // the same goal again: no new path, no stumble
                    Some(old) if old.goal == fresh.goal => Walk { speed, near, ..old },
                    Some(old) => Walk { fall: old.fall, on_ground: old.on_ground, ..fresh },
                    None => fresh,
                });
            }
            "entity.move" => {
                let pos = combat::json_vec3(&json!([a["x"], a["y"], a["z"]])).ok_or("bad position")?;
                let (yaw, pitch) = (num(&a["yaw"]), num(&a["pitch"]));
                let p = &self.puppets[i];
                let (yaw, pitch) = (yaw.unwrap_or(p.yaw), pitch.unwrap_or(p.pitch));
                self.move_puppet(i, pos, yaw, pitch);
            }
            _ => return Err(format!("unknown request {op}")),
        }
        Ok(json!({"ok": true}))
    }
}
