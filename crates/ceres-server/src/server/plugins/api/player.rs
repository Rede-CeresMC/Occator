//! `player.*`: everything about one player that is not the inventory.

use super::*;
use crate::server::effects::{effect_id, effect_name};

/// blocks one `player.show_blocks` may carry
const MAX_SHOWN: usize = 32_768;

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let pairs = text.as_bytes().chunks(2);
    pairs.map(|p| Some(digit(p[0])? << 4 | digit(*p.get(1)?)?)).collect()
}

fn num(v: &Value) -> Option<f32> {
    v.as_f64().filter(|f| f.is_finite() && f.abs() < 3.0e7).map(|f| f as f32)
}

impl Server {
    pub(super) fn target_player(&self, a: &Value) -> Result<SessionId, String> {
        let name = a["player"].as_str().unwrap_or_default();
        self.player_by_name(name).ok_or_else(|| format!("player {name:?} is not online"))
    }

    pub(super) fn player_api(&mut self, plugin: &str, op: &str, a: &Value) -> Result<Value, String> {
        let sid = self.target_player(a)?;
        let text = |k: &str| a[k].as_str().unwrap_or_default();
        let at = |p: &Player| match (num(&a["x"]), num(&a["y"]), num(&a["z"])) {
            (Some(x), Some(y), Some(z)) => [x, y, z],
            _ => p.pos,
        };
        match op {
            "player.get" => return Ok(self.player_json(sid)),
            "player.set" => return self.set_player_fields(sid, &a["fields"]),
            "player.aimed" => {
                let c = |k: &str| a[k].as_f64().map(|v| v.floor() as i32).ok_or("bad position");
                return Ok(json!({"aimed": self.aimed_put(sid, [c("x")?, c("y")?, c("z")?])}));
            }
            "player.teleport" if a["spawn"] == true => {
                if self.players[&sid].dead {
                    return Err("the player is dead".into());
                }
                let home = self.worlds.default;
                let spawn = self.worlds.worlds[home].safe_spawn(&self.gd);
                let feet = [spawn[0] as f32 + 0.5, spawn[1] as f32, spawn[2] as f32 + 0.5];
                if !self.teleport_allowed(sid, home, feet, "plugin") {
                    return Err("another plugin refused".into());
                }
                if self.players[&sid].world == home {
                    self.teleport(sid, feet);
                } else {
                    self.switch_world_at(sid, home, Some(feet));
                }
            }
            "player.teleport" => {
                let (Some(x), Some(y), Some(z)) = (num(&a["x"]), num(&a["y"]), num(&a["z"])) else {
                    return Err("bad position".into());
                };
                let here = self.players[&sid].world;
                let world = match a["world"].as_str() {
                    Some(w) => self.world_index(w).ok_or_else(|| format!("world {w:?} is not loaded"))?,
                    None => here,
                };
                if self.players[&sid].dead {
                    return Err("the player is dead".into());
                }
                if !self.teleport_allowed(sid, world, [x, y, z], "plugin") {
                    return Err("another plugin refused".into());
                }
                if let Some(p) = self.players.get_mut(&sid) {
                    let yaw = num(&a["yaw"]).unwrap_or(p.rot[1]);
                    p.rot = [num(&a["pitch"]).unwrap_or(p.rot[0]), yaw, yaw];
                }
                if world != here {
                    self.switch_world_at(sid, world, Some([x, y, z]));
                } else {
                    self.teleport(sid, [x, y, z]);
                }
            }
            "player.velocity" => {
                let (Some(x), Some(y), Some(z)) = (num(&a["x"]), num(&a["y"]), num(&a["z"])) else {
                    return Err("bad velocity".into());
                };
                let tick = self.ticks;
                let p = self.players.get_mut(&sid).unwrap();
                if let Some(t) = a["no_fall_ticks"].as_u64() {
                    p.ext.no_fall_until = tick + t.min(20 * 60);
                }
                // "add": on top of the movement they already have
                let now = if a["add"] == true { p.ext.velocity } else { [0.0; 3] };
                let y = if p.ext.on_ground { y } else { y + now[1] };
                p.out.push(protocol::set_actor_motion(p.entity_id, [x + now[0], y, z + now[2]]));
            }
            "player.damage" => {
                let by = a["attacker"].as_str().and_then(|n| self.player_by_name(n));
                // an entity of a plugin that hits like a player does
                let src = match a["entity"].as_i64() {
                    Some(eid) => combat::Source::mob("attack", eid),
                    None => combat::Source { attacker: by, ..combat::Source::of("plugin") },
                };
                let src = combat::Source { spare: a["spare"] == true, ..src };
                let msg = a["message"].as_str().map(String::from);
                let msg = msg.unwrap_or_else(|| format!("§c{} morreu", self.players[&sid].name));
                let kb = combat::json_vec3(&a["knockback"]);
                let armor = a["ignore_armor"].as_bool().unwrap_or(false);
                let hurt = self.damage_player(sid, num(&a["amount"]).unwrap_or(0.0).max(0.0), &msg, armor, kb, src);
                if let Some(p) = self.players.get(&sid).filter(|_| hurt && src.entity.is_some()) {
                    let (world, at) = (p.world, p.pos);
                    self.tell_world(world, &protocol::actor_sound("attack.strong", at, "minecraft:player", -1));
                }
                let lethal = self.players.get_mut(&sid).is_some_and(|p| std::mem::take(&mut p.ext.spared));
                return Ok(json!({"hurt": hurt, "lethal": lethal}));
            }
            "player.kill" => {
                let by = a["attacker"].as_str().and_then(|n| self.player_by_name(n));
                let msg = format!("§c{} morreu", self.players[&sid].name);
                self.kill_player(sid, &msg, combat::Source { attacker: by, ..combat::Source::of("plugin") });
            }
            "player.respawn" => {
                if self.players[&sid].dead {
                    self.respawn_player(sid);
                }
            }
            "player.effect" => {
                let id = effect_id(text("effect")).ok_or("unknown effect")?;
                if a["remove"].as_bool() == Some(true) {
                    self.remove_effect(sid, id);
                } else {
                    let level = a["level"].as_u64().unwrap_or(1).clamp(1, 255) as u8; // 1 = I
                    let seconds = a["seconds"].as_u64().map(|s| s.min(1_000_000) as u32);
                    self.add_effect(sid, id, level - 1, seconds, a["particles"].as_bool().unwrap_or(true));
                }
            }
            "player.stand_up" => self.dismount(sid),
            "player.gesture" => {
                let pk = super::entity::gesture(self.players[&sid].entity_id, text("gesture"))?;
                self.tell_both(sid, &pk);
            }
            "player.animate" => {
                let p = self.players.get_mut(&sid).unwrap();
                if let Some(pk) = super::entity::animate(p.entity_id, a, &mut p.ext.looping) {
                    self.tell_both(sid, &pk);
                }
            }
            "player.emote" => {
                let id = super::entity::emote_name(text("emote"))?;
                let p = &self.players[&sid];
                let eid = p.entity_id;
                // no xuid: the player's own game plays it too
                let pk = protocol::emote(eid, &id, 0, "", "", 3);
                self.tell_watchers(sid, &pk);
                self.players.get_mut(&sid).unwrap().out.push(pk);
            }
            "player.camera" => {
                let place = |k: &str| combat::json_vec3(&a[k]);
                let seconds = num(&a["seconds"]).unwrap_or(0.0).clamp(0.0, 600.0);
                let raised = num(&a["raised"]).unwrap_or(0.0).clamp(-16.0, 64.0);
                let camera = match text("camera") {
                    "own" => None,
                    "free" if place("pos").is_some() => Some(protocol::Camera::Free),
                    "third_person" => Some(protocol::Camera::ThirdPerson),
                    "front" => Some(protocol::Camera::ThirdPersonFront),
                    "raised" => Some(protocol::Camera::Raised),
                    c => return Err(format!("bad camera {c:?} (own, free with a pos, third_person, front, raised)")),
                };
                let p = self.players.get_mut(&sid).unwrap();
                let Some(camera) = camera else {
                    p.out.push(protocol::camera_clear());
                    return Ok(json!({"ok": true}));
                };
                // the game only knows the cameras it was told about
                if p.ext.camera_raised.is_none() || (camera == protocol::Camera::Raised && p.ext.camera_raised != Some(raised)) {
                    p.ext.camera_raised = Some(raised);
                    p.out.push(protocol::camera_presets(raised));
                }
                let look = match (place("look_at"), num(&a["pitch"]), num(&a["yaw"])) {
                    (Some(at), ..) => Some(protocol::Look::At(at)),
                    (None, Some(pitch), Some(yaw)) => Some(protocol::Look::Turned([pitch, yaw])),
                    _ => None,
                };
                let free = camera == protocol::Camera::Free;
                p.out.push(protocol::camera_set(camera, place("pos").filter(|_| free), look.filter(|_| free), seconds));
            }
            "player.fade" => {
                let color = a["color"].as_u64().unwrap_or(0);
                let part = |shift: u32| ((color >> shift) & 0xff) as f32 / 255.0;
                let time = |k: &str| num(&a[k]).unwrap_or(0.5).clamp(0.0, 60.0);
                let pk = protocol::camera_fade([part(16), part(8), part(0)], time("fade_in"), time("stay"), time("fade_out"));
                self.players.get_mut(&sid).unwrap().out.push(pk);
            }
            "player.shake" => {
                let pk = protocol::camera_shake(num(&a["intensity"]).unwrap_or(0.0).clamp(0.0, 4.0), num(&a["seconds"]).unwrap_or(1.0).clamp(0.0, 600.0));
                self.players.get_mut(&sid).unwrap().out.push(pk);
            }
            // {"parts": ["hotbar", ...], "visible": bool}
            "player.hud" => {
                let part = |v: &Value| {
                    let name = v.as_str().unwrap_or_default();
                    protocol::HUD.iter().position(|h| *h == name).ok_or_else(|| format!("unknown part {name:?} ({})", protocol::HUD.join(", ")))
                };
                let parts = a["parts"].as_array().into_iter().flatten().map(part).collect::<Result<Vec<_>, _>>()?;
                self.players.get_mut(&sid).unwrap().out.push(protocol::set_hud(&parts, a["visible"] == true));
            }
            "player.clear_effects" => self.clear_effects(sid),
            // whether `player` sees `target`
            "player.visible" => {
                let target = self.player_by_name(text("target")).ok_or("the target is not online")?;
                self.set_visible(sid, target, a["visible"].as_bool().unwrap_or(true));
            }
            // entities of this plugin that not everyone sees
            "player.entities" => {
                let on = a["visible"].as_bool().unwrap_or(true);
                for eid in a["entities"].as_array().into_iter().flatten().filter_map(Value::as_i64) {
                    if let Some(i) = self.puppet_index(plugin, eid) {
                        self.change_viewer(i, sid, on);
                    }
                }
            }
            "player.sound" => {
                let pk = self.sound_packet(a, at(&self.players[&sid]))?;
                self.players.get_mut(&sid).unwrap().out.push(pk);
            }
            "player.stop_sound" => {
                let p = self.players.get_mut(&sid).unwrap();
                p.out.push(protocol::stop_sound(text("sound")));
            }
            "player.shapes" => return self.show_shapes(sid, a),
            // {"x", "y", "z"}: where the pieces that came go, or what is shown moves to; without them, it goes away
            "player.preview" => {
                let at = if a["x"].is_null() { None } else { Some(super::world::block_pos(a)?) };
                self.show_preview(sid, at);
            }
            "player.particle" => {
                let p = self.players.get_mut(&sid).unwrap();
                let pos = at(p);
                p.out.push(protocol::spawn_particle(text("particle"), pos, None, None));
            }
            // {"blocks": [[x, y, z, "stone"], [x, y, z, null (the real one again)], ...]}
            "player.show_blocks" => {
                let world = self.players[&sid].world;
                let mut out = Vec::new();
                for b in a["blocks"].as_array().into_iter().flatten().take(MAX_SHOWN) {
                    let c = |i: usize| b[i].as_i64().map(|v| v as i32).ok_or("bad position");
                    let pos = [c(0)?, c(1)?, c(2)?];
                    let id = if b[3].is_null() { self.worlds.worlds[world].get_block(pos, &self.gd) } else { self.block_from(&b[3])? };
                    out.push(protocol::update_block(pos, id));
                }
                self.players.get_mut(&sid).unwrap().out.extend(out);
            }
            // {"id": 0x09, "data": the body in hexadecimal}
            "player.packet" => {
                let id = a["id"].as_u64().filter(|id| *id < 0x400).ok_or("bad packet id")? as u32;
                let mut w = ceres_codec::binary::W::new();
                w.uvarint(id);
                w.bytes(&unhex(text("data")).ok_or("data is not hexadecimal")?);
                self.players.get_mut(&sid).unwrap().out.push(w.0);
            }
            "player.title" => {
                let t = |k: &str, d: i64| a[k].as_i64().unwrap_or(d).clamp(0, 72_000) as i32;
                let times = [t("fade_in", 10), t("stay", 70), t("fade_out", 20)];
                self.show_title(sid, text("title").to_string(), text("subtitle").to_string(), times);
            }
            "player.tip" => self.show_tip(sid, "tip", text("text")),
            "player.popup" => self.show_tip(sid, "popup", text("text")),
            "player.toast" => self.players.get_mut(&sid).unwrap().out.push(protocol::toast_request(text("title"), text("text"))),
            "player.kick" => self.kick(sid, text("reason")),
            "player.command" => self.run_command(commands::Sender::Player(sid), text("line")),
            // the item cannot be used for a while; the client shows it when the item has a cooldown of its own
            "player.cooldown" => {
                let item = self.item_or_empty(&json!({"id": text("item")}))?;
                let name = self.gd.items_by_id.get(&item.id).map(|i| i.name.clone()).ok_or("unknown item")?;
                let ticks = a["ticks"].as_u64().unwrap_or(0).min(20 * 60 * 60) as u32;
                let category = name.trim_start_matches("minecraft:").to_string();
                self.start_cooldown(sid, &format!("plugin:{name}"), &category, ticks);
            }
            // {"file": "skins/ana.skin"}: kept in the plugin's folder, for entity.spawn
            "player.save_skin" => {
                use base64::Engine;
                let skin = self.players[&sid].info.as_ref().map(|i| i.skin.clone()).ok_or("no skin")?;
                let text = base64::engine::general_purpose::STANDARD.encode(skin.as_slice());
                return storage::file_api(plugin, "file.write", &json!({"file": a["file"], "text": text}));
            }
            // the skin the player came with (`worn`: the one everybody sees now)
            "player.skin" => {
                use base64::Engine;
                let b64 = base64::engine::general_purpose::STANDARD;
                let p = &self.players[&sid];
                let worn = p.info.as_ref().map(|i| i.skin.clone()).ok_or("no skin")?;
                let skin = if a["worn"] == true { worn } else { p.ext.own_skin.clone().unwrap_or(worn) };
                let s = crate::server::skin::parts(&skin).ok_or("the skin cannot be read")?;
                let patch: Value = serde_json::from_slice(s.patch).unwrap_or_default();
                return Ok(json!({
                    "id": String::from_utf8_lossy(s.id), "width": s.image.0, "height": s.image.1, "pixels": b64.encode(s.image.2),
                    "cape": if (s.cape.0, s.cape.1) == (64, 32) { b64.encode(s.cape.2) } else { String::new() },
                    "geometry_name": patch["geometry"]["default"], "geometry_json": String::from_utf8_lossy(s.geometry),
                    "slim": s.slim, "persona": s.persona,
                }));
            }
            // null: back to the player's own
            "player.set_skin" => {
                let new = if a["skin"].is_null() { None } else { Some(std::rc::Rc::new(super::entity::skin_of_files(plugin, &a["skin"])?)) };
                self.wear_skin(sid, new);
            }
            // where their compass points ("x" missing: the world's spawn again)
            "player.compass" => {
                let world = self.players[&sid].world;
                let to = match a["x"].is_null() {
                    true => self.worlds.worlds[world].spawn,
                    false => combat::json_vec3(&json!([a["x"], a["y"], a["z"]])).ok_or("bad position")?.map(|v| v.floor() as i32),
                };
                self.players.get_mut(&sid).unwrap().out.push(protocol::set_world_spawn(to));
            }
            // another name in the player list (null: their own)
            "player.list_name" => {
                let p = self.players.get_mut(&sid).unwrap();
                let name = commands::listed_name(a["name"].as_str().unwrap_or_default(), &p.name);
                if p.info.as_ref().is_some_and(|i| i.name != name) {
                    self.change_info(sid, |info| info.name = name);
                    self.list_again(sid);
                }
            }
            "player.close_window" => {
                self.close_menu(sid, true, true);
                self.close_container(sid, true);
                self.close_forms(sid);
            }
            _ => return Err(format!("unknown request {op}")),
        }
        Ok(json!({"ok": true}))
    }

    fn player_json(&self, sid: SessionId) -> Value {
        let p = &self.players[&sid];
        let feet = p.feet();
        let effects: serde_json::Map<String, Value> = p
            .effects
            .iter()
            .map(|(id, e)| (effect_name(*id).to_string(), json!({"level": e.amplifier as u32 + 1, "ticks": e.ticks})))
            .collect();
        let mut v = json!({
            "name": p.name, "entity": p.entity_id, "xuid": p.info.as_ref().map(|i| i.xuid.as_str()),
            "world": self.worlds.worlds[p.world].folder, "x": feet[0], "y": feet[1], "z": feet[2],
            "pitch": p.rot[0], "yaw": p.rot[1], "velocity": p.ext.velocity, "on_ground": p.ext.on_ground,
            "health": p.health, "max_health": p.ext.max_health, "absorption": p.absorption,
            "hunger": p.hunger, "saturation": p.saturation, "dead": p.dead, "gamemode": p.gamemode, "op": p.op,
            "sneaking": p.actor_state.sneaking, "sprinting": p.actor_state.sprinting, "swimming": p.actor_state.swimming,
            "gliding": p.actor_state.gliding, "flying": p.flying, "may_fly": p.can_fly(), "blocking": p.actor_state.blocking,
            "walk_speed": p.ext.walk_speed, "fly_speed": p.ext.fly_speed, "xp_level": p.xp_level, "xp_points": p.xp_points,
            "fire_ticks": p.fire_ticks, "invisible": p.actor_state.invisible, "immobile": p.actor_state.immobile,
            "scale": p.actor_state.scale_factor(), "nametag": self.nametag_of(p), "score_tag": p.ext.score_tag,
            "cps": p.cps(self.ticks), "ping": p.ping(), "protocol": p.protocol, "effects": effects,
            "attacker": p.ext.last_attacker.and_then(|(a, _)| self.players.get(&a)).map(|a| a.name.as_str()),
        });
        v["held_slot"] = json!(p.inventory.held_slot);
        v["mark_variant"] = json!(p.ext.mark_variant);
        v["ghost"] = json!(p.ext.ghost);
        v["vanished"] = json!(p.ext.vanished);
        v["landings"] = json!(p.ext.landings);
        v["idle"] = json!(if p.ext.active_at == 0 { 0.0 } else { self.ticks.saturating_sub(p.ext.active_at) as f64 / 20.0 });
        v["riding"] = json!(p.riding);
        v["device"] = p.ext.device.to_json();
        v["view_distance"] = json!(p.radius);
        v
    }

    fn set_player_fields(&mut self, sid: SessionId, fields: &Value) -> Result<Value, String> {
        let mut unknown = Vec::new();
        let (mut vitals, mut state, mut abilities, mut tag) = (false, false, false, false);
        let mut gamemode = None;
        let (mut hands, mut mark) = (false, false);
        let (before, mut sight) = (self.players[&sid].ext.sight.clone(), false);
        // the limits first: health is held to the new max_health, flying to the new may_fly
        let mut list: Vec<(&String, &Value)> = fields.as_object().into_iter().flatten().collect();
        list.sort_by_key(|(k, _)| !matches!(k.as_str(), "max_health" | "may_fly" | "xp_level"));
        for (k, v) in list {
            let (f, b) = (num(v), v.as_bool());
            // the spawn needs the world list
            if k == "spawn" {
                let spawn = match v {
                    Value::Null => None,
                    v => {
                        let w = v["world"].as_str().and_then(|w| self.world_index(w)).ok_or("spawn: world not loaded")?;
                        let c = |k: &str| num(&v[k]).map(|n| n.floor() as i32).ok_or("spawn: bad position");
                        Some((w, [c("x")?, c("y")?, c("z")?]))
                    }
                };
                self.players.get_mut(&sid).unwrap().spawn_point = spawn;
                continue;
            }
            let p = self.players.get_mut(&sid).unwrap();
            macro_rules! put {
                ($place:expr, $value:expr, $flag:ident) => {
                    match $value {
                        Some(x) => {
                            $place = x;
                            $flag = true;
                        }
                        None => return Err(format!("bad value for {k}")),
                    }
                };
            }
            match k.as_str() {
                // 0 would be death without a death: use player.kill
                "health" if !p.dead => put!(p.health, f.map(|f| f.clamp(0.5, p.ext.max_health)), vitals),
                "health" => {}
                "max_health" => {
                    put!(p.ext.max_health, f.map(|f| f.clamp(1.0, 2048.0)), vitals);
                    p.health = p.health.min(p.ext.max_health);
                }
                "absorption" => put!(p.absorption, f.map(|f| f.max(0.0)), vitals),
                "hunger" => put!(p.hunger, f.map(|f| f.clamp(0.0, 20.0)), vitals),
                "saturation" => put!(p.saturation, f.map(|f| f.clamp(0.0, 20.0)), vitals),
                "xp_level" => put!(p.xp_level, v.as_u64().map(|n| n.min(24_791) as u32), vitals),
                "xp_points" => {
                    let max = xp::points_for_level(p.xp_level).saturating_sub(1);
                    put!(p.xp_points, v.as_u64().map(|n| (n as u32).min(max)), vitals)
                }
                "walk_speed" => put!(p.ext.walk_speed, f.map(|f| f.clamp(0.0, 10.0)), abilities),
                "fly_speed" => put!(p.ext.fly_speed, f.map(|f| f.clamp(0.0, 10.0)), abilities),
                "may_fly" => {
                    put!(p.ext.may_fly, b, abilities);
                    p.flying &= p.can_fly();
                }
                "flying" => put!(p.flying, b.map(|b| b && p.can_fly()), abilities),
                "noclip" => put!(p.noclip, b, abilities),
                "gamemode" => gamemode = v.as_i64().filter(|m| matches!(m, 0 | 1 | 2 | 6)).map(|m| m as i32),
                "fire_ticks" => {
                    put!(p.fire_ticks, v.as_u64().map(|n| n.min(72_000) as u32), state);
                    p.actor_state.on_fire = p.fire_ticks > 0;
                }
                "invisible" => {
                    put!(p.actor_state.invisible, b, state);
                    hands = true;
                }
                "immobile" => put!(p.actor_state.immobile, b, state),
                "hide_nametag" => put!(p.actor_state.hide_nametag, b, state),
                "scale" => put!(p.actor_state.scale, f.map(|f| (f.clamp(0.05, 20.0) * 100.0) as u16), state),
                "nametag" => {
                    p.ext.nametag = v.as_str().map(String::from);
                    state = true;
                }
                "score_tag" => put!(p.ext.score_tag, Some(v.as_str().unwrap_or_default().to_string()), tag),
                "mark_variant" => put!(p.ext.mark_variant, v.as_i64().and_then(|n| i32::try_from(n).ok()), mark),
                "ghost" => put!(p.ext.ghost, b, state),
                "vanished" => p.ext.vanished = b.unwrap_or(false),
                "hide_items" => put!(p.ext.hide_items, b, hands),
                // ["move", "jump", ...]: null or [] gives them back
                "locks" => {
                    let bit = |v: &Value| protocol::INPUT_LOCKS.iter().find(|l| v == l.0).map(|l| l.1).ok_or_else(|| format!("locks: {v} is not camera, move, sneak, jump or dismount"));
                    let locks = v.as_array().into_iter().flatten().map(bit).try_fold(0, |all, b| b.map(|b| all | b))?;
                    if p.ext.locks != locks {
                        p.ext.locks = locks;
                        p.out.push(protocol::input_locks(locks));
                    }
                }
                k if p.ext.sight.set(k, v) => sight = true,
                "lock_inventory" => p.ext.lock_inventory = b.unwrap_or(false),
                "held_slot" => {
                    let slot = v.as_u64().filter(|s| *s < 9).ok_or("bad held_slot")? as u8;
                    p.inventory.held_slot = slot;
                    p.out.push(protocol::player_hotbar(slot as u32, protocol::window::INVENTORY, true));
                }
                _ => unknown.push(k.clone()),
            }
        }
        if sight {
            self.sight_changed(sid, &before);
        }
        if let Some(m) = gamemode {
            self.set_gamemode(sid, m);
        }
        let ab = protocol::update_abilities(&self.abilities_of(&self.players[&sid]));
        let p = self.players.get_mut(&sid).unwrap();
        if abilities {
            p.out.push(ab);
        }
        if vitals || abilities {
            let pk = p.vitals_with_movement();
            p.out.push(pk);
        }
        if hands {
            self.broadcast_equipment(sid);
        }
        if state {
            self.sync_actor_state(sid);
        }
        if tag {
            let p = &self.players[&sid];
            let pk = protocol::set_actor_metadata(p.entity_id, &[protocol::Meta::Str(84, p.ext.score_tag.clone())]);
            self.tell_watchers(sid, &pk);
        }
        if mark {
            // the player's own game draws them with it too
            let p = self.players.get_mut(&sid).unwrap();
            let pk = protocol::set_actor_metadata(p.entity_id, &[protocol::Meta::Int(protocol::meta_key::MARK_VARIANT, p.ext.mark_variant)]);
            p.out.push(pk.clone());
            self.tell_watchers(sid, &pk);
        }
        Ok(json!({"ok": true, "unknown": unknown}))
    }
}
