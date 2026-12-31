//! Anti-cheat: what a vanilla client cannot do, measured on everything its packets say.
//!
//! - `movement`: flying, speed, ignored knockback, running while eating (pure physics, see there);
//! - `hits`: the eye, the point and the look of each hit (reach, larger bodies, attacks that no
//!   crosshair made, hits through blocks), against `screen`: where the body was on that screen;
//! - `aim` and `clicks`: what is too regular for a hand;
//! - `hands`: blocks placed without looking or without holding them, broken too fast, too many, too far;
//! - `inputs`: impossible numbers, keys that do not match, packets held back only in fights;
//! - here: too many inputs per second (timer), hits behind the back or on several bodies at once,
//!   walking inside blocks.
//!
//! To be fair to players with lag, the server attaches a small latency packet to what it sends: when
//! the answer comes, everything before it is known to be on the player's screen. Pushes are judged
//! from there, and hits are measured against where the target *was on the attacker's screen*. Time is
//! counted in inputs (ticks of the client), which lag delays but does not change.
//!
//! `anticheat=` in server.properties: `off`, `alert` (tell the console and the staff, touch nothing)
//! or `on` (also undo: back to the last good place, impossible hits do not count). Plugins get a
//! `cheat` event, may cancel it, and decide on punishments; the server never bans by itself.

mod aim;
mod clicks;
mod hands;
mod hits;
mod inputs;
mod movement;
mod screen;

use super::*;
use super::commands::Sender;
use hits::{Hit, Look, REACH, REACH_COUNTED};
use movement::{Around, Movement, Step};
use screen::{Feet, Had, nearest, swept};
pub(crate) use hits::looks_between;
pub(crate) use screen::Trail;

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

/// what a hit may be over the reach before it is refused
const REACH_REFUSED: f32 = 0.35;
/// inputs remembered: where the player was and looked, and what was on the screen
const PATH: usize = 4;
const VIEWS: usize = 12;
/// confirmations answered in a row to know exactly what is on a screen
const EXACT: u32 = 4;
/// ticks without an answer that no line explains while the inputs go on coming
const NO_ANSWERS: u64 = 180;
/// ticks after a hit that are still the same fight
const FIGHT: u64 = 200;
/// a body that moves more than this in a tick is anywhere
const TOO_FAST: f32 = 1.0;
/// inputs with a window open before walking with it is strange
const WINDOW_OPEN: u32 = 60;
/// the staff hears about the same player and check at most this often (ticks)
const ALERT_EVERY: u64 = 60;
/// hits kept to show with an accusation
const PROOFS: usize = 8;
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

pub(crate) type Kinds = FastMap<i32, (Kind, f32)>;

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
    /// inputs since the player came in: ticks of their game
    inputs: u32,
    /// the last eyes and looks, and the last lot on the screen at each of them
    path: VecDeque<Look>,
    views: VecDeque<Had>,
    /// confirmations: last number sent, the lot and the tick of the last one answered, how many of a
    /// fight were answered in a row, the ones waiting
    ack: u32,
    acked: Option<(u64, u64)>,
    exact: u32,
    waiting: VecDeque<Sent>,
    /// the last lot sent
    last_lot: u64,
    /// input of the last accusation of not answering
    unanswered: u32,
    /// milliseconds there and back, smoothed
    pub ping: Option<f32>,
    last_ack_tick: u64,
    /// milliseconds of game the client is ahead of the clock (negative: behind)
    ahead: f32,
    last_input: Option<Instant>,
    inside: u32,
    /// keys down in the last input
    pushed_keys: bool,
    reach: f32,
    aura: f32,
    /// input count and targets of the last hit
    hit_input: u32,
    hit_targets: Vec<i64>,
    last_hit: u64,
    last_target: Option<(SessionId, i64)>,
    hits: (u32, u32),
    /// hits that wait for the next look
    pending: Vec<Hit>,
    record: hits::Record,
    /// how the last hits were judged
    proofs: VecDeque<Proof>,
    clicks: clicks::Clicks,
    aim: aim::Aim,
    hands: hands::Hands,
    said: inputs::Inputs,
    holes: inputs::Holes,
    /// 1 mouse, 2 touch, 3 gamepad
    pub mode: u32,
    window: u32,
    /// per check: score, tick of the last change, tick of the last alert
    pub scores: HashMap<&'static str, (f32, u64, u64)>,
}

/// How one hit was judged: goes to server.log with an accusation.
struct Proof {
    tick: u64,
    /// against what was on the screen, or against everywhere the target was lately
    screen: bool,
    distance: f32,
    outside: f32,
    off_line: f32,
    wrong: Option<&'static str>,
    eye: [f32; 3],
    point: [f32; 3],
}

impl std::fmt::Display for Proof {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let Proof { tick, distance, outside, off_line, eye, point, .. } = self;
        let how = if self.screen { "screen" } else { "around" };
        write!(f, "tick {tick}, {how}: {distance:.2} blocks away, point {outside:.2} out of the body and {off_line:.2} off the look")?;
        if let Some(w) = self.wrong {
            write!(f, " ({w})")?;
        }
        write!(f, ", eye {:.2} {:.2} {:.2}, point {:.2} {:.2} {:.2}", eye[0], eye[1], eye[2], point[0], point[1], point[2])
    }
}

/// A confirmation on its way.
struct Sent {
    id: u32,
    lot: u64,
    tick: u64,
    at: Instant,
    fight: bool,
}

impl Default for Guard {
    fn default() -> Self {
        Guard {
            movement: Movement::default(),
            safe: VecDeque::new(),
            back_to: None,
            inputs: 0,
            path: VecDeque::new(),
            views: VecDeque::new(),
            ack: 0,
            acked: None,
            exact: 0,
            waiting: VecDeque::new(),
            last_lot: 0,
            unanswered: 0,
            ping: None,
            last_ack_tick: 0,
            ahead: 0.0,
            last_input: None,
            inside: 0,
            pushed_keys: false,
            reach: 0.0,
            aura: 0.0,
            hit_input: 0,
            hit_targets: Vec::new(),
            last_hit: 0,
            last_target: None,
            hits: (0, 0),
            pending: Vec::new(),
            record: Default::default(),
            proofs: VecDeque::new(),
            clicks: Default::default(),
            aim: Default::default(),
            hands: Default::default(),
            said: Default::default(),
            holes: Default::default(),
            mode: 0,
            window: 0,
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
        self.path.clear();
        self.pending.clear();
        self.hands.unsure();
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
    pub(crate) fn before_send(&mut self, eid: i64, lot: u64, tick: u64, guarding: bool, out: &mut protocol::Outbox) {
        self.last_lot = lot;
        let next = self.ack + 1 + ((self.ack + 1) % 10 == 0) as u32;
        let mut pushed = false;
        for pk in out.packets().filter(|pk| guarding && pk.first() == Some(&SET_ACTOR_MOTION)) {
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
        let fight = guarding && self.fighting(tick);
        if !fight {
            self.exact = 0;
        }
        let silent = tick.saturating_sub(self.last_ack_tick);
        if !pushed && !(fight && silent >= 1) && silent < PING_EVERY {
            return;
        }
        self.ack = next;
        self.last_ack_tick = tick;
        if self.waiting.len() >= 200 {
            self.waiting.pop_front();
        }
        self.waiting.push_back(Sent { id: next, lot, tick, at: Instant::now(), fight });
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
        while let Some(s) = self.waiting.pop_front_if(|s| s.id as u64 <= id) {
            self.acked = Some((s.lot, s.tick));
            if s.fight {
                self.exact += 1;
            }
            if s.id as u64 == id {
                let ms = s.at.elapsed().as_secs_f32() * 1000.0;
                self.ping = Some(self.ping.map_or(ms, |old| old + (ms - old) * 0.25));
            }
        }
        self.movement.confirmed(id as u32);
    }

    /// What is on the player's screen by now.
    fn had(&self) -> Option<Had> {
        let surely = self.acked?.0;
        Some(Had { surely, maybe: self.waiting.front().map_or(self.last_lot, |s| s.lot - 1).max(surely) })
    }

    /// One more tick of the player's game went by: every input is one, also those of the dead and of who
    /// does not know of a teleport yet.
    pub(crate) fn ticked(&mut self) {
        if self.views.len() >= VIEWS {
            self.views.pop_front();
        }
        self.views.extend(self.had());
    }

    fn fighting(&self, tick: u64) -> bool {
        self.last_hit > 0 && tick.saturating_sub(self.last_hit) < FIGHT
    }

    /// A click of the attack button, that hit something or not.
    pub(crate) fn clicked(&mut self) {
        self.clicks.click();
    }

    /// The game says another slot is in the hand.
    pub(crate) fn holds(&mut self, slot: u8) {
        self.hands.announce(slot, self.inputs);
    }

    pub(crate) fn inputs(&self) -> u32 {
        self.inputs
    }

    /// The points of the clicks mean what was measured: with a mouse or a gamepad, not with a finger.
    fn points(&self) -> bool {
        matches!(self.mode, 1 | 3)
    }

    /// Everything about an input but where the player went.
    fn input(&mut self, look: Look, said: &inputs::Said, open: bool, now: Instant, tick: u64) -> Vec<(&'static str, String)> {
        self.inputs = self.inputs.wrapping_add(1);
        self.mode = said.mode;
        if self.path.len() >= PATH {
            self.path.pop_front();
        }
        self.path.push_back(look);
        self.window = if open { self.window + 1 } else { 0 };
        let said = inputs::Said { window: self.window > WINDOW_OPEN, ..*said };
        let (points, fighting) = (self.points(), self.fighting(tick));
        let path = &*self.path.make_contiguous();
        let mut found = Vec::new();
        for hit in std::mem::take(&mut self.pending) {
            if let Some(v) = hits::judge(&hit, path) {
                let (eye, point) = (hit.eye, hit.point);
                let wrong = v.forged.or(hit.wall.then_some("through a block"));
                note(&mut self.proofs, Proof { tick, screen: true, distance: v.distance, outside: v.outside, off_line: v.off_line, wrong, eye, point });
                found.extend(self.record.add(&v, hit.wall, points));
            }
        }
        found.extend(self.hands.input(self.inputs, path, points));
        if self.too_many_inputs(now) {
            found.push(("timer", "more than 20 inputs a second".into()));
        }
        found.extend(self.holes.input(now, fighting));
        // the inputs come and the answers do not: only on purpose, to hit people where they are no longer
        let oldest = self.waiting.front().map_or(0, |s| tick.saturating_sub(s.tick));
        if fighting && oldest > NO_ANSWERS && self.waiting.len() > 20 && self.inputs.wrapping_sub(self.unanswered) > 200 {
            self.unanswered = self.inputs;
            found.push(("no_answers", format!("plays on and says nothing for {} s", oldest / 20)));
        }
        found.extend(self.said.input(&said));
        found.extend(self.clicks.input().map(|how| ("autoclicker", how)));
        found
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

fn note(proofs: &mut VecDeque<Proof>, p: Proof) {
    if proofs.len() >= PROOFS {
        proofs.pop_front();
    }
    proofs.push_back(p);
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
    pub(crate) fn guard_input(&mut self, sid: SessionId, pos: [f32; 3], rot: [f32; 3], keys: [f32; 2], tail: Option<&protocol::AuthInputTail>) -> bool {
        let tick = self.ticks;
        let Some(p) = self.players.get(&sid) else { return true };
        let world = p.world;
        if p.state != State::Spawned || !self.guarded(world) {
            return true;
        }
        // the wings must be there: a client only has to say that it glides
        let wings = self.gd.items_by_id.get(&p.inventory.armor[1].id).is_some_and(|i| i.name == "minecraft:elytra");
        let exempt = p.can_fly()
            || p.riding.is_some()
            || (p.actor_state.gliding && wings)
            || p.effects.contains_key(&24)
            || p.effects.contains_key(&27)
            || p.dead;
        let (speed, jump, eating) = (p.movement_speed(), p.effect_level(8).map_or(0, |a| a.saturating_add(1)), p.eating.is_some());
        let sent = p.sent.contains(&((pos[0].floor() as i32) >> 4, (pos[2].floor() as i32) >> 4));
        let old_pos = p.pos;
        let feet = [pos[0], pos[1] - EYE_HEIGHT, pos[2]];
        let said = inputs::Said {
            pitch: rot[0],
            yaw: rot[1],
            keys: tail.and_then(|t| t.raw_move).unwrap_or(keys),
            tick: tail.map_or(0, |t| t.tick),
            mode: tail.map_or(0, |t| t.mode),
            sprinting: p.actor_state.sprinting && !p.can_fly() && !p.actor_state.swimming,
            hungry: p.hunger < 6.0 && (p.gamemode == 0 || p.gamemode == 2),
            window: false,
        };
        let open = p.inventory.container.is_some() || p.menu.is_some();
        // where the one they fight was on their screen
        let foe = p.ext.guard.last_target.filter(|_| tick.saturating_sub(p.ext.guard.last_hit) < 40 && p.ext.guard.exact >= EXACT);
        let foe = foe.and_then(|(s, eid)| {
            let q = self.players.get(&s).filter(|q| !q.dead && q.world == world)?;
            let ticks = q.ext.trail.drawn(&p.ext.guard.views, p.ext.guard.had()?);
            // (the last tick, with what it had for sure and with all it may have had)
            let last = |i: usize| ticks.get(i).copied();
            last(1).zip(last(3)).map(|((a, b), (c, d))| (eid, [a, b, c, d]))
        });

        // the guard leaves the player while it is used (it needs the world as well)
        let mut g = std::mem::take(&mut self.players.get_mut(&sid).unwrap().ext.guard);
        let now = self.now;
        let mut found = g.input((pos, [rot[0], rot[1]]), &said, open, now, tick);
        match foe {
            Some((eid, places)) if !exempt => found.extend(g.aim.input(eid, [old_pos, pos], rot[1], places).map(|how| ("aim", how))),
            _ => g.aim.rest(),
        }
        let mut correct = found.iter().any(|(check, _)| *check == "timer");
        if exempt || !sent {
            g.moved_by_server(30);
        } else {
            let around = self.around(world, feet, [old_pos[0], old_pos[1] - EYE_HEIGHT, old_pos[2]]);
            let pushing = |k: [f32; 2]| k[0].abs() + k[1].abs() > 0.01;
            // (a client that does not say its keys is not judged by them)
            let keys = tail.is_none() || pushing(keys) || pushing(said.keys) || std::mem::replace(&mut g.pushed_keys, pushing(keys));
            let step = Step { feet, around, speed, jump, eating, keys };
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
                    found.push((check, detail));
                    correct |= check != "velocity";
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
        let mut agreed = true;
        for (check, detail) in found {
            let moved = matches!(check, "fly" | "speed" | "no_slow" | "phase" | "timer");
            // a plugin may say it is all right
            agreed &= self.cheat(sid, check, detail) || !moved;
        }
        if !correct || !agreed || self.anticheat != Mode::On {
            return true;
        }
        // back to the last good place, if it is near (a plugin may have moved the player meanwhile)
        let here = self.players.get(&sid).map(|p| (p.world, p.teleport_to.is_some()));
        if here != Some((world, false)) {
            return false;
        }
        let near = |b: &[f32; 3]| (0..3).map(|i| (b[i] - feet[i]).powi(2)).sum::<f32>() < 32.0 * 32.0;
        let to = back.filter(near).unwrap_or([old_pos[0], old_pos[1] - EYE_HEIGHT, old_pos[2]]);
        self.metrics().corrections += 1;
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
            // other bodies hold the player up, and push a little
            || self.bodies_around(world, feet, 1.2).into_iter().any(|s| s != sid && self.players.get(&s).is_some_and(|p| near(p.feet(), 1.2)))
    }

    /// Whether a block that was already there stands between the eye and the point of a hit.
    fn wall_between(&mut self, world: usize, eye: [f32; 3], point: [f32; 3]) -> bool {
        let far = screen::distance(eye, point);
        if !(0.6..8.0).contains(&far) {
            return false;
        }
        let steps = (far / 0.2) as i32;
        // (the ends may touch a block)
        let wall = (1..steps).any(|k| {
            let at = std::array::from_fn(|i| (eye[i] + (point[i] - eye[i]) * k as f32 / steps as f32).floor() as i32);
            self.worlds.worlds[world].is_loaded(at) && self.block_kind(world, at).0 == Kind::Cube
        });
        wall && !self.worlds.worlds[world].changed_near(eye.map(|v| v.floor() as i32), 6, 60)
    }

    /// Judges a hit on another player. `eye` and `point`: what the game of the attacker says of it.
    /// False: it does not count.
    pub(crate) fn guard_attack(&mut self, sid: SessionId, victim: SessionId, eye: [f32; 3], point: [f32; 3]) -> bool {
        let tick = self.ticks;
        let Some(p) = self.players.get(&sid) else { return true };
        let (world, waiting) = (p.world, p.teleport_to.is_some());
        if !self.guarded(world) || p.can_fly() || p.riding.is_some() {
            return true;
        }
        let wall = eye.iter().chain(&point).all(|v| v.is_finite()) && self.wall_between(world, eye, point);
        let (Some(vic), Some(p)) = (self.players.get(&victim), self.players.get(&sid)) else { return true };
        let (target, target_now) = (vic.entity_id, vic.feet());
        let g = &p.ext.guard;
        let known = g.acked.is_some_and(|(_, t)| tick.saturating_sub(t) < 40);
        // where the target was on the attacker's screen
        let exact = known && g.exact >= EXACT;
        let mut drawn = match g.had() {
            Some(had) if exact => vic.ext.trail.drawn(&g.views, had),
            _ => Vec::new(),
        };
        let fast = drawn.iter().any(|(a, b)| (0..3).any(|i| (a[i] - b[i]).abs() > TOO_FAST));
        let since = g.views.front().map(|h| h.surely).or(g.acked.map(|(lot, _)| lot)).unwrap_or(0);
        // before the first confirmations of a fight, or when it flies by: anywhere it was since then
        let anywhere = !exact || fast || drawn.is_empty() || vic.riding.is_some() || vic.actor_state.gliding;
        let places: Vec<([f32; 3], [f32; 3])> = match anywhere {
            true => {
                let way: Vec<Feet> = vic.ext.trail.since(since).chain([target_now]).collect();
                way.iter().zip(way.iter().skip(1).chain([&target_now])).map(|(a, b)| swept(&(*a, *b))).collect()
            }
            false => drawn.iter().map(swept).collect(),
        };
        let here = [(p.pos, [p.rot[0], p.rot[1]])];
        let looks: Vec<Look> = g.path.iter().rev().take(2).copied().chain(here).collect();
        // (the game says from where it hit: believed when the player is there)
        let own = Some(eye).filter(|e| screen::distance(*e, p.pos) < 1.0);
        let eyes = || looks.iter().map(|l| l.0).chain(own);
        let from = |lo: [f32; 3], hi: [f32; 3]| eyes().map(|e| screen::distance(e, nearest(e, (lo, hi)))).fold(f32::MAX, f32::min);
        let distance = places.iter().map(|(lo, hi)| from(*lo, *hi)).fold(f32::MAX, f32::min);
        let middle = |(lo, hi): &([f32; 3], [f32; 3])| std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0);
        let angle = places.iter().flat_map(|b| looks.iter().map(move |(e, l)| away_from_view(*e, l[1], middle(b)))).fold(f32::MAX, f32::min);

        let g = &mut self.players.get_mut(&sid).unwrap().ext.guard;
        let mut found: Option<(&'static str, String)> = None;
        let mut counts = true;
        g.last_hit = tick;
        g.last_target = Some((victim, target));
        let input = g.inputs;
        // clicks: more than a hand can do in a second of their own game
        if input.wrapping_sub(g.hits.0) >= 20 {
            g.hits = (input, 0);
        }
        g.hits.1 += 1;
        if g.hits.1 == 31 {
            found = Some(("autoclicker", "more than 30 hits in a second".into()));
        }
        // sent before the player knew of a teleport: from another place, on another body
        if waiting {
            g.pending.clear();
            return distance <= REACH + REACH_REFUSED;
        }
        // reach: exactly, with the next look; until the screen is known, only what is out of any doubt
        let over = distance - REACH;
        counts &= over <= REACH_REFUSED;
        if !anywhere {
            let hit = Hit { eye, point, drawn: std::mem::take(&mut drawn), wall };
            if g.record.distrusted() {
                let v = hits::judge(&hit, g.path.make_contiguous());
                counts &= !wall && v.is_none_or(|v| v.forged.is_none() || !matches!(g.mode, 1 | 3));
            }
            if g.pending.len() < 16 {
                g.pending.push(hit);
            }
        } else if over > REACH_COUNTED && !fast {
            let last = looks.first().map_or(0.0, |l| hits::off_line(eye, l.1, point));
            note(&mut g.proofs, Proof { tick, screen: false, distance, outside: 0.0, off_line: last, wrong: (!known).then_some("no answers"), eye, point });
            // (with a line so bad that nothing is known of the screen the hit is refused, and that is all)
            g.reach += if known { over.min(1.0) } else { 0.0 };
            if g.reach > 1.5 {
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

    /// Something a client says that is impossible, found outside of the inputs.
    pub(crate) fn guard_found(&mut self, sid: SessionId, found: Option<(&'static str, String)>) {
        if let Some((check, detail)) = found
            && self.players.get(&sid).is_some_and(|p| self.guarded(p.world))
        {
            self.cheat(sid, check, detail);
        }
    }

    /// A block was used (`point`: where it was clicked, inside of it) with the item of a slot.
    pub(crate) fn guard_click(&mut self, sid: SessionId, u: &protocol::UseItem) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let held = p.inventory.held_slot;
        let block = p.inventory.main.get(u.hotbar_slot as usize).is_some_and(|it| it.block_runtime_id != 0);
        let far = p.can_fly();
        let g = &mut p.ext.guard;
        let input = g.inputs;
        g.hands.used(u.hotbar_slot.clamp(0, 8) as u8, held, input, block);
        let none = u.click_pos == [0.0; 3];
        let finite = u.click_pos.iter().chain(&u.player_pos).all(|v| v.is_finite());
        // (what the game repeats by itself, with the button down, may come without a point)
        if block && finite && !(none && u.trigger != 1) {
            let at = std::array::from_fn(|i| u.block_pos[i] as f32 + u.click_pos[i]);
            g.hands.click(u.player_pos, (!none).then_some(at));
        }
        if !far {
            let found = g.hands.reached(p.pos, u.block_pos);
            self.guard_found(sid, found);
        }
    }

    /// A block broken by a player: `slow` is what it took and what it needed, when that was not enough.
    pub(crate) fn guard_break(&mut self, sid: SessionId, pos: [i32; 3], slow: Option<(f32, f32)>) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let (eye, far) = (p.pos, p.can_fly());
        let hands = &mut p.ext.guard.hands;
        let mut found = if far { None } else { hands.reached(eye, pos) };
        match slow {
            Some((took, needed)) => found = hands.too_fast(took, needed).or(found),
            None => hands.broke(pos),
        }
        self.guard_found(sid, found);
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
        let mode = ["unknown", "mouse", "touch", "gamepad", "motion"].get(p.ext.guard.mode as usize).copied().unwrap_or("unknown");
        let ping = p.ext.guard.ping.map(|v| v.round() as u32);
        let ev = serde_json::json!({"event": "cheat", "player": name, "check": check, "detail": detail, "score": score, "input": mode, "ping": ping});
        self.metrics().cheats += 1;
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
        crate::logfile::log(&format!("[AntiCheat] {name}: {check} x{score:.0} ({detail}; {mode}, ping {})", ping.map_or("?".into(), |v| v.to_string())));
        if matches!(check, "reach" | "hitbox" | "aura")
            && let Some(p) = self.players.get(&sid)
        {
            for proof in &p.ext.guard.proofs {
                crate::logfile::detail(&format!("[AntiCheat] {name}, {proof}"));
            }
        }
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
            if wanted.is_some() {
                let g = &p.ext.guard;
                let mode = ["?", "mouse", "toque", "controle", "movimento"].get(g.mode as usize).copied().unwrap_or("?");
                lines.push(format!(
                    "§7{mode}, ping {} ms, {} cliques/s, {} golpes conferidos (o mais longe: {:.2} blocos)",
                    g.ping.map_or("?".into(), |v| format!("{v:.0}")),
                    g.clicks.per_second(),
                    g.record.judged,
                    g.record.longest
                ));
            }
        }
        self.reply(sender, &lines.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angles() {
        assert!(away_from_view([0.0; 3], 0.0, [0.0, 0.0, 5.0]) < 0.01); // yaw 0 looks at +z
        assert!((away_from_view([0.0; 3], 90.0, [-5.0, 0.0, 0.0])) < 0.01); // yaw 90 looks at -x
        assert!((away_from_view([0.0; 3], 0.0, [0.0, 0.0, -5.0]) - 180.0).abs() < 0.01);
    }

    #[test]
    fn answers_are_understood() {
        for factor in [1u64, 1000, 1_000_000] {
            let mut g = Guard { last_hit: 1, ..Guard::default() };
            for tick in 1..100 {
                g.before_send(1, tick * 3, tick, true, &mut Default::default());
            }
            let (id, lot, tick) = (g.waiting[50].id, g.waiting[50].lot, g.waiting[50].tick);
            g.on_answer(id as u64 * factor);
            assert_eq!(g.acked, Some((lot, tick)), "factor {factor}");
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
