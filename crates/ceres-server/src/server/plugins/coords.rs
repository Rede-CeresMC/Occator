//! Plugins speak of a world in the coordinates saved on disk; the server puts each open world
//! somewhere else (ceres_world, place.rs). Every position a plugin sends or gets is moved here, so
//! neither plugins nor their configuration know about it. Only raw packets go through untouched:
//! `world.get` tells the difference in "origin".

use super::*;

type Origin = [i32; 2];

fn add(v: Option<&mut Value>, d: i32) {
    let Some(v) = v else { return };
    if let Some(n) = v.as_i64() {
        *v = json!(n + d as i64);
    } else if let Some(n) = v.as_f64() {
        *v = json!(n + d as f64);
    }
}

/// {"x", "z"}
fn fields(v: &mut Value, o: Origin) {
    add(v.get_mut("x"), o[0]);
    add(v.get_mut("z"), o[1]);
}

/// [x, y, z, ...]
fn list(v: Option<&mut Value>, o: Origin) {
    if let Some(l) = v.and_then(|v| v.as_array_mut()).filter(|l| l.len() >= 3) {
        add(l.get_mut(0), o[0]);
        add(l.get_mut(2), o[1]);
    }
}

fn each<'a>(v: Option<&'a mut Value>) -> impl Iterator<Item = &'a mut Value> {
    v.and_then(|v| v.as_array_mut()).into_iter().flatten()
}

fn back(o: Origin) -> Origin {
    [-o[0], -o[1]]
}

impl Server {
    fn origin_of(&self, world: &Value) -> Origin {
        world.as_str().and_then(|w| self.world_index(w)).map_or([0, 0], |i| self.worlds.worlds[i].origin())
    }

    fn origin_at_player(&self, name: &Value) -> Origin {
        let p = name.as_str().and_then(|n| self.player_by_name(n)).and_then(|s| self.players.get(&s));
        p.map_or([0, 0], |p| self.worlds.worlds[p.world].origin())
    }

    /// The same request with its positions where the world really is. None: nothing to move.
    pub(super) fn request_to_real(&self, op: &str, a: &Value) -> Option<Value> {
        let (subject, _) = op.split_once('.').unwrap_or((op, ""));
        let o = match (subject, op) {
            (_, "player.teleport") if a["world"].is_string() => self.origin_of(&a["world"]),
            (_, "player.set") => self.origin_of(&a["fields"]["spawn"]["world"]),
            ("player" | "teleport", _) => self.origin_at_player(&a["player"]),
            (_, "entity.move" | "entity.walk") => {
                let eid = a["entity"].as_i64()?;
                self.puppets.iter().find(|p| p.eid == eid).map(|p| self.worlds.worlds[p.world].origin())?
            }
            ("world" | "block", _) | (_, "entity.spawn") => self.origin_of(&a["world"]),
            _ => return None,
        };
        if o == [0, 0] {
            return None;
        }
        let mut a = a.clone();
        match op {
            "teleport" if a["relative"] == true => return None,
            "teleport" | "player.teleport" | "player.compass" | "player.aimed" | "player.preview" | "player.sound" | "player.particle" | "entity.spawn" | "entity.move" => fields(&mut a, o),
            "world.explode" | "world.summon" | "world.drop_item" | "world.sound" | "world.particle" | "world.lightning" | "world.firework" => fields(&mut a, o),
            "player.camera" => {
                list(a.get_mut("pos"), o);
                list(a.get_mut("look_at"), o);
            }
            "player.set" => fields(a.get_mut("fields")?.get_mut("spawn")?, o),
            "entity.walk" => list(a.get_mut("to"), o),
            "world.set" => list(a.get_mut("fields").and_then(|f| f.get_mut("spawn")), o),
            "world.particles" => each(a.get_mut("particles")).for_each(|p| fields(p, o)),
            "player.shapes" => each(a.get_mut("shapes")).for_each(|s| {
                for k in ["line", "to", "box"] {
                    list(s.get_mut(k), o);
                }
            }),
            "block.put_tiles" => each(a.get_mut("tiles")).for_each(|t| list(Some(t), o)),
            "block.grow" => each(a.get_mut("at")).for_each(|p| list(Some(p), o)),
            "player.show_blocks" | "block.set_many" => each(a.get_mut("blocks")).for_each(|b| list(Some(b), o)),
            "block.fill" | "block.save_area" | "block.read" | "block.tiles" | "world.clear_entities" => {
                for k in ["from", "to"] {
                    a.get_mut(k).into_iter().for_each(|c| fields(c, o));
                }
            }
            _ if subject == "block" => fields(&mut a, o),
            _ => return None,
        }
        Some(a)
    }

    /// Puts the positions of an answer back where the plugin knows them.
    pub(super) fn answer_to_plugin(&self, op: &str, a: &Value, answer: &mut Value) {
        let o = match op {
            "player.get" | "entity.get" => self.origin_of(&answer["world"]),
            "world.get" | "world.entities" | "world.bodies" | "block.ray" | "block.tiles" | "block.grow" => self.origin_of(&a["world"]),
            _ => return,
        };
        if o == [0, 0] {
            return;
        }
        let o = back(o);
        match op {
            "world.get" => list(answer.get_mut("spawn"), o),
            "world.entities" => each(answer.get_mut("entities")).for_each(|e| fields(e, o)),
            "world.bodies" => each(answer.get_mut("bodies")).for_each(|b| fields(b, o)),
            "block.tiles" => each(answer.get_mut("tiles")).for_each(|t| list(Some(t), o)),
            "block.grow" => each(answer.get_mut("blocks")).for_each(|b| list(Some(b), o)),
            "block.ray" => {
                list(answer.get_mut("pos"), o);
                list(answer.get_mut("at"), o);
            }
            _ => fields(answer, o),
        }
    }

    /// Puts the positions of an event where the plugins know them.
    pub(super) fn event_to_plugins(&self, ev: &mut Value) {
        // most servers have a single world, at its own place
        if self.worlds.worlds.iter().all(|w| w.origin() == [0, 0]) {
            return;
        }
        let kind = ev["event"].as_str().unwrap_or_default().to_string();
        match kind.as_str() {
            // what other plugins say is already in their coordinates
            "request" | "plugin_event" => {}
            "teleport" => {
                let (from, to) = (self.origin_of(&ev["from_world"]), self.origin_of(&ev["to_world"]));
                list(ev.get_mut("from"), back(from));
                list(ev.get_mut("to"), back(to));
            }
            "move" => {
                let o = back(self.origin_of(&ev["world"]));
                list(ev.get_mut("from"), o);
                list(ev.get_mut("to"), o);
            }
            "inventory" => {
                let o = back(self.origin_at_player(&ev["player"]));
                list(ev.get_mut("container_pos"), o);
            }
            "reel" => {
                let o = back(self.origin_at_player(&ev["player"]));
                fields(ev, o);
            }
            _ => {
                let o = back(self.origin_of(&ev["world"]));
                if kind == "explode" {
                    each(ev.get_mut("blocks")).for_each(|b| list(Some(b), o));
                }
                fields(ev, o);
            }
        }
    }

    /// Moves what the plugins answered to an event. `ev`: the event with their changes in it.
    pub(super) fn event_answer_to_real(&self, ev: &Value, set: &mut serde_json::Map<String, Value>) {
        match ev["event"].as_str() {
            Some("explode") => {
                let o = self.origin_of(&ev["world"]);
                each(set.get_mut("blocks")).for_each(|b| list(Some(b), o));
            }
            // the place may be in another world than the one they would come back to
            Some("respawn") if ["world", "x", "y", "z"].iter().any(|k| set.contains_key(*k)) => {
                let mut at = json!({"x": ev["x"], "z": ev["z"]});
                fields(&mut at, self.origin_of(&ev["world"]));
                for k in ["x", "z"] {
                    set.insert(k.into(), at[k].take());
                }
            }
            _ => {}
        }
    }
}
