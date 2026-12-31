//! Weapons used with the use button and special hits:
//! - crossbow: hold to charge (1.25 s, less with Quick Charge), it stays loaded (the arrow is kept
//!   in the item's `chargedItem`, so everyone sees it loaded), the next use fires it; Multishot
//!   fires three arrows.
//! - trident: hold and let go to throw it (it sticks, can be picked up, comes back with Loyalty);
//!   with Riptide in water or rain the player is launched instead.
//! - mace: a hit after falling 1.5 blocks or more is a smash: extra damage by the height (Density
//!   adds more), no fall damage, whoever stands around is pushed away, Wind Burst throws the
//!   attacker up. Breach goes through part of the armor in any hit.

use super::*;
use ceres_codec::nbt::Tag;
use ceres_protocol::{ItemDesc, window};

const EYE_HEIGHT: f32 = 1.62;
const ENCHANT_RIPTIDE: i16 = 30;
const ENCHANT_MULTISHOT: i16 = 33;
const ENCHANT_PIERCING: i16 = 34;
const ENCHANT_QUICK_CHARGE: i16 = 35;
const ENCHANT_WIND_BURST: i16 = 38;
const ENCHANT_DENSITY: i16 = 39;
pub(crate) const ENCHANT_BREACH: i16 = 40;
/// a mace smashes from this fall on, and heavily above the second
const SMASH_FALL: f32 = 1.5;
const HEAVY_FALL: f32 = 5.0;
/// how far around who took the smash the others are pushed
const SMASH_RADIUS: f32 = 2.5;
/// blocks each level of Wind Burst throws the attacker up
const WIND_BURST_HEIGHT: f32 = 8.0;

/// The sound of a crossbow being pulled or done loading: Quick Charge has its own.
fn crossbow_sound(item: &ItemDesc, loaded: bool) -> &'static str {
    match (blocks::enchant_level(item, ENCHANT_QUICK_CHARGE) > 0, loaded) {
        (false, false) => "crossbow.loading.start",
        (false, true) => "crossbow.loading.end",
        (true, false) => "crossbow.quick_charge.start",
        (true, true) => "crossbow.quick_charge.end",
    }
}

/// Ticks to load a crossbow.
fn crossbow_charge_ticks(item: &ItemDesc) -> u64 {
    let qc = blocks::enchant_level(item, ENCHANT_QUICK_CHARGE) as u64;
    25u64.saturating_sub(5 * qc).max(1)
}

/// Extra damage of a mace hit after falling `fall` blocks, plus Density. `far`: what each block
/// beyond the eighth is worth.
fn mace_bonus(fall: f32, density: u8, far: f32) -> f32 {
    if fall < SMASH_FALL {
        return 0.0;
    }
    let first = fall.min(3.0) * 4.0;
    let second = (fall - 3.0).clamp(0.0, 5.0) * 2.0;
    let rest = (fall - 8.0).max(0.0) * far;
    first + second + rest + 0.5 * density as f32 * fall
}

/// The speed upwards that takes a player `height` blocks up.
fn rise_speed(height: f32) -> f32 {
    let peak = |mut v: f32| {
        let mut y = 0.0;
        while v > 0.0 {
            y += v;
            v = (v - 0.08) * 0.98;
        }
        y
    };
    let (mut low, mut high) = (0.0, 10.0);
    for _ in 0..24 {
        let middle = (low + high) / 2.0;
        if peak(middle) < height { low = middle } else { high = middle }
    }
    high
}

impl Server {
    /// Puts an exact stack (enchantments, damage...) in the player's inventory, dropping what does
    /// not fit.
    pub(crate) fn give_stack(&mut self, sid: SessionId, item: ItemDesc) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let (changed, leftover) = p.inventory.add_item(item.clone(), &self.gd);
        for s in &changed {
            let idx = *s as usize;
            p.out.push(protocol::inventory_slot(window::INVENTORY as u32, idx as u32, &p.inventory.main[idx]));
        }
        if changed.contains(&p.inventory.held_slot) {
            self.broadcast_equipment(sid);
        }
        if leftover > 0 {
            let mut rest = item;
            rest.count = leftover;
            self.drop_from_player(sid, rest);
        }
    }

    fn held_name(&self, sid: SessionId) -> String {
        self.players.get(&sid).and_then(|p| self.gd.items_by_id.get(&p.inventory.held_item().id)).map(|i| i.name.clone()).unwrap_or_default()
    }

    /// Replaces the held item and tells the player and everyone around.
    fn set_held(&mut self, sid: SessionId, item: ItemDesc) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let slot = (p.inventory.held_slot as usize).min(8);
        p.inventory.set_main(slot, item);
        p.out.push(protocol::inventory_slot(window::INVENTORY as u32, slot as u32, &p.inventory.main[slot]));
        self.broadcast_equipment(sid);
    }

    /// Use button in the air with a weapon. True when it was one.
    pub(crate) fn weapon_click_air(&mut self, sid: SessionId) -> bool {
        let name = self.held_name(sid);
        let ticks = self.ticks;
        match name.as_str() {
            "minecraft:crossbow" => {
                let Some(p) = self.players.get(&sid) else { return true };
                if p.dead || p.bodiless() {
                    return true;
                }
                let held = p.inventory.held_item().clone();
                if durability::item_field(&held, "chargedItem").is_some() {
                    self.fire_crossbow(sid, held);
                } else if !self.has_ammo(sid, true) {
                    // nothing to load: the client does not start either
                } else if let Some(p) = self.players.get_mut(&sid) {
                    if p.bow_since.is_none() {
                        p.bow_since = Some(ticks);
                        let at = p.pos;
                        let world = p.world;
                        self.tell_world(world, &protocol::level_sound_event(crossbow_sound(&held, false), at, -1));
                    }
                }
                true
            }
            n if n.ends_with("_spear") => {
                // held: a charge (see tick_spear_charges)
                if let Some(p) = self.players.get_mut(&sid) {
                    if !p.dead && !p.bodiless() && p.bow_since.is_none() {
                        p.bow_since = Some(ticks);
                    }
                }
                true
            }
            "minecraft:trident" => {
                if let Some(p) = self.players.get_mut(&sid) {
                    if !p.dead && !p.bodiless() && p.bow_since.is_none() {
                        p.bow_since = Some(ticks);
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// The use button was let go. True when a weapon handled it.
    pub(crate) fn weapon_release(&mut self, sid: SessionId) -> bool {
        let name = self.held_name(sid);
        if name.ends_with("_spear") {
            if let Some(p) = self.players.get_mut(&sid) {
                p.bow_since = None;
            }
            return true;
        }
        if name != "minecraft:crossbow" && name != "minecraft:trident" {
            return false;
        }
        let ticks = self.ticks;
        let Some(p) = self.players.get_mut(&sid) else { return true };
        let Some(since) = p.bow_since.take() else { return true };
        let held = p.inventory.held_item().clone();
        let held_for = ticks.saturating_sub(since);
        if name == "minecraft:crossbow" {
            if held_for >= crossbow_charge_ticks(&held) {
                self.load_crossbow(sid, held);
            }
        } else if held_for >= 5 {
            self.throw_trident(sid, held, held_for);
        }
        true
    }

    fn load_crossbow(&mut self, sid: SessionId, mut crossbow: ItemDesc) {
        let Some(p) = self.players.get(&sid) else { return };
        let creative = p.gamemode == 1;
        // a rocket in the other hand is loaded before arrows
        let off_rocket = self.gd.items_by_id.get(&p.inventory.offhand.id).is_some_and(|i| i.name == "minecraft:firework_rocket") && !p.inventory.offhand.is_empty();
        if off_rocket {
            let rocket = p.inventory.offhand.clone();
            let (world, at) = (p.world, p.pos);
            let mut fields = vec![
                ("Name".into(), Tag::String("minecraft:firework_rocket".into())),
                ("Count".into(), Tag::Byte(1)),
                ("Damage".into(), Tag::Short(0)),
                ("WasPickedUp".into(), Tag::Byte(0)),
            ];
            if let Some(fw) = durability::item_field(&rocket, "Fireworks") {
                fields.push(("tag".into(), Tag::Compound(vec![("Fireworks".into(), fw)])));
            }
            if !creative {
                let Some(p) = self.players.get_mut(&sid) else { return };
                p.inventory.offhand.count -= 1;
                if p.inventory.offhand.count == 0 {
                    p.inventory.offhand = ItemDesc::default();
                }
                self.broadcast_equipment(sid);
            }
            durability::set_item_field(&mut crossbow, "chargedItem", Some(Tag::Compound(fields)));
            let sound = crossbow_sound(&crossbow, true);
            self.set_held(sid, crossbow);
            self.tell_world(world, &protocol::level_sound_event(sound, at, -1));
            return;
        }
        let arrow_slot = p.inventory.main.iter().position(|it| !it.is_empty() && self.gd.items_by_id.get(&it.id).is_some_and(|i| i.name == "minecraft:arrow"));
        let off_arrow = self.gd.items_by_id.get(&p.inventory.offhand.id).is_some_and(|i| i.name == "minecraft:arrow") && !p.inventory.offhand.is_empty();
        if !creative && arrow_slot.is_none() && !off_arrow {
            return;
        }
        let (world, at) = (p.world, p.pos);
        if !creative {
            let Some(p) = self.players.get_mut(&sid) else { return };
            if off_arrow {
                p.inventory.offhand.count -= 1;
                if p.inventory.offhand.count == 0 {
                    p.inventory.offhand = ItemDesc::default();
                }
                self.broadcast_equipment(sid);
            } else if let Some(slot) = arrow_slot {
                let mut rest = p.inventory.main[slot].clone();
                rest.count -= 1;
                p.inventory.set_main(slot, if rest.count == 0 { ItemDesc::default() } else { rest });
                p.out.push(protocol::inventory_slot(window::INVENTORY as u32, slot as u32, &p.inventory.main[slot]));
            }
        }
        let charged = Tag::Compound(vec![
            ("Name".into(), Tag::String("minecraft:arrow".into())),
            ("Count".into(), Tag::Byte(1)),
            ("Damage".into(), Tag::Short(0)),
            ("WasPickedUp".into(), Tag::Byte(0)),
        ]);
        durability::set_item_field(&mut crossbow, "chargedItem", Some(charged));
        let sound = crossbow_sound(&crossbow, true);
        self.set_held(sid, crossbow);
        self.tell_world(world, &protocol::level_sound_event(sound, at, -1));
    }

    fn fire_crossbow(&mut self, sid: SessionId, mut crossbow: ItemDesc) {
        if !self.may_launch(sid, "arrow") {
            return;
        }
        let Some(p) = self.players.get(&sid) else { return };
        let (world, at, creative) = (p.world, p.pos, p.gamemode == 1);
        let multishot = blocks::enchant_level(&crossbow, ENCHANT_MULTISHOT) > 0;
        let charged = durability::item_field(&crossbow, "chargedItem");
        let rocket = charged.as_ref().and_then(|c| c.get("Name")).and_then(|n| n.as_str()) == Some("minecraft:firework_rocket");
        if rocket {
            let data = charged
                .as_ref()
                .and_then(|c| c.get("tag"))
                .and_then(|t| t.get("Fireworks"))
                .cloned()
                .unwrap_or_else(|| Tag::Compound(vec![("Explosions".into(), Tag::List(10, Vec::new())), ("Flight".into(), Tag::Byte(1))]));
            self.shoot_firework(sid, data.clone(), 0.0);
            if multishot {
                self.shoot_firework(sid, data.clone(), -10.0);
                self.shoot_firework(sid, data, 10.0);
            }
        } else {
            let pierce = blocks::enchant_level(&crossbow, ENCHANT_PIERCING);
            self.launch_rot(sid, projectiles::Kind::Arrow, 3.15, 0.0, 0, 0, !creative, 0, None);
            self.set_last_pierce(pierce);
            if multishot {
                self.launch_rot(sid, projectiles::Kind::Arrow, 3.15, -10.0, 0, 0, false, 0, None);
                self.set_last_pierce(pierce);
                self.launch_rot(sid, projectiles::Kind::Arrow, 3.15, 10.0, 0, 0, false, 0, None);
                self.set_last_pierce(pierce);
            }
        }
        durability::set_item_field(&mut crossbow, "chargedItem", None);
        self.set_held(sid, crossbow);
        self.tell_world(world, &protocol::level_sound_event("crossbow.shoot", at, -1));
        if !creative {
            self.wear_held(sid, if rocket { 3 } else if multishot { 3 } else { 1 });
        }
    }

    /// Throw force grows with the time held, as PowerNukkitX's ItemTrident: min((p^2+2p)/3, 1) * 2.5.
    fn throw_trident(&mut self, sid: SessionId, trident: ItemDesc, held_for: u64) {
        let secs = held_for as f32 / 20.0;
        let force = ((secs * secs + secs * 2.0) / 3.0).min(1.0) * 2.5;
        if force < 0.1 {
            return;
        }
        let Some(p) = self.players.get(&sid) else { return };
        let (world, pos, rot, creative, eid) = (p.world, p.pos, p.rot, p.gamemode == 1, p.entity_id);
        let riptide = blocks::enchant_level(&trident, ENCHANT_RIPTIDE);
        if riptide > 0 {
            // only in water or in the rain under the open sky
            let feet = [pos[0].floor() as i32, (pos[1] - EYE_HEIGHT).floor() as i32, pos[2].floor() as i32];
            let block = self.worlds.worlds[world].get_block(feet, &self.gd);
            let in_water = self.gd.block_name(block).contains("water");
            let rain_on = self.raining(world) && (feet[1] + 2..feet[1] + 64).all(|y| !self.gd.is_solid(self.worlds.worlds[world].get_block([feet[0], y, feet[2]], &self.gd)));
            if !(in_water || rain_on) {
                return;
            }
            let (pitch, yaw) = (rot[0].to_radians(), rot[1].to_radians());
            let dir = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
            let f = 3.0 * (1.0 + riptide as f32) / 4.0;
            let mot = protocol::set_actor_motion(eid, [dir[0] * f, dir[1] * f + 0.2, dir[2] * f]);
            let now = self.ticks;
            if let Some(p) = self.players.get_mut(&sid) {
                p.out.push(mot.clone());
                p.fall_start_y = None;
                p.ext.spin_until = now + 20;
            }
            self.tell_watchers(sid, &mot);
            let sound = format!("item.trident.riptide_{}", riptide.clamp(1, 3));
            self.tell_world(world, &protocol::level_sound_event(&sound, pos, -1));
            if !creative {
                self.wear_held(sid, 1);
            }
            return;
        }
        if !self.may_launch(sid, "trident") {
            return;
        }
        let mut thrown = trident.clone();
        thrown.count = 1;
        thrown.stack_id = 0;
        if !creative {
            durability::wear_item(&mut thrown, 1, &self.gd);
            self.set_held(sid, ItemDesc::default());
        }
        self.launch_rot(sid, projectiles::Kind::Trident, force, 0.0, 0, 0, !creative, 0, Some(thrown));
    }

    /// Mace smash after a hit landed on the entity `victim`, with the feet at `at`: the fall is used
    /// up, who stands around is pushed away, Wind Burst throws the attacker up. `fall` is how far
    /// the attacker had fallen.
    pub(crate) fn mace_smash_effects(&mut self, sid: SessionId, victim: i64, at: [f32; 3], fall: f32) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let (world, eid, feet_y) = (p.world, p.entity_id, p.feet()[1]);
        let wind = blocks::enchant_level(p.inventory.held_item(), ENCHANT_WIND_BURST);
        p.fall_start_y = Some(feet_y); // the fall that made the smash does not hurt
        let under = [at[0], at[1] - 0.05, at[2]].map(|v| v.floor() as i32);
        let grounded = self.worlds.worlds[world].is_loaded(under) && {
            let id = self.worlds.worlds[world].get_block(under, &self.gd);
            self.gd.is_solid(id)
        };
        let heavy = fall > HEAVY_FALL;
        let sound = match (grounded, heavy) {
            (false, _) => "mace.smash_air",
            (true, true) => "mace.heavy_smash_ground",
            (true, false) => "mace.smash_ground",
        };
        self.tell_world(world, &protocol::level_sound_event(sound, at, -1));
        // the wind of it, and the dust only when there is ground
        let middle = [at[0], at[1] + 1.0, at[2]];
        self.tell_world(world, &protocol::spawn_particle("minecraft:smash_ground_particle_center", middle, None, None));
        if grounded {
            self.tell_world(world, &protocol::spawn_particle("minecraft:smash_ground_particle", middle, None, None));
        }
        // (who took the hit keeps the push of the hit)
        let [side, up] = self.rules(world).push_of(Pusher::Mace).unwrap_or([if heavy { 0.6 } else { 0.4 }, 0.4]);
        for e in self.entities_near(world, at, SMASH_RADIUS, Some(victim)) {
            let Some(feet) = self.subj(e).map(|s| s.feet()) else { continue };
            let d = [feet[0] - at[0], feet[1] - at[1], feet[2] - at[2]];
            if d.iter().map(|v| v * v).sum::<f32>() > SMASH_RADIUS * SMASH_RADIUS {
                continue;
            }
            let flat = d[0].hypot(d[2]);
            let (x, z) = if flat > 1e-3 { (d[0] / flat, d[2] / flat) } else { (1.0, 0.0) };
            let push = [x * side, up, z * side];
            match e {
                mobs::Ent::Player(o) => {
                    let Some(q) = self.players.get_mut(&o).filter(|q| o != sid && q.entity_id != victim) else { continue };
                    let pk = protocol::set_actor_motion(q.entity_id, push);
                    self.tell_both(o, &pk);
                }
                mobs::Ent::Mob(m) => {
                    self.with_mob(m, |_, m| m.motion = push);
                }
            }
        }
        if wind > 0 {
            // it only goes up: the sideways part of the rule is not used
            let up = self.rules(world).push_of(Pusher::WindBurst).map_or_else(|| rise_speed(WIND_BURST_HEIGHT * wind as f32), |p| p[1]);
            self.soften_fall(sid, feet_y);
            self.tell_both(sid, &protocol::set_actor_motion(eid, [0.0, up, 0.0]));
            self.tell_world(world, &protocol::level_sound_event("wind_charge.burst", at, -1));
        }
    }

    /// Holding a mace after a fall that makes a smash: how far, and the damage it adds.
    pub(crate) fn mace_fall(&self, sid: SessionId) -> Option<(f32, f32)> {
        let p = self.players.get(&sid)?;
        let held = p.inventory.held_item();
        if self.gd.items_by_id.get(&held.id)?.name != "minecraft:mace" || p.flying {
            return None;
        }
        let fall = p.fall_start_y? - p.feet()[1];
        let far = self.rules(p.world).mace_far_damage;
        (fall >= SMASH_FALL).then(|| (fall, mace_bonus(fall, blocks::enchant_level(held, ENCHANT_DENSITY), far)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mace_curve() {
        assert_eq!(mace_bonus(1.0, 0, 1.0), 0.0);
        assert_eq!(mace_bonus(3.0, 0, 1.0), 12.0);
        assert_eq!(mace_bonus(8.0, 0, 1.0), 22.0);
        assert_eq!(mace_bonus(10.0, 0, 1.0), 24.0);
        assert_eq!(mace_bonus(10.0, 0, 0.5), 23.0);
        assert_eq!(mace_bonus(4.0, 2, 1.0), 14.0 + 4.0);
    }

    #[test]
    fn a_jump_reaches_the_height_asked() {
        // 0.42 is the jump of the game: 1.25 blocks
        assert!((rise_speed(1.2522) - 0.42).abs() < 0.001, "{}", rise_speed(1.2522));
        assert!(rise_speed(16.0) > rise_speed(8.0) && rise_speed(8.0) > 1.0);
    }
}

impl Server {
    /// Spear charge (as PowerNukkitX's ItemSpear.whileUsing, LGPL-3.0): while the use button
    /// is held and the player moves at least 0.13 blocks a tick, every 5 ticks the spear hits
    /// the closest living thing in front for 1.5 times its damage plus 3 per block of speed.
    pub(crate) fn tick_spear_charges(&mut self) {
        let users: Vec<(SessionId, [f32; 3], [f32; 3], usize, String)> = self
            .players
            .iter()
            .filter(|(_, p)| p.bow_since.is_some() && !p.dead)
            .filter_map(|(s, p)| {
                let name = self.gd.items_by_id.get(&p.inventory.held_item().id)?.name.clone();
                name.ends_with("_spear").then(|| (*s, p.pos, p.rot, p.world, name))
            })
            .collect();
        self.spear_prev.retain(|s, _| users.iter().any(|u| u.0 == *s));
        for (sid, pos, rot, world, name) in users {
            let prev = self.spear_prev.insert(sid, pos).unwrap_or(pos);
            let speed = ((pos[0] - prev[0]).powi(2) + (pos[1] - prev[1]).powi(2) + (pos[2] - prev[2]).powi(2)).sqrt();
            if self.ticks % 5 != 0 || speed < 0.13 {
                continue;
            }
            let (pitch, yaw) = (rot[0].to_radians(), rot[1].to_radians());
            let dir = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
            let feet = [pos[0], pos[1] - EYE_HEIGHT, pos[2]];
            let center = [feet[0] + dir[0] * 1.5, feet[1] + 0.9 + dir[1] * 1.5, feet[2] + dir[2] * 1.5];
            let target = self
                .entities_near(world, center, 2.0, None)
                .into_iter()
                .filter(|e| *e != mobs::Ent::Player(sid))
                .filter_map(|e| self.subj(e).map(|s| (e, mobs::filters_dist(s.feet(), feet))))
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let Some((target, _)) = target else { continue };
            let base = combat::item_damage_of(&name);
            let dmg = base * 1.5 + speed * 3.0;
            let kb = [dir[0] * 0.5, 0.3, dir[2] * 0.5];
            if !self.spear_hit(sid, target, dmg, kb) {
                continue;
            }
            let snd = format!("{}.attack_hit", name.trim_start_matches("minecraft:"));
            self.tell_world(world, &protocol::level_sound_event(&snd, pos, -1));
        }
    }
}

/// Lunge enchantment id (minecraft:lunge).
const LUNGE: i16 = 41;

impl Server {
    /// A spear stab (UseItem "use as attack", logic of PowerNukkitX's ItemSpear.onSpearStab,
    /// LGPL-3.0): the Lunge enchantment first pushes the player forward (0.5 + 0.4 per level,
    /// costing 4 exhaustion per level; not in water, and not under 6 hunger in survival); then,
    /// sprinting or riding, the spear hits the best target within 5 blocks in a narrow cone in
    /// front for its damage + 1.5 per Lunge level.
    pub(crate) fn spear_stab(&mut self, sid: SessionId) {
        let Some(p) = self.players.get(&sid) else { return };
        if p.dead || p.bodiless() {
            return;
        }
        let held = p.inventory.held_item().clone();
        let Some(name) = self.gd.items_by_id.get(&held.id).map(|i| i.name.clone()) else { return };
        if !name.ends_with("_spear") {
            return;
        }
        let (pos, rot, world, gm, hunger, eid) = (p.pos, p.rot, p.world, p.gamemode, p.hunger, p.entity_id);
        let moving = p.actor_state.sprinting || p.riding.is_some();
        let riding = p.riding;
        if self.on_cooldown(sid, &name) {
            return;
        }
        self.start_cooldown(sid, &name, "spear", 20);
        let level = super::blocks::enchant_level(&held, LUNGE) as f32;
        let feet = [pos[0].floor() as i32, (pos[1] - EYE_HEIGHT).floor() as i32, pos[2].floor() as i32];
        let wet = self.liquid_at(world, feet).is_some() || self.liquid_at(world, [feet[0], feet[1] + 1, feet[2]]).is_some();
        let yaw = rot[1].to_radians();
        if level > 0.0 && !wet && !((gm == 0 || gm == 2) && hunger < 6.0) {
            let k = 0.5 + level * 0.4;
            let push = [-yaw.sin() * k, 0.0, yaw.cos() * k];
            if let Some(p) = self.players.get_mut(&sid) {
                p.out.push(protocol::set_actor_motion(eid, push));
            }
            self.exhaust(sid, 4.0 * level);
            let snd = format!("item.enchant.lunge{}", (level as u32).clamp(1, 3));
            self.tell_world(world, &protocol::level_sound_event(&snd, pos, -1));
        }
        let short = name.trim_start_matches("minecraft:");
        if !moving {
            self.tell_world(world, &protocol::level_sound_event(&format!("item.{short}.attack_miss"), pos, -1));
            return;
        }
        let pitch = rot[0].to_radians();
        let dir = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
        let min_dot = if riding.is_some() { 0.75 } else { 0.866 };
        let mut best: Option<(mobs::Ent, f32, [f32; 3])> = None;
        for e in self.entities_near(world, pos, 6.0, None) {
            if e == mobs::Ent::Player(sid) || riding.is_some_and(|v| e == mobs::Ent::Mob(v)) {
                continue;
            }
            let Some(s) = self.subj(e) else { continue };
            let f = s.feet();
            let h = match e {
                mobs::Ent::Player(_) => 1.8,
                mobs::Ent::Mob(m) => self.mobs.iter().find(|x| x.entity_id == m).map_or(1.0, |x| x.t.height),
            };
            let t = [f[0], f[1] + h * 0.5, f[2]];
            let d = [t[0] - pos[0], t[1] - pos[1], t[2] - pos[2]];
            let dist = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if dist > 5.0 || dist < 1e-3 {
                continue;
            }
            let dot = (d[0] * dir[0] + d[1] * dir[1] + d[2] * dir[2]) / dist;
            if dot < min_dot {
                continue;
            }
            let score = dot - dist / 5.0 * 0.1;
            if best.as_ref().is_none_or(|b| score > b.1) {
                best = Some((e, score, f));
            }
        }
        let Some((target, _, _)) = best else {
            self.tell_world(world, &protocol::level_sound_event(&format!("item.{short}.attack_miss"), pos, -1));
            return;
        };
        let dmg = combat::item_damage_of(&name) + level * 1.5;
        let kb = match self.rules(world).push_of(Pusher::Spear) {
            Some(_) => self.rules(world).push(Pusher::Spear, [dir[0], dir[2]], [0.0; 2]),
            None => [dir[0] * 0.4, 0.3, dir[2] * 0.4],
        };
        if !self.spear_hit(sid, target, dmg, kb) {
            return;
        }
        if gm != 1 {
            self.wear_held(sid, 1);
        }
        self.tell_world(world, &protocol::level_sound_event(&format!("item.{short}.attack_hit"), pos, -1));
    }
}

impl Server {
    /// A spear hit, through the same gates as a melee attack: mobs via `attack_mob` (world,
    /// reach, `minecraft:cannot_be_attacked`), players only with PvP on, both alive in the same
    /// world, not in creative/spectator, allowed by plugins ("attack") and not blocked by a shield.
    /// True when the hit went through.
    fn spear_hit(&mut self, sid: SessionId, target: mobs::Ent, dmg: f32, kb: [f32; 3]) -> bool {
        match target {
            mobs::Ent::Mob(eid) => self.attack_mob(sid, eid, dmg),
            mobs::Ent::Player(o) => {
                if !self.rules_of(sid).pvp || o == sid {
                    return false;
                }
                let (Some(att), Some(vic)) = (self.players.get(&sid), self.players.get(&o)) else { return false };
                if att.dead || vic.dead || att.world != vic.world || att.bodiless() || vic.gamemode == 1 || vic.bodiless() {
                    return false;
                }
                let (attacker, victim, attacker_pos) = (att.name.clone(), vic.name.clone(), att.pos);
                if !self.plugins_allow(serde_json::json!({"event": "attack", "player": attacker, "target": victim})) {
                    return false;
                }
                if self.shield_blocks(o, attacker_pos, dmg, false) {
                    return false;
                }
                self.damage_player(o, dmg, &format!("§c{victim} foi atravessado por {attacker}"), false, Some(kb), combat::Source::by("attack", sid))
            }
        }
    }
}
