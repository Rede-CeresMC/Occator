//! Events about what a player does with their body and inventory: moving, sneaking, choosing a slot,
//! clicking items around, crafting, writing a sign, logging in.

use super::*;
use crate::server::durability::item_field;
use crate::server::inventory::Place;
use ceres_protocol::{ItemDesc, StackAction, StackRequest};

fn lock_of(it: &ItemDesc) -> i64 {
    if it.extra.len() <= 3 { 0 } else { item_field(it, "minecraft:item_lock").and_then(|t| t.as_i64()).unwrap_or(0) }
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
                let window = p.inventory.container.as_ref().map(|c| (c.world, c.pos));
                let block = window.map(|(w, pos)| {
                    let id = self.worlds.worlds[w].get_block(pos, &self.gd);
                    self.gd.block_name(id).to_string()
                });
                let (tp, ts, ti) = to.unwrap_or((Place::Ground, 0, Value::Null));
                let count = if count == 0 { from.2["count"].as_u64().unwrap_or(0) } else { count as u64 };
                let ev = json!({
                    "event": "inventory", "player": name, "count": count, "drop": drop,
                    "from": from.0.name(), "from_slot": from.1, "item": from.2,
                    "to": tp.name(), "to_slot": ts, "to_item": ti, "container": block, "container_pos": window.map(|w| w.1),
                });
                if !self.plugins_allow(ev) {
                    return false;
                }
            }
        }
        if self.any_listener("craft") {
            for a in &req.actions {
                let StackAction::CraftRecipe { net_id, reps, .. } = a else { continue };
                let Some(p) = self.players.get(&sid) else { return false };
                let Some(mut item) = p.inventory.recipe_result(*net_id, &self.gd) else { continue };
                item.count = item.count.saturating_mul((*reps).max(1) as u16);
                let ev = json!({"event": "craft", "player": name, "item": self.item_view(&item)});
                if !self.plugins_allow(ev) {
                    return false;
                }
            }
        }
        true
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
        let ev = json!({"event": "move", "player": p.name, "world": self.worlds.worlds[p.world].folder, "from": from, "to": to});
        let before = (p.world, p.pos);
        let allowed = self.plugins_allow(ev);
        // the plugin may have sent the player elsewhere instead
        let still = self.players.get(&sid).is_some_and(|p| (p.world, p.pos) == before && p.teleport_to.is_none());
        if !allowed && still {
            self.teleport(sid, from);
        }
        allowed && still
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
}
