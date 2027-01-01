//! Events about what a player does with their body and inventory: moving, sneaking, choosing a slot,
//! clicking items around, crafting, writing a sign, logging in.

use super::*;
use super::api::lock_of;
use crate::server::inventory::Place;
use crate::server::mobs::{Ent, Mob};
use ceres_protocol::{StackAction, StackRequest};

/// The steps a plugin asked for (`MoveWatch` of its library).
#[derive(Default)]
pub(crate) struct MoveWatch {
    pub players: HashSet<String>,
    /// world, and the corners of a box of blocks
    areas: Vec<(String, [i32; 3], [i32; 3])>,
    blocks: Vec<(String, std::sync::Arc<Vec<String>>)>,
}

impl MoveWatch {
    pub fn read(a: &Value) -> MoveWatch {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
        let texts = |v: &Value| v.as_array().into_iter().flatten().filter_map(|n| n.as_str().map(String::from)).collect::<Vec<_>>();
        let corner = |v: &Value| std::array::from_fn(|i| v[i].as_i64().unwrap_or(0).clamp(i32::MIN as i64, i32::MAX as i64) as i32);
        MoveWatch {
            players: texts(&a["players"]).into_iter().collect(),
            areas: a["areas"].as_array().into_iter().flatten().take(4096).map(|v| (text(&v[0]), corner(&v[1]), corner(&v[2]))).collect(),
            blocks: a["blocks"].as_array().into_iter().flatten().take(256).map(|v| (text(&v[0]), std::sync::Arc::new(texts(&v[1])))).collect(),
        }
    }

    pub fn in_area(&self, world: &str, c: [i32; 3]) -> bool {
        self.areas.iter().any(|(w, a, b)| w == world && (0..3).all(|i| c[i] >= a[i] && c[i] <= b[i]))
    }
}

impl Server {
    /// Whether everything in this request may happen: items a plugin locked stay, a locked
    /// inventory is not touched, and plugins may refuse a move or a recipe.
    pub(crate) fn inventory_allowed(&mut self, sid: SessionId, req: &StackRequest) -> bool {
        let Some(p) = self.players.get(&sid) else { return true };
        let moves = |a: &StackAction| matches!(a, StackAction::Move { .. } | StackAction::Swap { .. } | StackAction::Drop { .. });
        if p.ext.lock_inventory && req.actions.iter().any(moves) {
            return false;
        }
        let crafts = |a: &StackAction| {
            matches!(a, StackAction::CraftRecipe { .. } | StackAction::Grindstone | StackAction::Anvil { .. } | StackAction::Loom { .. })
        };
        if !self.rules(p.world).crafting && req.actions.iter().any(crafts) {
            return false;
        }
        if p.gamemode != 1 {
            for a in &req.actions {
                let (from, to, both) = match a {
                    StackAction::Move { src, dst, .. } => (src, Some(dst), false),
                    StackAction::Swap { a, b } => (a, Some(b), true),
                    StackAction::Drop { src, .. } => (src, None, false),
                    _ => continue,
                };
                let there = to.and_then(|t| p.inventory.look(t));
                if let Some((_, _, it)) = p.inventory.look(from) {
                    // 1: does not leave its slot; 2: does not leave the inventory
                    match lock_of(it) {
                        1 => return false,
                        2 if there.as_ref().is_none_or(|(place, _, _)| !place.own()) => return false,
                        _ => {}
                    }
                }
                if both && there.is_some_and(|(_, _, it)| lock_of(it) == 1) {
                    return false;
                }
            }
        }
        let name = p.name.clone();
        if self.any_listener("inventory") {
            for a in &req.actions {
                let Some(p) = self.players.get(&sid) else { return false };
                let end = |s| match p.inventory.look(s) {
                    Some((place, slot, it)) => (place, slot, self.item_view(it)),
                    // what a recipe or the creative menu just made
                    None => (Place::Created, 0, Value::Null),
                };
                let (from, to, count, drop) = match a {
                    StackAction::Move { count, src, dst } => (end(src), Some(end(dst)), *count, false),
                    StackAction::Swap { a, b } => (end(a), Some(end(b)), 0, false),
                    StackAction::Drop { count, src } => (end(src), None, *count, true),
                    _ => continue,
                };
                let window = p.inventory.container.as_ref().filter(|c| !c.menu).map(|c| (c.world, c.pos));
                let menu = p.inventory.container.as_ref().filter(|c| c.menu).and(p.menu.as_ref()).map(|m| m.id.clone());
                let block = window.map(|(w, pos)| {
                    let id = self.worlds.worlds[w].get_block(pos, &self.gd);
                    self.gd.block_name(id).to_string()
                });
                let (tp, ts, ti) = to.unwrap_or((Place::Ground, 0, Value::Null));
                let count = if count == 0 { from.2["count"].as_u64().unwrap_or(0) } else { count as u64 };
                let ev = json!({
                    "event": "inventory", "player": name, "count": count, "drop": drop,
                    "from": from.0.name(), "from_slot": from.1, "item": from.2,
                    "to": tp.name(), "to_slot": ts, "to_item": ti, "container": block, "container_pos": window.map(|w| w.1), "menu": menu,
                });
                if !self.plugins_allow(ev) {
                    return false;
                }
            }
        }
        if self.any_listener("craft") || self.any_listener("enchant") {
            for a in &req.actions {
                let StackAction::CraftRecipe { net_id, reps, .. } = a else { continue };
                let Some(p) = self.players.get(&sid) else { return false };
                if let Some(offer) = p.inventory.enchant_offers.iter().find(|o| o.net_id == *net_id) {
                    let item = super::super::enchanting::enchanted(&offer.input, offer, &self.gd);
                    let ev = json!({"event": "enchant", "player": name, "item": self.item_view(&item), "level": offer.cost});
                    if !self.plugins_allow(ev) {
                        return false;
                    }
                    continue;
                }
                let Some(mut item) = p.inventory.recipe_result(*net_id, &self.gd) else { continue };
                item.count = item.count.saturating_mul((*reps).max(1) as u16);
                let grid: Vec<Value> = p.inventory.craft_grid.iter().filter(|i| i.count > 0).map(|i| self.item_view(i)).collect();
                let ev = json!({"event": "craft", "player": name, "item": self.item_view(&item), "grid": grid});
                if !self.plugins_allow(ev) {
                    return false;
                }
            }
        }
        true
    }

    /// Whether plugin `i` wants to know of a step between these two cells.
    fn watches(&mut self, i: usize, player: &str, world: usize, steps: [[i32; 3]; 2]) -> bool {
        let Some(m) = &self.plugins.list[i].moves else { return true };
        let w = &self.worlds.worlds[world];
        let origin = w.origin();
        if m.players.contains(player) || steps.iter().any(|c| m.in_area(&w.folder, [c[0] - origin[0], c[1], c[2] - origin[1]])) {
            return true;
        }
        let Some(names) = m.blocks.iter().find(|(f, _)| *f == w.folder).map(|(_, n)| n.clone()) else { return false };
        steps.iter().any(|c| {
            let id = self.worlds.worlds[world].get_block(*c, &self.gd);
            id != self.gd.air_id && names.iter().any(|n| n == self.gd.block_name(id))
        })
    }

    /// The player walked into another block. False: a plugin keeps them where they were.
    pub(crate) fn move_allowed(&mut self, sid: SessionId, to_eyes: [f32; 3]) -> bool {
        if !self.any_listener("move") {
            return true;
        }
        let Some(p) = self.players.get(&sid) else { return true };
        let cell = |v: [f32; 3]| v.map(|c| c.floor() as i32);
        let from = p.feet();
        let to = [to_eyes[0], to_eyes[1] - 1.62, to_eyes[2]];
        if cell(from) == cell(to) || p.state != State::Spawned {
            return true;
        }
        let (w, name, before) = (p.world, p.name.clone(), (p.world, p.pos));
        // only for who asked about this player, this place or these blocks
        let wants: Vec<bool> = (0..self.plugins.list.len()).map(|i| self.wants(i, "move") && self.watches(i, &name, w, [cell(from), cell(to)])).collect();
        if !wants.contains(&true) {
            return true;
        }
        let names: Vec<String> = self.plugins.list.iter().zip(&wants).filter(|(_, w)| **w).map(|(p, _)| p.name.clone()).collect();
        let ev = json!({"event": "move", "player": name, "world": self.worlds.worlds[w].folder, "from": from, "to": to});
        let allowed = self.plugins_ask_only(ev, |p| names.contains(&p.name)).is_some();
        // the plugin may have sent the player elsewhere instead
        let still = self.players.get(&sid).is_some_and(|p| (p.world, p.pos) == before && p.teleport_to.is_none());
        if !allowed && still {
            self.teleport(sid, from);
        }
        allowed && still
    }

    /// A packet some plugin asked to see. False: the server ignores it.
    pub(crate) fn packet_allowed(&mut self, sid: SessionId, id: u32, body: &[u8]) -> bool {
        let wanted = |p: &LoadedPlugin| p.enabled && p.packets.contains(&id);
        if !self.plugins.list.iter().any(wanted) {
            return true;
        }
        let Some(name) = self.players.get(&sid).map(|p| p.name.clone()) else { return true };
        let hex: String = body.iter().map(|b| format!("{b:02x}")).collect();
        self.plugins_ask_only(json!({"event": "packet", "player": name, "id": id, "data": hex}), |p| p.packets.contains(&id)).is_some()
    }

    /// A bucket is about to take (`fill`) or pour water, lava or powder snow. When refused, the
    /// client gets the block and the bucket back.
    pub(crate) fn bucket_allowed(&mut self, sid: SessionId, pos: [i32; 3], what: &str, fill: bool) -> bool {
        if !self.any_listener("bucket") {
            return true;
        }
        let Some(p) = self.players.get(&sid) else { return false };
        let ev = json!({
            "event": "bucket", "player": p.name, "block": what, "fill": fill,
            "world": self.worlds.worlds[p.world].folder, "x": pos[0], "y": pos[1], "z": pos[2],
        });
        let allowed = self.plugins_allow(ev);
        if !allowed {
            self.resync(sid, pos);
            self.resync_held(sid);
        }
        allowed
    }

    /// Runs `work`, telling plugins about each block it changes (`cause`) and letting them refuse.
    pub(crate) fn by_nature(&mut self, cause: &'static str, work: impl FnOnce(&mut Self)) {
        self.nature = self.any_listener("block_change").then_some(cause);
        work(self);
        self.nature = None;
    }

    pub(crate) fn nature_allowed(&mut self, world: usize, pos: [i32; 3], id: i32) -> bool {
        // what a plugin does while answering is not nature
        let Some(cause) = self.nature.take() else { return true };
        let w = &mut self.worlds.worlds[world];
        let before = w.get_block(pos, &self.gd);
        let ev = json!({
            "event": "block_change", "cause": cause, "block": self.gd.block_name(before), "to": self.gd.block_name(id),
            "world": w.folder, "x": pos[0], "y": pos[1], "z": pos[2],
        });
        let allowed = self.plugins_allow(ev);
        self.nature = Some(cause);
        allowed
    }

    /// sneak, sprint, swim, glide, crawl, jump, fly
    pub(crate) fn toggle_allowed(&mut self, sid: SessionId, action: &str, on: bool) -> bool {
        if !self.any_listener("toggle") {
            return true;
        }
        let Some(name) = self.players.get(&sid).map(|p| p.name.clone()) else { return true };
        self.plugins_allow(json!({"event": "toggle", "player": name, "action": action, "on": on}))
    }

    pub(crate) fn held_allowed(&mut self, sid: SessionId, slot: u8) -> bool {
        if !self.any_listener("held_item") {
            return true;
        }
        let Some(p) = self.players.get(&sid) else { return true };
        let item = self.item_view(&p.inventory.main[slot as usize]);
        let ev = json!({"event": "held_item", "player": p.name, "slot": slot, "previous": p.inventory.held_slot, "item": item});
        self.plugins_allow(ev)
    }

    /// Someone is about to be moved to `feet`: "pearl", "chorus", "command" or "plugin".
    pub(crate) fn teleport_allowed(&mut self, sid: SessionId, world: usize, feet: [f32; 3], cause: &str) -> bool {
        let Some(p) = self.players.get(&sid) else { return false };
        let folder = |w: usize| self.worlds.worlds[w].folder.as_str();
        let ev = json!({
            "event": "teleport", "player": p.name, "cause": cause,
            "from_world": folder(p.world), "from": p.feet(), "to_world": folder(world), "to": feet,
        });
        self.plugins_allow(ev)
    }

    /// A player is about to run a command, of the server or of a plugin.
    pub(crate) fn command_allowed(&mut self, sid: SessionId, line: &str) -> bool {
        let Some(name) = self.players.get(&sid).map(|p| p.name.clone()) else { return false };
        self.plugins_allow(json!({"event": "any_command", "player": name, "line": line}))
    }

    /// A player is about to shoot or throw something. When refused, the client gets its items back.
    pub(crate) fn launch_allowed(&mut self, sid: SessionId, projectile: &str) -> bool {
        let Some(p) = self.players.get(&sid) else { return false };
        let ev = json!({"event": "launch", "player": p.name, "projectile": projectile, "item": self.item_view(p.inventory.held_item())});
        let allowed = self.plugins_allow(ev);
        if let Some(p) = self.players.get_mut(&sid).filter(|_| !allowed) {
            p.out.push(protocol::inventory_content(protocol::window::INVENTORY as u32, &p.inventory.main));
        }
        allowed
    }

    /// A mob is about to appear, by itself, from an egg, a spawner or a command.
    pub(crate) fn mob_spawn_allowed(&mut self, world: usize, kind: &str, pos: [f32; 3]) -> bool {
        if !self.any_listener("mob_spawn") {
            return true;
        }
        self.plugins_allow(json!({"event": "mob_spawn", "type": kind, "world": self.worlds.worlds[world].folder, "x": pos[0], "y": pos[1], "z": pos[2]}))
    }

    fn mob_event_json(&self, kind: &str, m: &Mob, cause: &str, attacker: Option<Ent>) -> Value {
        let player = match attacker {
            Some(Ent::Player(s)) => self.players.get(&s).map(|p| p.name.clone()),
            _ => None,
        };
        json!({
            "event": kind, "entity": m.entity_id, "type": m.def.id, "world": self.worlds.worlds[m.world].folder,
            "x": m.pos[0], "y": m.pos[1], "z": m.pos[2], "cause": cause, "player": player,
        })
    }

    /// How much a hit takes from a mob; None: a plugin refused it.
    pub(crate) fn mob_hurt_allowed(&mut self, m: &Mob, amount: f32, cause: &str, attacker: Option<Ent>) -> Option<f32> {
        if !self.any_listener("mob_hurt") {
            return Some(amount);
        }
        let mut ev = self.mob_event_json("mob_hurt", m, cause, attacker);
        ev["amount"] = json!(amount);
        ev["health"] = json!(m.health);
        let set = self.plugins_ask(ev)?;
        let amount = set.get("amount").and_then(Value::as_f64).filter(|v| v.is_finite()).map_or(amount, |v| v as f32);
        (amount > 0.0).then_some(amount)
    }

    /// A mob died: plugins may change what it leaves.
    pub(crate) fn mob_died(&mut self, m: &Mob, cause: &str, attacker: Option<Ent>, drops: &mut Vec<ItemDesc>, xp: &mut u32) {
        if !self.any_listener("mob_death") {
            return;
        }
        let mut ev = self.mob_event_json("mob_death", m, cause, attacker);
        ev["drops"] = drops.iter().map(|it| self.item_view(it)).collect();
        ev["xp"] = json!(*xp);
        let Some(set) = self.plugins_ask(ev) else { return };
        if let Some(list) = set.get("drops").and_then(Value::as_array) {
            *drops = list.iter().filter_map(|v| self.menu_item(v)).collect();
        }
        if let Some(v) = set.get("xp").and_then(Value::as_u64) {
            *xp = v.min(10_000) as u32;
        }
    }

    /// Experience points about to be gained; None: a plugin refused them.
    pub(crate) fn xp_allowed(&mut self, sid: SessionId, amount: i64) -> Option<i64> {
        if amount <= 0 || !self.any_listener("xp") {
            return Some(amount);
        }
        let name = self.players.get(&sid)?.name.clone();
        let set = self.plugins_ask(json!({"event": "xp", "player": name, "amount": amount}))?;
        Some(set.get("amount").and_then(Value::as_i64).map_or(amount, |v| v.clamp(0, i32::MAX as i64)))
    }

    pub(crate) fn bed_allowed(&mut self, sid: SessionId, world: usize, pos: [i32; 3], id: i32) -> bool {
        let ev = self.block_event_json("bed", sid, world, pos, id);
        self.plugins_allow(ev)
    }

    pub(crate) fn smelt_allowed(&mut self, world: usize, pos: [i32; 3], input: &ItemDesc, result: &ItemDesc) -> bool {
        if !self.any_listener("smelt") {
            return true;
        }
        let mut one = result.clone();
        one.count = one.count.max(1);
        self.plugins_allow(json!({
            "event": "smelt", "world": self.worlds.worlds[world].folder, "x": pos[0], "y": pos[1], "z": pos[2],
            "item": self.item_view(input), "result": self.item_view(&one),
        }))
    }

    pub(crate) fn brew_allowed(&mut self, world: usize, pos: [i32; 3], reagent: &ItemDesc, bottles: &[ItemDesc]) -> bool {
        if !self.any_listener("brew") {
            return true;
        }
        let bottles: Vec<Value> = bottles.iter().filter(|b| !b.is_empty()).map(|b| self.item_view(b)).collect();
        self.plugins_allow(json!({
            "event": "brew", "world": self.worlds.worlds[world].folder, "x": pos[0], "y": pos[1], "z": pos[2],
            "item": self.item_view(reagent), "bottles": bottles,
        }))
    }

    /// Shows a title, with what the plugins that listen to it change. `times`: fade in, stay and fade out, in ticks.
    pub(crate) fn show_title(&mut self, sid: SessionId, mut title: String, mut subtitle: String, mut times: [i32; 3]) {
        if self.any_listener("title") {
            let Some(p) = self.players.get(&sid) else { return };
            let ev = json!({"event": "title", "player": p.name, "title": title, "subtitle": subtitle, "times": times});
            let Some(mut set) = self.plugins_ask(ev) else { return };
            for (key, text) in [("title", &mut title), ("subtitle", &mut subtitle)] {
                if let Some(Value::String(new)) = set.remove(key) {
                    *text = new;
                }
            }
            for (i, t) in times.iter_mut().enumerate() {
                *t = set.get("times").and_then(|v| v[i].as_i64()).map_or(*t, |v| v.clamp(0, 72_000) as i32);
            }
        }
        let Some(p) = self.players.get_mut(&sid) else { return };
        let [fade_in, stay, fade_out] = times;
        // the game only takes the times from this packet: the ones in the others are ignored, and it would stay 5 seconds
        p.out.push(protocol::set_title(protocol::title_type::TIMES, "", fade_in, stay, fade_out));
        if !subtitle.is_empty() {
            p.out.push(protocol::set_title(protocol::title_type::SUBTITLE, &subtitle, fade_in, stay, fade_out));
        }
        p.out.push(protocol::set_title(protocol::title_type::TITLE, &title, fade_in, stay, fade_out));
    }

    /// Shows a line above the hotbar ("tip", "popup" or "actionbar"), with what the plugins that listen to it change.
    pub(crate) fn show_tip(&mut self, sid: SessionId, kind: &str, text: &str) {
        let mut line = text.to_string();
        if self.any_listener("tip") {
            let Some(p) = self.players.get(&sid) else { return };
            let ev = json!({"event": "tip", "player": p.name, "kind": kind, "text": line});
            let Some(mut set) = self.plugins_ask(ev) else { return };
            if let Some(Value::String(new)) = set.remove("text") {
                line = new;
            }
        }
        let Some(p) = self.players.get_mut(&sid) else { return };
        p.out.push(match kind {
            "tip" => protocol::tip(&line),
            "popup" => protocol::popup(&line),
            _ => protocol::set_title(protocol::title_type::ACTIONBAR, &line, 0, 40, 10),
        });
    }

    /// Gives health back, unless a plugin refuses. `cause`: "food", "regeneration" or "potion".
    pub(crate) fn heal(&mut self, sid: SessionId, mut amount: f32, cause: &str) -> bool {
        if self.any_listener("heal") {
            let Some(p) = self.players.get(&sid) else { return false };
            let ev = json!({"event": "heal", "player": p.name, "amount": amount, "cause": cause, "health": p.health});
            let Some(set) = self.plugins_ask(ev) else { return false };
            if let Some(v) = set.get("amount").and_then(Value::as_f64).filter(|v| v.is_finite()) {
                amount = v.max(0.0) as f32;
            }
        }
        let Some(p) = self.players.get_mut(&sid).filter(|p| !p.dead) else { return false };
        p.health = (p.health + amount).min(p.ext.max_health);
        let pk = p.vitals_packet();
        p.out.push(pk);
        true
    }
}
