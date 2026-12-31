//! Health, PvP combat (weapon damage, armor reduction, knockback, hurt flash), fall/void damage,
//! death and respawn.

use super::*;
use ceres_protocol::{ItemDesc, actor_event, respawn_state};

const EYE_HEIGHT: f32 = 1.62;

/// Damage of a weapon in the hand (the fist included).
pub(crate) fn item_damage_of(name: &str) -> f32 {
    item_attack_damage(name)
}

fn item_attack_damage(name: &str) -> f32 {
    if let Some(m) = ceres_world::mods::item(name) {
        return m.damage.unwrap_or(1.0);
    }
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        "wooden_sword" | "golden_sword" => 5.0,
        "stone_sword" | "copper_sword" => 6.0,
        "iron_sword" => 7.0,
        "diamond_sword" => 8.0,
        "netherite_sword" => 9.0,
        "trident" => 9.0,
        "mace" => 6.0,
        "wooden_axe" | "golden_axe" => 4.0,
        "stone_axe" | "copper_axe" => 5.0,
        "iron_axe" => 6.0,
        "diamond_axe" => 7.0,
        "netherite_axe" => 8.0,
        "wooden_pickaxe" | "golden_pickaxe" => 3.0,
        "stone_pickaxe" | "copper_pickaxe" => 4.0,
        "iron_pickaxe" => 5.0,
        "diamond_pickaxe" => 6.0,
        "netherite_pickaxe" => 7.0,
        "wooden_shovel" | "golden_shovel" => 2.0,
        "stone_shovel" | "copper_shovel" => 3.0,
        "iron_shovel" => 4.0,
        "diamond_shovel" => 5.0,
        "netherite_shovel" => 6.0,
        "wooden_hoe" | "golden_hoe" => 3.0,
        "stone_hoe" | "copper_hoe" => 4.0,
        "iron_hoe" => 5.0,
        "diamond_hoe" => 6.0,
        "netherite_hoe" => 7.0,
        // item_components.nbt: minecraft:damage 1/2/2/3/1/4/5, plus the fist
        "wooden_spear" | "golden_spear" => 2.0,
        "stone_spear" | "copper_spear" => 3.0,
        "iron_spear" => 4.0,
        "diamond_spear" => 5.0,
        "netherite_spear" => 6.0,
        _ => 1.0,
    }
}

/// What hurt a player.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Source {
    /// "attack", "projectile", "explosion", "fall", "void", "fire", "lava", "drowning", "suffocation",
    /// "magic", "poison", "wither", "starvation", "lightning", "mob", "command", "plugin"...
    pub cause: &'static str,
    pub attacker: Option<SessionId>,
    pub projectile: Option<&'static str>,
    /// entity id of the mob (or plugin entity) behind it
    pub entity: Option<i64>,
    /// what the weapon alone does, when enchantments and a critical hit are in the damage too
    pub base: Option<f32>,
    /// does not kill: the hit that would is not taken, and [`Ext::spared`] says so
    pub spare: bool,
    /// pushes inside the delay too, in worlds of `loose_hits`
    pub loose: bool,
    /// level of Breach: how much of the armor it goes through
    pub breach: u8,
}

impl Source {
    pub(crate) fn of(cause: &'static str) -> Source {
        Source { cause, attacker: None, projectile: None, entity: None, base: None, spare: false, loose: false, breach: 0 }
    }
    pub(crate) fn by(cause: &'static str, attacker: SessionId) -> Source {
        Source { attacker: Some(attacker), ..Source::of(cause) }
    }
    pub(crate) fn shot(projectile: &'static str, attacker: SessionId) -> Source {
        Source { attacker: Some(attacker), projectile: Some(projectile), loose: projectile != "ender_pearl", ..Source::of("projectile") }
    }
    pub(crate) fn mob(cause: &'static str, entity: i64) -> Source {
        Source { entity: Some(entity), ..Source::of(cause) }
    }
}

/// What a hit is worth, before the armor of who takes it.
struct Blow {
    /// the weapon alone
    base: f32,
    damage: f32,
    critical: bool,
    /// it shows the sparks of an enchanted weapon
    magic: bool,
    push: f32,
    /// what the enchantment Knockback pushes by itself
    extra: f32,
    up: f32,
    /// level of Fire Aspect
    fire: u32,
    breach: u8,
}

/// [x, y, z] of a JSON array.
pub(crate) fn json_vec3(v: &serde_json::Value) -> Option<[f32; 3]> {
    let a = v.as_array().filter(|a| a.len() == 3)?;
    let mut out = [0.0; 3];
    for (o, v) in out.iter_mut().zip(a) {
        *o = v.as_f64().filter(|v| v.is_finite() && v.abs() < 3.0e7)? as f32;
    }
    Some(out)
}

/// ticks somebody thrown up by the wind has to leave the ground
const SOFT_FALL_WAIT: u64 = 20;
const ENCHANT_PROTECTION: i16 = 0;
const ENCHANT_FIRE_PROTECTION: i16 = 1;
const ENCHANT_BLAST_PROTECTION: i16 = 3;
const ENCHANT_PROJECTILE_PROTECTION: i16 = 4;
const ENCHANT_FIRE_ASPECT: i16 = 13;
const ENCHANT_FEATHER_FALLING: i16 = 2;
const ENCHANT_SHARPNESS: i16 = 9;
const ENCHANT_KNOCKBACK: i16 = 12;
/// the part of the armor each level of Breach goes through
const BREACH: f32 = 0.15;

/// The enchantment made against this kind of damage, if there is one: it counts twice what Protection does.
fn special_protection(src: &Source) -> Option<i16> {
    match src.cause {
        "projectile" => Some(ENCHANT_PROJECTILE_PROTECTION),
        "explosion" => Some(ENCHANT_BLAST_PROTECTION),
        "fire" | "lava" => Some(ENCHANT_FIRE_PROTECTION),
        "fall" => Some(ENCHANT_FEATHER_FALLING),
        _ => None,
    }
}

/// The share of the damage the Protection enchantments take away as Java 1.8 counted it: each piece by
/// the square of its level, and a throw of dice on the total.
fn classic_protection(armor: &[ItemDesc; 4], src: &Source) -> f32 {
    // the weight of each one, in twelfths of (6 + level squared)
    let special = special_protection(src).map(|e| {
        let weight = match e {
            ENCHANT_FIRE_PROTECTION => 5,
            ENCHANT_FEATHER_FALLING => 10,
            _ => 6,
        };
        (e, weight)
    });
    let mut points = 0;
    for piece in armor.iter().filter(|a| !a.is_empty()) {
        for (enchant, weight) in [Some((ENCHANT_PROTECTION, 3)), special].into_iter().flatten() {
            let level = blocks::enchant_level(piece, enchant) as u32;
            if level > 0 {
                points += (6 + level * level) * weight / 12;
            }
        }
    }
    let dice = (50 + rand::random::<u32>() % 51) as f32 / 100.0;
    (points.min(25) as f32 * dice).ceil().min(20.0) * 0.04
}

/// Enchantment protection points of the armor worn: sum of level x weight, at most 20.
fn armor_enchant_points(armor: &[ItemDesc; 4], weights: &[(i16, u32)]) -> u32 {
    let mut total = 0;
    for piece in armor.iter().filter(|a| !a.is_empty()) {
        for (id, weight) in weights {
            total += blocks::enchant_level(piece, *id) as u32 * weight;
        }
    }
    total.min(20)
}

fn armor_defense_points(name: &str) -> i32 {
    if let Some(a) = ceres_world::mods::item(name).and_then(|m| m.armor.as_ref()) {
        return a.points;
    }
    match name.strip_prefix("minecraft:").unwrap_or(name) {
        "leather_helmet" | "leather_boots" | "golden_boots" | "chainmail_boots" => 1,
        "leather_leggings" | "golden_helmet" | "chainmail_helmet" | "iron_helmet" | "iron_boots" | "turtle_helmet" => 2,
        "leather_chestplate" | "golden_leggings" | "diamond_helmet" | "diamond_boots" | "netherite_helmet"
        | "netherite_boots" => 3,
        "chainmail_leggings" => 4,
        "golden_chestplate" | "chainmail_chestplate" | "iron_leggings" => 5,
        "iron_chestplate" | "diamond_leggings" | "netherite_leggings" => 6,
        "diamond_chestplate" | "netherite_chestplate" => 8,
        _ => 0,
    }
}

impl Server {
    fn armor_reduction(&self, armor: &[ItemDesc; 4]) -> f32 {
        let mut pts = 0;
        for a in armor {
            if !a.is_empty() {
                if let Some(info) = self.gd.items_by_id.get(&a.id) {
                    pts += armor_defense_points(&info.name);
                }
            }
        }
        (pts.min(20) as f32) * 0.04 // up to 80% damage reduction
    }

    pub(crate) fn respawn_destination(&mut self, sid: SessionId) -> (usize, [f32; 3]) {
        if let Some((wi, sp)) = self.players.get(&sid).and_then(|p| p.spawn_point) {
            if wi < self.worlds.worlds.len() {
                return (wi, [sp[0] as f32 + 0.5, sp[1] as f32, sp[2] as f32 + 0.5]);
            }
        }
        let wi = self.players.get(&sid).map(|p| p.world).unwrap_or(self.worlds.default);
        let sp = self.worlds.worlds[wi].safe_spawn(&self.gd);
        (wi, [sp[0] as f32 + 0.5, sp[1] as f32, sp[2] as f32 + 0.5])
    }

    /// Deals `raw_damage` to `sid`. Returns true if the damage landed.
    pub(crate) fn damage_player(
        &mut self,
        sid: SessionId,
        mut raw_damage: f32,
        death_msg: &str,
        bypass_armor: bool,
        mut knockback: Option<[f32; 3]>,
        src: Source,
    ) -> bool {
        let Some(p) = self.players.get(&sid) else { return false };
        if p.state != State::Spawned || p.dead {
            return false;
        }
        let base = src.base.unwrap_or(raw_damage);
        // still hurt by the last hit: only a stronger one gets through, for the difference
        let inside = p.hurt_cooldown > 0;
        if inside {
            let rules = self.rules(p.world);
            let loose = rules.classic_combat && rules.loose_hits && src.loose;
            if rules.classic_combat && base > p.ext.last_hit {
                raw_damage -= p.ext.last_hit;
            } else if loose {
                raw_damage = 0.0;
            } else {
                return false;
            }
            knockback = knockback.filter(|_| loose);
        }
        // peaceful only removes monsters and hunger: players still hurt each other (vanilla)
        if !bypass_armor && (p.gamemode == 1 || p.bodiless()) || p.ext.ghost && src.cause != "void" {
            return false;
        }
        let rules = *self.rules(p.world);
        let forbidden = match src.cause {
            "fall" => !rules.fall_damage,
            "fire" | "lava" => !rules.fire_damage,
            "drowning" => !rules.drowning,
            _ => src.attacker.is_some_and(|a| a != sid) && !rules.pvp,
        };
        if forbidden {
            return false;
        }
        let mut harmless = false;
        if self.plugins.list.iter().any(|q| q.enabled) {
            let attacker = src.attacker.and_then(|a| self.players.get(&a)).map(|a| a.name.clone());
            let final_damage = self.reduced_damage(p, raw_damage, bypass_armor, &src);
            let ev = serde_json::json!({
                "event": "damage", "player": p.name, "amount": raw_damage, "final": final_damage, "cause": src.cause,
                "attacker": attacker, "projectile": src.projectile, "entity": src.entity,
                "health": p.health + p.absorption, "knockback": knockback,
            });
            let Some(set) = self.plugins_ask(ev) else { return false };
            if let Some(v) = set.get("amount").and_then(|v| v.as_f64()).filter(|v| v.is_finite()) {
                raw_damage = v.max(0.0) as f32;
            }
            harmless = set.get("harmless").is_some_and(|v| v == true);
            if let Some(v) = set.get("knockback").filter(|_| !inside || src.loose) {
                knockback = json_vec3(v);
            }
        }
        let Some(p) = self.players.get(&sid).filter(|p| !p.dead) else { return false };
        let mut dmg = self.reduced_damage(p, raw_damage, bypass_armor, &src);
        let tick = self.ticks;
        let p = self.players.get_mut(&sid).unwrap();
        if let Some(a) = src.attacker.filter(|a| *a != sid) {
            p.ext.last_attacker = Some((a, tick));
        }
        if rules.classic_combat {
            p.ext.last_hit = base;
        }
        // a hit that does no damage (snowball) only pushes: no invulnerability frames, no hunger
        if raw_damage <= 0.0 {
            let eid = p.entity_id;
            if rules.classic_combat && !inside {
                p.hurt_cooldown = rules.hit_delay;
                self.tell_both(sid, &protocol::actor_event(eid, actor_event::HURT_ANIMATION, 0));
            }
            let Some(p) = self.players.get_mut(&sid) else { return true };
            if let Some(kb) = knockback {
                let mot_pk = protocol::set_actor_motion(eid, kb);
                p.out.push(mot_pk.clone());
                self.tell_watchers(sid, &mot_pk);
            }
            return true;
        }
        if harmless {
            dmg = 0.0;
        }
        // the plugin decides what dying is
        if src.spare && p.health + p.absorption - dmg <= 0.0 {
            let saved = self.try_totem(sid);
            if let Some(p) = self.players.get_mut(&sid) {
                p.ext.spared = !saved;
            }
            return saved;
        }
        // absorption hearts go first
        if p.absorption > 0.0 {
            let taken = p.absorption.min(dmg);
            p.absorption -= taken;
            dmg -= taken;
        }
        if !inside {
            p.hurt_cooldown = rules.hit_delay;
        }
        let lethal = p.health - dmg <= 0.0;
        // a totem acts before the health ever reaches 0 (the client shows death at 0)
        if lethal && self.try_totem(sid) {
            return true;
        }
        let Some(p) = self.players.get_mut(&sid) else { return false };
        p.health = (p.health - dmg).max(0.0);
        if (p.gamemode == 0 || p.gamemode == 2) && !bypass_armor {
            p.exhaustion = (p.exhaustion + food::exhaustion::HURT).min(40.0);
        }
        let (eid, health) = (p.entity_id, p.health);
        if !lethal {
            let pk = p.vitals_packet();
            p.out.push(pk);
        }

        if !inside {
            self.tell_both(sid, &protocol::actor_event(eid, actor_event::HURT_ANIMATION, 0));
        }
        if let Some(kb) = knockback {
            let mot_pk = protocol::set_actor_motion(eid, kb);
            if let Some(p) = self.players.get_mut(&sid) {
                p.out.push(mot_pk.clone());
            }
            self.tell_watchers(sid, &mot_pk);
        }

        if !bypass_armor && !harmless {
            self.wear_armor(sid, raw_damage);
        }
        if health <= 0.0 {
            self.kill_player(sid, death_msg, src);
        }
        true
    }

    /// Sets a player on fire for at least this many ticks (Fire Aspect, Flame).
    pub(crate) fn ignite_player(&mut self, sid: SessionId, ticks: u32) {
        if let Some(p) = self.players.get_mut(&sid).filter(|p| !p.dead && p.gamemode != 1) {
            p.fire_ticks = p.fire_ticks.max(ticks);
        }
    }

    /// `raw` damage after armor, Protection and Resistance.
    fn reduced_damage(&self, p: &Player, raw: f32, bypass_armor: bool, src: &Source) -> f32 {
        let classic = self.rules(p.world).classic_combat;
        self.worn_damage(&p.inventory.armor, classic, raw, bypass_armor, src) * (1.0 - p.resistance())
    }

    /// What is left of `raw` after this armor.
    fn worn_damage(&self, armor: &[ItemDesc; 4], classic: bool, raw: f32, bypass_armor: bool, src: &Source) -> f32 {
        let breach = src.breach as f32 * BREACH;
        let reduction = if bypass_armor { 0.0 } else { (self.armor_reduction(armor) - breach).max(0.0) };
        // Protection enchantments: 1 point per level (2 for the one made against this, 3 for Feather
        // Falling), 4% each, at most 20 points. Armor does nothing against burning and falls, but its
        // enchantments do
        let enchants = if bypass_armor && !matches!(src.cause, "fire" | "fall") {
            0.0
        } else if classic {
            classic_protection(armor, src)
        } else {
            let special = special_protection(src).map_or((ENCHANT_PROTECTION, 0), |e| (e, if e == ENCHANT_FEATHER_FALLING { 3 } else { 2 }));
            armor_enchant_points(armor, &[(ENCHANT_PROTECTION, 1), special]) as f32 * 0.04
        };
        // a snowball hurts nothing, anything else at least half a heart
        if raw > 0.0 { (raw * (1.0 - reduction) * (1.0 - enchants)).max(0.5) } else { 0.0 }
    }

    /// What a hit of this player does with what they hold, before the armor of who takes it.
    fn blow(&self, att: &Player, smash: Option<(f32, f32)>) -> Blow {
        let rules = self.rules(att.world);
        let held = att.inventory.held_item();
        let base = if held.is_empty() {
            1.0
        } else {
            self.gd.items_by_id.get(&held.id).map(|i| item_attack_damage(&i.name)).unwrap_or(1.0)
        };
        let sharpness = blocks::enchant_level(held, ENCHANT_SHARPNESS);
        let mut damage = (base + att.attack_bonus()).max(0.0) + rules.sharpness(sharpness);
        damage += smash.map_or(0.0, |s| s.1);
        let critical = rules.criticals && att.falling_hit() && !(rules.classic_combat && att.actor_state.sprinting);
        if critical {
            damage *= 1.5;
        }
        let level = blocks::enchant_level(held, ENCHANT_KNOCKBACK) as f32;
        Blow {
            base,
            damage: damage * rules.damage_factor,
            critical,
            magic: sharpness > 0,
            // Knockback is a second push, that halves the one of the hit
            push: if level > 0.0 { rules.kb_horizontal / 2.0 + rules.kb_enchant * level } else { rules.kb_horizontal },
            extra: rules.kb_enchant * level,
            up: rules.kb_vertical,
            fire: blocks::enchant_level(held, ENCHANT_FIRE_ASPECT) as u32,
            breach: blocks::enchant_level(held, weapons::ENCHANT_BREACH),
        }
    }

    /// A player hit a `hittable` puppet: its plugin hears what it was worth.
    pub(crate) fn hit_puppet(&mut self, sid: SessionId, eid: i64) {
        let Some(att) = self.players.get(&sid).filter(|p| !p.dead && !p.bodiless()) else { return };
        let Some(pup) = self.puppets.iter().find(|p| p.eid == eid) else { return };
        let smash = self.mace_fall(sid);
        let b = self.blow(att, smash);
        let (dx, dz) = (pup.pos[0] - att.pos[0], pup.pos[2] - att.pos[2]);
        let len = dx.hypot(dz).max(0.01);
        let (at, fall) = (pup.pos, att.fall_start_y.map_or(0.0, |y| (y - (att.pos[1] - EYE_HEIGHT)).max(0.0)));
        let src = Source { breach: b.breach, ..Source::by("attack", sid) };
        self.tell_puppet_hit(eid, &src, b.damage, [dx / len * b.push, b.up, dz / len * b.push], serde_json::json!({"critical": b.critical, "magic": b.magic, "fall": fall, "fire": b.fire}));
        if let Some((fall, _)) = smash {
            self.mace_smash_effects(sid, eid, at, fall);
        }
    }

    /// `more`: what else is known about the hit.
    pub(crate) fn tell_puppet_hit(&mut self, eid: i64, src: &Source, damage: f32, knockback: [f32; 3], more: serde_json::Value) {
        let Some(pup) = self.puppets.iter().find(|p| p.eid == eid) else { return };
        let classic = self.rules(pup.world).classic_combat;
        let last = self.worn_damage(&pup.armor, classic, damage, false, src);
        let plugin = pup.plugin.clone();
        let mut ev = serde_json::json!({
            "event": "entity_hit", "entity": eid, "player": src.attacker.and_then(|a| self.players.get(&a)).map(|p| p.name.clone()), "by": src.entity,
            "cause": src.cause, "projectile": src.projectile, "damage": damage, "final": last, "knockback": knockback,
        });
        for (k, v) in more.as_object().into_iter().flatten() {
            ev[k] = v.clone();
        }
        if let Some(idx) = self.plugins.index_of(&plugin) {
            self.plugin_event(idx, ev);
        }
    }

    pub(crate) fn kill_player(&mut self, sid: SessionId, death_msg: &str, src: Source) {
        let Some(p) = self.players.get(&sid) else { return };
        if p.dead {
            return;
        }
        let rules = *self.rules(p.world);
        let (mut message, mut keep, mut instant) = (Some(death_msg.to_string()), rules.keep_inventory, rules.instant_respawn);
        if self.plugins.list.iter().any(|q| q.enabled) {
            // whoever hurt them in the last 10 seconds takes the kill (pushed into the void...)
            let killer = src.attacker.or_else(|| {
                p.ext.last_attacker.filter(|(_, t)| self.ticks.saturating_sub(*t) < 200).map(|(a, _)| a)
            });
            let killer = killer.and_then(|a| self.players.get(&a)).map(|a| a.name.clone());
            let ev = serde_json::json!({
                "event": "death", "player": p.name, "killer": killer, "cause": src.cause, "projectile": src.projectile,
                "message": message, "keep_inventory": keep, "instant_respawn": instant,
            });
            match self.plugins_ask(ev) {
                None => {
                    // the plugin saved the player
                    if let Some(p) = self.players.get_mut(&sid) {
                        p.health = p.health.max(1.0);
                        let pk = p.vitals_packet();
                        p.out.push(pk);
                    }
                    return;
                }
                Some(set) => {
                    if let Some(v) = set.get("message") {
                        message = v.as_str().map(str::to_string);
                    }
                    keep = set.get("keep_inventory").and_then(|v| v.as_bool()).unwrap_or(keep);
                    instant = set.get("instant_respawn").and_then(|v| v.as_bool()).unwrap_or(instant);
                }
            }
        }
        self.dismount(sid);
        self.stop_sleeping(sid);
        self.stop_cracks(sid);
        self.close_menu(sid, true, true);
        self.close_container(sid, true);
        let Some(p) = self.players.get_mut(&sid) else { return };
        p.dead = true;
        p.health = 0.0;
        p.fall_start_y = None;
        p.ext.last_attacker = None;
        let (world, eid, pos) = (p.world, p.entity_id, p.pos);
        p.eating = None;
        p.bow_since = None;
        p.absorption = 0.0;
        if !instant {
            let pk = p.vitals_packet();
            p.out.push(pk);
        }
        self.clear_effects(sid);
        let Some(p) = self.players.get_mut(&sid) else { return };

        // dying costs the experience; up to 7 points per level (max 100) drop as orbs
        let xp_drop = if keep || p.gamemode == 1 || p.bodiless() {
            0
        } else {
            let drop = (p.xp_level * 7).min(100);
            p.xp_level = 0;
            p.xp_points = 0;
            drop
        };
        let dropped = if keep { Vec::new() } else { p.inventory.drain_all() };
        if !keep {
            self.sync_full_inventory(sid);
            self.broadcast_equipment(sid);
        }
        if xp_drop > 0 {
            self.spawn_xp(world, [pos[0], pos[1] - 1.0, pos[2]], xp_drop);
        }
        for item in dropped {
            let rx = (rand::random::<f32>() - 0.5) * 0.25;
            let rz = (rand::random::<f32>() - 0.5) * 0.25;
            self.spawn_item(world, [pos[0], pos[1] - 0.8, pos[2]], [rx, 0.2, rz], item, 20);
        }
        if let Some(m) = &message {
            self.broadcast(&protocol::system_message(m), |_, _| true);
        }
        if instant {
            self.respawn_player(sid);
            return;
        }
        self.tell_both(sid, &protocol::actor_event(eid, actor_event::DEATH_ANIMATION, 0));

        let (_, dest_feet) = self.respawn_destination(sid);
        let dest_eyes = [dest_feet[0], dest_feet[1] + EYE_HEIGHT, dest_feet[2]];
        if let Some(p) = self.players.get_mut(&sid) {
            // only "searching": the client then shows the death screen, and READY_TO_SPAWN goes
            // out when it presses respawn (sending it now would skip the screen)
            p.out.push(protocol::respawn(dest_eyes, respawn_state::SEARCHING_FOR_SPAWN, eid));
            p.out.push(protocol::death_info(message.as_deref().unwrap_or(death_msg)));
        }
    }

    pub(crate) fn on_respawn(&mut self, sid: SessionId, r: &mut R) -> Res<()> {
        let (_pos, state, _eid) = protocol::read_respawn(r)?;
        if state != respawn_state::CLIENT_READY_TO_SPAWN {
            return Ok(());
        }
        let Some(dead) = self.players.get(&sid).map(|p| p.dead) else { return Ok(()) };
        if !dead {
            return Ok(());
        }
        self.respawn_player(sid);
        Ok(())
    }

    /// Brings a dead player back at its respawn place (which plugins may change).
    pub(crate) fn respawn_player(&mut self, sid: SessionId) {
        let (mut dest_world, mut dest_feet) = self.respawn_destination(sid);
        let Some(p) = self.players.get(&sid) else { return };
        let mut yaw = None;
        let ev = serde_json::json!({
            "event": "respawn", "player": p.name, "world": self.worlds.worlds[dest_world].folder,
            "x": dest_feet[0], "y": dest_feet[1], "z": dest_feet[2],
        });
        if let Some(set) = self.plugins_ask(ev) {
            if let Some(w) = set.get("world").and_then(|v| v.as_str()).and_then(|w| self.world_index(w)) {
                dest_world = w;
            }
            for (i, k) in ["x", "y", "z"].into_iter().enumerate() {
                if let Some(v) = set.get(k).and_then(|v| v.as_f64()).filter(|v| v.abs() < 3.0e7) {
                    dest_feet[i] = v as f32;
                }
            }
            yaw = set.get("yaw").and_then(|v| v.as_f64()).map(|v| v as f32);
        }
        if !self.players.contains_key(&sid) {
            return;
        }
        let cur_world = self.players[&sid].world;
        if cur_world != dest_world {
            self.switch_world(sid, dest_world);
        }
        if let Some(p) = self.players.get_mut(&sid) {
            p.dead = false;
            p.health = p.ext.max_health;
            p.reset_food();
            p.fire_ticks = 0;
            p.hurt_cooldown = 20;
            p.fall_start_y = None;
            p.actor_state = p.actor_state.reborn();
            let eid = p.entity_id;
            let pk = p.vitals_packet();
            p.out.push(pk);
            let dest_eyes = [dest_feet[0], dest_feet[1] + EYE_HEIGHT, dest_feet[2]];
            p.out.push(protocol::respawn(dest_eyes, respawn_state::READY_TO_SPAWN, eid));
        }
        let eid = self.players[&sid].entity_id;
        self.tell_both(sid, &protocol::actor_event(eid, actor_event::RESPAWN, 0));
        if let (Some(p), Some(yaw)) = (self.players.get_mut(&sid), yaw) {
            p.rot = [0.0, yaw, yaw];
        }
        self.teleport(sid, dest_feet);
        self.sync_actor_state(sid);
        // the others' clients drop the body after the death animation: add the player again
        self.respawn_for_others(sid);
        if let Some(name) = self.players.get(&sid).map(|p| p.name.clone()) {
            self.plugin_event_all(serde_json::json!({"event": "respawned", "player": name}));
        }
    }

    /// Damage of a melee hit by this player: weapon, Strength/Weakness, Sharpness, critical.
    pub(crate) fn melee_damage(&self, sid: SessionId) -> f32 {
        let Some(att) = self.players.get(&sid) else { return 0.0 };
        let held = att.inventory.held_item();
        let mut dmg = if held.is_empty() {
            1.0
        } else {
            self.gd.items_by_id.get(&held.id).map(|i| item_attack_damage(&i.name)).unwrap_or(1.0)
        };
        dmg = (dmg + att.attack_bonus()).max(0.0);
        dmg += 1.25 * blocks::enchant_level(held, ENCHANT_SHARPNESS) as f32;
        dmg += self.mace_fall(sid).map_or(0.0, |s| s.1);
        if att.falling_hit() {
            dmg *= 1.5; // critical hit
        }
        dmg
    }

    /// Stars of a critical hit and sparks of an enchanted weapon, for everyone around.
    fn hit_particles(&mut self, world: usize, eid: i64, critical: bool, magic: bool) {
        for is_magic in [critical.then_some(false), magic.then_some(true)].into_iter().flatten() {
            let pk = protocol::animate_hit(eid, is_magic);
            match self.by_entity.get(&eid) {
                Some(sid) => self.tell_both(*sid, &pk),
                None => self.tell_world(world, &pk),
            }
        }
    }

    /// The sound of a hit on a body whose feet are at `feet`: strong when it counted, weak when not.
    pub(crate) fn hit_sound(&mut self, world: usize, feet: [f32; 3], counted: bool) {
        let at = [feet[0], feet[1] + 0.9, feet[2]];
        let sound = if counted { "attack.strong" } else { "attack.nodamage" };
        self.tell_world(world, &protocol::actor_sound(sound, at, "minecraft:player", -1));
    }

    /// A hit on a player that was not allowed to count.
    fn weak_hit(&mut self, victim: SessionId) {
        if let Some((world, feet)) = self.players.get(&victim).filter(|p| !p.dead && !p.bodiless()).map(|p| (p.world, p.feet())) {
            self.hit_sound(world, feet, false);
        }
    }

    /// Why a hit on a player did not count goes to server.log, to find PvP problems: one line every
    /// 5 seconds, for a player clicks 15 times in one.
    fn refuse_hit(&mut self, attacker: SessionId, target_eid: i64, why: &str) {
        let tick = self.ticks;
        let Some(p) = self.players.get_mut(&attacker).filter(|p| p.ext.refused_hit.is_none_or(|t| tick - t >= 100)) else { return };
        p.ext.refused_hit = Some(tick);
        crate::logfile::log(&format!("[Combat] attack by {} on entity {target_eid} ignored: {why}", p.name));
    }

    /// `eye` and `point`: from where and at which point of the body, as the game of the attacker says.
    pub(crate) fn on_attack_entity(&mut self, attacker_sid: SessionId, target_eid: i64, eye: [f32; 3], point: [f32; 3]) {
        if let Some(p) = self.players.get_mut(&attacker_sid) {
            p.ext.guard.clicked();
        }
        if !self.spear_ready(attacker_sid) {
            return;
        }
        // the arm swings whether the hit counts or not
        if self.players.get(&attacker_sid).is_some_and(|p| !p.dead) {
            self.swing_arm(attacker_sid);
        }
        if self.mobs.iter().any(|m| m.entity_id == target_eid) {
            let dmg = self.melee_damage(attacker_sid);
            let smash = self.mace_fall(attacker_sid);
            let health = |s: &Self| s.mobs.iter().find(|m| m.entity_id == target_eid).map(|m| (m.world, m.health));
            let (critical, magic) = self
                .players
                .get(&attacker_sid)
                .map(|p| (p.falling_hit(), blocks::enchant_level(p.inventory.held_item(), ENCHANT_SHARPNESS) > 0))
                .unwrap_or_default();
            let before = health(self);
            self.attack_mob(attacker_sid, target_eid, dmg);
            if let (Some((world, old)), Some((_, new))) = (before, health(self)) {
                if new < old {
                    self.hit_particles(world, target_eid, critical, magic);
                }
                if let Some(feet) = self.mobs.iter().find(|m| m.entity_id == target_eid).map(|m| m.pos) {
                    self.hit_sound(world, feet, new < old);
                }
            }
            if let (Some((fall, _)), Some(pos)) = (smash, self.mobs.iter().find(|m| m.entity_id == target_eid).map(|m| m.pos)) {
                self.mace_smash_effects(attacker_sid, target_eid, pos, fall);
            }
            return;
        }
        let victim_sid = self.by_entity.get(&target_eid).copied().filter(|v| self.players.get(v).is_some_and(|p| p.state == State::Spawned));
        let Some(victim_sid) = victim_sid else { return self.refuse_hit(attacker_sid, target_eid, "no such player") };
        if victim_sid == attacker_sid {
            return;
        }
        let Some(att) = self.players.get(&attacker_sid) else { return };
        let Some(vic) = self.players.get(&victim_sid) else { return };
        if att.dead || vic.dead || att.world != vic.world || att.bodiless() || vic.gamemode == 1 || vic.bodiless()
        {
            let why = format!(
                "attacker dead={} gm={}, victim dead={} gm={}, same world={}",
                att.dead, att.gamemode, vic.dead, vic.gamemode, att.world == vic.world
            );
            return self.refuse_hit(attacker_sid, target_eid, &why);
        }
        let rules = *self.rules(att.world);
        if !rules.pvp {
            self.weak_hit(victim_sid);
            return self.refuse_hit(attacker_sid, target_eid, "pvp is off");
        }
        if vic.ext.hidden.contains(&att.entity_id) || att.ext.hidden.contains(&vic.entity_id) {
            return self.refuse_hit(attacker_sid, target_eid, "one of them does not see the other");
        }
        if !self.guard_attack(attacker_sid, victim_sid, eye, point) {
            return self.refuse_hit(attacker_sid, target_eid, "not possible (anti-cheat)");
        }
        let (Some(att), Some(vic)) = (self.players.get(&attacker_sid), self.players.get(&victim_sid)) else { return };
        let d2: f32 = (0..3).map(|i| (att.pos[i] - vic.pos[i]).powi(2)).sum();
        if d2 > rules.reach * rules.reach {
            return self.refuse_hit(attacker_sid, target_eid, &format!("out of reach ({:.1} blocks)", d2.sqrt()));
        }
        let ev = serde_json::json!({"event": "attack", "player": att.name, "target": vic.name, "distance": d2.sqrt()});
        if !self.plugins_allow(ev) {
            return self.weak_hit(victim_sid);
        }
        let (Some(att), Some(vic)) = (self.players.get(&attacker_sid), self.players.get(&victim_sid)) else { return };
        let smash = self.mace_fall(attacker_sid);
        let Blow { base, damage: dmg, critical, magic, push, extra, up, fire, breach } = self.blow(att, smash);
        // inside the delay only Knockback is left of it, where the world lets it
        let push = if vic.hurt_cooldown > 0 { extra } else { push };
        let dx = vic.pos[0] - att.pos[0];
        let dz = vic.pos[2] - att.pos[2];
        let len = (dx * dx + dz * dz).sqrt().max(0.01);
        let kb = [dx / len * push, up, dz / len * push];
        let msg = format!("§c{} foi morto por {}", vic.name, att.name);
        let attacker_pos = att.pos;
        let (victim_pos, world) = (vic.pos, vic.world);
        let axe = self.gd.tool_info(att.inventory.held_item().id).is_some_and(|t| t.tool == ceres_world::Tool::Axe);
        if self.shield_blocks(victim_sid, attacker_pos, dmg, axe) {
            return;
        }
        // (inside the delay a smash counts for what it is worth, not for the weapon alone)
        let base = base + smash.map_or(0.0, |s| s.1);
        let src = Source { base: Some(base), loose: extra > 0.0, breach, ..Source::by("attack", attacker_sid) };
        if self.damage_player(victim_sid, dmg, &msg, false, Some(kb), src) {
            self.hit_sound(world, [victim_pos[0], victim_pos[1] - EYE_HEIGHT, victim_pos[2]], true);
            self.hit_particles(world, target_eid, critical, magic);
            if fire > 0 {
                self.ignite_player(victim_sid, 80 * fire);
            }
            if let Some((fall, _)) = smash {
                let feet = [victim_pos[0], victim_pos[1] - EYE_HEIGHT, victim_pos[2]];
                self.mace_smash_effects(attacker_sid, target_eid, feet, fall);
            }
            self.wear_held_item(attacker_sid, true);
            self.exhaust(attacker_sid, food::exhaustion::ATTACK);
        } else {
            self.weak_hit(victim_sid);
        }
    }

    /// A player comes down after `dist` blocks: bones when it hurts, else the block under them.
    fn landing_sound(&mut self, sid: SessionId, under: [i32; 3], dist: f32) {
        let Some(p) = self.players.get(&sid).filter(|p| !p.bodiless()) else { return };
        let (world, feet) = (p.world, p.feet());
        let (sound, block) = match (dist - 3.0).floor() {
            d if dist > 3.5 && d > 4.0 => ("fall.big", -1),
            _ if dist > 3.5 => ("fall.small", -1),
            _ if dist > 0.0 => ("land", self.worlds.worlds[world].get_block(under, &self.gd)),
            _ => return,
        };
        self.tell_hearers(sid, feet, &protocol::actor_sound(sound, feet, "minecraft:player", block));
    }

    /// A player thrown up by the wind: their fall is forgiven down to where it threw them.
    pub(crate) fn soften_fall(&mut self, sid: SessionId, from: f32) {
        let tick = self.ticks;
        if let Some(p) = self.players.get_mut(&sid) {
            (p.fall_start_y, p.ext.soft_fall) = (None, Some((from, tick)));
        }
    }

    pub(crate) fn tick_players_survival(&mut self) {
        let sids: Vec<SessionId> = self.players.keys().copied().collect();
        for sid in sids {
            let Some(p) = self.players.get_mut(&sid) else { continue };
            if p.state != State::Spawned || p.dead {
                continue;
            }
            if p.hurt_cooldown > 0 {
                p.hurt_cooldown -= 1;
            }
            self.tick_food(sid);
            self.tick_shield(sid);
            self.tick_pose(sid);
            // the ground may still be on its way from the disk: nothing around the body counts until then
            let there = self.players.get(&sid).is_some_and(|p| self.worlds.worlds[p.world].is_loaded([p.pos[0].floor() as i32, 0, p.pos[2].floor() as i32]));
            if self.players.get(&sid).is_some_and(|p| p.gamemode != 1 && !p.bodiless()) {
                self.tick_effects(sid);
                if there {
                    self.tick_environment(sid);
                }
            }
            let Some(p) = self.players.get_mut(&sid) else { continue };
            if p.dead {
                continue;
            }

            let feet_y = p.pos[1] - EYE_HEIGHT;
            let name = p.name.clone();
            let gm = p.gamemode;
            let world = p.world;
            // gliding with an elytra is not a fall either
            let flying = p.flying || p.actor_state.gliding;
            let feet_block = [p.pos[0].floor() as i32, (feet_y - 0.05).floor() as i32, p.pos[2].floor() as i32];
            let body_block = [p.pos[0].floor() as i32, feet_y.floor() as i32, p.pos[2].floor() as i32];

            // Void damage (< MIN_Y - 16)
            let rules = *self.rules(world);
            if feet_y < rules.void_y && gm != 6 {
                if rules.void_damage > 0.0 {
                    let msg = format!("§c{name} caiu no vazio");
                    self.damage_player(sid, rules.void_damage, &msg, gm != 1, None, Source::of("void"));
                }
                continue;
            }

            // Fall tracking in every mode but spectator (the mace smash needs it in creative too);
            // fall damage only in survival / adventure
            if gm != 6 && there {
                let tick = self.ticks;
                // (one who touched the ground and jumped again since the last tick landed too)
                let (mut on_ground, mut under, mut ground_y) = (false, feet_block, feet_y);
                if let Some(p) = self.players.get_mut(&sid) {
                    on_ground = p.ext.on_ground;
                    if let Some((block, y)) = p.ext.landed.take() {
                        (on_ground, under, ground_y) = (true, block, y);
                    }
                    if tick < p.ext.no_fall_until {
                        p.fall_start_y = None;
                    }
                }
                let in_liquid = {
                    let b = self.worlds.worlds[world]
                        .get_block(body_block, &self.gd);
                    self.gd.block_name(b).contains("water")
                };
                if in_liquid || flying {
                    if let Some(p) = self.players.get_mut(&sid) {
                        p.fall_start_y = None;
                    }
                } else if on_ground {
                    let fall = self.players.get_mut(&sid).and_then(|p| {
                        let start = p.fall_start_y.take();
                        // (whom the wind did not take up after all may still fall another day)
                        let late = p.ext.soft_fall.is_some_and(|(_, since)| tick > since + SOFT_FALL_WAIT);
                        let soft = if start.is_some() || late { p.ext.soft_fall.take() } else { None };
                        Some((start?, soft))
                    });
                    if let Some((start_y, soft)) = fall {
                        // thrown by the wind: only what they fall below the place of the burst counts
                        // (heights come with a rounding: 7 blocks must not count as 6.99)
                        let dist = ((soft.map_or(start_y, |(y, _)| start_y.min(y)) - ground_y) * 100.0).round() / 100.0;
                        self.landing_sound(sid, under, dist);
                        if dist > 3.5 && (gm == 0 || gm == 2) {
                            let msg = format!("§c{name} caiu de um lugar alto");
                            // armor does not soften falls (Feather Falling and Protection do)
                            self.damage_player(sid, (dist - 3.0).floor(), &msg, true, None, Source::of("fall"));
                        }
                    }
                } else if let Some(p) = self.players.get_mut(&sid) {
                    p.fall_start_y = Some(p.fall_start_y.map_or(feet_y, |prev| prev.max(feet_y)));
                }
            } else if let Some(p) = self.players.get_mut(&sid).filter(|_| gm == 6) {
                p.fall_start_y = None;
            }
        }
    }
}

/// Attack cooldown of a spear in ticks (item_components.nbt, minecraft:cooldown, category spear).
pub(crate) fn spear_cooldown(name: &str) -> Option<u32> {
    Some(match name.strip_prefix("minecraft:")? {
        "wooden_spear" => 13,
        "stone_spear" => 15,
        "copper_spear" => 17,
        "iron_spear" | "golden_spear" => 19,
        "diamond_spear" => 21,
        "netherite_spear" => 23,
        _ => return None,
    })
}

impl Server {
    /// A spear that is still cooling down does not hit; one that hits starts its cooldown.
    /// False when the attack must be ignored.
    pub(crate) fn spear_ready(&mut self, sid: SessionId) -> bool {
        let Some(p) = self.players.get(&sid) else { return true };
        let name = self.gd.items_by_id.get(&p.inventory.held_item().id).map(|i| i.name.clone()).unwrap_or_default();
        let Some(ticks) = spear_cooldown(&name) else { return true };
        if self.on_cooldown(sid, &name) {
            return false;
        }
        self.start_cooldown(sid, &name, "spear", ticks);
        true
    }
}
