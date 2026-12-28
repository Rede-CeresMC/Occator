//! Dropped item entities (AddItemActor / TakeItemActor / MoveActorAbsolute): gravity, ground
//! collision, stack merging, 5-minute despawn and automatic player pickup.

use super::*;
use ceres_protocol::{ItemDesc, level_event, window};

const DESPAWN_TICKS: u32 = 6000; // 5 minutes at 20 TPS
const GRAVITY: f32 = 0.04;
/// stacks this close become one
const MERGE_DISTANCE: f32 = 1.2;

pub(crate) struct ItemEntity {
    pub(crate) entity_id: i64,
    pub(crate) world: usize,
    pub(crate) item: ItemDesc,
    pub(crate) pos: [f32; 3],
    pub(crate) motion: [f32; 3],
    pub(crate) on_ground: bool,
    pub(crate) pickup_delay: u16,
    pub(crate) age: u32,
}

impl Server {
    pub(crate) fn spawn_item(
        &mut self,
        world: usize,
        pos: [f32; 3],
        motion: [f32; 3],
        mut item: ItemDesc,
        pickup_delay: u16,
    ) {
        if item.is_empty() {
            return;
        }
        item.stack_id = 0;
        let eid = self.next_entity_id;
        self.next_entity_id += 1;
        let pk = protocol::add_item_actor(eid, &item, pos, motion);
        self.thing_appears(eid, world, pos, pk);
        self.items.push(ItemEntity {
            entity_id: eid,
            world,
            item,
            pos,
            motion,
            on_ground: false,
            pickup_delay,
            age: 0,
        });
    }

    /// Throws `item` forward from `sid`'s eye position.
    pub(crate) fn drop_from_player(&mut self, sid: SessionId, item: ItemDesc) {
        let Some(p) = self.players.get(&sid) else { return };
        let (world, pos, pitch, yaw) = (p.world, p.pos, p.rot[0].to_radians(), p.rot[1].to_radians());
        let cos_p = pitch.cos();
        let motion = [-yaw.sin() * cos_p * 0.3, -pitch.sin() * 0.3 + 0.1, yaw.cos() * cos_p * 0.3];
        self.spawn_item(world, [pos[0], pos[1] - 0.3, pos[2]], motion, item, 40);
    }

    /// Stacks of the same thing lying together become one.
    fn merge_items(&mut self) {
        // only those that could: not full, by world, kind and place
        let mut alike: FastMap<(usize, i16), Vec<usize>> = FastMap::default();
        for (i, it) in self.items.iter().enumerate() {
            if it.item.count < self.gd.max_stack(it.item.id) as u16 {
                alike.entry((it.world, it.item.id)).or_default().push(i);
            }
        }
        let mut gone: Vec<usize> = Vec::new();
        for mut group in alike.into_values().filter(|g| g.len() > 1) {
            group.sort_unstable_by(|a, b| self.items[*a].pos[0].total_cmp(&self.items[*b].pos[0]));
            for n in 0..group.len() {
                let i = group[n];
                if self.items[i].item.is_empty() {
                    continue; // already in another one
                }
                let max = self.gd.max_stack(self.items[i].item.id) as u16;
                let before = self.items[i].item.count;
                for &j in group[n + 1..].iter() {
                    let (a, b) = (&self.items[i], &self.items[j]);
                    if b.pos[0] - a.pos[0] > MERGE_DISTANCE {
                        break;
                    }
                    let d2: f32 = (0..3).map(|k| (a.pos[k] - b.pos[k]).powi(2)).sum();
                    if b.item.is_empty() || d2 > MERGE_DISTANCE * MERGE_DISTANCE || a.item.count + b.item.count > max || !a.item.same_type(&b.item) {
                        continue;
                    }
                    self.items[i].item.count += b.item.count;
                    self.items[j].item.count = 0;
                    gone.push(j);
                    self.thing_goes(self.items[j].entity_id);
                }
                if self.items[i].item.count != before {
                    let it = &self.items[i];
                    let (eid, world, pos) = (it.entity_id, it.world, it.pos);
                    self.thing_appears(eid, world, pos, protocol::add_item_actor(eid, &it.item, pos, [0.0; 3]));
                }
            }
        }
        gone.sort_unstable();
        for j in gone.into_iter().rev() {
            self.items.swap_remove(j);
        }
    }

    pub(crate) fn tick_items(&mut self) {
        if self.items.is_empty() {
            return;
        }

        // 1. Physics + despawn
        let mut expired = Vec::new();
        let mut moved: Vec<(i64, [f32; 3], bool)> = Vec::new();
        for i in 0..self.items.len() {
            self.items[i].age += 1;
            if self.items[i].pickup_delay > 0 {
                self.items[i].pickup_delay -= 1;
            }
            if self.items[i].age >= DESPAWN_TICKS || self.items[i].pos[1] < (ceres_world::MIN_Y - 32) as f32 {
                expired.push(i);
                continue;
            }
            let world = self.items[i].world;
            let mut pos = self.items[i].pos;
            let mut mot = self.items[i].motion;

            let below = [pos[0].floor() as i32, (pos[1] - 0.05).floor() as i32, pos[2].floor() as i32];
            let solid_below = self.gd.is_solid(self.worlds.worlds[world].get_block(below, &self.gd));
            if solid_below && mot[1] <= 0.0 && (pos[1] - (below[1] as f32 + 1.0)).abs() < 0.2 {
                pos[1] = below[1] as f32 + 1.0;
                mot[1] = 0.0;
                mot[0] *= 0.6;
                mot[2] *= 0.6;
                self.items[i].on_ground = true;
            } else {
                self.items[i].on_ground = false;
                mot[1] = (mot[1] - GRAVITY).max(-1.0);
                mot[0] *= 0.98;
                mot[2] *= 0.98;
            }

            let speed2 = mot[0] * mot[0] + mot[1] * mot[1] + mot[2] * mot[2];
            if speed2 > 1e-4 {
                let nx = pos[0] + mot[0];
                let ny = pos[1] + mot[1];
                let nz = pos[2] + mot[2];
                let next_block = [nx.floor() as i32, ny.floor() as i32, nz.floor() as i32];
                if self.gd.is_solid(self.worlds.worlds[world].get_block(next_block, &self.gd)) {
                    if mot[1] < 0.0 {
                        pos[1] = (next_block[1] + 1) as f32;
                        mot[1] = 0.0;
                        self.items[i].on_ground = true;
                    }
                    mot[0] = 0.0;
                    mot[2] = 0.0;
                } else {
                    pos = [nx, ny, nz];
                }
                self.items[i].pos = pos;
                self.items[i].motion = mot;
                if self.items[i].age % 2 == 0 {
                    moved.push((self.items[i].entity_id, pos, self.items[i].on_ground));
                }
            } else {
                self.items[i].motion = [0.0; 3];
            }
        }
        for i in expired.into_iter().rev() {
            let dead = self.items.swap_remove(i);
            self.thing_goes(dead.entity_id);
        }
        for (eid, pos, on_ground) in moved {
            self.thing_moves(eid, pos, &protocol::move_actor_absolute(eid, pos, on_ground, false));
        }

        // 2. Stack merging (every 10 ticks)
        if self.ticks % 10 == 0 && self.items.len() > 1 {
            self.merge_items();
        }

        // 3. Player pickup
        let mut picked_indices: Vec<usize> = Vec::new();
        for idx in 0..self.items.len() {
            if self.items[idx].pickup_delay > 0 {
                continue;
            }
            let item_world = self.items[idx].world;
            let item_pos = self.items[idx].pos;
            let item_eid = self.items[idx].entity_id;
            let item_stack = self.items[idx].item.clone();

            for sid in self.bodies_around(item_world, item_pos, 1.6) {
                let Some(p) = self.players.get(&sid) else { continue };
                let (taker_eid, world, feet, gm) = (p.entity_id, p.world, [p.pos[0], p.pos[1] - 1.62, p.pos[2]], p.gamemode);
                let dx = feet[0] - item_pos[0];
                let dy = (feet[1] + 0.9) - item_pos[1];
                let dz = feet[2] - item_pos[2];
                if dx * dx + dz * dz > 1.6 * 1.6 || dy.abs() > 1.5 {
                    continue;
                }
                if !self.rules(world).item_pickup {
                    continue;
                }
                if self.any_listener("pickup") {
                    let Some(name) = self.players.get(&sid).map(|p| p.name.clone()) else { continue };
                    let ev = serde_json::json!({"event": "pickup", "player": name, "item": self.item_view(&item_stack), "entity": item_eid});
                    if !self.plugins_allow(ev) {
                        continue;
                    }
                }
                let Some(p) = self.players.get_mut(&sid) else { continue };
                let (changed, rem) = p.inventory.add_item(item_stack.clone(), &self.gd);
                if changed.is_empty() && gm != 1 {
                    continue; // survival inventory full
                }
                for slot in &changed {
                    let s = *slot as usize;
                    p.out.push(protocol::inventory_slot(window::INVENTORY as u32, s as u32, &p.inventory.main[s]));
                }
                let held_changed = changed.contains(&p.inventory.held_slot);
                if rem == 0 || gm == 1 {
                    picked_indices.push(idx);
                    self.tell_thing(item_eid, &protocol::take_item_actor(item_eid, taker_eid));
                    self.thing_goes(item_eid);
                    self.tell_world(world, &protocol::level_event(level_event::SOUND_POP, item_pos, 0));
                } else {
                    self.items[idx].item.count = rem;
                }
                if held_changed {
                    self.broadcast_equipment(sid);
                }
                break;
            }
        }
        picked_indices.sort_unstable();
        for idx in picked_indices.into_iter().rev() {
            self.items.swap_remove(idx);
        }
    }
}
