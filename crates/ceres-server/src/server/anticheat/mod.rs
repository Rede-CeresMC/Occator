//! Anti-cheat: what a vanilla client cannot do, measured on the packets the server already reads.
//!
//! - `movement`: flying, speed, ignored knockback, running while eating (pure physics, see there);
//! - here: too many inputs per second (timer), hits from too far (reach), hits on what is behind the
//!   player or on several bodies at once (aura), more clicks than a hand can do, walking inside
//!   blocks, a view angle no client sends.
//!
//! To be fair to players with lag, the server attaches a small latency packet to what it sends: when
//! the answer comes, everything before it is known to be on the player's screen. Pushes are judged
//! from there, and hits are measured against where the target *was on the attacker's screen*.
//!
//! `anticheat=` in server.properties: `off`, `alert` (tell the console and the staff, touch nothing)
//! or `on` (also undo: back to the last good place, impossible hits do not count). Plugins get a
//! `cheat` event, may cancel it, and decide on punishments; the server never bans by itself.

mod movement;

use super::*;
use super::commands::Sender;
use movement::{Around, Movement, Step};

const EYE_HEIGHT: f32 = 1.62;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mode {
    Off,
    Alert,
    On,
}

impl Mode {
    pub(crate) fn parse(s: &str) -> Option<Mode> {
        match s.trim().to_ascii_lowercase().as_str() {
            "off" | "false" | "no" => Some(Mode::Off),
            "alert" | "alerts" => Some(Mode::Alert),
            "on" | "true" | "yes" => Some(Mode::On),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Alert => "alert",
            Mode::On => "on",
        }
    }
}

pub(crate) const ALERT_PERMISSION: &str = "occator.anticheat.alerts";

/// NetworkStackLatency
pub(crate) const LATENCY: u32 = 0x73;
/// ticks between confirmations when nothing else asks for one
const PING_EVERY: u64 = 100;
const SET_ACTOR_MOTION: u8 = 0x28;

/// vanilla survival reach, and what a hit may be over it before it is counted / refused
const REACH: f32 = 3.0;
const REACH_COUNTED: f32 = 0.12;
const REACH_REFUSED: f32 = 0.35;
/// positions kept of each player (ticks)
const HISTORY: usize = 40;
/// ticks the client takes to glide another player to a new position
const INTERPOLATION: u64 = 6;
/// the staff hears about the same player and check at most this often (ticks)
const ALERT_EVERY: u64 = 60;
/// a score point is forgiven after this many ticks (1 minute)
const FORGIVE: u64 = 1200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// nothing to stand on
    Air,
    Support,
    /// has its own physics
    Loose,
    Bouncy,
    /// a full, opaque cube: no body fits inside
    Cube,
}

pub(crate) type Kinds = HashMap<i32, (Kind, f32)>;

fn classify(name: &str, replaceable: bool) -> (Kind, f32) {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    const LOOSE: [&str; 13] = [
        "water", "lava", "ladder", "vine", "scaffolding", "web", "powder_snow", "honey_block", "bubble_column", "berry_bush",
        "soul_", "moving_block", "piston_arm",
    ];
    if n != "cobweb_block" && LOOSE.iter().any(|l| n.contains(l)) {
        return (Kind::Loose, 0.6);
    }
    if n == "slime" || n == "slime_block" {
        return (Kind::Bouncy, 0.8);
    }
    if n == "bed" || n.ends_with("_bed") {
        return (Kind::Bouncy, 0.6);
    }
    if n.contains("ice") && (n == "ice" || n.ends_with("_ice")) {
        return (Kind::Support, if n == "blue_ice" { 0.989 } else { 0.98 });
    }
    if replaceable {
        return (Kind::Air, 0.6);
    }
    const CUBES: [&str; 12] = [
        "stone", "cobblestone", "bedrock", "dirt", "grass_block", "obsidian", "deepslate", "sandstone", "end_stone", "netherrack",
        "smooth_stone", "blackstone",
    ];
    const CUBE_ENDS: [&str; 7] = ["_planks", "_wool", "_concrete", "_terracotta", "_log", "_ore", "_bricks"];
    if CUBES.contains(&n) || CUBE_ENDS.iter().any(|e| n.ends_with(e)) {
        return (Kind::Cube, 0.6);
    }
    (Kind::Support, 0.6)
}

/// What the anti-cheat remembers about one player.
pub(crate) struct Guard {
    movement: Movement,
    /// last places standing on the ground with nothing wrong, oldest first
    safe: VecDeque<[f32; 3]>,
    /// where the anti-cheat is sending the player back to (eyes)
    back_to: Option<[f32; 3]>,
    history: VecDeque<(u64, [f32; 3])>,
    prev_pos: [f32; 3],
    prev_yaw: f32,
    /// confirmations: last number sent, last one answered with the tick it was sent in, the ones waiting
    ack: u32,
    acked: Option<u64>,
    waiting: VecDeque<(u32, u64, Instant)>,
    /// milliseconds there and back, smoothed
    pub ping: Option<f32>,
    last_ack_tick: u64,
    /// milliseconds of game the client is ahead of the clock (negative: behind)
    ahead: f32,
    last_input: Option<Instant>,
    inside: u32,
    reach: f32,
    aura: f32,
    /// input count and targets of the last hit
    hit_input: u32,
    hit_targets: Vec<i64>,
    last_hit: u64,
    hits: (u64, u32),
    /// per check: score, tick of the last change, tick of the last alert
    pub scores: HashMap<&'static str, (f32, u64, u64)>,
}

impl Default for Guard {
    fn default() -> Self {
        Guard {
            movement: Movement::default(),
            safe: VecDeque::new(),
            back_to: None,
            history: VecDeque::new(),
            prev_pos: [0.0; 3],
            prev_yaw: 0.0,
            ack: 0,
            acked: None,
            waiting: VecDeque::new(),
            ping: None,
            last_ack_tick: 0,
            ahead: 0.0,
            last_input: None,
            inside: 0,
            reach: 0.0,
            aura: 0.0,
            hit_input: 0,
            hit_targets: Vec::new(),
            last_hit: 0,
            hits: (0, 0),
            scores: HashMap::new(),
        }
    }
}

impl Guard {
    /// The place changed by the server's will: nothing before counts.
    pub(crate) fn moved_by_server(&mut self, inputs: u32) {
        self.movement.reset(inputs);
        self.safe.clear();
        self.inside = 0;
    }

    /// The player arrived where a teleport sent them.
    pub(crate) fn arrived(&mut self, at: [f32; 3]) {
        if self.back_to.take() == Some(at) {
            // our own correction: the good places are still good
            self.movement.reset(5);
            self.inside = 0;
        } else {
            self.moved_by_server(10);
        }
    }

    /// Something near may not be on the player's screen yet.
    pub(crate) fn calm(&mut self, inputs: u32) {
        self.movement.calm(inputs);
        self.inside = 0;
    }

    /// Called with everything about to be sent: notes the pushes and attaches a confirmation.
    pub(crate) fn before_send(&mut self, eid: i64, tick: u64, guarding: bool, out: &mut Vec<Vec<u8>>) {
        let next = self.ack + 1 + ((self.ack + 1) % 10 == 0) as u32;
        let mut pushed = false;
        for pk in out.iter().filter(|pk| guarding && pk.first() == Some(&SET_ACTOR_MOTION)) {
            let mut r = R::new(&pk[1..]);
            let Ok(id) = r.uvarlong() else { continue };
            if id as i64 != eid {
                continue;
            }
            let (Ok(x), Ok(y), Ok(z)) = (r.f32_le(), r.f32_le(), r.f32_le()) else { continue };
            self.movement.pushed([x, y, z], next);
            pushed = true;
        }
        // fighting: often, to know what is on the screen; otherwise with a push, and now and then for the ping
        let fighting = guarding && tick.saturating_sub(self.last_hit) < 200 && self.last_hit > 0;
        let silent = tick.saturating_sub(self.last_ack_tick);
        if !pushed && !(fighting && silent >= 2) && silent < PING_EVERY {
            return;
        }
        self.ack = next;
        self.last_ack_tick = tick;
        if self.waiting.len() >= 200 {
            self.waiting.pop_front();
        }
        self.waiting.push_back((next, tick, Instant::now()));
        let mut pk = vec![LATENCY as u8];
        pk.extend_from_slice(&(next as u64).to_le_bytes());
        pk.push(1);
        out.push(pk);
    }

    /// The client's answer. Clients send the number back multiplied by a thousand or a million;
    /// no number sent is a multiple of ten, so there is no doubt which.
    pub(crate) fn on_answer(&mut self, value: u64) {
        let id = if value % 1_000_000 == 0 {
            value / 1_000_000
        } else if value % 1000 == 0 {
            value / 1000
        } else {
            value
        };
        if id == 0 || id > self.ack as u64 {
            return;
        }
        while let Some(&(n, tick, sent)) = self.waiting.front() {
            if n as u64 > id {
                break;
            }
            self.acked = Some(tick);
            if n as u64 == id {
                let ms = sent.elapsed().as_secs_f32() * 1000.0;
                self.ping = Some(self.ping.map_or(ms, |old| old + (ms - old) * 0.25));
            }
            self.waiting.pop_front();
        }
        self.movement.confirmed(id as u32);
    }

    /// How far the clock of the client runs ahead: true when it is too much.
    fn too_many_inputs(&mut self, now: Instant) -> bool {
        let Some(last) = self.last_input.replace(now) else { return false };
        let passed = now.duration_since(last).as_secs_f32() * 1000.0;
        // 2% of tolerance for clocks that do not agree; silence is credit for the burst after it
        // (that credit does not last forever: half of it is gone after 14 seconds)
        if self.ahead < 0.0 {
            self.ahead *= (-passed / 20_000.0).exp();
        }
        self.ahead = (self.ahead + 49.0 - passed).max(-10_000.0);
        if self.ahead > 500.0 {
            self.ahead = 0.0;
            return true;
        }
        false
    }
}

/// Distance from a point to a player's body (feet position), as big as the client makes it.
fn to_body(eye: [f32; 3], feet: [f32; 3]) -> f32 {
    let (lo, hi) = ([feet[0] - 0.4, feet[1] - 0.1, feet[2] - 0.4], [feet[0] + 0.4, feet[1] + 1.9, feet[2] + 0.4]);
    (0..3).map(|i| (lo[i] - eye[i]).max(eye[i] - hi[i]).max(0.0).powi(2)).sum::<f32>().sqrt()
}

/// Degrees between where a player looks (sideways only) and a point.
fn away_from_view(eye: [f32; 3], yaw: f32, to: [f32; 3]) -> f32 {
    let want = (-(to[0] - eye[0])).atan2(to[2] - eye[2]).to_degrees();
    ((want - yaw + 180.0).rem_euclid(360.0) - 180.0).abs()
}

impl Server {
    pub(crate) fn guarded(&self, world: usize) -> bool {
        self.anticheat != Mode::Off && self.rules(world).anticheat
    }

    fn block_kind(&mut self, world: usize, pos: [i32; 3]) -> (Kind, f32) {
        let id = self.worlds.worlds[world].get_block(pos, &self.gd);
        let gd = &self.gd;
        *self.block_kinds.entry(id).or_insert_with(|| classify(gd.block_name(id), gd.is_replaceable(id)))
    }

    /// `from`: the feet one input ago. The client falls first and moves sideways after, so a body that
    /// landed on an edge may already be past it: what it touched on the way down counts as support.
    fn around(&mut self, world: usize, feet: [f32; 3], from: [f32; 3]) -> Around {
        let mut a = Around { slip: 0.6, ..Around::default() };
        let cell = |v: f32| v.floor() as i32;
        let (x0, x1) = (cell(feet[0] - 0.299), cell(feet[0] + 0.299));
        let (z0, z1) = (cell(feet[2] - 0.299), cell(feet[2] + 0.299));
        let ground = cell(feet[1] + 0.1);
        for y in cell(feet[1] - 0.61)..=cell(feet[1] + 1.0) {
            for x in x0..=x1 {
                for z in z0..=z1 {
                    let (kind, slip) = self.block_kind(world, [x, y, z]);
                    match kind {
                        Kind::Air => continue,
                        Kind::Loose => a.loose = true,
                        _ if y > ground => continue,
                        Kind::Bouncy => (a.support, a.bouncy) = (true, true),
                        _ => a.support = true,
                    }
                    a.slip = a.slip.max(slip);
                }
            }
        }
        let near = (feet[0] - from[0]).abs().max((feet[2] - from[2]).abs()) < 1.0;
        if !a.support && near && feet[1] <= from[1] {
            let under = cell(feet[1] - 0.01);
            // fences and walls are one and a half blocks tall
            let tall = (0.45..0.55).contains(&(feet[1] - feet[1].floor()));
            for y in under - i32::from(tall)..=under {
                for x in cell(from[0] - 0.299)..=cell(from[0] + 0.299) {
                    for z in cell(from[2] - 0.299)..=cell(from[2] + 0.299) {
                        a.support |= !matches!(self.block_kind(world, [x, y, z]).0, Kind::Air | Kind::Loose);
                    }
                }
            }
        }
        a
    }

    /// Judges one input. `p.pos`/`p.rot` are still the previous ones. False: do not take this
    /// position (the player was sent back).
    pub(crate) fn guard_input(&mut self, sid: SessionId, pos: [f32; 3], pitch: f32) -> bool {
        let tick = self.ticks;
        let Some(p) = self.players.get(&sid) else { return true };
        let world = p.world;
        if p.state != State::Spawned || !self.guarded(world) {
            return true;
        }
        let mut found: Option<(&'static str, String)> = None;
        let exempt = p.can_fly()
            || p.riding.is_some()
            || p.actor_state.gliding
            || p.actor_state.swimming
            || p.effects.contains_key(&24)
            || p.effects.contains_key(&27)
            || p.dead;
        let (speed, jump, eating) = (p.movement_speed(), p.effect_level(8).map_or(0, |a| a.saturating_add(1)), p.eating.is_some());
        let sent = p.sent.contains(&((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4));
        let (old_pos, old_yaw) = (p.pos, p.rot[1]);
        let feet = [pos[0], pos[1] - EYE_HEIGHT, pos[2]];

        // the guard leaves the player while it is used (it needs the world as well)
        let mut g = std::mem::take(&mut self.players.get_mut(&sid).unwrap().ext.guard);
        if g.history.len() >= HISTORY {
            g.history.pop_front();
        }
        g.history.push_back((tick, feet));
        (g.prev_pos, g.prev_yaw) = (old_pos, old_yaw);
        if g.too_many_inputs(Instant::now()) {
            found = Some(("timer", "more than 20 inputs a second".into()));
        }
        if pitch.abs() > 90.5 {
            found = Some(("bad_angle", format!("pitch {pitch:.1}")));
        }
        if exempt || !sent {
            g.moved_by_server(30);
        } else {
            let around = self.around(world, feet, [old_pos[0], old_pos[1] - EYE_HEIGHT, old_pos[2]]);
            let step = Step { feet, around, speed, jump, eating };
            let wall = |at: [f32; 3]| {
                (0..2).any(|dy| {
                    let c = [at[0].floor() as i32, at[1].floor() as i32 + dy, at[2].floor() as i32];
                    self.block_kind(world, c).0 != Kind::Air
                })
            };
            let excess = g.movement.step(&step, wall);
            // the middle of the body inside a full cube, and going somewhere
            let c = [feet[0].floor() as i32, (feet[1] + 0.9).floor() as i32, feet[2].floor() as i32];
            let moving = (pos[0] - old_pos[0]).abs() + (pos[2] - old_pos[2]).abs() > 0.03;
            if moving && self.block_kind(world, c).0 == Kind::Cube {
                g.inside += 1;
            } else if g.inside > 0 && !moving {
                g.inside -= 1;
            } else {
                g.inside = 0;
            }
            let excess = excess.map(|e| (e.check, e.detail));
            let excess = excess.or_else(|| (g.inside >= 8).then(|| ("phase", "walking inside blocks".to_string())));
            if let Some((check, detail)) = excess {
                if self.explained(sid, world, feet) {
                    g.calm(10);
                } else {
                    found = Some((check, detail));
                    g.inside = 0;
                }
            } else if g.movement.inputs % 10 == 0 {
                if let Some(s) = g.movement.safe.take() {
                    if g.safe.len() >= 3 {
                        g.safe.pop_front();
                    }
                    g.safe.push_back(s);
                }
            }
        }
        let back = g.safe.front().copied();
        if let Some(p) = self.players.get_mut(&sid) {
            p.ext.guard = g;
        }
        let Some((check, detail)) = found else { return true };
        if !self.cheat(sid, check, detail) || self.anticheat != Mode::On || check == "velocity" || check == "bad_angle" {
            return true;
        }
        // back to the last good place, if it is near (a plugin may have moved the player meanwhile)
        let here = self.players.get(&sid).map(|p| (p.world, p.teleport_to.is_some()));
        if here != Some((world, false)) {
            return false;
        }
        let near = |b: &[f32; 3]| (0..3).map(|i| (b[i] - feet[i]).powi(2)).sum::<f32>() < 32.0 * 32.0;
        let to = back.filter(near).unwrap_or([old_pos[0], old_pos[1] - EYE_HEIGHT, old_pos[2]]);
        self.teleport(sid, to);
        if let Some(p) = self.players.get_mut(&sid) {
            p.ext.guard.back_to = p.teleport_to;
        }
        false
    }

    /// Things around that make a strange movement normal: blocks that just changed (the client may
    /// not know yet), water sharing a cell, boats and other bodies to stand on.
    fn explained(&mut self, sid: SessionId, world: usize, feet: [f32; 3]) -> bool {
        let cell: [i32; 3] = std::array::from_fn(|i| feet[i].floor() as i32);
        let w = &mut self.worlds.worlds[world];
        if w.changed_near(cell, 4, 40) {
            return true;
        }
        for dy in -1..=1 {
            let id = w.get_block_layer([cell[0], cell[1] + dy, cell[2]], 1, &self.gd);
            if id.is_some_and(|id| id != self.gd.air_id) {
                return true;
            }
        }
        let near = |p: [f32; 3], r: f32| (0..3).all(|i| (p[i] - feet[i]).abs() < r);
        self.mobs.iter().any(|m| m.world == world && near(m.pos, 3.0))
            || self.puppets.iter().any(|m| m.world == world && near(m.pos, 3.0))
            || self.players.iter().any(|(s, p)| {
                *s != sid && p.world == world && p.state == State::Spawned && near(p.feet(), 1.2) && p.feet()[1] < feet[1] - 0.5
            })
    }

    /// Judges a hit on another player. False: it does not count.
    pub(crate) fn guard_attack(&mut self, sid: SessionId, victim: SessionId) -> bool {
        let tick = self.ticks;
        let Some(vic) = self.players.get(&victim) else { return true };
        let (target, target_now) = (vic.entity_id, vic.feet());
        let trail = &vic.ext.guard.history;
        let Some(p) = self.players.get(&sid) else { return true };
        if !self.guarded(p.world) || p.can_fly() || p.riding.is_some() {
            return true;
        }
        let g = &p.ext.guard;
        // where the target was on the attacker's screen: from the last confirmed moment on
        let since = g.acked.map_or(0, |t| t.saturating_sub(INTERPOLATION));
        let eyes = [p.pos, g.prev_pos];
        let mut distance = f32::MAX;
        let mut angle = f32::MAX;
        let shown = trail.iter().filter(|(t, _)| *t >= since).map(|(_, f)| *f).chain([target_now]);
        for feet in shown {
            for (eye, yaw) in [(eyes[0], p.rot[1]), (eyes[1], g.prev_yaw)] {
                distance = distance.min(to_body(eye, feet));
                angle = angle.min(away_from_view(eye, yaw, feet));
            }
        }
        // servers and plugins may want a longer reach on purpose, never a shorter one than vanilla
        let known = g.acked.is_some_and(|t| tick.saturating_sub(t) < 40);
        let input = g.movement.inputs;

        let g = &mut self.players.get_mut(&sid).unwrap().ext.guard;
        let mut found: Option<(&'static str, String)> = None;
        let mut counts = true;
        g.last_hit = tick;
        // clicks
        if tick.saturating_sub(g.hits.0) >= 20 {
            g.hits = (tick, 0);
        }
        g.hits.1 += 1;
        if g.hits.1 == 31 {
            found = Some(("autoclicker", "more than 30 hits in a second".into()));
        }
        // reach
        let over = distance - REACH;
        if over > REACH_COUNTED {
            g.reach += if known { over.min(1.0) } else { 0.1 };
            counts = over <= REACH_REFUSED;
            if g.reach > 1.0 {
                g.reach = 0.0;
                found = Some(("reach", format!("{distance:.2} blocks")));
            }
        } else {
            g.reach = (g.reach - 0.05).max(0.0);
        }
        // hits behind the back (touch screens hit anything in view, so only the sides and back count)
        if angle > 100.0 && distance > 0.6 {
            g.aura += 1.0;
            counts = false;
        } else {
            g.aura = (g.aura - 0.1).max(0.0);
        }
        // several bodies between two inputs
        if g.hit_input != input {
            g.hit_input = input;
            g.hit_targets.clear();
        }
        if !g.hit_targets.contains(&target) {
            g.hit_targets.push(target);
            if g.hit_targets.len() > 1 {
                g.aura += 1.0;
            }
        }
        if g.aura > 3.5 {
            g.aura = 0.0;
            found = Some(("aura", if angle > 100.0 { format!("{angle:.0}° away from the view") } else { "several targets at once".into() }));
        }
        if let Some((check, detail)) = found {
            if !self.cheat(sid, check, detail) {
                return true; // a plugin says it is fine
            }
        }
        counts || self.anticheat != Mode::On
    }

    /// Something no client does. Asks the plugins, counts it and tells the staff. False: a plugin
    /// said it is all right.
    fn cheat(&mut self, sid: SessionId, check: &'static str, detail: String) -> bool {
        let tick = self.ticks;
        let Some(p) = self.players.get_mut(&sid) else { return false };
        let s = p.ext.guard.scores.entry(check).or_insert((0.0, tick, 0));
        s.0 = (s.0 - tick.saturating_sub(s.1) as f32 / FORGIVE as f32).max(0.0) + 1.0;
        s.1 = tick;
        let score = s.0;
        let name = p.name.clone();
        let ev = serde_json::json!({"event": "cheat", "player": name, "check": check, "detail": detail, "score": score});
        if !self.plugins_allow(ev) {
            if let Some(s) = self.players.get_mut(&sid).and_then(|p| p.ext.guard.scores.get_mut(check)) {
                s.0 = (s.0 - 1.0).max(0.0);
            }
            return false;
        }
        let Some(s) = self.players.get_mut(&sid).and_then(|p| p.ext.guard.scores.get_mut(check)) else { return true };
        if s.2 != 0 && tick.saturating_sub(s.2) < ALERT_EVERY {
            return true;
        }
        s.2 = tick;
        println!("[AntiCheat] {name}: {check} x{score:.0} ({detail})");
        let staff: Vec<SessionId> = self.players.iter().filter(|(_, p)| p.state == State::Spawned).map(|(s, _)| *s).collect();
        let msg = protocol::system_message(&format!("§c[AntiCheat]§r {name}: §e{check}§r x{score:.0} §7({detail})"));
        for s in staff {
            if self.player_has(s, ALERT_PERMISSION) {
                if let Some(p) = self.players.get_mut(&s) {
                    p.out.push(msg.clone());
                }
            }
        }
        true
    }

    /// `/ac [off|alert|on | <player>]`
    pub(crate) fn cmd_anticheat(&mut self, sender: Sender, args: &[&str]) {
        if let Some(mode) = args.first().and_then(|a| Mode::parse(a)) {
            self.anticheat = mode;
            return self.reply(sender, &format!("§aAnti-cheat: {}", mode.name()));
        }
        let tick = self.ticks;
        let wanted = args.first().map(|a| a.to_lowercase());
        let mut lines = vec![format!("§6Anti-cheat:§r {}", self.anticheat.name())];
        for p in self.players.values().filter(|p| wanted.as_ref().is_none_or(|w| p.name.to_lowercase() == *w)) {
            let mut list: Vec<String> = Vec::new();
            for (check, (score, at, _)) in &p.ext.guard.scores {
                let now = score - tick.saturating_sub(*at) as f32 / FORGIVE as f32;
                if now >= 0.5 {
                    list.push(format!("{check} x{now:.0}"));
                }
            }
            list.sort();
            if !list.is_empty() || wanted.is_some() {
                lines.push(format!("§e{}§r: {}", p.name, if list.is_empty() { "nada".into() } else { list.join(", ") }));
            }
        }
        self.reply(sender, &lines.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances_and_angles() {
        assert!((to_body([0.0, 1.62, 0.0], [0.0, 0.0, 3.4]) - 3.0).abs() < 0.001);
        assert!(to_body([0.0, 1.62, 0.0], [0.0, 0.0, 0.0]) == 0.0);
        assert!(away_from_view([0.0; 3], 0.0, [0.0, 0.0, 5.0]) < 0.01); // yaw 0 looks at +z
        assert!((away_from_view([0.0; 3], 90.0, [-5.0, 0.0, 0.0])) < 0.01); // yaw 90 looks at -x
        assert!((away_from_view([0.0; 3], 0.0, [0.0, 0.0, -5.0]) - 180.0).abs() < 0.01);
    }

    #[test]
    fn answers_are_understood() {
        for factor in [1u64, 1000, 1_000_000] {
            let mut g = Guard { last_hit: 1, ..Guard::default() };
            for tick in 1..100 {
                g.before_send(1, tick * 2, true, &mut vec![]);
            }
            let id = g.waiting[50];
            g.on_answer(id.0 as u64 * factor);
            assert_eq!(g.acked, Some(id.1), "factor {factor}");
        }
    }

    #[test]
    fn the_clock_forgives_lag_but_not_speed() {
        let ms = Duration::from_millis;
        let mut t = Instant::now();
        let mut g = Guard::default();
        for i in 0..5000 {
            // three seconds of silence now and then, and everything at once after it
            t += if i >= 500 && i % 500 < 60 { ms(0) } else if i % 500 == 499 { ms(3050) } else { ms(50) };
            assert!(!g.too_many_inputs(t), "input {i}");
        }
        let mut g = Guard::default();
        let mut caught = 0;
        for i in 0..400 {
            t += ms(42); // 20% faster
            if g.too_many_inputs(t) && caught == 0 {
                caught = i;
            }
        }
        assert!(caught > 0 && caught < 120, "{caught}");
    }

    #[test]
    fn blocks_have_kinds() {
        for (n, k) in [
            ("minecraft:flowing_water", Kind::Loose),
            ("minecraft:oak_planks", Kind::Cube),
            ("minecraft:grindstone", Kind::Support),
            ("minecraft:oak_slab", Kind::Support),
            ("minecraft:slime", Kind::Bouncy),
            ("minecraft:bedrock", Kind::Cube),
            ("minecraft:cave_vines", Kind::Loose),
        ] {
            assert_eq!(classify(n, false).0, k, "{n}");
        }
        assert_eq!(classify("minecraft:packed_ice", false).1, 0.98);
        assert_eq!(classify("minecraft:air", true).0, Kind::Air);
    }
}
