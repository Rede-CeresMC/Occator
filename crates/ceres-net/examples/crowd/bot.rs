//! One player: reads what the server sends, moves with the physics of the game, plays its part and
//! measures how long the server takes to answer.

use crate::cheats::Cheat;
use crate::identity::{Crypt, Device, Identity};
use crate::wire::{self, Place, flag};
use ceres_codec::binary::R;
use ceres_net::{Line, RakNetClient};
use ceres_protocol::{self as protocol, ItemDesc, id};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use std::collections::{HashMap, VecDeque};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const EYES: f32 = 1.62;
/// Feet of who stands on the flat world: where the first one was put.
static GROUND: OnceLock<f32> = OnceLock::new();

pub fn ground() -> f32 {
    GROUND.get().copied().unwrap_or(0.0)
}
const HOTBAR: u8 = 28;
const INVENTORY: u8 = 29;
const CURSOR: u8 = 59;
const EMOTES: [&str; 3] = ["4c8ae710-df2e-47cd-814d-cc7bf21a3d67", "9a469a61-c83b-4ba9-b507-bdbe64430582", "ce5c0300-7f03-455d-aaf1-352e4927b54d"];
const WORDS: [&str; 12] = ["oi", "alguem quer fazer time?", "gg", "kkkkkk", "bora", "lagou?", "quem tem bloco", "vem pro meio", "boa", "noob", "aff", "tp aqui"];

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Role {
    /// walks about, talks, dances, opens the inventory, uses commands
    Lobby,
    /// fights the others of its group
    Fight,
    /// builds, breaks, uses chests and signs
    Build,
    /// flies over a generated world
    Explore,
    /// in the game and not touching it
    Idle,
}

pub const ROLES: [(&str, Role); 5] =
    [("lobby", Role::Lobby), ("fight", Role::Fight), ("build", Role::Build), ("explore", Role::Explore), ("idle", Role::Idle)];

/// What each one is told to be.
#[derive(Clone, Debug)]
pub struct Part {
    pub number: usize,
    pub role: Role,
    /// feet, where it belongs
    pub home: [f32; 3],
    /// how far it goes from there
    pub range: f32,
    pub line: Line,
    /// seconds between one line of chat and the next
    pub chat_every: f32,
    pub cheat: Option<Cheat>,
}

/// What a worker adds up for all its bots.
#[derive(Default)]
pub struct Stats {
    /// by packet number: how many and how many bytes
    pub sent: HashMap<u32, (u64, u64)>,
    pub received: HashMap<u32, (u64, u64)>,
    /// answers to RakNet pings (ms), without the simulated line
    pub ping: Vec<f32>,
    /// and with it
    pub ping_seen: Vec<f32>,
    /// from doing something to seeing it done, without the line (ms): a hit, a block, moving an item, chat
    pub hit: Vec<f32>,
    pub block: Vec<f32>,
    pub item: Vec<f32>,
    pub chat: Vec<f32>,
    /// how late the bots themselves were (ms)
    pub late: Vec<f32>,
    pub hits_sent: u64,
    pub hurt: u64,
    pub deaths: u64,
    /// the server put a player back somewhere (not counting those it was told to move)
    pub moved_back: u64,
    pub refused_requests: u64,
    pub blocks_placed: u64,
    pub blocks_broken: u64,
    pub meals: u64,
    pub why_left: HashMap<String, u32>,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

impl Stats {
    pub fn add(&mut self, o: Stats) {
        for (mine, theirs) in [(&mut self.sent, o.sent), (&mut self.received, o.received)] {
            for (k, v) in theirs {
                let e = mine.entry(k).or_default();
                *e = (e.0 + v.0, e.1 + v.1);
            }
        }
        for (a, b) in [
            (&mut self.ping, o.ping),
            (&mut self.ping_seen, o.ping_seen),
            (&mut self.hit, o.hit),
            (&mut self.block, o.block),
            (&mut self.item, o.item),
            (&mut self.chat, o.chat),
            (&mut self.late, o.late),
        ] {
            a.extend(b);
        }
        for (a, b) in [
            (&mut self.hits_sent, o.hits_sent),
            (&mut self.hurt, o.hurt),
            (&mut self.deaths, o.deaths),
            (&mut self.moved_back, o.moved_back),
            (&mut self.refused_requests, o.refused_requests),
            (&mut self.blocks_placed, o.blocks_placed),
            (&mut self.blocks_broken, o.blocks_broken),
            (&mut self.meals, o.meals),
            (&mut self.bytes_in, o.bytes_in),
            (&mut self.bytes_out, o.bytes_out),
        ] {
            *a += b;
        }
        for (k, v) in o.why_left {
            *self.why_left.entry(k).or_default() += v;
        }
    }
}

/// Another player, as this one's screen shows them: gliding to where they were last seen.
struct Other {
    at: [f32; 3],
    shown: [f32; 3],
    steps: u8,
}

/// What a builder is doing.
#[derive(Clone, Copy, PartialEq)]
enum Job {
    Rest(u32),
    Put(usize),
    Break(usize, u32),
    /// walking over what fell
    Collect(usize),
}

/// A window of things to do with an item in the hand that takes a while.
#[derive(Clone, Copy, PartialEq)]
enum Using {
    Nothing,
    /// ticks left
    Food(u32),
    Bow(u32),
    /// snowballs left
    Throw(u32),
}

pub struct Bot {
    pub net: RakNetClient,
    pub part: Part,
    pub name: String,
    identity: Identity,
    device: Device,
    crypt: Option<Crypt>,
    compression: bool,
    pub spawned: bool,
    pub gone: Option<String>,
    /// when its next tick is
    pub next: Instant,
    pub leave_at: Option<Instant>,
    /// when the server surely knows it is in the game: the console may speak of it
    pub ready_at: Option<Instant>,
    /// when it knocked, and when the world started to come
    pub came: Instant,
    pub started: Option<Instant>,
    rng: StdRng,
    out: Vec<Vec<u8>>,
    eid: i64,
    tick: u64,

    feet: [f32; 3],
    v: [f32; 3],
    ground: bool,
    yaw: f32,
    pitch: f32,
    sprinting: bool,
    sneaking: bool,
    flying: bool,
    moved_by_server: bool,
    /// until when a teleport is something the test asked for
    settling: Instant,
    dead: Option<u32>,

    others: HashMap<i64, Other>,
    target: Option<i64>,
    looking_at: Option<i64>,
    inv: Vec<ItemDesc>,
    cursor: ItemDesc,
    held: u8,
    using: Using,
    clicks: f32,
    cps: f32,
    /// How the hand is now (1 = its usual rhythm) and where it is going: it speeds up, tires and rests.
    hand: [f32; 2],
    way: [f32; 2],
    strafe: f32,
    job: Job,
    turn: f32,

    /// the last hits, newest last
    hits: VecDeque<(i64, Instant)>,
    put_at: Option<([i32; 3], Instant)>,
    request: Option<(i32, Instant, Place, bool)>,
    next_request: i32,
    said: Option<(String, Instant)>,
    form: Option<(u32, u32)>,
    window: Option<(u8, u8, u32)>,
    /// a sign to write on, and ticks until it is written
    writing: Option<([i32; 3], u32)>,
    dressed: bool,
}

/// Network ids of the items the parts are played with, from the first ItemRegistry that comes.
#[derive(Debug)]
struct Items {
    sword: i16,
    apple: i16,
    snowball: i16,
    bow: i16,
    planks: i16,
    axe: i16,
    chest: i16,
    sign: i16,
    armor: [i16; 4],
}

static ITEMS: OnceLock<Items> = OnceLock::new();

/// What the console gives to each part, in this order.
pub fn kit(role: Role) -> &'static [(&'static str, u32)] {
    match role {
        Role::Fight => &[
            ("iron_sword", 1),
            ("golden_apple", 32),
            ("snowball", 16),
            ("bow", 1),
            ("arrow", 64),
            ("iron_helmet", 1),
            ("iron_chestplate", 1),
            ("iron_leggings", 1),
            ("iron_boots", 1),
        ],
        Role::Build => &[("oak_planks", 64), ("iron_axe", 1), ("chest", 4), ("oak_sign", 8), ("torch", 16)],
        Role::Lobby => &[("compass", 1), ("nether_star", 1), ("cobblestone", 32)],
        Role::Explore | Role::Idle => &[],
    }
}

fn items_of(registry: &[u8]) -> Option<Items> {
    let find = |name: &str| -> Option<i16> {
        let mut want = vec![name.len() as u8 + 10];
        want.extend(b"minecraft:");
        want.extend(name.as_bytes());
        let at = registry.windows(want.len()).position(|w| w == want)? + want.len();
        Some(i16::from_le_bytes(registry[at..at + 2].try_into().ok()?))
    };
    Some(Items {
        sword: find("iron_sword")?,
        apple: find("golden_apple")?,
        snowball: find("snowball")?,
        bow: find("bow")?,
        planks: find("oak_planks")?,
        axe: find("iron_axe")?,
        chest: find("chest")?,
        sign: find("oak_sign")?,
        armor: [find("iron_helmet")?, find("iron_chestplate")?, find("iron_leggings")?, find("iron_boots")?],
    })
}

fn turn_to(from: f32, to: f32, most: f32) -> f32 {
    let d = (to - from + 180.0).rem_euclid(360.0) - 180.0;
    (from + d.clamp(-most, most) + 180.0).rem_euclid(360.0) - 180.0
}

/// Where a look from `eye` enters a box, and how far.
fn ray(eye: [f32; 3], dir: [f32; 3], lo: [f32; 3], hi: [f32; 3]) -> Option<f32> {
    let (mut near, mut far) = (0.0f32, f32::MAX);
    for i in 0..3 {
        if dir[i].abs() < 1e-6 {
            if eye[i] < lo[i] || eye[i] > hi[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((lo[i] - eye[i]) / dir[i], (hi[i] - eye[i]) / dir[i]);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far).then_some(near)
}

fn direction(pitch: f32, yaw: f32) -> [f32; 3] {
    let (p, y) = (pitch.to_radians(), yaw.to_radians());
    [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]
}

/// Cells a builder works on, around where it stands.
const CELLS: [[i32; 2]; 8] = [[2, 0], [2, 1], [2, -1], [0, 2], [1, 2], [-1, 2], [-2, 0], [0, -2]];

impl Bot {
    pub fn new(mut net: RakNetClient, part: Part, session: u64) -> Bot {
        let mut rng = StdRng::seed_from_u64(part.number as u64 * 7919 + session);
        let identity = Identity::new(&mut rng);
        let device = Device::any(&mut rng);
        net.set_line(part.line);
        let cps = match device.input {
            1 => rng.random_range(6.0..13.0),
            2 => rng.random_range(4.0..8.0),
            _ => rng.random_range(4.0..9.0),
        };
        let mut b = Bot {
            name: format!("Crowd{}", part.number),
            net,
            identity,
            device,
            crypt: None,
            compression: false,
            spawned: false,
            gone: None,
            next: Instant::now(),
            leave_at: None,
            ready_at: None,
            came: Instant::now(),
            started: None,
            out: Vec::new(),
            eid: 0,
            tick: 0,
            feet: part.home,
            v: [0.0; 3],
            ground: true,
            yaw: 0.0,
            pitch: 0.0,
            sprinting: false,
            sneaking: false,
            flying: false,
            moved_by_server: false,
            settling: Instant::now(),
            dead: None,
            others: HashMap::new(),
            target: None,
            looking_at: None,
            inv: vec![ItemDesc::default(); 36],
            cursor: ItemDesc::default(),
            held: 0,
            using: Using::Nothing,
            clicks: 0.0,
            cps,
            hand: [1.0; 2],
            way: [part.home[0], part.home[2]],
            strafe: 1.0,
            job: Job::Rest(40),
            turn: rng.random_range(-180.0..180.0),
            hits: VecDeque::new(),
            put_at: None,
            request: None,
            next_request: -1,
            said: None,
            form: None,
            window: None,
            writing: None,
            dressed: false,
            part,
            rng,
        };
        b.out.push(protocol::packet(id::REQUEST_NETWORK_SETTINGS, |w| w.u32_be(protocol::NEWEST_PROTOCOL)));
        b
    }

    fn chance(&mut self, each_seconds: f32) -> bool {
        self.rng.random::<f32>() < 1.0 / (each_seconds * 20.0)
    }

    fn eyes(&self) -> [f32; 3] {
        [self.feet[0], self.feet[1] + EYES, self.feet[2]]
    }

    /// Hands over what is waiting to go, as one batch.
    pub fn flush(&mut self, stats: &mut Stats) {
        if !self.out.is_empty() {
            for pk in &self.out {
                let id = R::new(pk).uvarint().unwrap_or(0) & 0x3ff;
                let e = stats.sent.entry(id).or_default();
                *e = (e.0 + 1, e.1 + pk.len() as u64);
                crate::capture::sent(pk);
            }
            let batch = protocol::encode_batch(&self.out, self.compression);
            self.out.clear();
            match &mut self.crypt {
                Some(c) => {
                    let batch = c.encrypt(&batch);
                    self.net.send(&batch)
                }
                None => self.net.send(&batch),
            }
        }
        self.net.flush();
    }

    // ------------------------------------------------------------ reading

    pub fn read(&mut self, stats: &mut Stats) {
        let mut got = Vec::new();
        if !self.net.poll(&mut got) && self.gone.is_none() {
            self.gone = Some("closed".into());
        }
        let line = self.part.line.ping.as_secs_f32() * 1000.0;
        for ms in self.net.pongs.drain(..) {
            stats.ping.push((ms - line).max(0.0));
            stats.ping_seen.push(ms);
        }
        for batch in got {
            stats.bytes_in += batch.len() as u64;
            let batch = match &mut self.crypt {
                Some(c) => match c.decrypt(batch) {
                    Some(b) => b,
                    None => {
                        self.gone = Some("could not decrypt what the server sent".into());
                        return;
                    }
                },
                None => batch,
            };
            let packets = match protocol::decode_batch(&batch, self.compression) {
                Ok(p) => p,
                Err(e) => {
                    self.gone = Some(format!("bad batch: {e}"));
                    return;
                }
            };
            for pk in packets {
                let mut r = R::new(&pk);
                let id = r.uvarint().unwrap_or(0) & 0x3ff;
                let e = stats.received.entry(id).or_default();
                *e = (e.0 + 1, e.1 + pk.len() as u64);
                if self.take(id, &pk, &mut r, stats).is_err() {
                    self.gone = Some(format!("could not read packet 0x{id:02x}"));
                }
            }
        }
    }

    /// Milliseconds since `at` the simulated line does not explain.
    fn since(&self, at: Instant) -> f32 {
        ((at.elapsed().as_secs_f32() - self.part.line.ping.as_secs_f32()) * 1000.0).max(0.0)
    }

    fn take(&mut self, id: u32, pk: &[u8], r: &mut R, stats: &mut Stats) -> Result<(), String> {
        let place = |r: &mut R| -> Result<[f32; 3], String> { Ok([r.f32_le()?, r.f32_le()?, r.f32_le()?]) };
        match id {
            id::NETWORK_SETTINGS => {
                self.compression = true;
                let login = self.identity.login(&self.name, "play.example.net:19132", self.device, &mut self.rng);
                self.out.push(login);
            }
            id::SERVER_TO_CLIENT_HANDSHAKE => {
                self.crypt = Some(self.identity.answer(&r.string()?).ok_or("handshake")?);
                self.out.push(protocol::packet(id::CLIENT_TO_SERVER_HANDSHAKE, |_| {}));
            }
            id::PLAY_STATUS => match r.u32_be()? {
                protocol::play_status::LOGIN_SUCCESS => self.out.push(protocol::packet(id::CLIENT_CACHE_STATUS, |w| w.bool(false))),
                protocol::play_status::PLAYER_SPAWN => {
                    self.out.push(wire::loading_screen(1));
                    self.out.push(wire::loading_screen(2));
                    self.out.push(protocol::packet(id::SET_LOCAL_PLAYER_AS_INITIALIZED, |w| w.uvarlong(self.eid as u64)));
                    self.out.push(wire::emote_list(self.eid));
                    self.out.push(wire::hold(self.eid, 0, &self.inv[0]));
                    self.spawned = true;
                    self.ready_at = Some(Instant::now() + self.part.line.ping * 3 + Duration::from_millis(300));
                    self.settling = Instant::now() + Duration::from_secs(8);
                }
                _ => {}
            },
            id::RESOURCE_PACKS_INFO => self.out.push(wire::packs(2)),
            id::RESOURCE_PACK_STACK => self.out.push(wire::packs(3)),
            id::START_GAME => {
                self.started = Some(Instant::now());
                r.varlong()?;
                self.eid = r.uvarlong()? as i64;
                r.varint()?;
                let at = place(r)?;
                self.feet = [at[0], at[1] - EYES, at[2]];
                let _ = GROUND.set(self.feet[1].round());
                self.out.push(wire::chunk_radius(self.device.radius));
            }
            id::ITEM_REGISTRY => {
                if ITEMS.get().is_none() {
                    let _ = ITEMS.set(items_of(pk).ok_or("no known items")?);
                }
            }
            id::CHANGE_DIMENSION => {
                // the screen of the other dimension, and the answer that it ended
                self.others.clear();
                self.out.push(wire::loading_screen(1));
                self.out.push(wire::action(self.eid, 14, [0; 3], 0));
                self.out.push(wire::loading_screen(2));
            }
            0x73 => {
                let n = r.f64_le()?.to_bits();
                if r.bool()? && !(self.is(Cheat::Silent) && self.tick > 200) {
                    self.out.push(wire::latency(n));
                }
            }
            protocol::mp::MOVE_PLAYER => {
                let eid = r.uvarlong()? as i64;
                let at = place(r)?;
                let feet = [at[0], at[1] - EYES, at[2]];
                if eid == self.eid {
                    (self.feet, self.v, self.moved_by_server) = (feet, [0.0; 3], true);
                    self.ground = false;
                    if Instant::now() > self.settling {
                        stats.moved_back += 1;
                    }
                } else if let Some(o) = self.others.get_mut(&eid) {
                    *o = Other { at: feet, shown: feet, steps: 0 }; // a teleport is seen at once
                }
            }
            protocol::mp::MOVE_ACTOR_ABSOLUTE => {
                let eid = r.uvarlong()? as i64;
                r.u8()?;
                let at = place(r)?;
                self.seen(eid, [at[0], at[1] - EYES, at[2]]);
            }
            protocol::mp::ADD_PLAYER => {
                r.take(16)?;
                r.string()?;
                let eid = r.uvarlong()? as i64;
                r.string()?;
                let at = place(r)?;
                self.others.insert(eid, Other { at, shown: at, steps: 0 });
            }
            protocol::mp::REMOVE_ACTOR => {
                let eid = r.varlong()?;
                self.others.remove(&eid);
                if self.target == Some(eid) {
                    self.target = None;
                }
            }
            protocol::mp::SET_ACTOR_MOTION if r.uvarlong()? as i64 == self.eid && !self.is(Cheat::Rock) => {
                self.v = place(r)?;
                self.ground = false;
            }
            protocol::mp::ACTOR_EVENT => {
                let eid = r.uvarlong()? as i64;
                if r.u8()? == 2 {
                    if eid == self.eid {
                        stats.hurt += 1;
                    }
                    // a body that was just hurt ignores the next hits: the one that counted is the newest
                    // that had the time to go there and back
                    let line = self.part.line.ping;
                    if let Some((_, at)) = self.hits.iter().rev().find(|(who, at)| *who == eid && at.elapsed() >= line) {
                        let ms = self.since(*at);
                        if ms < 500.0 {
                            stats.hit.push(ms);
                        }
                    }
                }
            }
            protocol::mp::RESPAWN => {
                let at = place(r)?;
                match r.u8()? {
                    0 => {
                        // the button takes a while to be pressed
                        self.dead = Some(self.rng.random_range(15..50));
                        stats.deaths += 1;
                        (self.using, self.target) = (Using::Nothing, None);
                    }
                    1 => {
                        (self.feet, self.v, self.dead) = ([at[0], at[1] - EYES, at[2]], [0.0; 3], None);
                        self.settling = Instant::now() + Duration::from_secs(2);
                    }
                    _ => {}
                }
            }
            protocol::INVENTORY_CONTENT => {
                if r.uvarint()? == 0 {
                    for i in 0..r.uvarint()? as usize {
                        let it = protocol::read_item(r)?;
                        if let Some(slot) = self.inv.get_mut(i) {
                            *slot = it;
                        }
                    }
                }
            }
            protocol::INVENTORY_SLOT => {
                let (window, slot) = (r.uvarint()?, r.uvarint()? as usize);
                if window == 0 && !r.bool()? && !r.bool()? {
                    if let Some(s) = self.inv.get_mut(slot) {
                        *s = protocol::read_item(r)?;
                    }
                }
            }
            protocol::ITEM_STACK_RESPONSE => self.answered(r, stats)?,
            protocol::UPDATE_BLOCK => {
                let at = [r.varint()?, r.varint()?, r.varint()?];
                if let Some((_, sent)) = self.put_at.take_if(|(p, _)| *p == at) {
                    stats.block.push(self.since(sent));
                }
            }
            protocol::mp::TEXT => {
                if let Some((text, at)) = &self.said {
                    if pk.windows(text.len()).any(|w| w == text.as_bytes()) {
                        stats.chat.push(self.since(*at));
                        self.said = None;
                    }
                }
            }
            0x64 => self.form = Some((r.uvarint()?, self.rng.random_range(15..60))),
            protocol::CONTAINER_OPEN => self.window = Some((r.u8()?, r.u8()?, self.rng.random_range(20..60))),
            protocol::CONTAINER_CLOSE => self.window = None,
            id::DISCONNECT => {
                r.varint()?;
                r.uvarint()?;
                self.gone = Some(r.string().unwrap_or_default());
            }
            _ => {}
        }
        Ok(())
    }

    fn seen(&mut self, eid: i64, feet: [f32; 3]) {
        if let Some(o) = self.others.get_mut(&eid) {
            (o.at, o.steps) = (feet, 3);
        }
    }

    // ------------------------------------------------------------ a tick of the game

    /// 50 ms of the player's game.
    pub fn play(&mut self, stats: &mut Stats) {
        if !self.spawned {
            return;
        }
        self.tick += 1;
        if self.tick % 20 == 1 {
            self.net.ping();
        }
        // three ticks to glide to where someone is now
        if matches!(self.part.role, Role::Fight) {
            for o in self.others.values_mut().filter(|o| o.steps > 0) {
                for i in 0..3 {
                    o.shown[i] += (o.at[i] - o.shown[i]) / o.steps as f32;
                }
                o.steps -= 1;
            }
        }
        if let Some(left) = self.dead {
            self.dead = Some(left.saturating_sub(1));
            if left == 1 {
                self.out.push(wire::respawn(self.eid));
                self.out.push(wire::action(self.eid, 7, [0; 3], -1));
            }
            // the game of the dead goes on sending inputs
            self.send_input([0.0; 2], Vec::new(), &[]);
            return;
        }
        if self.tick % 200 == 0 {
            let fps = self.rng.random_range(25.0..60.0);
            self.out.push(wire::diagnostics(fps));
        }
        self.forms_and_windows();
        match self.part.role {
            Role::Lobby => self.wander(stats),
            Role::Fight => self.fight(stats),
            Role::Build => self.build(stats),
            Role::Explore => self.explore(),
            Role::Idle => self.send_input([0.0; 2], Vec::new(), &[]),
        }
    }

    fn forms_and_windows(&mut self) {
        if let Some((form, left)) = self.form {
            self.form = Some((form, left.saturating_sub(1)));
            if left == 0 {
                let answer = (self.rng.random_range(0..4) > 0).then_some("0\n");
                self.out.push(wire::form_answer(form, answer));
                self.form = None;
            }
        }
        if let Some((window, kind, left)) = self.window {
            self.window = Some((window, kind, left.saturating_sub(1)));
            if left == 0 {
                self.out.push(wire::container_close(window, kind));
                self.window = None;
            }
        }
    }

    fn is(&self, cheat: Cheat) -> bool {
        self.part.cheat == Some(cheat)
    }

    /// Real time between two ticks of its game.
    pub fn tick_time(&self) -> Duration {
        Duration::from_micros(if self.spawned && self.is(Cheat::Clock) { 38_500 } else { 50_000 })
    }

    fn slot_of(&self, item: i16) -> Option<u8> {
        self.inv.iter().take(9).position(|i| i.id == item && i.count > 0).map(|s| s as u8)
    }

    fn hold(&mut self, slot: u8) {
        if self.held != slot {
            self.held = slot;
            self.out.push(wire::hold(self.eid, slot, &self.inv[slot as usize]));
        }
    }

    /// Talks, dances, asks for help: everybody does, more or less.
    fn socialise(&mut self) {
        if self.chance(self.part.chat_every) && self.said.as_ref().is_none_or(|(_, at)| at.elapsed().as_secs() > 5) {
            let word = WORDS[self.rng.random_range(0..WORDS.len())];
            let text = format!("{word} {:05}", self.rng.random_range(0..99999));
            self.out.push(protocol::chat(&self.name, &text));
            self.said = Some((text, Instant::now()));
        }
    }

    fn send_input(&mut self, keys: [f32; 2], mut flags: Vec<i32>, blocks: &[(i32, [i32; 3], i32)]) {
        let before = self.eyes();
        // breaking a block wears the tool: the game asks for it in the same packet
        let tool = &self.inv[self.held as usize];
        let broke = !tool.is_empty() && blocks.iter().any(|b| b.0 == 26);
        let request = broke.then(|| wire::wear(self.next_request, self.held, 1, tool.stack_id));
        if broke {
            self.next_request -= 2;
            flags.push(flag::PERFORM_STACK_REQUEST);
        }
        let flying = self.flying;
        let slow = match self.using {
            Using::Food(_) | Using::Bow(_) if !self.is(Cheat::Eater) => 0.2,
            _ => 1.0,
        };
        // the keys, as the game says them
        for (on, f) in [(keys[1] > 0.0, flag::UP), (keys[1] < 0.0, flag::DOWN), (keys[0] > 0.0, flag::LEFT), (keys[0] < 0.0, flag::RIGHT)] {
            if on {
                flags.push(f);
            }
        }
        let jump = flags.contains(&flag::JUMP_DOWN) && self.ground && !flying;
        if jump {
            flags.extend([flag::JUMPING, flag::START_JUMPING, flag::WANT_UP]);
        }
        let sprint = flags.contains(&flag::SPRINT_DOWN) && (keys[1] > 0.0 || self.is(Cheat::Backwards)) && slow == 1.0 && !self.sneaking;
        if sprint != self.sprinting {
            self.sprinting = sprint;
            flags.push(if sprint { flag::START_SPRINTING } else { flag::STOP_SPRINTING });
        }
        if sprint {
            flags.push(flag::SPRINTING);
        }
        if self.sneaking {
            flags.extend([flag::SNEAKING, flag::SNEAK_DOWN]);
        }
        if std::mem::take(&mut self.moved_by_server) {
            flags.push(flag::HANDLED_TELEPORT);
        }
        flags.push(flag::BREAKING_DELAY);
        if self.dead.is_none() {
            self.physics(keys, jump, sprint, slow);
        }
        if self.ground {
            flags.push(flag::VERTICAL_COLLISION);
        }
        if !blocks.is_empty() {
            flags.push(flag::PERFORM_BLOCK_ACTIONS);
        }
        flags.sort_unstable();
        let eyes = self.eyes();
        self.out.push(wire::input(&wire::Input {
            pitch: if self.is(Cheat::Neck) && self.tick % 40 < 5 { 135.0 } else { self.pitch },
            yaw: self.yaw,
            eyes,
            keys,
            flags: &flags,
            mode: self.device.input,
            tick: self.tick,
            delta: std::array::from_fn(|i| eyes[i] - before[i]),
            blocks,
            request: request.as_deref(),
        }));
    }

    /// The movement of the vanilla game on a flat floor.
    fn physics(&mut self, keys: [f32; 2], jump: bool, sprint: bool, slow: f32) {
        let yaw = self.yaw.to_radians();
        let (fx, fz) = (-yaw.sin(), yaw.cos());
        let len = (keys[0] * keys[0] + keys[1] * keys[1]).sqrt().max(1.0);
        let (left, forward) = (keys[0] / len, keys[1] / len);
        let (dx, dz) = (fx * forward + fz * left, fz * forward - fx * left);
        if self.part.role == Role::Explore && !self.flying {
            (self.v, self.ground) = ([0.0; 3], true); // not in the air yet
            return;
        }
        if self.flying {
            let speed = 0.5;
            let want = [dx * speed, (140.0 - self.feet[1]).clamp(-0.3, 0.3), dz * speed];
            for i in 0..3 {
                self.v[i] += (want[i] - self.v[i]) * 0.2;
                self.feet[i] += self.v[i];
            }
            self.ground = false;
            return;
        }
        if jump {
            self.v[1] = 0.42;
            if sprint {
                self.v[0] += fx * 0.2;
                self.v[2] += fz * 0.2;
            }
        }
        let slow = if self.sneaking { slow * 0.3 } else if self.is(Cheat::Speed) { 1.7 } else { slow };
        let push = if self.ground { 0.1 } else { 0.02 } * if sprint { 1.3 } else { 1.0 } * 0.98 * slow;
        let grip = if self.ground { 0.546 } else { 0.91 };
        self.v[0] += dx * push;
        self.v[2] += dz * push;
        for i in 0..3 {
            self.feet[i] += self.v[i];
        }
        self.ground = false;
        if self.is(Cheat::Fly) && self.tick % 400 > 200 {
            (self.feet[1], self.v[1]) = (ground() + 2.5, 0.0);
        }
        if self.feet[1] <= ground() {
            (self.feet[1], self.v[1], self.ground) = (ground(), 0.0, true);
        }
        self.v[1] = (self.v[1] - 0.08) * 0.98;
        self.v[0] *= grip;
        self.v[2] *= grip;
    }

    fn look(&mut self, at: [f32; 3], fast: f32) {
        let eye = self.eyes();
        let d: [f32; 3] = std::array::from_fn(|i| at[i] - eye[i]);
        // nobody aims without shaking
        let shake = match self.part.cheat {
            Some(Cheat::Aim) => 0.01,
            Some(Cheat::Hitbox) => 14.0,
            _ if self.device.input == 1 => 0.8,
            _ => 2.0,
        };
        let yaw = (-d[0]).atan2(d[2]).to_degrees() + self.rng.random_range(-shake..shake);
        let pitch = -d[1].atan2((d[0] * d[0] + d[2] * d[2]).sqrt()).to_degrees() + self.rng.random_range(-shake..shake) * 0.5;
        self.yaw = turn_to(self.yaw, yaw, fast);
        self.pitch = (self.pitch + (pitch - self.pitch).clamp(-fast, fast)).clamp(-89.0, 89.0);
    }

    /// Goes to `way`; true: it is there.
    fn walk_to(&mut self, fast: f32) -> bool {
        let d = [self.way[0] - self.feet[0], self.way[1] - self.feet[2]];
        let at = [self.way[0], ground() + 1.4, self.way[1]];
        if d[0].hypot(d[1]) > 0.4 {
            self.look(at, fast);
            return false;
        }
        true
    }

    fn new_way(&mut self) {
        let (r, a) = (self.part.range * self.rng.random::<f32>().sqrt(), self.rng.random_range(0.0..std::f32::consts::TAU));
        self.way = [self.part.home[0] + r * a.cos(), self.part.home[2] + r * a.sin()];
    }

    fn wander(&mut self, stats: &mut Stats) {
        self.socialise();
        let there = self.walk_to(18.0);
        let mut flags = Vec::new();
        let mut keys = [0.0, 0.0];
        if there {
            // stands looking around for a while
            self.yaw = turn_to(self.yaw, self.turn, 4.0);
            if self.chance(2.0) {
                self.turn = self.rng.random_range(-180.0..180.0);
                self.pitch = self.rng.random_range(-20.0..25.0);
            }
            if self.chance(5.0) {
                self.new_way();
            }
        } else {
            keys[1] = if self.is(Cheat::Backwards) { -1.0 } else { 1.0 };
            flags.push(flag::SPRINT_DOWN);
            if self.chance(1.2) {
                flags.push(flag::JUMP_DOWN);
            }
        }
        if self.chance(12.0) {
            self.sneaking = !self.sneaking;
            flags.push(if self.sneaking { flag::START_SNEAKING } else { flag::STOP_SNEAKING });
        }
        if self.chance(4.0) {
            let slot = self.rng.random_range(0..9);
            self.hold(slot);
        }
        if self.chance(45.0) {
            let which = EMOTES[self.rng.random_range(0..EMOTES.len())];
            self.out.push(wire::emote(self.eid, which));
            flags.push(flag::EMOTING);
        }
        if self.chance(80.0) {
            self.out.push(wire::command(if self.rng.random() { "/list" } else { "/help" }));
        }
        // clicks at nothing, and at who is in front
        if self.chance(3.0) {
            flags.push(flag::MISSED_SWING);
            self.out.push(wire::swing(self.eid, "attack"));
        }
        if self.chance(1.5) {
            self.hover();
        }
        if self.chance(25.0) && self.window.is_none() {
            self.out.push(wire::interact(6, self.eid, None));
            self.out.push(wire::inventory_options());
        }
        self.move_an_item(stats);
        self.send_input(keys, flags, &[]);
    }

    /// The crosshair is over someone, or not anymore: the game tells every time it changes.
    fn hover(&mut self) {
        let near = self.others.iter().find(|(_, o)| (o.at[0] - self.feet[0]).hypot(o.at[2] - self.feet[2]) < 6.0);
        let now = near.map(|(e, o)| (*e, o.at)).filter(|(e, _)| self.looking_at != Some(*e));
        self.looking_at = now.map(|n| n.0);
        self.out.push(wire::interact(4, now.map_or(0, |n| n.0), Some(now.map_or([0.0; 3], |n| n.1))));
    }

    // ------------------------------------------------------------ moving items

    fn place_of(slot: u8, stack: i32) -> Place {
        Place { container: if slot < 9 { HOTBAR } else { INVENTORY }, slot, stack }
    }

    /// Takes an item to the cursor and puts it down somewhere empty, one click after the other.
    fn move_an_item(&mut self, stats: &mut Stats) {
        if self.request.as_ref().is_some_and(|r| r.1.elapsed().as_secs() > 5) {
            stats.refused_requests += 1;
            (self.request, self.cursor) = (None, ItemDesc::default());
        }
        if self.request.is_some() {
            return;
        }
        let (kind, from, to, count) = if !self.cursor.is_empty() {
            if self.rng.random_range(0..6) > 0 {
                return; // people take a moment between clicks
            }
            // what the part needs stays in the hotbar
            let empty: Vec<u8> = (9..36).filter(|s| self.inv[*s as usize].is_empty()).collect();
            let Some(to) = empty.get(self.rng.random_range(0..empty.len().max(1))) else { return };
            let from = Place { container: CURSOR, slot: 0, stack: self.cursor.stack_id };
            (1, from, Self::place_of(*to, 0), self.cursor.count)
        } else {
            if !self.chance(8.0) {
                return;
            }
            let full: Vec<u8> = (9..36).filter(|s| !self.inv[*s as usize].is_empty()).collect();
            let from = match full.get(self.rng.random_range(0..full.len().max(1))) {
                Some(s) => *s,
                None if self.part.role == Role::Lobby && !self.inv[2].is_empty() => 2,
                None => return,
            };
            let it = &self.inv[from as usize];
            (0, Self::place_of(from, it.stack_id), Place { container: CURSOR, slot: 0, stack: 0 }, it.count)
        };
        let n = self.next_request;
        self.next_request -= 2;
        self.out.push(wire::stack_requests(&wire::stack_request(n, kind, count.min(64) as u8, from, to)));
        self.request = Some((n, Instant::now(), if kind == 0 { from } else { to }, kind == 0));
    }

    fn answered(&mut self, r: &mut R, stats: &mut Stats) -> Result<(), String> {
        for _ in 0..r.uvarint()? {
            let ok = r.u8()? == 0;
            let n = r.varint()?;
            let Some((_, at, place, take)) = self.request.take_if(|q| q.0 == n) else { return Ok(()) };
            stats.item.push(self.since(at));
            let slot = place.slot as usize;
            if !ok {
                stats.refused_requests += 1;
                self.cursor = ItemDesc::default();
                return Ok(());
            }
            let mut moved = if take { std::mem::take(&mut self.inv[slot]) } else { std::mem::take(&mut self.cursor) };
            // the server gives the stack its new number
            if r.bool()? {
                for _ in 0..r.uvarint()? {
                    let container = r.u8()?;
                    if r.bool()? {
                        r.u32_le()?;
                    }
                    for _ in 0..r.uvarint()? {
                        r.u8()?;
                        r.u8()?;
                        let count = r.u8()?;
                        let stack = if r.bool()? { r.varint()? } else { 0 };
                        r.string()?;
                        if r.bool()? {
                            r.string()?;
                        }
                        r.varint()?;
                        if (container == CURSOR) == take && count > 0 {
                            (moved.stack_id, moved.count) = (stack, count as u16);
                        }
                    }
                }
            }
            if take {
                self.cursor = moved;
            } else {
                self.inv[slot] = moved;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ fighting

    fn fight(&mut self, stats: &mut Stats) {
        self.socialise();
        let Some(items) = ITEMS.get() else { return };
        let mut flags = Vec::new();
        // armour goes on with a click in the air
        if !self.dressed && self.tick % 6 == 0 {
            match items.armor.iter().find_map(|a| self.slot_of(*a)) {
                Some(slot) => {
                    self.hold(slot);
                    self.use_in_air();
                }
                None => self.dressed = !self.inv[0].is_empty(),
            }
            self.send_input([0.0; 2], flags, &[]);
            return;
        }
        if self.tick % 10 == 0 || self.target.is_none() {
            let dist = |o: &Other| (o.at[0] - self.feet[0]).hypot(o.at[2] - self.feet[2]);
            let near = self.others.iter().map(|(e, o)| (*e, dist(o))).filter(|(_, d)| *d < 40.0).min_by(|a, b| a.1.total_cmp(&b.1));
            self.target = near.map(|n| n.0);
        }
        let mut keys = [0.0, 0.0];
        let foe = self.target.and_then(|t| self.others.get(&t).map(|o| (t, o.shown)));
        let Some((eid, foe)) = foe else {
            // nobody around: back to the middle
            self.way = [self.part.home[0], self.part.home[2]];
            if !self.walk_to(20.0) {
                keys[1] = 1.0;
            }
            self.send_input(keys, flags, &[]);
            return;
        };
        let fast = if self.device.input == 1 { 45.0 } else { 28.0 };
        if self.is(Cheat::Aura) {
            self.yaw = turn_to(self.yaw, self.yaw + 6.0, fast); // spins, as they do
        } else {
            self.look([foe[0], foe[1] + 1.2, foe[2]], if self.is(Cheat::Aim) { 360.0 } else { fast });
        }
        let far = (foe[0] - self.feet[0]).hypot(foe[2] - self.feet[2]);
        if self.chance(0.8) {
            self.strafe = -self.strafe;
        }
        if far > if self.is(Cheat::Reach) { 3.7 } else { 2.2 } {
            keys[1] = 1.0;
            flags.push(flag::SPRINT_DOWN);
        }
        if far < 4.0 {
            keys[0] = self.strafe;
        }
        if self.chance(0.6) {
            flags.push(flag::JUMP_DOWN);
        }
        let using = self.use_things(items, far, stats);
        if self.using != using && using != Using::Nothing {
            flags.push(flag::START_USING_ITEM);
        }
        self.using = using;
        if using == Using::Nothing {
            if let Some(s) = self.slot_of(items.sword) {
                self.hold(s);
            }
            // about once a second the hand changes its mind
            if self.chance(1.0) {
                self.hand[1] = if self.rng.random_bool(0.12) { 0.2 } else { self.rng.random_range(0.55..1.35) };
            }
            self.hand[0] += (self.hand[1] - self.hand[0]) * 0.15;
            self.clicks += if self.is(Cheat::Clicker) { 12.0 / 20.0 } else { self.cps / 20.0 * self.hand[0] * self.rng.random_range(0.4..1.6) };
        }
        while self.clicks >= 1.0 {
            self.clicks -= 1.0;
            self.click(eid, foe, &mut flags, stats);
        }
        if self.chance(2.0) {
            self.hover();
        }
        if self.chance(90.0) && self.inv[self.held as usize].count > 1 {
            let it = &self.inv[self.held as usize];
            self.out.push(wire::drop_one(self.held, it));
        }
        self.send_input(keys, flags, &[]);
    }

    /// One click of the attack button: the game looks for a body in the way of the crosshair.
    fn click(&mut self, eid: i64, foe: [f32; 3], flags: &mut Vec<i32>, stats: &mut Stats) {
        let eye = self.eyes();
        let (lo, hi) = ([foe[0] - 0.3, foe[1], foe[2] - 0.3], [foe[0] + 0.3, foe[1] + 1.8, foe[2] + 0.3]);
        let straight = (0..3).map(|i| (lo[i] - eye[i]).max(eye[i] - hi[i]).max(0.0).powi(2)).sum::<f32>().sqrt();
        let dir = direction(self.pitch, self.yaw);
        let larger = if self.is(Cheat::Hitbox) { 0.6 } else { 0.1 };
        let near = match self.part.cheat {
            // the closest point of the body, whatever the crosshair is on
            Some(Cheat::Aura) => Some(straight),
            _ => ray(eye, dir, lo.map(|v| v - larger), hi.map(|v| v + larger)),
        };
        let longest = if self.is(Cheat::Reach) { 4.2 } else { 3.0 };
        self.out.push(wire::swing(self.eid, "attack"));
        match near.filter(|_| straight <= longest) {
            Some(d) => {
                let at = std::array::from_fn(|i| if self.is(Cheat::Aura) { eye[i].clamp(lo[i], hi[i]) } else { eye[i] + dir[i] * d });
                self.out.push(wire::use_on_entity(eid, true, self.held, &self.inv[self.held as usize], eye, at));
                stats.hits_sent += 1;
                if self.hits.len() >= 16 {
                    self.hits.pop_front();
                }
                self.hits.push_back((eid, Instant::now()));
            }
            None => {
                flags.push(flag::MISSED_SWING);
                self.out.push(wire::sound("attack.nodamage", eye, -1));
            }
        }
    }

    fn use_in_air(&mut self) {
        let eyes = self.eyes();
        let pk = wire::use_item(&wire::Use { action: 1, block: [0; 3], face: 255, slot: self.held, item: &self.inv[self.held as usize], eyes, at: [0.0; 3] });
        self.out.push(pk);
    }

    /// Eats, shoots and throws in the middle of the fight.
    fn use_things(&mut self, items: &Items, far: f32, stats: &mut Stats) -> Using {
        match self.using {
            Using::Food(0) => {
                self.out.push(wire::release(self.held, &self.inv[self.held as usize], self.eyes()));
                stats.meals += 1;
                Using::Nothing
            }
            Using::Food(n) => Using::Food(n - 1),
            Using::Bow(0) => {
                self.out.push(wire::release(self.held, &self.inv[self.held as usize], self.eyes()));
                Using::Nothing
            }
            Using::Bow(n) => Using::Bow(n - 1),
            Using::Throw(0) => Using::Nothing,
            Using::Throw(n) => {
                if self.tick % 5 == 0 {
                    self.use_in_air();
                    self.out.push(wire::swing(self.eid, "useitem"));
                    return Using::Throw(n - 1);
                }
                Using::Throw(n)
            }
            Using::Nothing => {
                let (item, next) = if self.chance(if self.is(Cheat::Eater) { 2.0 } else { 18.0 }) {
                    (items.apple, Using::Food(34))
                } else if far > 6.0 && self.chance(4.0) {
                    (items.bow, Using::Bow(self.rng.random_range(12..26)))
                } else if self.chance(15.0) {
                    (items.snowball, Using::Throw(3))
                } else {
                    return Using::Nothing;
                };
                let Some(slot) = self.slot_of(item) else { return Using::Nothing };
                self.hold(slot);
                if !matches!(next, Using::Throw(_)) {
                    self.use_in_air();
                }
                next
            }
        }
    }

    // ------------------------------------------------------------ building

    fn cell(&self, i: usize) -> [i32; 3] {
        let c = CELLS[i % CELLS.len()];
        [self.part.home[0].floor() as i32 + c[0], ground() as i32, self.part.home[2].floor() as i32 + c[1]]
    }

    fn build(&mut self, stats: &mut Stats) {
        self.socialise();
        self.move_an_item(stats);
        let Some(items) = ITEMS.get() else { return };
        let mut blocks: Vec<(i32, [i32; 3], i32)> = Vec::new();
        let mut keys = [0.0, 0.0];
        let middle = |c: [i32; 3], y: f32| [c[0] as f32 + 0.5, c[1] as f32 + y, c[2] as f32 + 0.5];
        if let Some((cell, left)) = self.writing {
            self.writing = (left > 0).then(|| (cell, left - 1));
            if left == 0 {
                self.out.push(wire::sign_text(cell, "oi\ntudo bem?"));
            }
        }
        if self.chance(20.0) {
            self.out.push(wire::pick_block(self.cell(0)));
        }
        self.way = [self.part.home[0], self.part.home[2]];
        let last = CELLS.len() - 1;
        if self.job == Job::Break(last, 0) && self.chance(0.5) {
            self.click_block(self.cell(last), 1); // opens the chest
            return self.send_input(keys, Vec::new(), &[]);
        }
        self.job = match self.job {
            Job::Rest(0) if self.slot_of(items.planks).is_some() => Job::Put(0),
            Job::Rest(0) => Job::Rest(100),
            Job::Rest(n) => {
                if self.chance(30.0) && self.window.is_none() {
                    self.out.push(wire::interact(6, self.eid, None));
                }
                Job::Rest(n - 1)
            }
            Job::Put(i) if i >= CELLS.len() => Job::Break(0, 0),
            Job::Put(i) => {
                let cell = self.cell(i);
                // the last one is a chest, to be opened
                let sign = i == CELLS.len() - 2;
                let item = if i == CELLS.len() - 1 { items.chest } else if sign { items.sign } else { items.planks };
                match self.slot_of(item) {
                    Some(slot) if self.is(Cheat::Scaffold) => self.held = slot, // tells nobody
                    Some(slot) => self.hold(slot),
                    None => {
                        self.job = Job::Break(0, 0);
                        return self.send_input(keys, Vec::new(), &[]);
                    }
                }
                if !self.is(Cheat::Scaffold) {
                    self.look(middle(cell, 0.0), 40.0);
                }
                if self.tick % 6 == 0 {
                    let under = [cell[0], cell[1] - 1, cell[2]];
                    self.click_block(under, 1);
                    if self.is(Cheat::Arm) {
                        self.click_block([cell[0] + 9, cell[1] - 1, cell[2]], 1);
                    }
                    self.put_at = Some((cell, Instant::now()));
                    stats.blocks_placed += 1;
                    if sign {
                        self.writing = Some((cell, 30));
                    }
                    Job::Put(i + 1)
                } else {
                    Job::Put(i)
                }
            }
            Job::Break(i, _) if i >= CELLS.len() => Job::Collect(0),
            Job::Break(i, n) => {
                let cell = self.cell(i);
                if let Some(slot) = self.slot_of(items.axe) {
                    self.hold(slot);
                }
                self.look(middle(cell, 0.5), 40.0);
                let ticks = if self.is(Cheat::FastBreak) { 2 } else if i == CELLS.len() - 1 { 14 } else { 11 };
                if self.is(Cheat::Nuker) && n == 1 {
                    blocks.extend((i..CELLS.len()).flat_map(|k| [(0, self.cell(k), 1), (26, self.cell(k), 1)]));
                }
                blocks.push(match n {
                    0 => (0, cell, 1),
                    n if n < ticks => (27, cell, 1),
                    _ => (26, cell, 1),
                });
                if n % 5 == 0 {
                    self.out.push(wire::swing(self.eid, "mine"));
                }
                if n >= ticks {
                    stats.blocks_broken += 1;
                    self.put_at = Some((cell, Instant::now()));
                    Job::Break(i + 1, 0)
                } else {
                    Job::Break(i, n + 1)
                }
            }
            Job::Collect(i) if i >= CELLS.len() => Job::Rest(self.rng.random_range(20..120)),
            Job::Collect(i) => {
                let c = middle(self.cell(i), 0.0);
                self.way = [c[0], c[2]];
                Job::Collect(i + usize::from((c[0] - self.feet[0]).hypot(c[2] - self.feet[2]) < 0.8))
            }
        };
        // to what fell, or back home
        if !matches!(self.job, Job::Put(_) | Job::Break(..)) && !self.walk_to(40.0) {
            keys[1] = 1.0;
        }
        self.send_input(keys, Vec::new(), &blocks);
    }

    fn click_block(&mut self, block: [i32; 3], face: u8) {
        let eyes = self.eyes();
        self.out.push(wire::action(self.eid, 28, block, face as i32));
        let at = [0.5, 1.0, 0.5];
        let pk = wire::use_item(&wire::Use { action: 0, block, face, slot: self.held, item: &self.inv[self.held as usize], eyes, at });
        self.out.push(pk);
        self.out.push(wire::swing(self.eid, "build"));
        self.out.push(wire::action(self.eid, 29, block, face as i32));
    }

    // ------------------------------------------------------------ exploring

    fn explore(&mut self) {
        self.socialise();
        let mut flags = Vec::new();
        if !self.flying && self.tick > 100 {
            // twice the jump key: the game asks, and says it did
            self.flying = true;
            flags.push(flag::START_FLYING);
            self.out.push(wire::ask_to_fly(true));
        }
        if self.chance(20.0) {
            self.turn = self.yaw + self.rng.random_range(-60.0..60.0);
        }
        self.yaw = turn_to(self.yaw, self.turn, 3.0);
        self.pitch = 15.0;
        let keys = if self.flying { [0.0, 1.0] } else { [0.0; 2] };
        self.send_input(keys, flags, &[]);
    }
}
