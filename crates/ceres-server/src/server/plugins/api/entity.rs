//! `entity.*`: entities of the plugin (see puppets.rs), and shooting projectiles.

use super::*;
use crate::server::projectiles::Kind;
use crate::server::puppets::{Look, Puppet};

fn num(v: &Value) -> Option<f32> {
    v.as_f64().filter(|f| f.is_finite() && f.abs() < 3.0e7).map(|f| f as f32)
}

fn names(v: &Value) -> Option<HashSet<String>> {
    v.as_array().map(|a| a.iter().filter_map(|n| n.as_str()).map(|n| n.to_ascii_lowercase()).collect())
}

impl Server {
    pub(super) fn entity_api(&mut self, plugin: &str, op: &str, a: &Value) -> Result<Value, String> {
        let text = |k: &str| a[k].as_str().unwrap_or_default();
        match op {
            "entity.spawn" => {
                let world = self.world_index(text("world")).ok_or("world not loaded")?;
                let pos = combat::json_vec3(&json!([a["x"], a["y"], a["z"]])).ok_or("bad position")?;
                if self.puppets.len() >= 5000 {
                    return Err("too many entities".into());
                }
                let look = match text("look") {
                    "text" => Look::Text,
                    "item" => Look::Item(self.item_or_empty(&a["item"])?),
                    "block" => Look::Block(self.gd.default_block(text("block")).ok_or("unknown block")?),
                    "person" => {
                        let of = self.player_by_name(text("skin_of")).ok_or("skin_of: not online")?;
                        let mut info = self.players[&of].info.clone().ok_or("skin_of: no skin")?;
                        info.uuid = crate::server::skin::random_uuid();
                        info.name = "npc".into();
                        info.xuid = String::new();
                        Look::Person(Box::new(info))
                    }
                    _ if text("type").contains(':') => Look::Entity(text("type").to_string()),
                    _ => return Err("look must be text, item, block, person or have a type".into()),
                };
                let mut armor: [ItemDesc; 4] = Default::default();
                for (slot, v) in armor.iter_mut().zip(a["armor"].as_array().into_iter().flatten()) {
                    *slot = self.item_or_empty(v)?;
                }
                let pup = Puppet {
                    eid: 0,
                    plugin: plugin.to_string(),
                    world,
                    pos,
                    yaw: num(&a["yaw"]).unwrap_or(0.0),
                    pitch: num(&a["pitch"]).unwrap_or(0.0),
                    look,
                    name: text("name").to_string(),
                    scale: num(&a["scale"]).unwrap_or(1.0).clamp(0.01, 50.0),
                    hand: self.item_or_empty(&a["hand"])?,
                    armor,
                    viewers: names(&a["viewers"]),
                    watches: num(&a["watches"]).unwrap_or(0.0).clamp(0.0, 64.0),
                    fuse: a["fuse"].as_i64().map(|f| f.clamp(0, 12_000) as i32),
                };
                return Ok(json!({"entity": self.add_puppet(pup)}));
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
                let pr = self.projectiles.swap_remove(i);
                self.broadcast(&protocol::remove_actor(eid), |_, q| q.world == pr.world);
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
            "entity.viewers" => {
                let v = names(&a["viewers"]);
                self.change_puppet(i, true, |p| p.viewers = v);
            }
            "entity.item" => {
                let item = self.item_or_empty(&a["item"])?;
                self.change_puppet(i, true, |p| match &mut p.look {
                    Look::Item(it) => *it = item,
                    _ => p.hand = item,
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
