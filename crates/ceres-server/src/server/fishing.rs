//! Fishing rods: using one casts a bobber (`minecraft:fishing_hook`, its owner set so the client
//! draws the line). In water it floats and, after 5 to 30 seconds (Lure takes 5 s off per level),
//! a fish bites for a second or two; reeling in then catches loot from
//! `loot_tables/gameplay/fishing.json` (Luck of the Sea favours treasure) with 1 to 6 experience.
//! A bobber that hooks a mob or a player goes with it and pulls it in; one that hits a wall slides
//! down to the floor and lies there. The numbers are those of the official server, measured.

use super::*;
use ceres_protocol::ItemDesc;

const EYE_HEIGHT: f32 = 1.62;
const ENCHANT_LUCK_OF_THE_SEA: i16 = 23;
const ENCHANT_LURE: i16 = 24;
const FISHHOOK_BUBBLE: u8 = 11;
const FISHHOOK_HOOKTIME: u8 = 13;
/// Metadata: who the hook holds
const TARGET: u32 = 6;
/// LevelEvent "legacy particle" mask and the particle ids (gophertunnel `ParticleType*`)
const PARTICLE: i32 = 0x4000;
const PARTICLE_BUBBLE: i32 = 1;
const PARTICLE_WATER_WAKE: i32 = 25;
/// ticks before the bite when the fish shows up and swims to the bobber
const ATTRACT: u32 = 40;
/// Half the width of a bobber, and its height.
const HALF: f32 = 0.075;
const HIGH: f32 = 0.15;
/// How far around a body the line still catches it, as in PocketMine and PowerNukkitX.
const AROUND: f32 = 0.3;
/// What touches a wall stays this far from it (coordinates have few decimals far from 0).
const GAP: f32 = 0.01;
/// A bobber floats this much above the water, and goes up and down `WAVE` around it.
const FLOATS: f32 = 0.066;
const WAVE: f32 = 0.045;
const WAVE_TICKS: f32 = 30.0;
/// Who goes further than this in a tick was teleported: off the hook.
const SLIPS: f32 = 8.0;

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
    /// where the players were told it is
    shown: [f32; 3],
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

/// When something that goes `way` in this tick gets into a box (0 now, 1 at the end of the tick) and
/// by which side (0 x, 1 y, 2 z).
fn enters(from: [f32; 3], way: [f32; 3], low: [f32; 3], high: [f32; 3]) -> Option<(f32, usize)> {
    let (mut first, mut last, mut side) = (f32::NEG_INFINITY, f32::INFINITY, 1);
    for k in 0..3 {
        if way[k].abs() < 1e-6 {
            if from[k] <= low[k] || from[k] >= high[k] {
                return None;
            }
            continue;
        }
        let (a, b) = ((low[k] - from[k]) / way[k], (high[k] - from[k]) / way[k]);
        if a.min(b) > first {
            (first, side) = (a.min(b), k);
        }
        last = last.min(a.max(b));
    }
    (first < last && last > 0.0 && first <= 1.0).then_some((first.max(0.0), side))
}

fn along(from: [f32; 3], way: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| from[k] + way[k] * t)
}

fn cell(p: [f32; 3]) -> [i32; 3] {
    p.map(|v| v.floor() as i32)
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
}

/// What a line can catch.
#[derive(Clone, Copy)]
enum Body {
    Alive(mobs::Ent),
    Puppet(i64),
}

impl Server {
    /// The bottom and the top of what a bobber cannot go through in a cell.
    fn stops_from_to(&mut self, world: usize, at: [i32; 3]) -> Option<(f32, f32)> {
        let class = self.class_at(world, at);
        if class & mobs::nav::SOLID == 0 {
            return None;
        }
        if !self.worlds.worlds[world].is_loaded(at) {
            return Some((0.0, 1.0));
        }
        let id = self.worlds.worlds[world].get_block(at, &self.gd);
        let state = |k: &str| self.gd.block_states.get(&id).and_then(|s| s.states.get(k));
        if class & mobs::nav::TALL != 0 {
            let open = state("open_bit").and_then(|t| t.as_i64()) == Some(1);
            return (!open).then_some((0.0, 1.5));
        }
        let name = self.gd.block_name(id);
        if name.ends_with("_slab") && !name.contains("double") {
            let top = state("minecraft:vertical_half").and_then(|t| t.as_str()) == Some("top");
            return Some(if top { (0.5, 1.0) } else { (0.0, 0.5) });
        }
        Some((0.0, 1.0))
    }

    /// The first block in the way of a bobber: when it gets there (0 to 1), the side it touches and
    /// where along that side.
    fn bobber_stops(&mut self, world: usize, from: [f32; 3], way: [f32; 3]) -> Option<(f32, usize, f32)> {
        let steps = way.iter().fold(0.0f32, |m, v| m.max(v.abs())).ceil().max(1.0);
        for s in 0..steps as u32 {
            let end = (s + 1) as f32 / steps;
            let (a, b) = (along(from, way, s as f32 / steps), along(from, way, end));
            let low = cell([a[0].min(b[0]) - HALF, a[1].min(b[1]), a[2].min(b[2]) - HALF]);
            let high = cell([a[0].max(b[0]) + HALF, a[1].max(b[1]) + HIGH, a[2].max(b[2]) + HALF]);
            let mut first: Option<(f32, usize, f32)> = None;
            for x in low[0]..=high[0] {
                for z in low[2]..=high[2] {
                    // a fence reaches into the cell above it
                    for y in low[1] - 1..=high[1] {
                        let Some((bottom, top)) = self.stops_from_to(world, [x, y, z]) else { continue };
                        if y < low[1] && top <= 1.0 {
                            continue;
                        }
                        let lo = [x as f32 - HALF, y as f32 + bottom - HIGH, z as f32 - HALF];
                        let hi = [x as f32 + 1.0 + HALF, y as f32 + top, z as f32 + 1.0 + HALF];
                        if let Some((t, side)) = enters(from, way, lo, hi).filter(|(t, _)| *t <= end && first.is_none_or(|f| *t < f.0)) {
                            first = Some((t, side, if way[side] > 0.0 { lo[side] } else { hi[side] }));
                        }
                    }
                }
            }
            if first.is_some() {
                return first;
            }
        }
        None
    }

    /// The height of the water around a place.
    fn water_top(&mut self, world: usize, p: [f32; 3]) -> Option<f32> {
        let at = cell(p);
        let water = |s: &mut Server, at| s.class_at(world, at) & mobs::nav::WATER != 0;
        if !water(self, at) {
            return None;
        }
        if water(self, [at[0], at[1] + 1, at[2]]) {
            return Some(at[1] as f32 + 1.0);
        }
        let id = self.worlds.worlds[world].get_block(at, &self.gd);
        let depth = self.gd.block_states.get(&id).and_then(|s| s.states.get("liquid_depth")).and_then(|t| t.as_i64()).unwrap_or(0);
        Some(at[1] as f32 + if depth < 8 { (8 - depth) as f32 / 9.0 } else { 1.0 })
    }

    /// The first body in the way of a bobber.
    fn bobber_catches(&self, world: usize, owner: SessionId, from: [f32; 3], way: [f32; 3]) -> Option<(f32, Body)> {
        let mut first: Option<(f32, Body)> = None;
        let mut look = |body: Body, feet: [f32; 3], half: f32, height: f32| {
            let r = half + AROUND;
            let (low, high) = ([feet[0] - r, feet[1] - AROUND, feet[2] - r], [feet[0] + r, feet[1] + height + AROUND, feet[2] + r]);
            if let Some((t, _)) = enters(from, way, low, high).filter(|(t, _)| first.is_none_or(|f| *t < f.0)) {
                first = Some((t, body));
            }
        };
        let me = self.players.get(&owner)?;
        let reach = way.iter().fold(0.0f32, |m, v| m.max(v.abs())) / 2.0;
        for sid in self.bodies_around(world, along(from, way, 0.5), reach + 1.0) {
            let Some(q) = self.players.get(&sid).filter(|_| sid != owner) else { continue };
            // who does not see the other does not touch them
            if !q.ext.hidden.contains(&me.entity_id) && !me.ext.hidden.contains(&q.entity_id) {
                look(Body::Alive(mobs::Ent::Player(sid)), [q.pos[0], q.pos[1] - EYE_HEIGHT, q.pos[2]], 0.3, 1.8);
            }
        }
        for m in self.mobs.iter().filter(|m| m.world == world && m.alive()) {
            look(Body::Alive(mobs::Ent::Mob(m.entity_id)), m.pos, m.t.width / 2.0, m.t.height);
        }
        for (eid, feet, half, height) in self.puppet_targets(world, owner, None) {
            // (they come with a margin of their own)
            look(Body::Puppet(eid), feet, half - 0.1, height - 0.1);
        }
        first
    }

    /// Where the hook holds someone: high on their chest. None: they are gone, or out of reach of a
    /// line.
    fn hook_place(&self, world: usize, who: mobs::Ent) -> Option<([f32; 3], i64)> {
        let (feet, height, eid) = match who {
            mobs::Ent::Player(s) => {
                let q = self.players.get(&s).filter(|q| q.world == world && q.state == super::State::Spawned && !q.dead && !q.bodiless())?;
                ([q.pos[0], q.pos[1] - EYE_HEIGHT, q.pos[2]], 1.8, q.entity_id)
            }
            mobs::Ent::Mob(eid) => {
                let m = self.mob_ref(eid).filter(|m| m.world == world)?;
                (m.pos, m.t.height, eid)
            }
        };
        Some(([feet[0], feet[1] + height * 0.8, feet[2]], eid))
    }

    /// A line is about to hold someone: may it?
    fn hook_allowed(&mut self, i: usize, at: [f32; 3], who: mobs::Ent) -> bool {
        let mobs::Ent::Player(s) = who else { return true };
        let b = &self.bobbers[i];
        let (Some(owner), Some(target)) = (self.players.get(&b.owner), self.players.get(&s)) else { return false };
        let ev = serde_json::json!({
            "event": "projectile_hit", "player": owner.name, "projectile": "fishing_rod", "entity": b.entity_id,
            "world": self.worlds.worlds[b.world].folder, "x": at[0], "y": at[1], "z": at[2],
            "motion": b.motion, "target": target.name, "shooter": null, "target_entity": null,
        });
        self.plugins_allow(ev)
    }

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
        if self.players.get(&sid).is_none_or(|p| p.dead || p.bodiless()) || !self.launch_allowed(sid, "fishing_rod") {
            return true;
        }
        let Some(p) = self.players.get(&sid) else { return true };
        let (world, start, rot, eid) = (p.world, p.pos, p.rot, p.entity_id);
        // from the eyes, to go where they look
        let speed = self.rules(world).rod_speed;
        let motion = projectiles::look_vector(rot[0], rot[1]).map(|d| d * speed);
        let bid = self.next_entity_id;
        self.next_entity_id += 1;
        self.thing_flies(bid, world, start, protocol::add_projectile(bid, "minecraft:fishing_hook", start, motion, eid, None), sid);
        self.tell_world(world, &protocol::actor_sound("throw", start, "minecraft:fishing_hook", -1));
        self.swing_arm(sid);
        let lure = blocks::enchant_level(&rod, ENCHANT_LURE) as u32;
        self.bobbers.push(Bobber { entity_id: bid, owner: sid, world, pos: start, shown: start, motion, state: State::Flying, wait: Self::bite_wait(lure), bite: 0, fish: None, age: 0 });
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
                    let pull = [d[0] * 0.1, d[1] * 0.1 + 0.16, d[2] * 0.1];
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
        let mut gone: Vec<i64> = Vec::new();
        let out: Vec<i64> = self.bobbers.iter().map(|b| b.entity_id).collect();
        for (n, eid) in out.into_iter().enumerate() {
            let Some(i) = self.bobber_at(n, eid) else { continue };
            self.bobbers[i].age += 1;
            let (owner, world, at) = (self.bobbers[i].owner, self.bobbers[i].world, self.bobbers[i].pos);
            // the line breaks when the angler goes away or puts the rod down
            let length = self.rules(world).rod_length;
            let holds = self.players.get(&owner).is_some_and(|p| p.world == world && !p.dead && p.state == super::State::Spawned && apart(p.pos, at) < length);
            if !holds || self.held_rod(owner).is_none() || self.bobbers[i].age > 6000 {
                gone.push(eid);
                continue;
            }
            let was = self.bobbers[i].state;
            let stays = match was {
                State::Flying => self.bobber_flies(i),
                State::Water => self.bobber_floats(i),
                State::Hooked(who) => {
                    self.bobber_holds(i, who);
                    true
                }
                State::Ground => {
                    self.bobber_lies(i);
                    true
                }
            };
            match self.bobber_at(i, eid) {
                Some(i) if stays => self.show_bobber(i, was),
                _ => gone.push(eid),
            }
        }
        if !gone.is_empty() {
            self.bobbers.retain(|b| !gone.contains(&b.entity_id));
        }
        for eid in gone {
            self.thing_goes(eid);
        }
    }

    /// Where a bobber is in the list: at `n`, unless a plugin that heard of a hit closed a world.
    fn bobber_at(&self, n: usize, eid: i64) -> Option<usize> {
        let there = |b: &Bobber| b.entity_id == eid;
        if self.bobbers.get(n).is_some_and(there) { Some(n) } else { self.bobbers.iter().position(there) }
    }

    /// Tells where a bobber is: when it moved, and now and then when it does not, since the game of
    /// each player goes on by itself from the last that it heard.
    fn show_bobber(&mut self, i: usize, was: State) {
        let b = &mut self.bobbers[i];
        let turned = b.state != was;
        if !turned && apart(b.pos, b.shown) < 0.012 && !b.age.is_multiple_of(20) {
            return;
        }
        b.shown = b.pos;
        let (eid, pos, state) = (b.entity_id, b.pos, b.state);
        let still = state == State::Ground || turned && state != State::Flying;
        // off a wall or off someone: it falls from there
        let drops = b.motion[0] == 0.0 && b.motion[2] == 0.0 && state == State::Flying;
        let motion = b.motion;
        if still || drops {
            self.tell_thing(eid, &protocol::set_actor_motion(eid, if drops { motion } else { [0.0; 3] }));
        }
        if turned && (matches!(state, State::Hooked(_)) || matches!(was, State::Hooked(_))) {
            let held = match state {
                State::Hooked(who) => self.hook_place(self.bobbers[i].world, who).map_or(0, |h| h.1),
                _ => 0,
            };
            self.tell_thing(eid, &protocol::set_actor_metadata(eid, &[protocol::Meta::Long(TARGET, held)]));
        }
        self.thing_moves(eid, pos, &protocol::move_actor_absolute(eid, pos, state == State::Ground, false));
    }

    /// One tick through the air. False: it is over.
    fn bobber_flies(&mut self, i: usize) -> bool {
        let b = &self.bobbers[i];
        let (owner, world, from, way, eid) = (b.owner, b.world, b.pos, b.motion, b.entity_id);
        let rules = *self.rules(world);
        let wall = self.bobber_stops(world, from, way);
        let free = wall.map_or(1.0, |w| w.0);
        // into the water?
        let len = apart([0.0; 3], way) * free;
        let looks = (len / 0.5).ceil().max(1.0) as u32;
        let wet = (1..=looks).map(|s| free * s as f32 / looks as f32).find(|t| {
            let p = along(from, way, *t);
            self.water_top(world, p).is_some_and(|top| p[1] < top)
        });
        let caught = self.bobber_catches(world, owner, from, way).filter(|(t, _)| *t <= wet.unwrap_or(free));
        if let Some((t, body)) = caught {
            let at = along(from, way, t);
            let who = match body {
                Body::Puppet(eid) => {
                    self.rod_hits_puppet(owner, eid);
                    return false;
                }
                Body::Alive(who) => who,
            };
            if let (mobs::Ent::Player(victim), Some(_)) = (who, rules.push_of(Pusher::FishingRod)) {
                self.rod_hit(owner, victim);
                return false;
            }
            if !self.hook_allowed(i, at, who) {
                return false;
            }
            let (Some((at, _)), Some(i)) = (self.hook_place(world, who), self.bobber_at(i, eid)) else { return false };
            let b = &mut self.bobbers[i];
            (b.pos, b.motion, b.state) = (at, [0.0; 3], State::Hooked(who));
            return true;
        }
        if let Some(t) = wet {
            let at = along(from, way, t);
            let b = &mut self.bobbers[i];
            // the water stops it little by little
            (b.pos, b.motion, b.state) = (at, way.map(|v| v * 0.5), State::Water);
            self.tell_world(world, &protocol::actor_sound("splash", at, "minecraft:fishing_hook", -1));
            return true;
        }
        let b = &mut self.bobbers[i];
        b.pos = along(from, way, free);
        let Some((_, side, face)) = wall else {
            b.motion = [way[0] * rules.rod_drag, way[1] * rules.rod_drag - rules.rod_gravity, way[2] * rules.rod_drag];
            return true;
        };
        if side == 1 && way[1] <= 0.0 {
            b.pos[1] = face;
            (b.motion, b.state) = ([0.0; 3], State::Ground);
        } else {
            // it loses all its speed there and falls along the wall
            b.pos[side] = face - GAP.copysign(way[side]);
            b.motion = [0.0, -rules.rod_gravity, 0.0];
        }
        rules.rod_stays
    }

    /// On the floor: until someone takes it away, or water comes.
    fn bobber_lies(&mut self, i: usize) {
        let b = &self.bobbers[i];
        let (world, pos) = (b.world, b.pos);
        if !b.age.is_multiple_of(4) {
            return;
        }
        if self.water_top(world, pos).is_some_and(|top| pos[1] < top) {
            self.bobbers[i].state = State::Water;
        } else if self.bobber_stops(world, pos, [0.0, -0.05, 0.0]).is_none() {
            let fall = -self.rules(world).rod_gravity;
            let b = &mut self.bobbers[i];
            (b.motion, b.state) = ([0.0, fall, 0.0], State::Flying);
        }
    }

    /// With whoever it holds, until they die, leave or are taken elsewhere.
    fn bobber_holds(&mut self, i: usize, who: mobs::Ent) {
        let (world, pos) = (self.bobbers[i].world, self.bobbers[i].pos);
        let to = self.hook_place(world, who).map(|h| h.0).filter(|to| apart(*to, pos) < SLIPS);
        let fall = -self.rules(world).rod_gravity;
        let b = &mut self.bobbers[i];
        match to {
            Some(to) => b.pos = to,
            None => (b.motion, b.state) = ([0.0, fall, 0.0], State::Flying),
        }
    }

    /// Up to the surface, and bobbing there while the fish come. False: it is over.
    fn bobber_floats(&mut self, i: usize) -> bool {
        let b = &self.bobbers[i];
        let (owner, world, pos, mut motion, eid, age) = (b.owner, b.world, b.pos, b.motion, b.entity_id, b.age);
        // (floating, it is a little above the water)
        let Some(top) = self.water_top(world, pos).or_else(|| self.water_top(world, [pos[0], pos[1] - 0.25, pos[2]])) else {
            self.bobbers[i].state = State::Flying;
            return true;
        };
        let line = top + FLOATS + WAVE * (age as f32 * std::f32::consts::TAU / WAVE_TICKS).sin();
        let below = line - pos[1];
        motion[1] = if below > 0.4 || motion[1] < -0.03 { motion[1] * 0.5 + 0.058 } else { below * 0.25 };
        let mut to = along(pos, motion, 1.0);
        if let Some((t, side, face)) = self.bobber_stops(world, pos, motion) {
            to = along(pos, motion, t);
            to[side] = if side == 1 && motion[1] <= 0.0 { face } else { face - GAP.copysign(motion[side]) };
            motion[side] = 0.0;
        }
        for k in [0, 2] {
            motion[k] = if motion[k].abs() < 0.002 { 0.0 } else { motion[k] * 0.5 };
        }
        if self.fish_come(i, owner, world, eid, to) {
            to[1] -= 0.2; // the bobber dips
        }
        let b = &mut self.bobbers[i];
        (b.pos, b.motion) = (to, motion);
        true
    }

    /// The fish around a bobber in the water. True: one bites right now.
    fn fish_come(&mut self, i: usize, owner: SessionId, world: usize, eid: i64, pos: [f32; 3]) -> bool {
        let (bite, wait) = (self.bobbers[i].bite, self.bobbers[i].wait);
        if bite > 0 {
            self.bobbers[i].bite -= 1;
            if bite == 1 {
                let lure = self.held_rod(owner).map(|r| blocks::enchant_level(&r, ENCHANT_LURE) as u32).unwrap_or(0);
                self.bobbers[i].wait = Self::bite_wait(lure);
            }
            return false;
        }
        if wait == 0 {
            return false;
        }
        self.bobbers[i].wait -= 1;
        // as PowerNukkitX's EntityFishingHook: a fish appears 1-2.2 blocks away and closes 10 % of the
        // distance each tick, leaving a wake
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
        if wait != 1 {
            return false;
        }
        self.bobbers[i].fish = None;
        for _ in 0..5 {
            let at = [pos[0] + rand::random::<f32>() * 0.5 - 0.25, pos[1] + 0.1, pos[2] + rand::random::<f32>() * 0.5 - 0.25];
            self.tell_world(world, &protocol::level_event(PARTICLE | PARTICLE_BUBBLE, at, 0));
        }
        self.bobbers[i].bite = 20 + rand::random::<u32>() % 20;
        self.tell_thing(eid, &protocol::actor_event(eid, FISHHOOK_HOOKTIME, 0));
        self.tell_world(world, &protocol::actor_sound("splash", pos, "minecraft:fishing_hook", -1));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::enters;

    #[test]
    fn a_line_stops_at_the_side_it_comes_by() {
        let (low, high) = ([0.0; 3], [1.0; 3]);
        // straight on, however fast
        assert_eq!(enters([-1.0, 0.5, 0.5], [4.0, 0.0, 0.0], low, high), Some((0.25, 0)));
        assert_eq!(enters([0.5, 3.0, 0.5], [0.0, -4.0, 0.0], low, high), Some((0.5, 1)));
        // it does not get there, goes by, or goes away
        assert_eq!(enters([-5.0, 0.5, 0.5], [4.0, 0.0, 0.0], low, high), None);
        assert_eq!(enters([-1.0, 1.5, 0.5], [4.0, 0.0, 0.0], low, high), None);
        assert_eq!(enters([1.5, 0.5, 0.5], [1.0, 0.0, 0.0], low, high), None);
        // on the floor: down is at once, along it is free
        assert_eq!(enters([0.5, 1.0, 0.5], [0.0, -0.1, 0.0], low, high), Some((0.0, 1)));
        assert_eq!(enters([0.5, 1.0, 0.5], [0.3, 0.0, 0.0], low, high), None);
        // from the inside, at once
        assert_eq!(enters([0.5; 3], [0.1, 0.0, 0.0], low, high).map(|h| h.0), Some(0.0));
    }
}
