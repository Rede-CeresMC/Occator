//! Projectiles: snowballs, eggs, ender pearls (thrown with a click in the air) and arrows (bow:
//! hold to draw, let go to shoot). Simulated on the server: gravity, drag, block and player hits.

use super::*;
use ceres_protocol::ItemDesc;

const EYE_HEIGHT: f32 = 1.62;
const MAX_AGE: u32 = 1200;
const ENCHANT_POWER: i16 = 19;
const ENCHANT_PUNCH: i16 = 20;
const ENCHANT_FLAME: i16 = 21;
const ENCHANT_INFINITY: i16 = 22;
/// ticks between two throws (vanilla 4)
const THROW_COOLDOWN: u64 = 4;
const MAX_PER_PLAYER: usize = 64;
const MAX_TOTAL: usize = 2000;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Snowball,
    Egg,
    EnderPearl,
    Arrow,
    SplashPotion,
    LingeringPotion,
    Trident,
    XpBottle,
    /// only plugins shoot it: flies straight and explodes. A player who hits it sends it back.
    Fireball,
    /// flies straight and bursts (wind.rs); it can be sent back too
    WindCharge,
    /// the hook of a rod held by an entity of a plugin (players have fishing.rs)
    Hook,
}

impl Kind {
    fn entity(self) -> &'static str {
        match self {
            Kind::Snowball => "minecraft:snowball",
            Kind::Egg => "minecraft:egg",
            Kind::EnderPearl => "minecraft:ender_pearl",
            Kind::Arrow => "minecraft:arrow",
            Kind::SplashPotion | Kind::LingeringPotion => "minecraft:splash_potion",
            Kind::Trident => "minecraft:thrown_trident",
            Kind::XpBottle => "minecraft:xp_bottle",
            Kind::Fireball => "minecraft:fireball",
            Kind::WindCharge => "minecraft:wind_charge_projectile",
            Kind::Hook => "minecraft:fishing_hook",
        }
    }
    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Snowball => "snowball",
            Kind::Egg => "egg",
            Kind::EnderPearl => "ender_pearl",
            Kind::Arrow => "arrow",
            Kind::SplashPotion => "splash_potion",
            Kind::LingeringPotion => "lingering_potion",
            Kind::Trident => "trident",
            Kind::XpBottle => "xp_bottle",
            Kind::Fireball => "fireball",
            Kind::WindCharge => "wind_charge",
            Kind::Hook => "fishing_rod",
        }
    }
    /// What is heard when it leaves: a throw sounds like what was thrown.
    fn launch_sound(self, at: [f32; 3]) -> Vec<u8> {
        match self {
            Kind::Arrow => protocol::level_sound_event("bow", at, -1),
            Kind::Trident => protocol::level_sound_event("item.trident.throw", at, -1),
            Kind::Fireball => protocol::actor_sound("shoot", at, "minecraft:ghast", -1),
            _ => protocol::actor_sound("throw", at, self.entity(), -1),
        }
    }
    pub(crate) fn from_name(name: &str) -> Option<Kind> {
        let all = [Kind::Snowball, Kind::Egg, Kind::EnderPearl, Kind::Arrow, Kind::SplashPotion, Kind::XpBottle, Kind::Fireball, Kind::WindCharge, Kind::Hook];
        all.into_iter().find(|k| k.name() == name)
    }
    fn gravity(self) -> f32 {
        match self {
            Kind::Arrow | Kind::SplashPotion | Kind::LingeringPotion | Kind::Trident => 0.05,
            Kind::XpBottle | Kind::Hook => 0.1,
            Kind::Fireball | Kind::WindCharge => 0.0,
            _ => 0.03,
        }
    }
    /// Where exactly it touches a block counts: it stops at the face, not somewhere inside.
    fn stops_at_the_face(self) -> bool {
        matches!(self, Kind::Fireball | Kind::WindCharge | Kind::EnderPearl)
    }
}

pub(crate) struct Projectile {
    entity_id: i64,
    pub(crate) world: usize,
    kind: Kind,
    owner: SessionId,
    /// the entity of a plugin that shot it
    pub(crate) from: Option<i64>,
    pos: [f32; 3],
    motion: [f32; 3],
    age: u32,
    /// what it falls per tick, faster each tick
    pub(crate) gravity: f32,
    /// arrows: extra damage from Power, knockback from Punch, dropped as an item on a block hit
    pub(crate) power: u8,
    punch: u8,
    pickup: bool,
    /// potion type of a thrown potion
    potion: u32,
    /// arrows of a bow fully drawn, in worlds of `classic_combat`: up to half more damage
    pub(crate) critical: bool,
    /// arrows of a bow with Flame: who is hit burns
    flame: bool,
    /// arrows: ticks since it stuck in a block (0 = flying)
    stuck: u32,
    /// tridents: the item itself (enchantments, durability), given back on pickup
    item: Option<ItemDesc>,
    /// tridents: already hit something (it falls away and no longer hurts)
    dealt: bool,
    /// crossbow arrows with Piercing: entities it may still go through, and those it hit
    pierce: u8,
    pierced: Vec<i64>,
    /// blocks per tick it was shot with
    speed: f32,
    /// it passes through its owner until this age
    spares_owner: u32,
    /// the face of the block it stopped at, as a direction (zero: none)
    face: [f32; 3],
    /// fireballs: stopped against this player, exploding at this age if nobody hits it before
    waiting: Option<(u32, SessionId)>,
    /// wind charges: the pearl it burst on
    pub(crate) met: Option<i64>,
}

/// ticks a fireball stays against who it hit, to be sent back
const FIREBALL_WAIT: u32 = 5;
/// how far from the centre of a fireball a player is hit
const FIREBALL_REACH: f32 = 0.6;
/// side of the box a client can click on a fireball
const FIREBALL_TARGET: f32 = 1.0;
/// how close a wind charge passes to a pearl to burst on it
const PEARL_REACH: f32 = 0.8;

/// How far along this tick (0 to 1) two things that move are closest, and how far from each other.
fn closest(a: [f32; 3], a_moves: [f32; 3], b: [f32; 3], b_moves: [f32; 3]) -> (f32, f32) {
    let apart: [f32; 3] = std::array::from_fn(|i| a[i] - b[i]);
    let closing: [f32; 3] = std::array::from_fn(|i| a_moves[i] - b_moves[i]);
    let speed = closing.iter().map(|v| v * v).sum::<f32>();
    let t = if speed < 1e-6 { 0.0 } else { (-(0..3).map(|i| apart[i] * closing[i]).sum::<f32>() / speed).clamp(0.0, 1.0) };
    (t, (0..3).map(|i| (apart[i] + closing[i] * t).powi(2)).sum::<f32>().sqrt())
}

impl Projectile {
    pub(crate) fn eid(&self) -> i64 {
        self.entity_id
    }
    pub(crate) fn at(&self) -> [f32; 3] {
        self.pos
    }
    /// The wind of a burst takes a pearl along, on top of where it was going.
    pub(crate) fn blown(&mut self, by: [f32; 3]) -> Option<(i64, [f32; 3])> {
        if self.kind != Kind::EnderPearl {
            return None;
        }
        self.motion = std::array::from_fn(|i| self.motion[i] + by[i]);
        Some((self.entity_id, self.motion))
    }
    /// World, owner, motion and the face of the block it stopped at.
    pub(crate) fn flight(&self) -> (usize, SessionId, [f32; 3], [f32; 3]) {
        (self.world, self.owner, self.motion, self.face)
    }
}

/// a stuck arrow stays this long (vanilla 60 s)
const STUCK_TICKS: u32 = 1200;

fn throwable(name: &str) -> Option<Kind> {
    match name {
        "minecraft:snowball" => Some(Kind::Snowball),
        "minecraft:egg" => Some(Kind::Egg),
        "minecraft:ender_pearl" => Some(Kind::EnderPearl),
        "minecraft:splash_potion" => Some(Kind::SplashPotion),
        "minecraft:lingering_potion" => Some(Kind::LingeringPotion),
        "minecraft:experience_bottle" => Some(Kind::XpBottle),
        _ => None,
    }
}

/// Items the game spends by itself as soon as they are thrown.
pub(crate) fn leaves_the_hand(item: &str) -> bool {
    item == "minecraft:wind_charge" || throwable(item).is_some()
}

/// Unit vector of where a player looks.
pub(super) fn look_vector(pitch: f32, yaw: f32) -> [f32; 3] {
    let (p, y) = (pitch.to_radians(), yaw.to_radians());
    [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]
}

impl Server {
    /// Whether `sid` may launch a projectile now (cooldown and limits). Records the launch.
    pub(crate) fn may_launch(&mut self, sid: SessionId, projectile: &str) -> bool {
        let ticks = self.ticks;
        let mine = self.projectiles.iter().filter(|p| p.owner == sid).count();
        if mine >= MAX_PER_PLAYER || self.projectiles.len() >= MAX_TOTAL {
            return false;
        }
        let Some(p) = self.players.get_mut(&sid) else { return false };
        if p.dead || p.bodiless() || p.state != State::Spawned || ticks < p.last_throw + THROW_COOLDOWN {
            return false;
        }
        p.last_throw = ticks;
        self.launch_allowed(sid, projectile)
    }

    #[allow(clippy::too_many_arguments)]
    fn launch(&mut self, sid: SessionId, kind: Kind, speed: f32, power: u8, punch: u8, pickup: bool, potion: u32) {
        self.launch_rot(sid, kind, speed, 0.0, power, punch, pickup, potion, None);
    }

    /// Launches a projectile along the player's look turned by `yaw_offset` degrees.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn launch_rot(&mut self, sid: SessionId, kind: Kind, speed: f32, yaw_offset: f32, power: u8, punch: u8, pickup: bool, potion: u32, item: Option<ItemDesc>) {
        let Some(p) = self.players.get(&sid) else { return };
        let (world, pos, rot) = (p.world, p.pos, p.rot);
        let dir = look_vector(rot[0], rot[1] + yaw_offset);
        let motion = [dir[0] * speed, dir[1] * speed, dir[2] * speed];
        // a fireball leaves from the eyes themselves, so that it bursts where they look
        let (ahead, below) = match kind {
            // (and a pearl never leaves from inside a wall)
            Kind::Fireball | Kind::EnderPearl => (0.0, 0.0),
            Kind::WindCharge => (0.0, 0.1),
            _ => (0.5, 0.1),
        };
        let start = [pos[0] + dir[0] * ahead, pos[1] - below + dir[1] * ahead, pos[2] + dir[2] * ahead];
        let eid = self.next_entity_id;
        self.next_entity_id += 1;
        let aux = matches!(kind, Kind::SplashPotion | Kind::LingeringPotion).then_some(potion as i16);
        self.thing_flies(eid, world, start, protocol::add_projectile(eid, kind.entity(), start, motion, sid_owner_eid(self, sid), aux), sid);
        if kind == Kind::Fireball {
            use ceres_protocol::{Meta, meta_key};
            let size = [Meta::Float(meta_key::BOUNDING_BOX_WIDTH, FIREBALL_TARGET), Meta::Float(meta_key::BOUNDING_BOX_HEIGHT, FIREBALL_TARGET)];
            self.tell_thing(eid, &protocol::set_actor_metadata(eid, &size));
        }
        let item = if kind == Kind::Trident { item } else { None };
        self.tell_world(world, &kind.launch_sound(start));
        self.projectiles.push(Projectile { entity_id: eid, world, kind, owner: sid, from: None, pos: start, motion, age: 0, gravity: kind.gravity(), power, punch, pickup, potion, critical: false, flame: false, stuck: 0, item, dealt: false, pierce: 0, pierced: Vec::new(), speed, spares_owner: if kind == Kind::WindCharge { u32::MAX } else { 5 }, face: [0.0; 3], waiting: None, met: None });
    }

    /// Click in the air with a throwable: throw it. Returns true when the held item was one.
    pub(crate) fn throw_held(&mut self, sid: SessionId) -> bool {
        let Some(p) = self.players.get(&sid) else { return false };
        let gm = p.gamemode;
        let held = p.inventory.held_item().clone();
        let Some(name) = self.gd.items_by_id.get(&held.id).map(|i| i.name.clone()) else { return false };
        let Some(kind) = throwable(&name) else { return false };
        let pearl_wait = kind == Kind::EnderPearl && self.on_cooldown(sid, &name);
        if pearl_wait || !self.may_launch(sid, kind.name()) {
            // tell the client its item is still there
            let slot = (self.players[&sid].inventory.held_slot as usize).min(8);
            if let Some(p) = self.players.get_mut(&sid) {
                p.out.push(protocol::inventory_slot(ceres_protocol::window::INVENTORY as u32, slot as u32, &p.inventory.main[slot]));
            }
            return true;
        }
        // potions are thrown a little slower and higher than snowballs
        let speed = match kind {
            Kind::SplashPotion | Kind::LingeringPotion => 0.5,
            Kind::XpBottle => 1.0,
            _ => 1.5,
        };
        self.launch(sid, kind, speed, 0, 0, false, held.meta);
        if kind == Kind::EnderPearl {
            self.start_cooldown(sid, &name, "ender_pearl", 20);
        }
        self.consume_held(sid, gm);
        self.swing_arm(sid);
        true
    }

    /// Click in the air with a bow: start drawing it (if there are arrows).
    pub(crate) fn start_bow(&mut self, sid: SessionId) -> bool {
        let ticks = self.ticks;
        let Some(p) = self.players.get(&sid) else { return false };
        let held = p.inventory.held_item();
        if self.gd.items_by_id.get(&held.id).is_none_or(|i| i.name != "minecraft:bow") {
            return false;
        }
        if p.dead || p.bodiless() || p.bow_since.is_some() || !self.has_ammo(sid, false) {
            return true;
        }
        if let Some(p) = self.players.get_mut(&sid) {
            p.bow_since = Some(ticks);
        }
        true
    }

    /// Whether the player has something to shoot (a crossbow also takes it from the other hand).
    pub(crate) fn has_ammo(&self, sid: SessionId, crossbow: bool) -> bool {
        let Some(p) = self.players.get(&sid) else { return false };
        let is = |it: &ItemDesc, name: &str| !it.is_empty() && self.gd.items_by_id.get(&it.id).is_some_and(|i| i.name == name);
        p.gamemode == 1
            || p.inventory.main.iter().any(|it| is(it, "minecraft:arrow"))
            || (crossbow && ["minecraft:arrow", "minecraft:firework_rocket"].iter().any(|n| is(&p.inventory.offhand, n)))
    }

    /// Let go of the bow: shoot with a force that depends on how long it was drawn.
    pub(crate) fn release_bow(&mut self, sid: SessionId) {
        let ticks = self.ticks;
        let Some(p) = self.players.get_mut(&sid) else { return };
        let Some(since) = p.bow_since.take() else { return };
        let gm = p.gamemode;
        let bow = p.inventory.held_item().clone();
        if self.gd.items_by_id.get(&bow.id).is_none_or(|i| i.name != "minecraft:bow") {
            return;
        }
        let charge = (ticks.saturating_sub(since)) as f32 / 20.0;
        let force = ((charge * charge + charge * 2.0) / 3.0).min(1.0);
        if force < 0.1 {
            return;
        }
        let infinity = blocks::enchant_level(&bow, ENCHANT_INFINITY) > 0;
        let arrow_slot = p.inventory.main.iter().position(|it| {
            self.gd.items_by_id.get(&it.id).is_some_and(|i| i.name == "minecraft:arrow") && !it.is_empty()
        });
        if gm != 1 && arrow_slot.is_none() {
            return;
        }
        if !self.may_launch(sid, "arrow") {
            return;
        }
        let Some(p) = self.players.get_mut(&sid) else { return };
        let pickup = gm != 1 && !infinity;
        if pickup {
            let slot = arrow_slot.unwrap();
            let mut rest = p.inventory.main[slot].clone();
            rest.count -= 1;
            p.inventory.set_main(slot, if rest.count == 0 { ItemDesc::default() } else { rest });
            p.out.push(protocol::inventory_slot(
                ceres_protocol::window::INVENTORY as u32,
                slot as u32,
                &p.inventory.main[slot],
            ));
        }
        let power = blocks::enchant_level(&bow, ENCHANT_POWER);
        let punch = blocks::enchant_level(&bow, ENCHANT_PUNCH);
        let flame = blocks::enchant_level(&bow, ENCHANT_FLAME) > 0;
        self.launch(sid, Kind::Arrow, force * 3.0, power, punch, pickup, 0);
        let rules = self.rules_of(sid);
        if let Some(arrow) = self.projectiles.last_mut() {
            arrow.flame = flame;
            arrow.critical = force >= 1.0 && rules.classic_combat && rules.criticals;
        }
        self.wear_held(sid, 1);
    }

    pub(crate) fn tick_projectiles(&mut self) {
        let mut done = Vec::new();
        let mut landed = Vec::new();
        let mut hit_mobs: Vec<(usize, i64, [f32; 3])> = Vec::new();
        let mut hit_puppets: Vec<(usize, i64)> = Vec::new();
        for i in 0..self.projectiles.len() {
            let (world, kind, owner, age) = {
                let pr = &mut self.projectiles[i];
                pr.age += 1;
                (pr.world, pr.kind, pr.owner, pr.age)
            };
            match self.trident_return(i) {
                Some(true) => {
                    done.push((i, None));
                    continue;
                }
                Some(false) => continue,
                None => {}
            }
            if let Some((until, target)) = self.projectiles[i].waiting {
                if age >= until {
                    done.push((i, Some((self.projectiles[i].pos, Some(target)))));
                }
                continue;
            }
            if self.projectiles[i].stuck > 0 {
                // an arrow in a block: it waits to be picked up, then goes away
                self.projectiles[i].stuck += 1;
                let (pos, pickup, eid) = (self.projectiles[i].pos, self.projectiles[i].pickup, self.projectiles[i].entity_id);
                if self.projectiles[i].stuck > STUCK_TICKS {
                    done.push((i, None));
                    continue;
                }
                if pickup && self.projectiles[i].stuck > 10 {
                    let near = self.bodies_around(world, pos, 1.2);
                    let taker = near.iter().filter_map(|s| self.players.get(s).map(|q| (s, q))).find(|(_, q)| {
                        (q.gamemode == 0 || q.gamemode == 2)
                            && (pos[0] - q.pos[0]).abs() < 1.2
                            && (pos[2] - q.pos[2]).abs() < 1.2
                            && pos[1] > q.pos[1] - EYE_HEIGHT - 1.0
                            && pos[1] < q.pos[1] + 0.5
                    });
                    if let Some((&sid, q)) = taker {
                        let peid = q.entity_id;
                        self.tell_thing(eid, &protocol::take_item_actor(eid, peid));
                        // next to what they have: the bow in the hand stays there
                        let arrow = || self.gd.items_by_name.get("minecraft:arrow").map(|info| ItemDesc { id: info.id, count: 1, extra: ceres_world::extra_data(None), ..Default::default() });
                        if let Some(it) = self.projectiles[i].item.clone().or_else(arrow) {
                            self.give_stack(sid, it);
                        }
                        self.tell_world(world, &protocol::level_sound_event("pop", pos, -1));
                        done.push((i, None));
                    }
                }
                continue;
            }
            if age > MAX_AGE {
                done.push((i, None));
                continue;
            }
            let (from, motion) = (self.projectiles[i].pos, self.projectiles[i].motion);
            let to = [from[0] + motion[0], from[1] + motion[1], from[2] + motion[2]];
            // walk the path in small steps: first thing hit wins
            let steps = ((motion[0].abs() + motion[1].abs() + motion[2].abs()) * 4.0).ceil().max(1.0) as i32;
            let mut hit: Option<([f32; 3], Option<SessionId>)> = None;
            let mut mob_hit: Option<i64> = None;
            let targets = self.puppet_targets(world, owner, self.projectiles[i].from);
            // a wind charge also bursts on a pearl in the air (either of them may have moved first this tick)
            let pearl = if kind == Kind::WindCharge { self.pearl_ahead(i) } else { None };
            // whoever its path could touch this tick
            let half = (0..3).map(|k| motion[k].abs()).fold(0.0, f32::max) / 2.0;
            let near = self.bodies_around(world, std::array::from_fn(|k| from[k] + motion[k] / 2.0), half + 1.0);
            for s in 1..=steps {
                let t = s as f32 / steps as f32;
                let at = [from[0] + motion[0] * t, from[1] + motion[1] * t, from[2] + motion[2] * t];
                if let Some((_, eid)) = pearl.filter(|p| t >= p.0) {
                    self.projectiles[i].met = Some(eid);
                    hit = Some((at, None));
                    break;
                }
                // players (not the shooter during the first ticks); a trident that already hit only falls
                let dealt = self.projectiles[i].dealt;
                let spares = self.projectiles[i].spares_owner;
                let (wide, below) = if kind == Kind::Fireball { (FIREBALL_REACH, 0.3) } else { (0.4, 0.0) };
                let player = near.iter().filter_map(|s| self.players.get(s).map(|q| (s, q))).find(|(psid, q)| {
                    !dealt
                        && (**psid != owner || age > spares)
                        && {
                            let feet_y = q.pos[1] - EYE_HEIGHT;
                            (at[0] - q.pos[0]).abs() < wide && (at[2] - q.pos[2]).abs() < wide && at[1] >= feet_y - below && at[1] <= feet_y + 1.9 + below
                        }
                });
                if let Some((psid, _)) = player {
                    hit = Some((at, Some(*psid)));
                    break;
                }
                if let Some((eid, ..)) = targets.iter().find(|t| !dealt && inside(at, t)) {
                    hit_puppets.push((i, *eid));
                    hit = Some((at, None));
                    break;
                }
                if let Some(eid) = self.mob_at(world, at, None).filter(|_| !dealt) {
                    mob_hit = Some(eid);
                    hit = Some((at, None));
                    break;
                }
                let bpos = [at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32];
                // never load chunks for a projectile: it stops where the loaded world ends
                if !self.worlds.worlds[world].is_loaded(bpos) {
                    hit = Some((at, None));
                    break;
                }
                let b = self.worlds.worlds[world].get_block(bpos, &self.gd);
                if self.gd.is_solid(b) {
                    let (mut free, mut inside) = ((s - 1) as f32 / steps as f32, t);
                    let cell = |t: f32| -> [i32; 3] { std::array::from_fn(|k| (from[k] + motion[k] * t).floor() as i32) };
                    for _ in 0..if kind.stops_at_the_face() { 10 } else { 0 } {
                        let half = (free + inside) / 2.0;
                        let there = self.worlds.worlds[world].get_block(cell(half), &self.gd);
                        if self.gd.is_solid(there) { inside = half } else { free = half }
                    }
                    let (out, block) = (cell(free), cell(inside));
                    self.projectiles[i].face = std::array::from_fn(|k| (out[k] - block[k]) as f32);
                    let t = if kind.stops_at_the_face() { free } else { t };
                    hit = Some((std::array::from_fn(|k| from[k] + motion[k] * t), None));
                    break;
                }
            }
            if let (Kind::Fireball, Some((at, Some(target)))) = (kind, hit) {
                let pr = &mut self.projectiles[i];
                (pr.pos, pr.waiting) = (at, Some((age + FIREBALL_WAIT, target)));
                let pk = protocol::move_projectile(pr.entity_id, at, motion, false);
                let still = protocol::set_actor_motion(pr.entity_id, [0.0; 3]);
                let eid = pr.entity_id;
                self.thing_moves(eid, at, &pk);
                self.tell_thing(eid, &still);
                continue;
            }
            if kind == Kind::Trident {
                let target = match (mob_hit, hit) {
                    (Some(eid), _) => Some(mobs::Ent::Mob(eid)),
                    (None, Some((_, Some(psid)))) => Some(mobs::Ent::Player(psid)),
                    _ => None,
                };
                if let Some(t) = target {
                    self.trident_hit(i, t);
                    continue;
                }
            }
            if kind == Kind::Arrow && self.projectiles[i].pierce > 0 {
                let target = match (mob_hit, hit) {
                    (Some(e), _) => Some(mobs::Ent::Mob(e)),
                    (None, Some((_, Some(s)))) => Some(mobs::Ent::Player(s)),
                    _ => None,
                };
                if let Some(t) = target {
                    let key = match t {
                        mobs::Ent::Mob(e) => e,
                        mobs::Ent::Player(s) => -(s as i64) - 1,
                    };
                    if !self.projectiles[i].pierced.contains(&key) {
                        self.projectiles[i].pierced.push(key);
                        self.projectiles[i].pierce -= 1;
                        self.arrow_pierce_damage(i, t);
                    }
                    // it goes on through
                    let pr = &mut self.projectiles[i];
                    pr.pos = to;
                    pr.motion = [motion[0] * 0.99, motion[1] * 0.99 - pr.gravity, motion[2] * 0.99];
                    let (eid, pos, motion) = (pr.entity_id, pr.pos, pr.motion);
                    self.thing_moves(eid, pos, &protocol::move_projectile(eid, pos, motion, false));
                    continue;
                }
            }
            if let Some(eid) = mob_hit {
                done.push((i, None));
                hit_mobs.push((i, eid, hit.map(|h| h.0).unwrap_or(to)));
                continue;
            }
            if let Some((at, None)) = hit.filter(|_| hit_puppets.last().is_none_or(|h| h.0 != i)) {
                if matches!(kind, Kind::Arrow | Kind::Trident) && self.worlds.worlds[world].is_loaded([at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32]) {
                    // the arrow sticks in the block, its tip just inside
                    let len = (motion[0].powi(2) + motion[1].powi(2) + motion[2].powi(2)).sqrt().max(0.01);
                    let pr = &mut self.projectiles[i];
                    pr.pos = [at[0] - motion[0] / len * 0.05, at[1] - motion[1] / len * 0.05, at[2] - motion[2] / len * 0.05];
                    pr.stuck = 1;
                    landed.push((pr.entity_id, at));
                    let (eid, at2) = (pr.entity_id, pr.pos);
                    self.thing_moves(eid, at2, &protocol::move_projectile(eid, at2, motion, true));
                    let snd = if kind == Kind::Trident { "item.trident.hit_ground" } else { "bow.hit" };
                    self.tell_world(world, &protocol::level_sound_event(snd, at2, -1));
                    continue;
                }
            }
            if let Some(h) = hit {
                done.push((i, Some(h)));
                continue;
            }
            let drag = match kind {
                Kind::Hook => self.rules(world).rod_drag,
                Kind::WindCharge => 1.0,
                _ => 0.99,
            };
            let pr = &mut self.projectiles[i];
            pr.pos = to;
            let g = pr.gravity;
            pr.motion = [motion[0] * drag, motion[1] * drag - g, motion[2] * drag];
            let (eid, pos, motion) = (pr.entity_id, pr.pos, pr.motion);
            self.thing_moves(eid, pos, &protocol::move_projectile(eid, pos, motion, false));
        }
        for (i, hit) in done.into_iter().rev() {
            let pr = self.projectiles.swap_remove(i);
            self.thing_goes(pr.entity_id);
            if let Some(&(_, eid, at)) = hit_mobs.iter().find(|h| h.0 == i) {
                if pr.kind == Kind::Arrow {
                    self.tell_world(pr.world, &protocol::level_sound_event("bow.hit", at, -1));
                }
                self.projectile_hit_mob(&pr, eid, at);
                continue;
            }
            if let Some((at, target)) = hit {
                let body = hit_puppets.iter().find(|h| h.0 == i).map(|h| h.1);
                if pr.kind == Kind::Arrow && (target.is_some() || body.is_some()) {
                    self.tell_world(pr.world, &protocol::level_sound_event("bow.hit", at, -1));
                }
                self.projectile_hit(pr, at, target, body);
            }
        }
        // stuck in a block: a plugin that refuses the hit makes it vanish
        for (eid, at) in landed {
            let Some(pr) = self.projectiles.iter().find(|p| p.entity_id == eid) else { continue };
            if self.plugins_allow(self.hit_event(pr, at, None, None)) {
                continue;
            }
            if let Some(i) = self.projectiles.iter().position(|p| p.entity_id == eid) {
                self.projectiles.swap_remove(i);
                self.thing_goes(eid);
            }
        }
    }

    /// How far along this tick (0 to 1) projectile `i` meets a pearl, and which.
    fn pearl_ahead(&self, i: usize) -> Option<(f32, i64)> {
        let me = &self.projectiles[i];
        let pearls = self.projectiles.iter().enumerate().filter(|(_, p)| p.kind == Kind::EnderPearl && p.world == me.world);
        let meets = pearls.filter_map(|(n, p)| {
            // those before it in the list already moved this tick
            let start = if n < i { std::array::from_fn(|k| p.pos[k] - p.motion[k]) } else { p.pos };
            let (t, far) = closest(me.pos, me.motion, start, p.motion);
            (far <= PEARL_REACH).then_some((t, p.entity_id))
        });
        meets.min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// A player hit a fireball or a wind charge: it goes where they look, and is theirs from now on.
    /// False when the entity is neither.
    pub(crate) fn return_fireball(&mut self, sid: SessionId, eid: i64) -> bool {
        let Some(i) = self.projectiles.iter().position(|p| p.entity_id == eid && matches!(p.kind, Kind::Fireball | Kind::WindCharge)) else { return false };
        let Some(p) = self.players.get(&sid) else { return true };
        let pr = &mut self.projectiles[i];
        let d2: f32 = (0..3).map(|k| (p.pos[k] - pr.pos[k]).powi(2)).sum();
        // the one who shot it cannot speed it up on its way out
        let own = pr.owner == sid && pr.waiting.is_none();
        if p.dead || p.bodiless() || p.world != pr.world || own || d2 > 36.0 {
            return true;
        }
        pr.motion = look_vector(p.rot[0], p.rot[1]).map(|c| c * pr.speed);
        (pr.owner, pr.waiting) = (sid, None);
        pr.spares_owner = if pr.kind == Kind::WindCharge { u32::MAX } else { pr.age + 20 };
        let (world, at, motion) = (pr.world, pr.pos, pr.motion);
        self.tell_thing(eid, &protocol::set_actor_motion(eid, motion));
        self.tell_world(world, &protocol::actor_sound("attack.strong", at, "minecraft:player", -1));
        true
    }

    /// The `hittable` entities of plugins a projectile can stop on: (entity, middle of the feet, half
    /// the width, height).
    pub(crate) fn puppet_targets(&self, world: usize, owner: SessionId, from: Option<i64>) -> Vec<(i64, [f32; 3], f32, f32)> {
        let who = self.players.get(&owner);
        let there = self.puppets.iter().filter(|p| p.world == world && p.hittable && !p.pose.invisible && Some(p.eid) != from);
        // one shown only to some is not in the way of the others
        let seen = there.filter(|p| who.is_none_or(|w| p.allowed(w)));
        seen.map(|p| (p.eid, p.pos, p.body()[0] / 2.0 + 0.1, p.body()[1] + 0.1)).collect()
    }

    /// An entity of a plugin shoots from its eyes along `dir` (any length).
    pub(crate) fn puppet_shoots(&mut self, i: usize, kind: Kind, dir: [f32; 3], speed: f32) -> Option<&mut Projectile> {
        let len = dir.iter().map(|d| d * d).sum::<f32>().sqrt();
        if len < 1e-6 {
            return None;
        }
        let dir = dir.map(|d| d / len);
        let pup = &self.puppets[i];
        let (world, shooter) = (pup.world, pup.eid);
        let eyes = pup.pos[1] + pup.body()[1] * 0.9;
        let start = [pup.pos[0] + dir[0] * 0.3, eyes - 0.1, pup.pos[2] + dir[2] * 0.3];
        let motion = dir.map(|d| d * speed);
        let eid = self.next_entity_id;
        self.next_entity_id += 1;
        self.thing_flies(eid, world, start, protocol::add_projectile(eid, kind.entity(), start, motion, shooter, None), NO_OWNER);
        self.tell_world(world, &kind.launch_sound(start));
        let gravity = if kind == Kind::Hook { self.rules(world).rod_gravity } else { kind.gravity() };
        self.projectiles.push(Projectile { entity_id: eid, world, kind, owner: NO_OWNER, from: Some(shooter), pos: start, motion, age: 0, gravity, power: 0, punch: 0, pickup: false, potion: 0, critical: false, flame: false, stuck: 0, item: None, dealt: false, pierce: 0, pierced: Vec::new(), speed, spares_owner: 5, face: [0.0; 3], waiting: None, met: None });
        self.projectiles.last_mut()
    }

    /// What the plugins hear about a projectile that hit something (`target`: a player, `body`: an
    /// entity of a plugin).
    fn hit_event(&self, pr: &Projectile, at: [f32; 3], target: Option<SessionId>, body: Option<i64>) -> serde_json::Value {
        let owner_name = self.players.get(&pr.owner).map(|p| p.name.clone()).unwrap_or_default();
        serde_json::json!({
            "event": "projectile_hit", "player": owner_name, "projectile": pr.kind.name(), "entity": pr.entity_id,
            "world": self.worlds.worlds[pr.world].folder, "x": at[0], "y": at[1], "z": at[2],
            "motion": pr.motion, "target": target.and_then(|t| self.players.get(&t)).map(|t| t.name.clone()),
            "shooter": pr.from, "target_entity": body,
        })
    }

    /// The damage of an arrow that comes this fast.
    fn arrow_damage(pr: &Projectile) -> f32 {
        let speed = pr.motion.iter().map(|m| m * m).sum::<f32>().sqrt();
        let mut dmg = (speed * 2.0).ceil();
        if pr.power > 0 {
            dmg *= 1.0 + 0.25 * (pr.power as f32 + 1.0);
        }
        if pr.critical {
            dmg += (rand::random::<u32>() % (dmg as u32 / 2 + 2)) as f32;
        }
        dmg
    }

    /// Who is behind the damage of a projectile.
    fn shot_by(pr: &Projectile, name: &'static str) -> combat::Source {
        match pr.from {
            Some(eid) => combat::Source { projectile: Some(name), loose: true, ..combat::Source::mob("projectile", eid) },
            None => combat::Source::shot(name, pr.owner),
        }
    }

    fn projectile_hit(&mut self, pr: Projectile, at: [f32; 3], target: Option<SessionId>, body: Option<i64>) {
        let owner_name = self.players.get(&pr.owner).map(|p| p.name.clone()).unwrap_or_default();
        if !self.plugins_allow(self.hit_event(&pr, at, target, body)) {
            return;
        }
        if let Some(eid) = body {
            let by = match pr.kind {
                Kind::Snowball => Some(Pusher::Snowball),
                Kind::Egg => Some(Pusher::Egg),
                Kind::EnderPearl => Some(Pusher::EnderPearl),
                Kind::Arrow => Some(Pusher::Arrow),
                Kind::Hook => Some(Pusher::FishingRod),
                Kind::Trident => Some(Pusher::Trident),
                _ => None,
            };
            if let Some(by) = by {
                let own = if by == Pusher::EnderPearl { [0.0; 2] } else { [0.4, 0.4] };
                let kb = self.rules(pr.world).push(by, [pr.motion[0], pr.motion[2]], own);
                let damage = match pr.kind {
                    Kind::Arrow => Self::arrow_damage(&pr),
                    Kind::Trident => 8.0,
                    _ => 0.0,
                };
                self.tell_puppet_hit(eid, &Self::shot_by(&pr, pr.kind.name()), damage, kb, serde_json::json!({"critical": pr.critical, "fire": pr.flame as u32}));
            }
        }
        match pr.kind {
            Kind::EnderPearl => {
                // who it hits is pushed where the world says so
                if let Some(victim) = target.filter(|v| *v != pr.owner && self.rules(pr.world).push_of(Pusher::EnderPearl).is_some()) {
                    let kb = self.rules(pr.world).push(Pusher::EnderPearl, [pr.motion[0], pr.motion[2]], [0.0; 2]);
                    let victim_name = self.players.get(&victim).map(|p| p.name.clone()).unwrap_or_default();
                    self.damage_player(victim, 0.0, &victim_name, false, Some(kb), combat::Source::shot("ender_pearl", pr.owner));
                }
                self.land_pearl(&pr, at);
            }
            Kind::WindCharge => self.burst_wind_charge(&pr, at, target.map(mobs::Ent::Player), body),
            Kind::Arrow => {
                if let Some(victim) = target {
                    let dmg = Self::arrow_damage(&pr);
                    let origin = [at[0] - pr.motion[0], at[1], at[2] - pr.motion[2]];
                    if self.shield_blocks(victim, origin, dmg, false) {
                        return;
                    }
                    // (a push set by the world is exact: Punch adds nothing to it)
                    let own = [0.4 + 0.6 * pr.punch as f32, if pr.punch > 0 { 0.5 } else { 0.4 }];
                    let kb = self.rules(pr.world).push(Pusher::Arrow, [pr.motion[0], pr.motion[2]], own);
                    let victim_name = self.players.get(&victim).map(|p| p.name.clone()).unwrap_or_default();
                    let hit = self.damage_player(victim, dmg, &format!("§c{victim_name} foi flechado por {owner_name}"), false, Some(kb), Self::shot_by(&pr, "arrow"));
                    if hit && pr.flame {
                        self.ignite_player(victim, 100);
                    }
                } else if pr.pickup {
                    // the arrow lands as an item that can be picked up again
                    if let Some(info) = self.gd.items_by_name.get("minecraft:arrow") {
                        let item = ItemDesc {
                            id: info.id,
                            count: 1,
                            meta: 0,
                            stack_id: 0,
                            block_runtime_id: 0,
                            extra: ceres_world::extra_data(None),
                        };
                        let back = [at[0] - pr.motion[0] * 0.1, at[1] - pr.motion[1] * 0.1, at[2] - pr.motion[2] * 0.1];
                        self.spawn_item(pr.world, back, [0.0; 3], item, 10);
                    }
                }
            }
            Kind::SplashPotion | Kind::LingeringPotion => {
                self.burst_potion(pr.world, at, pr.potion, pr.kind == Kind::LingeringPotion, target, pr.owner);
            }
            Kind::XpBottle => self.burst_xp_bottle(pr.world, at),
            Kind::Fireball => self.explode_with(pr.world, at, &mobs::fight::Blast { power: 1.0, attacker: Some(pr.owner), ..Default::default() }),
            Kind::Trident => {
                // stopped where the loaded world ends: it lands there as an item
                if let Some(it) = pr.item.clone().filter(|_| pr.pickup) {
                    self.spawn_item(pr.world, at, [0.0; 3], it, 10);
                }
            }
            Kind::Snowball | Kind::Egg | Kind::Hook => {
                if let Some(victim) = target {
                    // no damage to players, only a push (and the hurt flash)
                    let by = match pr.kind {
                        Kind::Egg => Pusher::Egg,
                        Kind::Hook => Pusher::FishingRod,
                        _ => Pusher::Snowball,
                    };
                    let kb = self.rules(pr.world).push(by, [pr.motion[0], pr.motion[2]], [0.4, 0.4]);
                    let victim_name = self.players.get(&victim).map(|p| p.name.clone()).unwrap_or_default();
                    self.damage_player(victim, 0.0, &victim_name, false, Some(kb), Self::shot_by(&pr, pr.kind.name()));
                }
            }
        }
    }
}

/// Whether a point is in the body of one of `puppet_targets`.
pub(crate) fn inside(at: [f32; 3], (_, feet, half, height): &(i64, [f32; 3], f32, f32)) -> bool {
    (at[0] - feet[0]).abs() < *half && (at[2] - feet[2]).abs() < *half && at[1] >= feet[1] && at[1] <= feet[1] + height
}

fn sid_owner_eid(server: &Server, sid: SessionId) -> i64 {
    server.players.get(&sid).map(|p| p.entity_id).unwrap_or(-1)
}

impl Server {
    /// A player's projectile hit a mob: arrows hurt it, snowballs and eggs push it, potions burst.
    fn projectile_hit_mob(&mut self, pr: &Projectile, eid: i64, at: [f32; 3]) {
        let speed = (pr.motion[0].powi(2) + pr.motion[1].powi(2) + pr.motion[2].powi(2)).sqrt();
        let from = [at[0] - pr.motion[0] * 5.0, at[1], at[2] - pr.motion[2] * 5.0];
        let who = Some(mobs::Ent::Player(pr.owner));
        match pr.kind {
            Kind::Arrow => {
                let mut dmg = (speed * 2.0).ceil();
                if pr.power > 0 {
                    dmg *= 1.0 + 0.25 * (pr.power as f32 + 1.0);
                }
                let tick = self.ticks;
                self.mobsys.player_attacked.insert(pr.owner, (mobs::Ent::Mob(eid), tick));
                self.with_mob(eid, |s, m| s.hurt(m, dmg, "projectile", who, Some(from)));
            }
            Kind::Snowball | Kind::Egg => {
                // snowballs hurt blazes (filter in snowball.json), otherwise only a push
                let blaze = self.mob_ref(eid).is_some_and(|m| m.t.is("blaze"));
                self.with_mob(eid, |s, m| {
                    if blaze && pr.kind == Kind::Snowball {
                        s.hurt(m, 3.0, "projectile", who, Some(from));
                    } else {
                        let h = (pr.motion[0].powi(2) + pr.motion[2].powi(2)).sqrt().max(0.01);
                        m.motion = [pr.motion[0] / h * 0.3, 0.2, pr.motion[2] / h * 0.3];
                        m.last_hurt_by = who;
                    }
                });
            }
            Kind::SplashPotion | Kind::LingeringPotion => {
                self.burst_potion(pr.world, at, pr.potion, pr.kind == Kind::LingeringPotion, None, pr.owner);
            }
            Kind::Trident | Kind::Hook => {}
            Kind::Fireball => self.explode_with(pr.world, at, &mobs::fight::Blast { power: 1.0, attacker: Some(pr.owner), ..Default::default() }),
            Kind::XpBottle => self.burst_xp_bottle(pr.world, at),
            Kind::EnderPearl => self.land_pearl(pr, at),
            Kind::WindCharge => self.burst_wind_charge(pr, at, Some(mobs::Ent::Mob(eid)), None),
        }
    }
}

impl Server {
    /// The thrower of a pearl goes to where it stopped, and the landing hurts like a fall: armor
    /// does nothing against it, its Protection and Feather Falling do.
    fn land_pearl(&mut self, pr: &Projectile, at: [f32; 3]) {
        let Some(p) = self.players.get(&pr.owner).filter(|p| p.world == pr.world && !p.dead) else { return };
        let (from, name, mortal) = (p.feet(), p.name.clone(), p.gamemode == 0 || p.gamemode == 2);
        let Some(to) = self.room_for_body(pr.world, at, pr.motion) else { return };
        if !self.teleport_allowed(pr.owner, pr.world, to, "pearl") {
            return;
        }
        self.tell_world(pr.world, &protocol::level_event(2013, from, 0)); // ParticlesTeleport
        self.tell_world(pr.world, &protocol::actor_sound("teleport", from, "minecraft:player", -1));
        self.teleport(pr.owner, to);
        self.tell_world(pr.world, &protocol::actor_sound("teleport", to, "minecraft:player", -1));
        if mortal {
            self.damage_player(pr.owner, PEARL_DAMAGE, &format!("§c{name} caiu"), true, None, combat::Source::of("fall"));
        }
    }

    /// The closest place to `at` (a free point, reached with this motion) where a body fits without
    /// touching a block: beside the wall, under the ceiling, on the floor. None: nowhere near.
    fn room_for_body(&mut self, world: usize, at: [f32; 3], motion: [f32; 3]) -> Option<[f32; 3]> {
        let len = motion.iter().map(|m| m * m).sum::<f32>().sqrt().max(1e-3);
        // in a hole too small for a body, the last place before it
        for back in 0..=12 {
            let p: [f32; 3] = std::array::from_fn(|k| at[k] - motion[k] / len * back as f32 * 0.25);
            let mut places = body_places(p);
            places.sort_by(|a, b| mobs::filters_dist(*a, p).total_cmp(&mobs::filters_dist(*b, p)));
            if let Some(to) = places.into_iter().find(|to| self.fits(world, *to)) {
                return Some(to);
            }
        }
        None
    }
}

/// Feet of the bodies that could stand around a free point: right there, off the walls of its cell,
/// lower for what is above the head, one step up.
fn body_places(p: [f32; 3]) -> Vec<[f32; 3]> {
    const SIDE: f32 = 0.31;
    const TALL: f32 = 1.81;
    let beside = |v: f32| [v, v.floor() + SIDE, v.floor() + 1.0 - SIDE];
    let top = (p[1] + TALL).floor();
    let heights = [p[1], top - TALL, top - 1.0 - TALL, p[1].floor() + 1.0];
    let mut out = Vec::with_capacity(36);
    for y in heights {
        for x in beside(p[0]) {
            out.extend(beside(p[2]).map(|z| [x, y, z]));
        }
    }
    out
}

/// what landing with a pearl takes
const PEARL_DAMAGE: f32 = 5.0;
const ENCHANT_IMPALING: i16 = 29;
const ENCHANT_LOYALTY: i16 = 31;
const ENCHANT_CHANNELING: i16 = 32;

impl Server {
    /// A thrown trident hits a player or a mob: 8 damage (+2.5 per Impaling level on creatures
    /// of the water), then it bounces off and falls.
    fn trident_hit(&mut self, i: usize, target: mobs::Ent) {
        let (owner, motion, pos, world) = {
            let pr = &self.projectiles[i];
            (pr.owner, pr.motion, pr.pos, pr.world)
        };
        let item = self.projectiles[i].item.clone().unwrap_or_default();
        let impaling = blocks::enchant_level(&item, ENCHANT_IMPALING) as f32;
        let kb = self.rules(world).push(Pusher::Trident, [motion[0], motion[2]], [0.4, 0.4]);
        let owner_name = self.players.get(&owner).map(|p| p.name.clone()).unwrap_or_default();
        match target {
            mobs::Ent::Player(victim) => {
                if victim != owner {
                    let name = self.players.get(&victim).map(|p| p.name.clone()).unwrap_or_default();
                    let rain = self.raining(world);
                    let wet = self.mobsys.penv.get(&victim).is_some_and(|e| e.in_water || (rain && e.sky));
                    let dmg = 8.0 + if wet { 2.5 * impaling } else { 0.0 };
                    let origin = [pos[0] - motion[0], pos[1], pos[2] - motion[2]];
                    if !self.shield_blocks(victim, origin, dmg, false) {
                        self.damage_player(victim, dmg, &format!("§c{name} foi empalado por {owner_name}"), false, Some(kb), combat::Source::shot("trident", owner));
                    }
                }
            }
            mobs::Ent::Mob(eid) => {
                // Bedrock's Impaling: anything touching water or in the rain under the sky
                let rain = self.raining(world);
                let wet = self.mob_ref(eid).is_some_and(|m| m.env.in_water || (rain && m.env.sky));
                let dmg = 8.0 + if wet { 2.5 * impaling } else { 0.0 };
                let tick = self.ticks;
                self.mobsys.player_attacked.insert(owner, (mobs::Ent::Mob(eid), tick));
                let from = [pos[0] - motion[0] * 5.0, pos[1], pos[2] - motion[2] * 5.0];
                self.with_mob(eid, |s, m| s.hurt(m, dmg, "projectile", Some(mobs::Ent::Player(owner)), Some(from)));
            }
        }
        self.tell_world(world, &protocol::level_sound_event("item.trident.hit", pos, -1));
        if blocks::enchant_level(&item, ENCHANT_CHANNELING) > 0 {
            if let Some(at) = self.subj(target).map(|s| s.feet()) {
                self.channeling_strike(world, at);
            }
        }
        let pr = &mut self.projectiles[i];
        pr.dealt = true;
        pr.motion = [-motion[0] * 0.01, -0.1, -motion[2] * 0.01];
    }

    /// Loyalty: after a hit (or stuck in a block) the trident flies back to its thrower.
    /// Some(true) = it arrived (remove it), Some(false) = moved this tick, None = not returning.
    fn trident_return(&mut self, i: usize) -> Option<bool> {
        let pr = &self.projectiles[i];
        if pr.kind != Kind::Trident || !(pr.dealt || pr.stuck > 0) {
            return None;
        }
        let item = pr.item.clone()?;
        let loyalty = blocks::enchant_level(&item, ENCHANT_LOYALTY);
        if loyalty == 0 || (pr.stuck > 0 && pr.stuck < 10) {
            return None;
        }
        let (owner, world, eid, pos) = (pr.owner, pr.world, pr.entity_id, pr.pos);
        let p = self.players.get(&owner).filter(|p| p.world == world && !p.dead && p.state == State::Spawned)?;
        let (target, peid) = ([p.pos[0], p.pos[1] - 0.4, p.pos[2]], p.entity_id);
        let d = [target[0] - pos[0], target[1] - pos[1], target[2] - pos[2]];
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len < 1.5 {
            self.tell_thing(eid, &protocol::take_item_actor(eid, peid));
            self.tell_world(world, &protocol::level_sound_event("item.trident.return", target, -1));
            if self.projectiles[i].pickup {
                self.give_stack(owner, item);
            }
            return Some(true);
        }
        let step = (0.4 + 0.25 * loyalty as f32).min(len);
        let motion = [d[0] / len * step, d[1] / len * step, d[2] / len * step];
        let pr = &mut self.projectiles[i];
        pr.stuck = 0;
        pr.dealt = true;
        pr.pos = [pos[0] + motion[0], pos[1] + motion[1], pos[2] + motion[2]];
        pr.motion = motion;
        let new_pos = pr.pos;
        let pk = protocol::move_projectile(eid, new_pos, [-motion[0], -motion[1], -motion[2]], false);
        self.thing_moves(eid, new_pos, &pk);
        Some(false)
    }
}

impl Server {
    /// Gives the arrow fired last by a crossbow its Piercing level.
    pub(crate) fn set_last_pierce(&mut self, level: u8) {
        if let Some(pr) = self.projectiles.last_mut() {
            pr.pierce = level;
        }
    }

    /// A piercing arrow hurts what it passes through, as an arrow does.
    fn arrow_pierce_damage(&mut self, i: usize, target: mobs::Ent) {
        let (motion, pos, owner, world) = (self.projectiles[i].motion, self.projectiles[i].pos, self.projectiles[i].owner, self.projectiles[i].world);
        let speed = (motion[0].powi(2) + motion[1].powi(2) + motion[2].powi(2)).sqrt();
        let dmg = (speed * 2.0).ceil();
        match target {
            mobs::Ent::Player(victim) => {
                if victim == owner {
                    return;
                }
                let name = self.players.get(&victim).map(|p| p.name.clone()).unwrap_or_default();
                let owner_name = self.players.get(&owner).map(|p| p.name.clone()).unwrap_or_default();
                let kb = self.rules(world).push(Pusher::Arrow, [motion[0], motion[2]], [0.4, 0.4]);
                self.damage_player(victim, dmg, &format!("§c{name} foi flechado por {owner_name}"), false, Some(kb), combat::Source::shot("arrow", owner));
            }
            mobs::Ent::Mob(eid) => {
                let from = [pos[0] - motion[0] * 5.0, pos[1], pos[2] - motion[2] * 5.0];
                self.with_mob(eid, |s, m| s.hurt(m, dmg, "projectile", Some(mobs::Ent::Player(owner)), Some(from)));
            }
        }
    }
}

impl Server {
    /// A bottle o' enchanting breaks: blue splash, glass sound and 3-11 experience (as
    /// PowerNukkitX's EntityXpBottle).
    fn burst_xp_bottle(&mut self, world: usize, at: [f32; 3]) {
        self.tell_world(world, &protocol::level_event(2002, at, 0x0038_5dc6)); // potion splash particles
        self.tell_world(world, &protocol::level_sound_event("glass", at, -1));
        self.spawn_xp(world, at, 3 + rand::random::<u32>() % 9);
    }
}

/// Owner of projectiles nobody threw (dispensers).
pub(crate) const NO_OWNER: SessionId = SessionId::MAX;

impl Server {
    /// A dispenser shoots the item named `name` (arrows, snowballs, eggs, potions, bottles o'
    /// enchanting) from `at` along `dir`; false when it is not a projectile.
    pub(crate) fn dispense_projectile(&mut self, world: usize, at: [f32; 3], dir: [f32; 3], name: &str, meta: u32) -> bool {
        let (kind, speed) = match name {
            "minecraft:arrow" => (Kind::Arrow, 1.1),
            "minecraft:snowball" => (Kind::Snowball, 1.1),
            "minecraft:egg" => (Kind::Egg, 1.1),
            "minecraft:splash_potion" => (Kind::SplashPotion, 0.6),
            "minecraft:lingering_potion" => (Kind::LingeringPotion, 0.6),
            "minecraft:experience_bottle" => (Kind::XpBottle, 0.7),
            _ => return false,
        };
        let jitter = || (rand::random::<f32>() - 0.5) * 0.06;
        let motion = [dir[0] * speed + jitter(), dir[1] * speed + jitter(), dir[2] * speed + jitter()];
        let eid = self.next_entity_id;
        self.next_entity_id += 1;
        let aux = matches!(kind, Kind::SplashPotion | Kind::LingeringPotion).then_some(meta as i16);
        self.thing_flies(eid, world, at, protocol::add_projectile(eid, kind.entity(), at, motion, -1, aux), NO_OWNER);
        let pickup = kind == Kind::Arrow;
        self.projectiles.push(Projectile {
            entity_id: eid,
            world,
            kind,
            owner: NO_OWNER,
            from: None,
            pos: at,
            motion,
            gravity: kind.gravity(),
            age: 0,
            power: 0,
            punch: 0,
            pickup,
            potion: meta,
            critical: false,
            flame: false,
            stuck: 0,
            item: None,
            dealt: false,
            pierce: 0,
            pierced: Vec::new(),
            speed,
            spares_owner: 5,
            face: [0.0; 3],
            waiting: None, met: None,
        });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::closest;

    #[test]
    fn a_wind_charge_meets_the_pearl_it_chases() {
        // two blocks behind, 0.75 faster: not in this tick
        let (t, far) = closest([0.0; 3], [2.25, 0.0, 0.0], [2.0, 0.0, 0.0], [1.5, 0.0, 0.0]);
        assert!(t == 1.0 && (far - 1.25).abs() < 1e-5, "{t} {far}");
        // half a block behind: it passes through it
        let (t, far) = closest([0.0; 3], [2.25, 0.0, 0.0], [0.5, 0.3, 0.0], [1.5, 0.0, 0.0]);
        assert!((t - 0.6667).abs() < 1e-3 && (far - 0.3).abs() < 1e-5, "{t} {far}");
        // crossing: both at the same place half way
        let (t, far) = closest([-1.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 2.0, 0.0]);
        assert!((t - 0.5).abs() < 1e-5 && far < 1e-5, "{t} {far}");
    }
}
