//! Fishing rods: using one casts a bobber (`minecraft:fishing_hook`, its owner set so the client
//! draws the line). In water it floats and, after 5 to 30 seconds (Lure takes 5 s off per level),
//! a fish bites for a second or two; reeling in then catches loot from
//! `loot_tables/gameplay/fishing.json` (Luck of the Sea favours treasure) with 1 to 6 experience.
//! A bobber that hooks a mob or a player pulls it in; one stuck in the ground just comes back.

use super::*;
use ceres_protocol::ItemDesc;

const EYE_HEIGHT: f32 = 1.62;
const ENCHANT_LUCK_OF_THE_SEA: i16 = 23;
const ENCHANT_LURE: i16 = 24;
const FISHHOOK_BUBBLE: u8 = 11;
const FISHHOOK_HOOKTIME: u8 = 13;
/// LevelEvent "legacy particle" mask and the particle ids (gophertunnel `ParticleType*`)
const PARTICLE: i32 = 0x4000;
const PARTICLE_BUBBLE: i32 = 1;
const PARTICLE_WATER_WAKE: i32 = 25;
/// ticks before the bite when the fish shows up and swims to the bobber
const ATTRACT: u32 = 40;

#[derive(Clone, Copy, PartialEq, Debug)]
enum State {
    Flying,
    Water,
    Ground,
    Hooked(mobs::Ent),
}

pub(crate) struct Bobber {
    entity_id: i64,
    owner: SessionId,
    pub(crate) world: usize,
    pos: [f32; 3],
    motion: [f32; 3],
    state: State,
    /// ticks until a fish bites
    wait: u32,
    /// ticks a fish stays on the hook
    bite: u32,
    /// the fish swimming to the bobber before it bites (its wake shows on the water)
    fish: Option<[f32; 3]>,
    age: u32,
}

impl Server {
    fn held_rod(&self, sid: SessionId) -> Option<ItemDesc> {
        let p = self.players.get(&sid)?;
        let held = p.inventory.held_item();
        (self.gd.items_by_id.get(&held.id)?.name == "minecraft:fishing_rod").then(|| held.clone())
    }

    /// The use button with a fishing rod: cast, or reel in the bobber already out.
    pub(crate) fn use_fishing_rod(&mut self, sid: SessionId) -> bool {
        let Some(rod) = self.held_rod(sid) else { return false };
        if let Some(i) = self.bobbers.iter().position(|b| b.owner == sid) {
            let b = self.bobbers.swap_remove(i);
            self.reel_in(sid, b, &rod);
            return true;
        }
        let Some(p) = self.players.get(&sid) else { return true };
        if p.dead || p.bodiless() {
            return true;
        }
        let (world, pos, rot, eid) = (p.world, p.pos, p.rot, p.entity_id);
        let (pitch, yaw) = (rot[0].to_radians(), rot[1].to_radians());
        let dir = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
        let jitter = || (rand::random::<f32>() - 0.5) * 0.03;
        let speed = self.rules(world).rod_speed;
        let motion = dir.map(|d| d * speed + jitter());
        let start = [pos[0] + dir[0] * 0.4, pos[1] - 0.2, pos[2] + dir[2] * 0.4];
        let bid = self.next_entity_id;
        self.next_entity_id += 1;
        self.thing_flies(bid, world, start, protocol::add_projectile(bid, "minecraft:fishing_hook", start, motion, eid, None), sid);
        self.tell_world(world, &protocol::level_sound_event("throw", start, -1));
        self.swing_arm(sid);
        let lure = blocks::enchant_level(&rod, ENCHANT_LURE) as u32;
        self.bobbers.push(Bobber { entity_id: bid, owner: sid, world, pos: start, motion, state: State::Flying, wait: Self::bite_wait(lure), bite: 0, fish: None, age: 0 });
        true
    }

    fn bite_wait(lure: u32) -> u32 {
        (100 + rand::random::<u32>() % 500).saturating_sub(100 * lure).max(20)
    }

    fn reel_in(&mut self, sid: SessionId, b: Bobber, rod: &ItemDesc) {
        self.thing_goes(b.entity_id);
        let Some(p) = self.players.get(&sid) else { return };
        let (world, eye, survival, name) = (p.world, p.pos, p.gamemode != 1, p.name.clone());
        let hooked = match b.state {
            State::Hooked(mobs::Ent::Player(o)) => self.players.get(&o).map(|q| q.name.clone()),
            _ => None,
        };
        let fish = b.bite > 0 && b.state == State::Water;
        let ev = serde_json::json!({"event": "reel", "player": name, "target": hooked, "fish": fish, "x": b.pos[0], "y": b.pos[1], "z": b.pos[2]});
        if !self.plugins_allow(ev) {
            self.swing_arm(sid);
            return;
        }
        let mut wear = 0;
        match b.state {
            State::Water if b.bite > 0 => {
                let luck = blocks::enchant_level(rod, ENCHANT_LUCK_OF_THE_SEA) as f32;
                let cx = mobs::loot::LootCx { luck, difficulty: self.cfg.difficulty, killed_by_player: true, ..Default::default() };
                // jungle waters have their own fish and junk (bamboo, cocoa beans...)
                let bp = [b.pos[0].floor() as i32, b.pos[1].floor() as i32, b.pos[2].floor() as i32];
                let biome = self.worlds.worlds[world].biome_at(bp, &self.gd);
                let jungle = self.gd.biomes.get(&biome).is_some_and(|bi| bi.tags.iter().any(|t| t == "jungle"));
                let table = if jungle { "loot_tables/gameplay/jungle_fishing.json" } else { "loot_tables/gameplay/fishing.json" };
                let catch = self.roll_loot(table, &cx);
                for it in catch {
                    // the catch flies to the player
                    let d = [eye[0] - b.pos[0], eye[1] - b.pos[1], eye[2] - b.pos[2]];
                    let h = (d[0] * d[0] + d[2] * d[2]).sqrt();
                    let motion = [d[0] * 0.1, d[1] * 0.1 + h.sqrt() * 0.08, d[2] * 0.1];
                    self.spawn_item(world, b.pos, motion, it, 0);
                }
                self.spawn_xp(world, [eye[0], eye[1] - 1.0, eye[2]], 1 + rand::random::<u32>() % 6);
                wear = 1;
            }
            State::Hooked(e) => {
                if let Some(target) = self.subj(e).map(|s| s.feet()) {
                    let d = [eye[0] - target[0], eye[1] - EYE_HEIGHT - target[1], eye[2] - target[2]];
                    let pull = [d[0] * 0.1, d[1] * 0.1 + 0.2, d[2] * 0.1];
                    match e {
                        mobs::Ent::Player(o) => {
                            if let Some(q) = self.players.get(&o) {
                                let pk = protocol::set_actor_motion(q.entity_id, pull);
                                if let Some(q) = self.players.get_mut(&o) {
                                    q.out.push(pk.clone());
                                }
                                self.tell_watchers(o, &pk);
                            }
                        }
                        mobs::Ent::Mob(eid) => {
                            if let Some(m) = self.mobs.iter_mut().find(|m| m.entity_id == eid) {
                                m.motion = pull;
                            }
                        }
                    }
                }
                wear = 3;
            }
            State::Ground => wear = 2,
            _ => {}
        }
        self.tell_world(world, &protocol::level_sound_event("throw", eye, -1));
        self.swing_arm(sid);
        if survival && wear > 0 {
            self.wear_held(sid, wear);
        }
    }

    /// In worlds where the rod has a push of its own (rule `knockback`), the bobber hits as in old
    /// PvP: the red flash and the push, no health taken, as often as a hit of the hand.
    fn rod_hit(&mut self, owner: SessionId, victim: SessionId) {
        let tick = self.ticks;
        let (Some(att), Some(vic)) = (self.players.get(&owner), self.players.get(&victim)) else { return };
        let rules = *self.rules(att.world);
        let unseen = vic.ext.hidden.contains(&att.entity_id) || att.ext.hidden.contains(&vic.entity_id);
        if !rules.pvp || tick < att.ext.rod_ready || unseen || vic.dead || vic.gamemode == 1 || vic.bodiless() || vic.ext.ghost {
            return;
        }
        let mut kb = Some(rules.push(Pusher::FishingRod, [vic.pos[0] - att.pos[0], vic.pos[2] - att.pos[2]], [0.0; 2]));
        let ev = serde_json::json!({
            "event": "damage", "player": vic.name, "amount": 0.0, "final": 0.0, "cause": "projectile", "attacker": att.name,
            "projectile": "fishing_rod", "entity": null, "health": vic.health + vic.absorption, "knockback": kb,
        });
        if self.plugins.list.iter().any(|q| q.enabled) {
            let Some(set) = self.plugins_ask(ev) else { return };
            if let Some(v) = set.get("knockback") {
                kb = combat::json_vec3(v);
            }
        }
        if let Some(att) = self.players.get_mut(&owner) {
            att.ext.rod_ready = tick + rules.hit_delay as u64;
        }
        let Some(vic) = self.players.get_mut(&victim).filter(|p| !p.dead) else { return };
        vic.ext.last_attacker = Some((owner, tick));
        let eid = vic.entity_id;
        self.tell_both(victim, &protocol::actor_event(eid, ceres_protocol::actor_event::HURT_ANIMATION, 0));
        if let Some(kb) = kb {
            self.tell_both(victim, &protocol::set_actor_motion(eid, kb));
        }
    }

    fn rod_hits_puppet(&mut self, owner: SessionId, eid: i64) {
        let (Some(att), Some(pup)) = (self.players.get(&owner), self.puppets.iter().find(|p| p.eid == eid)) else { return };
        let kb = self.rules(att.world).push(Pusher::FishingRod, [pup.pos[0] - att.pos[0], pup.pos[2] - att.pos[2]], [0.4, 0.4]);
        self.tell_puppet_hit(eid, &combat::Source::shot("fishing_rod", owner), 0.0, kb, serde_json::json!({}));
    }

    pub(crate) fn tick_fishing(&mut self) {
        let mut gone = Vec::new();
        for i in 0..self.bobbers.len() {
            let (owner, world) = (self.bobbers[i].owner, self.bobbers[i].world);
            self.bobbers[i].age += 1;
            // the line breaks when the angler goes away or puts the rod down
            let keep = self.players.get(&owner).is_some_and(|p| {
                p.world == world && !p.dead && p.state == super::State::Spawned && {
                    let b = self.bobbers[i].pos;
                    (0..3).map(|k| (p.pos[k] - b[k]).powi(2)).sum::<f32>() < 32.0 * 32.0
                }
            }) && self.held_rod(owner).is_some();
            if !keep || self.bobbers[i].age > 6000 {
                gone.push(i);
                continue;
            }
            let b = &self.bobbers[i];
            let (pos, mut motion, state, eid) = (b.pos, b.motion, b.state, b.entity_id);
            let block_at = |s: &mut Server, p: [f32; 3]| {
                let bp = [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32];
                if !s.worlds.worlds[world].is_loaded(bp) {
                    return (true, false);
                }
                let id = s.worlds.worlds[world].get_block(bp, &s.gd);
                let name = s.gd.block_name(id);
                (s.gd.is_solid(id), name.contains("water"))
            };
            let mut new_pos = pos;
            let mut new_state = state;
            match state {
                State::Flying => {
                    let (gravity, drag) = (self.rules(world).rod_gravity, self.rules(world).rod_drag);
                    // a fast bobber goes over a body in one tick: look along the way
                    let targets = self.puppet_targets(world, owner, None);
                    let steps = (motion.iter().map(|m| m * m).sum::<f32>().sqrt() / 0.4).ceil().clamp(1.0, 25.0);
                    for _ in 0..steps as u32 {
                        let next = [new_pos[0] + motion[0] / steps, new_pos[1] + motion[1] / steps, new_pos[2] + motion[2] / steps];
                        if let Some((body, ..)) = targets.iter().find(|t| projectiles::inside(next, t)) {
                            self.rod_hits_puppet(owner, *body);
                            gone.push(i);
                            break;
                        }
                        // anything with a body on the way gets hooked
                        if let Some(e) = self.entity_at(world, next, None).filter(|e| *e != mobs::Ent::Player(owner)) {
                            if let (mobs::Ent::Player(victim), Some(_)) = (e, self.rules(world).push_of(Pusher::FishingRod)) {
                                self.rod_hit(owner, victim);
                                gone.push(i);
                            }
                            (new_state, new_pos) = (State::Hooked(e), next);
                            break;
                        }
                        let (solid, water) = block_at(self, next);
                        if water {
                            (new_state, new_pos) = (State::Water, next);
                            self.tell_world(world, &protocol::level_sound_event("splash", next, -1));
                            break;
                        }
                        if solid {
                            new_state = State::Ground;
                            if !self.rules(world).rod_stays {
                                gone.push(i);
                            }
                            break;
                        }
                        new_pos = next;
                    }
                    motion = match new_state {
                        State::Flying => [motion[0] * drag, motion[1] * drag - gravity, motion[2] * drag],
                        _ => [0.0; 3],
                    };
                }
                State::Water => {
                    // float at the surface
                    let (_, water_above) = block_at(self, [pos[0], pos[1] + 0.3, pos[2]]);
                    let (_, water_here) = block_at(self, pos);
                    if water_above {
                        new_pos[1] += 0.05;
                    } else if !water_here {
                        new_pos[1] -= 0.05;
                    }
                    let (bite, wait) = (self.bobbers[i].bite, self.bobbers[i].wait);
                    if bite > 0 {
                        self.bobbers[i].bite -= 1;
                        if bite == 1 {
                            let lure = self.held_rod(owner).map(|r| blocks::enchant_level(&r, ENCHANT_LURE) as u32).unwrap_or(0);
                            self.bobbers[i].wait = Self::bite_wait(lure);
                        }
                    } else if wait > 0 {
                        self.bobbers[i].wait -= 1;
                        // as PowerNukkitX's EntityFishingHook: a fish appears 1-2.2 blocks away and
                        // closes 10 % of the distance each tick, leaving a wake
                        if wait == ATTRACT {
                            let r = || (1.0 + rand::random::<f32>() * 1.2) * if rand::random::<bool>() { -1.0 } else { 1.0 };
                            self.bobbers[i].fish = Some([pos[0] + r(), pos[1], pos[2] + r()]);
                        }
                        if let Some(f) = self.bobbers[i].fish.as_mut() {
                            f[0] += (pos[0] - f[0]) * 0.1;
                            f[2] += (pos[2] - f[2]) * 0.1;
                            let at = [f[0], pos[1] + 0.1, f[2]];
                            if rand::random::<u32>() % 100 < 85 {
                                self.tell_world(world, &protocol::level_event(PARTICLE | PARTICLE_WATER_WAKE, at, 0));
                            }
                        }
                        if wait == 21 {
                            self.tell_thing(eid, &protocol::actor_event(eid, FISHHOOK_BUBBLE, 0));
                        }
                        if wait == 1 {
                            self.bobbers[i].fish = None;
                            for _ in 0..5 {
                                let at = [pos[0] + rand::random::<f32>() * 0.5 - 0.25, pos[1] + 0.1, pos[2] + rand::random::<f32>() * 0.5 - 0.25];
                                self.tell_world(world, &protocol::level_event(PARTICLE | PARTICLE_BUBBLE, at, 0));
                            }
                            self.bobbers[i].bite = 20 + rand::random::<u32>() % 20;
                            new_pos[1] -= 0.2; // the bobber dips
                            self.tell_thing(eid, &protocol::actor_event(eid, FISHHOOK_HOOKTIME, 0));
                            self.tell_world(world, &protocol::level_sound_event("splash", pos, -1));
                        }
                    }
                }
                State::Hooked(e) => match self.subj(e) {
                    Some(s) => {
                        let f = s.feet();
                        new_pos = [f[0], f[1] + 1.0, f[2]];
                    }
                    None => new_state = State::Flying,
                },
                State::Ground => {}
            }
            let b = &mut self.bobbers[i];
            b.motion = motion;
            b.state = new_state;
            if new_pos != b.pos {
                b.pos = new_pos;
                self.thing_moves(eid, new_pos, &protocol::move_actor_absolute(eid, new_pos, false, false));
            }
        }
        for i in gone.into_iter().rev() {
            let b = self.bobbers.swap_remove(i);
            self.thing_goes(b.entity_id);
        }
    }
}
