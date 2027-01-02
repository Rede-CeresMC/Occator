//! Breaking, placing, orienting, interacting with blocks and editing signs.

use super::*;
use ceres_codec::nbt::Tag;
use ceres_protocol::{ItemDesc, UseItem, block_action, level_event, use_item_action, window};

/// Block position next to `pos` on `face` (0 down, 1 up, 2 north, 3 south, 4 west, 5 east).
pub(crate) fn side(pos: [i32; 3], face: u8) -> Option<[i32; 3]> {
    let [x, y, z] = pos;
    Some(match face {
        0 => [x, y - 1, z],
        1 => [x, y + 1, z],
        2 => [x, y, z - 1],
        3 => [x, y, z + 1],
        4 => [x - 1, y, z],
        5 => [x + 1, y, z],
        _ => return None,
    })
}

/// Players may only touch blocks within this distance of their eyes.
const REACH: f32 = 12.0;
const EYE_HEIGHT: f32 = 1.62;

pub(crate) fn default_sign_nbt(pos: [i32; 3]) -> Tag {
    let text_side = || {
        Tag::Compound(vec![
            ("Text".into(), Tag::String(String::new())),
            ("SignTextColor".into(), Tag::Int(-16777216)),
            ("IgnoreLighting".into(), Tag::Byte(0)),
            ("PersistFormatting".into(), Tag::Byte(1)),
            ("HideGlowOutline".into(), Tag::Byte(0)),
            ("TextOwner".into(), Tag::String(String::new())),
        ])
    };
    Tag::Compound(vec![
        ("id".into(), Tag::String("Sign".into())),
        ("x".into(), Tag::Int(pos[0])),
        ("y".into(), Tag::Int(pos[1])),
        ("z".into(), Tag::Int(pos[2])),
        ("isMovable".into(), Tag::Byte(1)),
        ("FrontText".into(), text_side()),
        ("BackText".into(), text_side()),
        ("IsWaxed".into(), Tag::Byte(0)),
        ("LockedForEditingBy".into(), Tag::Long(-1)),
    ])
}

impl Server {
    pub(crate) fn in_reach(p: &Player, pos: [i32; 3]) -> bool {
        let d = |i: usize| p.pos[i] - (pos[i] as f32 + 0.5);
        d(0) * d(0) + d(1) * d(1) + d(2) * d(2) <= REACH * REACH
    }

    /// True if a full block at `pos` intersects any living non-spectator player in `world`.
    pub(crate) fn collides_with_player(&self, world: usize, pos: [i32; 3]) -> bool {
        let (bx0, bx1) = (pos[0] as f32, pos[0] as f32 + 1.0);
        let (by0, by1) = (pos[1] as f32, pos[1] as f32 + 1.0);
        let (bz0, bz1) = (pos[2] as f32, pos[2] as f32 + 1.0);
        for p in self.players.values() {
            // spectators and players with no-clip do not block placement: blocks go right where they stand
            if p.state != State::Spawned || p.world != world || p.dead || p.bodiless() || p.noclip {
                continue;
            }
            let feet_y = p.pos[1] - EYE_HEIGHT;
            let (px0, px1) = (p.pos[0] - 0.29, p.pos[0] + 0.29);
            let (py0, py1) = (feet_y + 0.01, feet_y + p.actor_state.hitbox_height() - 0.01);
            let (pz0, pz1) = (p.pos[2] - 0.29, p.pos[2] + 0.29);
            if bx0 < px1 && bx1 > px0 && by0 < py1 && by1 > py0 && bz0 < pz1 && bz1 > pz0 {
                return true;
            }
        }
        false
    }

    /// Tells one player what is really at `pos` (undoes a client prediction we rejected).
    pub(crate) fn resync(&mut self, sid: SessionId, pos: [i32; 3]) {
        let Some(p) = self.players.get(&sid) else { return };
        let world = p.world;
        if p.ext.preview.as_ref().is_some_and(|v| v.get(pos).is_some()) {
            return self.tell_seen(sid, pos);
        }
        let id = self.worlds.worlds[world].get_block(pos, &self.gd);
        let be = self.worlds.worlds[world].get_block_entity(pos, &self.gd);
        if let Some(p) = self.players.get_mut(&sid) {
            p.ext.guard.calm(20);
            p.out.push(protocol::update_block(pos, id));
            if let Some(tag) = be {
                p.out.push(protocol::block_actor_data(pos, &tag));
            }
        }
    }

    /// Changes a block and shows it to everyone in that world.
    pub(crate) fn change_block(&mut self, world: usize, pos: [i32; 3], id: i32) -> bool {
        if self.nature.is_some() && !self.nature_allowed(world, pos, id) {
            return false;
        }
        if !self.worlds.worlds[world].set_block(pos, id, &self.gd) {
            return false;
        }
        let pk = protocol::update_block(pos, id);
        self.tell_world(world, &pk);
        self.keep_previews(world, pos);
        self.queue_gravity(world, pos);
        self.queue_liquid(world, pos);
        self.update_connections(world, pos);
        self.redstone_update(world, pos);
        self.move_ghosts_out(world, pos, id);
        true
    }

    /// A block now stands where a ghost was: the ghost goes to the nearest free place, sideways if
    /// there is one, so that nobody can be kept from building by one.
    fn move_ghosts_out(&mut self, world: usize, pos: [i32; 3], id: i32) {
        if !self.gd.is_solid(id) {
            return;
        }
        let base = pos.map(|c| c as f32);
        let inside = |f: [f32; 3]| {
            f[0] + 0.3 > base[0] && f[0] - 0.3 < base[0] + 1.0 && f[2] + 0.3 > base[2] && f[2] - 0.3 < base[2] + 1.0 && f[1] + 1.8 > base[1] && f[1] < base[1] + 1.0
        };
        let ghosts = self.players.iter().filter(|(_, p)| p.ext.ghost && p.world == world && p.state == State::Spawned && !p.noclip);
        let stuck: Vec<(SessionId, [f32; 3])> = ghosts.map(|(s, p)| (*s, p.feet())).filter(|(_, f)| inside(*f)).collect();
        for (sid, at) in stuck {
            let mut places = Vec::new();
            for far in 0..3 {
                let (low, high) = (0.31 + far as f32, 1.31 + far as f32);
                let mut sides = [
                    [base[0] - low, at[1], at[2]],
                    [base[0] + high, at[1], at[2]],
                    [at[0], at[1], base[2] - low],
                    [at[0], at[1], base[2] + high],
                ];
                let d = |p: &[f32; 3]| (p[0] - at[0]).abs() + (p[2] - at[2]).abs();
                sides.sort_by(|a, b| d(a).total_cmp(&d(b)));
                places.extend(sides);
                places.push([at[0], base[1] + 1.01 + far as f32, at[2]]);
            }
            if let Some(to) = places.into_iter().find(|p| self.fits(world, *p)) {
                self.teleport(sid, to);
            }
        }
    }

    /// Whether a player with the feet here touches no solid block.
    pub(crate) fn fits(&mut self, world: usize, feet: [f32; 3]) -> bool {
        let range = |lo: f32, hi: f32| (lo + 0.001).floor() as i32..=(hi - 0.001).floor() as i32;
        for x in range(feet[0] - 0.3, feet[0] + 0.3) {
            for y in range(feet[1], feet[1] + 1.8) {
                for z in range(feet[2] - 0.3, feet[2] + 0.3) {
                    if !self.worlds.worlds[world].is_loaded([x, y, z]) {
                        return false;
                    }
                    let id = self.worlds.worlds[world].get_block([x, y, z], &self.gd);
                    if self.gd.is_solid(id) {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// The cracks this player was making in a block go away.
    pub(crate) fn stop_cracks(&mut self, sid: SessionId) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        p.punching = None;
        let Some((pos, world)) = p.ext.cracks.take() else { return };
        let pk = protocol::level_event(level_event::BLOCK_STOP_BREAK, pos.map(|c| c as f32), 0);
        self.tell_world(world, &pk);
    }

    pub(crate) fn break_block(&mut self, sid: SessionId, pos: [i32; 3]) {
        let Some(p) = self.players.get(&sid) else { return };
        let (world, gm, dead) = (p.world, p.gamemode, p.dead);
        if dead || gm == 2 || p.bodiless() || !Self::in_reach(p, pos) {
            self.resync(sid, pos);
            return;
        }
        let old = self.worlds.worlds[world].get_block(pos, &self.gd);
        let air = self.gd.air_id;
        if old == air {
            return;
        }
        // Bedrock is unbreakable in survival
        if gm == 0 && self.gd.block_name(old) == "minecraft:bedrock" {
            self.resync(sid, pos);
            return;
        }
        let (mut drops, mut xp) = self.mined_drops(sid, world, pos, old);
        if self.any_listener("block_break") {
            let mut ev = self.block_event_json("block_break", sid, world, pos, old);
            ev["drops"] = drops.iter().map(|it| self.item_view(it)).collect();
            ev["xp"] = xp.into();
            let Some(set) = self.plugins_ask(ev) else {
                self.resync(sid, pos);
                return;
            };
            if let Some(list) = set.get("drops").and_then(|v| v.as_array()) {
                drops = list.iter().filter_map(|v| self.menu_item(v)).collect();
            }
            if let Some(v) = set.get("xp").and_then(|v| v.as_u64()) {
                xp = v.min(10_000) as _;
            }
            // the plugin may have changed the block already
            if self.worlds.worlds[world].get_block(pos, &self.gd) != old {
                self.resync(sid, pos);
                return;
            }
        }
        let mut contents = if containers::container_kind(self.gd.block_name(old)).is_some() {
            self.take_container_items(world, pos)
        } else {
            Vec::new()
        };
        if self.gd.block_name(old) == "minecraft:jukebox" {
            contents.extend(self.eject_jukebox(world, pos));
        }
        contents.extend(self.take_holder_contents(world, pos));
        let held_water = self.water_layer(world, pos);
        if held_water {
            self.set_water_layer(world, pos, false);
        }
        let after = if held_water { self.gd.default_block("minecraft:water").unwrap_or(air) } else { air };
        if !self.change_block(world, pos, after) {
            self.resync(sid, pos);
            return;
        }
        self.break_partner(world, pos, old);
        self.piston_part_broken(world, pos, old);
        self.support_update(sid, world, pos);
        self.swing_arm(sid);
        let center = [pos[0] as f32 + 0.5, pos[1] as f32 + 0.5, pos[2] as f32 + 0.5];
        // a broken container spills what it held, in every game mode (like vanilla)
        for item in contents {
            let rx = (rand::random::<f32>() - 0.5) * 0.2;
            let rz = (rand::random::<f32>() - 0.5) * 0.2;
            self.spawn_item(world, center, [rx, 0.2, rz], item, 10);
        }
        // break particles and sound, for everyone (the breaker too, like vanilla servers do)
        let destroy_fx = protocol::level_event(level_event::PARTICLE_DESTROY, center, old);
        self.tell_world(world, &destroy_fx);

        if self.gd.break_info(old).is_some_and(|b| b.hardness > 0.0) {
            self.wear_held_item(sid, false);
        }
        self.exhaust(sid, food::exhaustion::MINE);
        if xp > 0 {
            self.spawn_xp(world, center, xp);
        }
        for drop in drops {
            let rx = (rand::random::<f32>() - 0.5) * 0.15;
            let rz = (rand::random::<f32>() - 0.5) * 0.15;
            self.spawn_item(world, center, [rx, 0.15, rz], drop, 10);
        }
    }

    /// What a survival player gets from this block with what is in hand: items and experience
    /// (nothing when the tool is not good enough, like stone by hand).
    fn mined_drops(&mut self, sid: SessionId, world: usize, pos: [i32; 3], block: i32) -> (Vec<ItemDesc>, u32) {
        let Some(p) = self.players.get(&sid) else { return Default::default() };
        let held = p.inventory.held_item();
        if p.gamemode != 0 || !self.rules(world).block_drops || !self.gd.can_harvest(block, held.id) {
            return Default::default();
        }
        let (fortune, silk_touch) = loot::loot_enchants(held);
        let name = self.gd.block_name(block);
        let xp = if silk_touch { 0 } else { xp::block_xp(name) };
        let loot = if farming::is_crop(name) {
            let g = self.gd.block_states.get(&block).and_then(|s| s.states.get("growth")).and_then(|t| t.as_i64());
            loot::Loot::Items(farming::crop_drops(name, g.unwrap_or(0)).into_iter().map(|(n, c)| (n.to_string(), c)).collect())
        } else {
            let shears = self.gd.items_by_id.get(&held.id).is_some_and(|i| i.name == "minecraft:shears");
            loot::block_loot(name, fortune, silk_touch, shears)
        };
        let mut drops = Vec::new();
        if let loot::Loot::Items(items) = loot {
            for (name, count) in items {
                let Some(info) = self.gd.items_by_name.get(&name) else { continue };
                drops.push(ItemDesc {
                    id: info.id,
                    count: count.min(64) as u16,
                    meta: 0,
                    stack_id: 0,
                    block_runtime_id: info.block_runtime_id,
                    extra: ceres_world::extra_data(None),
                });
            }
        } else if let Some(ce) = self.gd.block_to_item.get(&block).cloned() {
            let bed = if name == "minecraft:bed" {
                let tile = self.worlds.worlds[world].get_block_entity(pos, &self.gd);
                tile.and_then(|t| t.get("color").and_then(|v| v.as_i64())).unwrap_or(0) as u32
            } else {
                0
            };
            drops.push(ItemDesc {
                id: ce.id,
                count: if name.contains("_double_slab") { 2 } else { 1 },
                meta: if bed != 0 { bed } else { ce.meta },
                stack_id: 0,
                block_runtime_id: ce.block_runtime_id,
                extra: ce.extra,
            });
        }
        (drops, xp)
    }

    pub(crate) fn place_block(&mut self, sid: SessionId, u: UseItem) {
        let clicked = u.block_pos;
        let face = u.face;
        let Some(p) = self.players.get(&sid) else { return };
        if p.dead {
            return;
        }
        let (world, gm, sneaking, pitch, yaw) = (p.world, p.gamemode, p.actor_state.sneaking, p.rot[0], p.rot[1]);
        if p.bodiless() || !Self::in_reach(p, clicked) {
            self.resync(sid, clicked);
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }

        // Sync hotbar selection if the client sent a valid hotbar slot
        if (0..9).contains(&u.hotbar_slot) {
            if let Some(p) = self.players.get_mut(&sid) {
                if p.inventory.held_slot != u.hotbar_slot as u8 {
                    p.inventory.held_slot = u.hotbar_slot as u8;
                    self.broadcast_equipment(sid);
                }
            }
        }

        let clicked_id = self.worlds.worlds[world].get_block(clicked, &self.gd);

        // 1. Containers (chest, barrel, shulker box) and interactive blocks (doors, trapdoors,
        //    fence gates, levers) when not sneaking
        let adventure = gm == 2;
        if !sneaking && !adventure && self.use_music_block(sid, clicked) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        // the uses below change the block or the world around it: plugins may cancel them
        // (block_interact), e.g. in protected areas
        let ev = self.block_event_json("block_interact", sid, world, clicked, clicked_id);
        if !self.plugins_allow(ev) {
            self.resync(sid, clicked);
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        if !adventure && self.place_vehicle(sid, clicked, face) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        if !sneaking && !adventure && self.use_fence_leash(sid, clicked) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        if !sneaking && !adventure && self.use_on_decoration(sid, clicked) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        if !sneaking && !adventure && self.use_holder(sid, clicked) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        if !sneaking && self.use_bed(sid, clicked) {
            self.swing_arm(sid);
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        if !sneaking && self.open_container(sid, clicked) {
            self.swing_arm(sid);
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        if !sneaking && (self.use_button(sid, clicked) || self.use_repeater(sid, clicked) || self.use_daylight_sensor(sid, clicked) || self.use_comparator(sid, clicked)) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        if !sneaking {
            if self.open_by_hand(world, clicked, clicked_id) {
                self.swing_arm(sid);
                if let Some(t) = side(clicked, face) {
                    self.resync(sid, t);
                }
                return;
            }
        }

        // adventure: nothing is placed or changed with an item
        if adventure {
            self.resync(sid, clicked);
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }

        // cauldrons take and give buckets and bottles
        if self.use_cauldron(sid, clicked) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        // axe and honeycomb on copper, fire charges
        if self.use_ender_eye(sid, clicked) || self.plant_item(sid, clicked, face) || self.use_egg_on_spawner(sid, clicked) || self.use_on_sign(sid, clicked) || self.use_on_copper(sid, clicked) || self.use_fire_charge(sid, clicked, face) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        // spawn eggs and buckets holding a mob, powder snow and buckets
        if self.use_mob_item_on_block(sid, clicked, face) || self.use_powder_snow(sid, clicked, face) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        // buckets fill from or empty into the world instead of placing a block
        if self.use_bucket(sid, clicked, side(clicked, face)) {
            return;
        }
        // a rocket used on a block takes off from the clicked face
        if let Some(t) = side(clicked, face) {
            let from = [t[0] as f32 + 0.5, t[1] as f32 + 0.1, t[2] as f32 + 0.5];
            if self.launch_firework_at(sid, from) {
                self.resync(sid, t);
                return;
            }
        }
        // armor used on a block is put on, like in the air
        if self.equip_held_armor(sid) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }
        // tools on blocks (hoe, shovel, axe, flint and steel), seeds and bone meal
        if self.use_item_on_block(sid, clicked, face) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            return;
        }

        // 2. Determine which block the player is placing
        let (base_block, survival_slot): (i32, Option<u8>) = if gm == 1 {
            // another version's id for it: found by the item
            let mut b = Some(u.item.block_runtime_id).filter(|b| self.gd.block_states.contains_key(b)).unwrap_or(0);
            if b == 0 && u.item.id != 0 {
                if let Some(info) = self.gd.items_by_id.get(&u.item.id) {
                    b = info.block_runtime_id;
                    if b == 0 && info.name.ends_with("_sign") {
                        let standing = info.name.replace("_sign", "_standing_sign");
                        b = self.gd.default_block(&standing).unwrap_or(0);
                    }
                    // items placed as the block of the same name (beds, doors...)
                    if b == 0 {
                        b = self.gd.default_block(&info.name).unwrap_or(0);
                    }
                    // items placed as a block of another name (redstone dust...)
                    if b == 0 {
                        b = item_block_alias(&info.name).and_then(|n| self.gd.default_block(n)).unwrap_or(0);
                    }
                }
            }
            (b, None)
        } else {
            let p = self.players.get(&sid).unwrap();
            let slot = p.inventory.held_slot;
            let held = p.inventory.held_item();
            if held.is_empty() {
                if let Some(t) = side(clicked, face) {
                    self.resync(sid, t);
                }
                self.resync(sid, clicked);
                return;
            }
            let mut b = held.block_runtime_id;
            if b == 0 {
                if let Some(info) = self.gd.items_by_id.get(&held.id) {
                    b = info.block_runtime_id;
                    if b == 0 && info.name.ends_with("_sign") {
                        let standing = info.name.replace("_sign", "_standing_sign");
                        b = self.gd.default_block(&standing).unwrap_or(0);
                    }
                    // items placed as the block of the same name (beds, doors...)
                    if b == 0 {
                        b = self.gd.default_block(&info.name).unwrap_or(0);
                    }
                    // items placed as a block of another name (redstone dust...)
                    if b == 0 {
                        b = item_block_alias(&info.name).and_then(|n| self.gd.default_block(n)).unwrap_or(0);
                    }
                }
            }
            (b, Some(slot))
        };

        if base_block == 0 || !self.gd.state_nbt.contains_key(&base_block) {
            if let Some(t) = side(clicked, face) {
                self.resync(sid, t);
            }
            self.resync(sid, clicked);
            return;
        }

        // 3. Double slab combination on the clicked slab (inner face) or target slab
        let clicked_half = self
            .gd
            .block_states
            .get(&clicked_id)
            .and_then(|s| s.states.get("minecraft:vertical_half"))
            .and_then(|t| t.as_str());
        let inner_slab_click = matches!((clicked_half, face), (Some("bottom"), 1) | (Some("top"), 0));
        if inner_slab_click {
            if let Some(double_id) = self.gd.try_merge_double_slab(clicked_id, base_block) {
                if !self.collides_with_player(world, clicked) && self.change_block(world, clicked, double_id) {
                    self.finish_placement(sid, world, clicked, double_id, survival_slot);
                    return;
                }
            }
        }

        // 4. Replaceable clicked block vs adjacent target block
        let (target, place_face) = if self.gd.is_replaceable(clicked_id) {
            (clicked, 1)
        } else {
            let Some(adj) = side(clicked, face) else { return };
            (adj, face)
        };

        let Some(p) = self.players.get(&sid) else { return };
        if !Self::in_reach(p, target) {
            self.resync(sid, target);
            self.resync(sid, clicked);
            return;
        }

        let target_existing = self.worlds.worlds[world].get_block(target, &self.gd);
        let final_block = if let Some(double_id) = self.gd.try_merge_double_slab(target_existing, base_block) {
            double_id
        } else if self.gd.is_replaceable(target_existing) {
            self.gd.orient_placement(base_block, place_face, u.click_pos, yaw, pitch)
        } else {
            self.resync(sid, target);
            self.resync(sid, clicked);
            return;
        };

        // plants need their soil, torches something to hang on...
        let in_water = self.gd.block_name(target_existing).contains("water") || self.water_layer(world, target);
        let against = (target != clicked).then_some(clicked);
        if !self.can_stay(world, target, final_block, against, in_water) {
            self.resync(sid, target);
            self.resync(sid, clicked);
            return;
        }

        self.remember_put(sid, target, face);
        let ev = self.block_event_json("block_place", sid, world, target, final_block);
        if !self.plugins_allow(ev) {
            self.resync(sid, target);
            self.resync(sid, clicked);
            if let Some(slot) = survival_slot {
                if let Some(p) = self.players.get_mut(&sid) {
                    let item = p.inventory.main[slot as usize].clone();
                    p.out.push(protocol::inventory_slot(window::INVENTORY as u32, slot as u32, &item));
                }
            }
            return;
        }
        // doors, tall plants and beds take two blocks
        let item_meta = if gm == 1 {
            u.item.meta
        } else {
            self.players.get(&sid).map(|p| p.inventory.held_item().meta).unwrap_or(0)
        };
        if let Some(placed) = self.place_two_part(world, target, final_block, yaw, item_meta) {
            if placed {
                let placed_id = self.worlds.worlds[world].get_block(target, &self.gd);
                self.finish_placement(sid, world, target, placed_id, survival_slot);
            } else {
                self.resync(sid, target);
                self.resync(sid, clicked);
            }
            return;
        }

        if self.gd.is_solid(final_block) && self.collides_with_player(world, target) {
            self.resync(sid, target);
            self.resync(sid, clicked);
            return;
        }

        // placed in still water: a block that can hold water keeps it on the second layer
        let water_here = {
            let old = self.worlds.worlds[world].get_block(target, &self.gd);
            let n = self.gd.block_name(old);
            (n == "minecraft:water" || n == "minecraft:flowing_water")
                && self.gd.block_states.get(&old).and_then(|s| s.states.get("liquid_depth")).and_then(|t| t.as_i64()).unwrap_or(0) == 0
        };
        // a sea pickle out of water is dead (gives no light), as PowerNukkitX's BlockSeaPickle
        let final_block = if self.gd.block_name(final_block) == "minecraft:sea_pickle" {
            self.gd.with_states(final_block, &[("dead_bit", Tag::Byte((!water_here) as i8))]).unwrap_or(final_block)
        } else {
            final_block
        };
        if !self.change_block(world, target, final_block) {
            self.resync(sid, target);
            return;
        }
        if water_here && waterloggable(self.gd.block_name(final_block)) {
            self.set_water_layer(world, target, true);
        }
        self.finish_placement(sid, world, target, final_block, survival_slot);
    }

    /// What a door, trapdoor, gate or lever becomes when a hand (or the wind) moves it. Iron ones
    /// only open with redstone.
    pub(crate) fn opened(&self, id: i32) -> Option<i32> {
        let iron = self.gd.block_name(id).starts_with("minecraft:iron_");
        self.gd.toggle_interactive(id).filter(|_| !iron)
    }

    pub(crate) fn open_by_hand(&mut self, world: usize, pos: [i32; 3], id: i32) -> bool {
        let Some(toggled) = self.opened(id) else { return false };
        self.change_block(world, pos, toggled);
        self.toggle_partner(world, pos, toggled);
        let center = [pos[0] as f32 + 0.5, pos[1] as f32 + 0.5, pos[2] as f32 + 0.5];
        let name = self.gd.block_name(id).to_string();
        let open = self.gd.block_states.get(&toggled).and_then(|s| s.states.get("open_bit")).and_then(|t| t.as_i64()) == Some(1);
        let sound = if name.ends_with("trapdoor") {
            if open { "trapdoor.open" } else { "trapdoor.close" }
        } else if name.ends_with("door") {
            if open { "door.open" } else { "door.close" }
        } else if name.ends_with("lever") {
            let on = self.gd.block_states.get(&toggled).and_then(|s| s.states.get("open_bit")).and_then(|t| t.as_i64()) == Some(1);
            if on { "power.on" } else { "power.off" }
        } else if open {
            "fence_gate.open"
        } else {
            "fence_gate.close"
        };
        // which one of them (wood, iron, bamboo...) comes from the block
        self.tell_world(world, &protocol::level_sound_event(sound, center, toggled));
        true
    }

    /// JSON of a block event for plugins.
    pub(crate) fn block_event_json(&self, event: &str, sid: SessionId, world: usize, pos: [i32; 3], block: i32) -> serde_json::Value {
        serde_json::json!({
            "event": event,
            "player": self.players.get(&sid).map(|p| p.name.clone()).unwrap_or_default(),
            "block": self.gd.block_name(block),
            "world": self.worlds.worlds[world].folder,
            "x": pos[0], "y": pos[1], "z": pos[2],
        })
    }

    fn finish_placement(
        &mut self,
        sid: SessionId,
        world: usize,
        pos: [i32; 3],
        placed_id: i32,
        survival_slot: Option<u8>,
    ) {
        self.swing_arm(sid);
        let center = [pos[0] as f32 + 0.5, pos[1] as f32 + 0.5, pos[2] as f32 + 0.5];
        // the placer hears it too: the client does not play it by itself
        let snd = protocol::level_sound_event("place", center, placed_id);
        self.tell_world(world, &snd);

        if let Some(slot) = survival_slot {
            if let Some(p) = self.players.get_mut(&sid) {
                if let Some(rem) = p.inventory.consume_slot(slot, 1) {
                    p.out.push(protocol::inventory_slot(window::INVENTORY as u32, slot as u32, &rem));
                }
            }
            self.broadcast_equipment(sid);
        }

        // containers get their (empty) block entity right away, so hoppers work before anyone opens them
        if let Some((_, tile_id, _)) = containers::container_kind(self.gd.block_name(placed_id)) {
            if !tile_id.is_empty() && self.worlds.worlds[world].get_block_entity(pos, &self.gd).is_none() {
                let tile = ceres_codec::nbt::Tag::Compound(vec![
                    ("id".into(), ceres_codec::nbt::Tag::String(tile_id.into())),
                    ("isMovable".into(), ceres_codec::nbt::Tag::Byte(1)),
                    ("Items".into(), ceres_codec::nbt::Tag::List(10, Vec::new())),
                ]);
                self.worlds.worlds[world].set_block_entity(pos, tile, &self.gd);
            }
        }
        self.pair_new_chest(world, pos);
        if self.gd.block_name(placed_id) == "minecraft:beacon" {
            self.place_beacon(world, pos);
        }
        // If a sign was placed, create its BlockEntity NBT and open the sign editor on the placer!
        if self.gd.is_sign(placed_id) {
            let nbt = default_sign_nbt(pos);
            self.worlds.worlds[world].set_block_entity(pos, nbt.clone(), &self.gd);
            let be_pk = protocol::block_actor_data(pos, &nbt);
            self.tell_world(world, &be_pk);
            if let Some(p) = self.players.get_mut(&sid) {
                p.out.push(protocol::open_sign(pos, true));
                p.editing_sign = Some((pos, Instant::now()));
            }
        }
    }

    /// Client edited a sign (BlockActorDataPacket 0x38).
    pub(crate) fn on_block_actor_data(&mut self, sid: SessionId, r: &mut R) -> Res<()> {
        let (pos, incoming) = protocol::read_block_actor_data(r)?;
        let Some(p) = self.players.get_mut(&sid) else { return Ok(()) };
        // only the sign whose editor we opened for this player, for a limited time
        let allowed = matches!(p.editing_sign, Some((spos, at)) if spos == pos && at.elapsed().as_secs() < 120);
        p.editing_sign = None;
        if !allowed || p.dead || p.gamemode == 2 || p.bodiless() || !Self::in_reach(p, pos) {
            return Ok(());
        }
        let world = p.world;
        let bid = self.worlds.worlds[world].get_block(pos, &self.gd);
        if !self.gd.is_sign(bid) {
            return Ok(());
        }
        let mut sign =
            self.worlds.worlds[world].get_block_entity(pos, &self.gd).unwrap_or_else(|| default_sign_nbt(pos));
        if sign.get("IsWaxed").and_then(|t| t.as_i64()).unwrap_or(0) != 0 {
            return Ok(());
        }
        for (side_key, side) in [("FrontText", "front"), ("BackText", "back")] {
            if let Some(text) = incoming.get(side_key).and_then(|t| t.get("Text")).and_then(|t| t.as_str()) {
                let clean = |t: &str| -> String { t.chars().filter(|c| *c == '\n' || !c.is_control()).take(256).collect() };
                let mut clean_text = clean(text);
                let old = sign.get(side_key).and_then(|t| t.get("Text")).and_then(|t| t.as_str()).unwrap_or("");
                if old != clean_text {
                    let mut ev = self.block_event_json("sign", sid, world, pos, bid);
                    ev["side"] = side.into();
                    ev["text"] = clean_text.clone().into();
                    let Some(set) = self.plugins_ask(ev) else {
                        // shows what is really written
                        let pk = protocol::block_actor_data(pos, &sign);
                        if let Some(p) = self.players.get_mut(&sid) {
                            p.out.push(pk);
                        }
                        return Ok(());
                    };
                    if let Some(t) = set.get("text").and_then(|t| t.as_str()) {
                        clean_text = clean(t);
                    }
                }
                let mut side_compound = sign.get(side_key).cloned().unwrap_or_else(Tag::empty_compound);
                side_compound.set("Text", Tag::String(clean_text));
                sign.set(side_key, side_compound);
            }
        }
        self.worlds.worlds[world].set_block_entity(pos, sign.clone(), &self.gd);
        let pk = protocol::block_actor_data(pos, &sign);
        self.tell_world(world, &pk);
        Ok(())
    }

    /// Survival mining must take as long as vanilla says (hardness, tool, tier, Efficiency).
    /// A little faster is tolerated for lag; much faster (instant mining, nukers) is refused.
    fn mining_done(&mut self, sid: SessionId, pos: [i32; 3]) -> bool {
        let Some(p) = self.players.get(&sid) else { return false };
        if p.gamemode == 1 {
            self.guard_break(sid, pos, None);
            return true;
        }
        if p.ext.no_mining == Some(pos) {
            return false;
        }
        let block = self.worlds.worlds[p.world].get_block(pos, &self.gd);
        let held = p.inventory.held_item();
        let Some(needed) = self.gd.break_time(block, held.id, enchant_level(held, ENCHANT_EFFICIENCY)) else {
            return false; // unbreakable
        };
        let needed = needed / p.mining_multiplier();
        // by the clock, or by the ticks of their own game: after a hole in the connection the start and
        // the end of the mining come together
        let elapsed = match p.breaking {
            Some((at, since)) if at == pos => since.elapsed().as_secs_f32().max(p.ext.guard.inputs().wrapping_sub(p.ext.mining_since) as f32 / 20.0),
            _ => 0.0,
        };
        let ok = elapsed + 0.15 >= needed * 0.8;
        if !ok && ceres_net::debug_enabled() {
            println!("[Debug] {sid}: block broken too fast ({elapsed:.2}s of {needed:.2}s) at {pos:?}");
        }
        self.guard_break(sid, pos, (!ok).then_some((elapsed, needed)));
        ok
    }

    /// Every 5 ticks while someone mines: hit particles on the face being mined, the hit sound and
    /// the arm swing (vanilla's punch effects).
    pub(crate) fn tick_punch_effects(&mut self) {
        if self.ticks % 5 != 0 {
            return;
        }
        let miners: Vec<(SessionId, usize, [i32; 3], u8)> = self
            .players
            .iter()
            .filter_map(|(s, p)| p.punching.map(|(pos, face)| (*s, p.world, pos, face)))
            .collect();
        for (sid, world, pos, face) in miners {
            let block = self.worlds.worlds[world].get_block(pos, &self.gd);
            // broken by someone else, or the client never said it stopped
            let lost = |p: &Player, needed: u32| p.breaking.is_none_or(|(at, since)| at != pos || since.elapsed().as_secs_f32() > needed as f32 / 10.0 + 2.0);
            let needed = self.break_ticks(sid, pos);
            if block == self.gd.air_id || self.players.get(&sid).is_some_and(|p| lost(p, needed.unwrap_or(1200))) {
                self.stop_cracks(sid);
                continue;
            }
            let at = [pos[0] as f32, pos[1] as f32, pos[2] as f32];
            let center = [at[0] + 0.5, at[1] + 0.5, at[2] + 0.5];
            let particles = protocol::level_event(level_event::PARTICLE_PUNCH_BLOCK_DOWN + face as i32, at, block);
            self.tell_world(world, &particles);
            let sound = protocol::level_sound_event("hit", center, block);
            self.tell_world(world, &sound);
            self.swing_arm(sid);
        }
    }

    /// Ticks a survival player needs for the block, for the crack animation others see. None: it
    /// does not break.
    fn break_ticks(&mut self, sid: SessionId, pos: [i32; 3]) -> Option<u32> {
        let p = self.players.get(&sid)?;
        let block = self.worlds.worlds[p.world].get_block(pos, &self.gd);
        let held = p.inventory.held_item();
        let secs = self.gd.break_time(block, held.id, enchant_level(held, ENCHANT_EFFICIENCY))? / p.mining_multiplier();
        Some(((secs * 20.0) as u32).max(1))
    }

    pub(crate) fn on_use_item(&mut self, sid: SessionId, u: UseItem) {
        match u.action {
            use_item_action::BREAK_BLOCK => {
                if self.mining_done(sid, u.block_pos) {
                    self.break_block(sid, u.block_pos);
                } else {
                    self.resync(sid, u.block_pos);
                }
            }
            use_item_action::CLICK_BLOCK => {
                self.guard_click(sid, &u);
                if self.item_use_allowed(sid, Some((u.block_pos, u.face))) {
                    self.place_block(sid, u);
                } else {
                    self.resync(sid, u.block_pos);
                }
            }
            use_item_action::CLICK_AIR => {
                if self.item_use_allowed(sid, None) {
                    self.on_click_air(sid);
                }
            }
            3 => self.spear_stab(sid), // use as attack
            _ => {}
        }
    }

    pub(crate) fn on_block_action(&mut self, sid: SessionId, action: i32, pos: [i32; 3], face: i32) {
        let Some(world) = self.players.get(&sid).map(|p| p.world) else { return };
        let fpos = [pos[0] as f32, pos[1] as f32, pos[2] as f32];
        match action {
            block_action::START_BREAK | block_action::CONTINUE_DESTROY_BLOCK => {
                let start = action == block_action::START_BREAK;
                let block = self.worlds.worlds[world].get_block(pos, &self.gd);
                let Some(p) = self.players.get_mut(&sid) else { return };
                // only one block has the cracks of a player
                let moved = p.ext.cracks.is_some_and(|c| c != (pos, world));
                if start {
                    p.ext.no_mining = None;
                }
                let untouched = p.bodiless() || block == self.gd.air_id || p.ext.no_mining == Some(pos);
                if moved || untouched {
                    self.stop_cracks(sid);
                }
                if untouched {
                    return;
                }
                if start {
                    // hitting a note block plays it
                    self.punch_note_block(world, pos);
                    self.punch_holder(sid, pos);
                    if self.any_listener("block_punch") {
                        let mut ev = self.block_event_json("block_punch", sid, world, pos, block);
                        ev["face"] = face.into();
                        if !self.plugins_allow(ev) {
                            if let Some(p) = self.players.get_mut(&sid) {
                                p.ext.no_mining = Some(pos);
                                p.breaking = None;
                            }
                            self.stop_cracks(sid);
                            self.swing_arm(sid);
                            return;
                        }
                    }
                }
                let ticks = self.break_ticks(sid, pos);
                // continuing onto a new block starts its timer
                if let Some(p) = self.players.get_mut(&sid) {
                    if p.breaking.is_none_or(|(at, _)| at != pos) {
                        p.breaking = Some((pos, Instant::now()));
                        p.ext.mining_since = p.ext.guard.inputs();
                    }
                    // hit particles while mining (survival: creative breaks instantly)
                    p.punching = (p.gamemode != 1).then_some((pos, face.clamp(0, 5) as u8));
                    if p.gamemode != 1 && ticks.is_some() {
                        p.ext.cracks = Some((pos, world));
                    }
                }
                self.swing_arm(sid);
                // the cracks: everyone, the miner too (server-authoritative breaking)
                if let Some(ticks) = ticks {
                    let pk = protocol::level_event(level_event::BLOCK_START_BREAK, fpos, (65535 / ticks) as i32);
                    self.tell_world(world, &pk);
                }
            }
            block_action::ABORT_BREAK | block_action::STOP_BREAK => {
                let Some(p) = self.players.get_mut(&sid) else { return };
                // it may come after the start of the next block, which goes on
                let here = p.breaking.is_none_or(|(at, _)| at == pos);
                if here && action == block_action::ABORT_BREAK {
                    p.breaking = None;
                }
                if here {
                    self.stop_cracks(sid);
                }
                let pk = protocol::level_event(level_event::BLOCK_STOP_BREAK, fpos, 0);
                self.tell_world(world, &pk);
            }
            block_action::CREATIVE_PLAYER_DESTROY_BLOCK | block_action::PREDICT_DESTROY_BLOCK => {
                let stop = protocol::level_event(level_event::BLOCK_STOP_BREAK, fpos, 0);
                self.tell_world(world, &stop);
                let creative_only = action == block_action::CREATIVE_PLAYER_DESTROY_BLOCK
                    && self.players.get(&sid).is_some_and(|p| p.gamemode != 1);
                if creative_only || !self.mining_done(sid, pos) {
                    self.resync(sid, pos);
                    return;
                }
                if let Some(p) = self.players.get_mut(&sid).filter(|p| p.breaking.is_none_or(|(at, _)| at == pos)) {
                    p.breaking = None;
                    self.stop_cracks(sid);
                }
                self.break_block(sid, pos);
            }
            _ => {}
        }
    }

    /// Writes changed chunks (and level.dat) of every world to disk, plus player states.
    /// Everything, now: when this returns it is on the disk.
    pub(crate) fn save_worlds(&mut self) {
        self.save_all_players();
        (0..self.worlds.worlds.len()).for_each(|w| self.save_mobs(w));
        self.save_maps(usize::MAX);
        self.disk.flush();
        for w in self.worlds.worlds.iter_mut() {
            match w.save(&self.gd) {
                Ok(0) => {}
                Ok(n) => {
                    if ceres_net::debug_enabled() {
                        println!("[World {}] saved {n} chunk(s)", w.folder);
                    }
                }
                Err(e) => eprintln!("[World {}] save failed: {e}", w.folder),
            }
        }
    }

    /// The saving of every day: all of it once every `SAVE_ROUND` ticks, a little in each tick.
    pub(crate) fn save_some(&mut self) {
        use crate::prof::time;
        const SAVE_ROUND: u64 = 100;
        time("save: players", || self.save_some_players(SAVE_ROUND));
        time("save: maps", || self.save_maps(1));
        for i in 0..self.worlds.worlds.len() {
            // each world starts at a different moment
            let turn = self.ticks + i as u64 * 7;
            if turn % SAVE_ROUND == 0 && self.worlds.worlds[i].is_open() {
                time("save: mobs", || self.save_mobs(i));
            }
            let w = &mut self.worlds.worlds[i];
            if let Err(e) = time("save: worlds", || w.save_some(turn, SAVE_ROUND, &self.gd)) {
                eprintln!("[World {}] save failed: {e}", w.folder);
            }
        }
    }
}

pub(crate) const ENCHANT_EFFICIENCY: i16 = 15;

/// Level of an enchantment on an item (0 when it does not have it).
pub(crate) fn enchant_level(item: &ItemDesc, id: i16) -> u8 {
    use ceres_codec::nbt::{self, Flavor};
    // network extra data: 0xffff, version 1, little-endian NBT
    if item.extra.len() <= 3 || item.extra[0] != 0xff || item.extra[1] != 0xff {
        return 0;
    }
    let Ok((_, tag)) = nbt::read_root(&mut R::new(&item.extra[3..]), Flavor::LittleEndian) else { return 0 };
    tag.get("ench")
        .and_then(|l| l.as_list())
        .and_then(|l| l.iter().find(|e| e.get("id").and_then(|v| v.as_i64()) == Some(id as i64)))
        .and_then(|e| e.get("lvl").and_then(|v| v.as_i64()))
        .unwrap_or(0)
        .clamp(0, 255) as u8
}

/// The block an item places when it has no block of its own name.
fn item_block_alias(item: &str) -> Option<&'static str> {
    Some(match item {
        "minecraft:redstone" => "minecraft:redstone_wire",
        "minecraft:repeater" => "minecraft:unpowered_repeater",
        "minecraft:comparator" => "minecraft:unpowered_comparator",
        "minecraft:string" => "minecraft:tripwire",
        _ => return None,
    })
}

/// Blocks that hold water in Bedrock when placed in it (not full cubes).
pub(crate) fn waterloggable(name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    ["_slab", "_stairs", "fence", "_wall", "glass_pane", "iron_bars", "chest", "_sign", "ladder", "lantern", "chain", "trapdoor", "leaves", "coral", "candle", "sea_pickle", "campfire", "lightning_rod", "grate", "dripleaf", "conduit", "_head", "_skull", "_bars", "scaffolding", "pointed_dripstone", "amethyst_cluster", "_bud", "heavy_core", "decorated_pot", "hanging_roots", "mangrove_roots", "glow_lichen", "sculk_vein", "copper_golem_statue", "shelf", "kelp", "seagrass"]
        .iter()
        .any(|k| n.contains(k))
}

impl Server {
    /// Puts water on (or takes it off) the second layer of a block and tells the players.
    pub(crate) fn set_water_layer(&mut self, world: usize, pos: [i32; 3], water: bool) {
        let id = if water { self.gd.default_block("minecraft:water").unwrap_or(self.gd.air_id) } else { self.gd.air_id };
        if self.worlds.worlds[world].set_block_layer(pos, 1, id, &self.gd) {
            self.tell_world(world, &protocol::update_block_layer(pos, id, 1));
            self.queue_liquid(world, pos);
        }
        // a sea pickle lights up in water and dies out of it
        let block = self.worlds.worlds[world].get_block(pos, &self.gd);
        if self.gd.block_name(block) == "minecraft:sea_pickle" {
            if let Some(n) = self.gd.with_states(block, &[("dead_bit", Tag::Byte((!water) as i8))]) {
                if n != block {
                    self.change_block(world, pos, n);
                }
            }
        }
    }

    /// The water a waterlogged block held, when the block goes.
    pub(crate) fn water_layer(&mut self, world: usize, pos: [i32; 3]) -> bool {
        self.worlds.worlds[world].get_block_layer(pos, 1, &self.gd).is_some_and(|id| self.gd.block_name(id).contains("water"))
    }
}
