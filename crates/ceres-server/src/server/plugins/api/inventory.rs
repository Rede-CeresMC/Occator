//! `inv.*`: reading and writing a player's inventory slot by slot.

use super::*;

impl Server {
    pub(super) fn inventory_api(&mut self, op: &str, a: &Value) -> Result<Value, String> {
        let sid = self.target_player(a)?;
        match op {
            "inv.get" => {
                let inv = &self.players[&sid].inventory;
                let list = |s: &[ItemDesc]| s.iter().map(|i| self.item_view(i)).collect::<Vec<_>>();
                Ok(json!({
                    "main": list(&inv.main), "armor": list(&inv.armor), "offhand": self.item_view(&inv.offhand),
                    "cursor": self.item_view(&inv.cursor), "ender": list(&inv.ender), "held_slot": inv.held_slot,
                }))
            }
            "inv.held" => Ok(json!({"item": self.item_view(self.players[&sid].inventory.held_item())})),
            // {"slots": [{"part": "main"|"armor"|"offhand"|"cursor", "slot": 0, "item": {...}|null}]}
            "inv.set" => {
                let mut items = Vec::new();
                for s in a["slots"].as_array().into_iter().flatten() {
                    let slot = s["slot"].as_u64().unwrap_or(0) as usize;
                    items.push((s["part"].as_str().unwrap_or("main").to_string(), slot, self.item_or_empty(&s["item"])?));
                }
                let inv = &mut self.players.get_mut(&sid).unwrap().inventory;
                for (part, slot, mut item) in items {
                    if !item.is_empty() {
                        item.stack_id = inv.alloc_id();
                    }
                    match part.as_str() {
                        "main" if slot < 36 => inv.main[slot] = item,
                        "armor" if slot < 4 => inv.armor[slot] = item,
                        "offhand" => inv.offhand = item,
                        "ender" if slot < inv.ender.len() => inv.ender[slot] = item,
                        "cursor" => inv.cursor = item,
                        _ => return Err(format!("no slot {slot} in {part}")),
                    }
                }
                inv.dirty = true;
                self.sync_full_inventory(sid);
                self.broadcast_equipment(sid);
                Ok(json!({"ok": true}))
            }
            // what does not fit is counted, not dropped
            "inv.add" => {
                let mut item = self.item_or_empty(&a["item"])?;
                if a["ender"] == true {
                    let mut items = self.players[&sid].inventory.ender.clone();
                    let slots = 0..items.len();
                    while item.count > 0 && self.insert_one(&mut items, slots.clone(), &item) {
                        item.count -= 1;
                    }
                    let inv = &mut self.players.get_mut(&sid).unwrap().inventory;
                    inv.ender = items;
                    inv.dirty = true;
                    return Ok(json!({"left": item.count}));
                }
                let (_, left) = self.players.get_mut(&sid).unwrap().inventory.add_item(item, &self.gd);
                self.sync_full_inventory(sid);
                self.broadcast_equipment(sid);
                Ok(json!({"left": left}))
            }
            "inv.count" | "inv.remove" => {
                let id = self.gd.find_item(a["id"].as_str().unwrap_or_default()).ok_or("unknown item")?.id;
                let inv = &mut self.players.get_mut(&sid).unwrap().inventory;
                let have: u64 = inv.main.iter().chain([&inv.offhand]).filter(|i| i.id == id).map(|i| i.count as u64).sum();
                if op == "inv.count" {
                    return Ok(json!({"count": have}));
                }
                let want = a["count"].as_u64().unwrap_or(1);
                // all or nothing: a purchase never takes half of its price
                if have < want {
                    return Ok(json!({"removed": false, "count": have}));
                }
                let mut need = want;
                for i in 0..37 {
                    let new_id = inv.alloc_id();
                    let slot = if i < 36 { &mut inv.main[i] } else { &mut inv.offhand };
                    if need == 0 || slot.id != id || slot.is_empty() {
                        continue;
                    }
                    let take = need.min(slot.count as u64);
                    need -= take;
                    slot.count -= take as u16;
                    slot.stack_id = new_id;
                    if slot.count == 0 {
                        *slot = ItemDesc::default();
                    }
                }
                inv.dirty = true;
                self.sync_full_inventory(sid);
                self.broadcast_equipment(sid);
                Ok(json!({"removed": true, "count": have - want}))
            }
            _ => Err(format!("unknown request {op}")),
        }
    }
}
