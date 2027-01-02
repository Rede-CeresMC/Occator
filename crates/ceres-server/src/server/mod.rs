//! Game layer: player sessions, login flow, entities, combat, moderation and chunk streaming.

mod anvil;
mod arrivals;
mod audience;
mod menus;
mod mobs;
mod plugins;
mod rules;
mod worlds;
pub(crate) use rules::Pusher;
mod ext;
mod resource_packs;
mod scoreboard;
mod armor;
mod brewing;
mod blocks;
mod blockuse;
mod books;
mod cauldron;
mod chunks;
mod clicks;
mod disk;
mod combat;
mod cartography;
mod dispenser;
mod loom;
mod smithing;
mod beacon;
mod pistons;
mod backup;
mod metrics;
mod ops;
mod recorder;
mod permissions;
mod redstone;
mod connections;
mod commands;
mod anticheat;
mod containers;
mod defense;
mod doublechest;
mod durability;
mod effects;
mod enchanting;
mod environment;
mod falling;
mod fishing;
mod farming;
mod fireworks;
mod food;
mod footing;
mod frames;
mod furnace;
mod trees;
mod twopart;
mod useitems;
mod weapons;
mod wind;
mod grindstone;
mod handler;
mod login;
mod hopper;
mod inventory;
mod items;
mod lightning;
mod maps;
mod liquids;
mod loot;
mod moderation;
mod music;
mod plants;
mod players;
mod potions;
mod preview;
mod projectiles;
mod puppets;
mod walkers;
mod png;
mod skin;
mod spawners;
mod structures;
mod seats;
mod sight;
mod things;
mod support;
mod sleep;
mod status;
mod timings;
mod xp;

use crate::config::Config;

use ceres_codec::binary::{R, Res};
use ceres_codec::{FastMap, FastSet};
use ceres_net::transport::{NetEvent, SessionId, Transport};
use ceres_protocol::{self as protocol, ActorState, PlayerInfo, id, play_status};
use ceres_world::{GameData, WorldManager};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::time::{Duration, Instant};

#[derive(PartialEq, Eq, Debug, Clone, Copy)]
pub(crate) enum State {
    AwaitNetworkSettings,
    AwaitLogin,
    /// its login is with the thread that checks them (login.rs)
    CheckingLogin,
    /// ServerToClientHandshake sent, waiting for the client to answer encrypted
    AwaitHandshake,
    ResourcePacks,
    PreSpawn,
    Spawned,
}

/// How long a client has to answer the encryption handshake.
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

impl Player {
    /// What waits to go to this player, as work for the network threads: rewriting it for the
    /// player's version, compressing and encrypting.
    pub(crate) fn mail(&mut self, gd: &GameData) -> ceres_net::Mail {
        let (parts, protocol, compression) = (self.out.take(), self.protocol, self.compression);
        let ids = gd.client_blocks(protocol).clone();
        let cipher = self.ciphers.as_ref().map(|c| c.send.clone());
        Box::new(move |give| {
            for part in parts {
                part.into_batch(protocol, &ids, compression, &mut |batch| match &cipher {
                    None => give(batch),
                    // an error (the stream ran out, after 64 GB): the player stops getting anything
                    // and the connection times out
                    Some(c) => {
                        if let Ok(b) = c.lock().unwrap_or_else(|e| e.into_inner()).encrypt(batch) {
                            give(&b);
                        }
                    }
                });
            }
        })
    }
}

pub(crate) struct Player {
    addr: SocketAddr,
    /// client key the transport tied the connection to (NetherNet identity); the login must match
    transport_key: Option<String>,
    state: State,
    compression: bool,
    /// network protocol of the client (2225 = 1.26.60, 2193 = 1.26.50/1.26.52; see ceres_protocol::compat)
    protocol: u32,
    /// latest "ceres:*" values the proxy sent on this player's connection (e.g. "ceres:beta"),
    /// read by plugins with ceres_plugin::Player::proxy_value
    proxy_values: std::collections::HashMap<String, String>,
    name: String,
    entity_id: i64,
    world: usize,
    /// eye position
    pos: [f32; 3],
    /// pitch, yaw, head yaw
    rot: [f32; 3],
    /// set at login; what other clients need to draw this player
    info: Option<PlayerInfo>,
    inventory: inventory::Inventory,
    actor_state: ActorState,
    flying: bool,
    last_swing_tick: u64,
    health: f32,
    hunger: f32,
    saturation: f32,
    exhaustion: f32,
    /// ticks since the last regeneration / starvation step
    food_timer: u32,
    /// tick the player started eating
    eating: Option<u64>,
    /// ate; waiting for the client's own end-of-use click
    /// the server finished their food at this tick, in this slot: the game still sends its own "done" click
    done_eating: Option<(u64, u8)>,
    /// active status effects by id
    effects: HashMap<u8, effects::Effect>,
    /// extra hearts from Absorption, used up before health
    absorption: f32,
    /// ticks left burning
    fire_ticks: u32,
    /// tick the player started drawing a bow
    bow_since: Option<u64>,
    /// tick the player lay down in a bed, and the world of that bed
    sleep_since: u64,
    sleep_world: usize,
    /// tick of the last projectile thrown or shot
    last_throw: u64,
    xp_level: u32,
    /// points inside the current level
    xp_points: u32,
    dead: bool,
    hurt_cooldown: u8,
    fall_start_y: Option<f32>,
    spawn_point: Option<(usize, [i32; 3])>,
    /// protocol game mode: 0 survival, 1 creative, 2 adventure, 6 spectator
    gamemode: i32,
    op: bool,
    /// set by a teleport: movement far from here is stale and ignored until the client catches up
    teleport_to: Option<[f32; 3]>,
    /// sign whose editor was opened for this player, and when
    editing_sign: Option<([i32; 3], Instant)>,
    last_skin_change: Option<Instant>,
    /// survival: block being mined and when it started
    breaking: Option<([i32; 3], Instant)>,
    /// block and face being hit (for the hit particles)
    punching: Option<([i32; 3], u8)>,
    /// walks through blocks and may fly, in any game mode (/noclip, plugins)
    noclip: bool,
    /// entity id of the mob this player rides
    riding: Option<i64>,
    /// forward input of the last PlayerAuthInput (-1 to 1; drives carts)
    move_forward: f32,
    /// ticks the shield stays disabled (hit by an axe)
    shield_cooldown: u32,
    /// ticks until a raised shield makes a sound and wears again
    shield_block_cooldown: u8,
    /// last window id handed out (1..=99) for block containers
    window_counter: u8,
    radius: i32,
    /// what the client asked for, before the limits (sight.rs)
    asked_radius: i32,
    center: Option<(i32, i32)>,
    sent: FastSet<(i32, i32)>,
    queue: VecDeque<(i32, i32)>,
    spawn_sent: bool,
    /// the dimension the client is showing (0 overworld, 1 nether, 2 the end)
    dimension: u8,
    pkt_sec: u64,
    pkt_count: u32,
    /// commands typed in this same second
    cmd_count: u32,
    /// packet kinds this player already sent (the first of each goes to server.log, to debug)
    /// resource pack chunks already sent to this player (pack index, chunk): each is sent once
    pack_chunks_sent: HashSet<(usize, u32)>,
    /// chest menu of a plugin open on this player's screen
    menu: Option<menus::FakeMenu>,
    /// forms sent by plugins waiting for an answer, by form id
    forms: HashMap<u32, plugins::PendingForm>,
    out: protocol::Outbox,
    close: Option<String>,
    /// sidebar scoreboard the client has now, and the one plugins asked for since the last flush
    /// (Some(None) = take it away); see scoreboard.rs
    sidebar: Option<scoreboard::Sidebar>,
    sidebar_want: Option<Option<(String, Vec<String>)>>,
    /// login encryption, once the handshake started (see crate::crypto)
    ciphers: Option<crate::crypto::Ciphers>,
    /// when ServerToClientHandshake went out; the client must answer within HANDSHAKE_TIMEOUT
    handshake_since: Option<Instant>,
    /// what plugins change on a player, and what the server measures for them
    pub(crate) ext: ext::PlayerExt,
}

pub struct Server {
    /// rules of the worlds that have their own (the others use `default_rules`)
    world_rules: HashMap<usize, rules::WorldRules>,
    default_rules: rules::WorldRules,
    anticheat: anticheat::Mode,
    /// what the anti-cheat thinks of each block id
    block_kinds: anticheat::Kinds,
    tops: footing::Tops,
    /// chat messages when someone joins or leaves ("{player}" = the name; None = silent)
    /// values the proxy (WaterdogPE + CeresTroca) sends as ScriptMessage "ceres:*" (e.g. ceres:online, players
    /// per server), read by plugins with ceres_plugin::proxy_value
    proxy_values: std::collections::HashMap<String, String>,
    /// logins waiting for Mojang's keys: (session, Login packet, since)
    pending_logins: Vec<(SessionId, Vec<u8>, Instant)>,
    /// Mojang's login keys, filled in by a background thread
    auth_keys: crate::auth::SharedKeys,
    /// key for the login encryption handshake
    logins: login::Logins,
    cfg: Config,
    gd: std::sync::Arc<GameData>,
    worlds: WorldManager,
    transports: Vec<Box<dyn Transport>>,
    /// which transport owns which session
    owner: HashMap<SessionId, usize>,
    players: BySession<Player>,
    /// the player with each entity id
    by_entity: FastMap<i64, SessionId>,
    /// who has each name (small letters), from the login on
    by_name: HashMap<String, SessionId>,
    /// kinds of packets already seen from any client: (protocol, packet, kind)
    seen_packets: HashSet<(u32, u32, u32)>,
    /// where they are, by region (audience.rs)
    crowd: audience::Crowd,
    /// number of the next lot of packets (one at each flush)
    lot: u64,
    things: things::Things,
    /// those who moved since the others were told
    walked: Vec<SessionId>,
    items: Vec<items::ItemEntity>,
    /// falling sand, gravel...
    falling: Vec<falling::FallingBlock>,
    xp_orbs: Vec<xp::XpOrb>,
    mobs: Vec<mobs::Mob>,
    /// mob AI state: entity definitions, indexes, sensors
    mobsys: mobs::MobSys,
    /// arrows, fireballs, potions... shot by mobs
    mob_projectiles: Vec<mobs::fight::MobProjectile>,
    /// items on cooldown per player (goat horns...): tick they may be used again
    item_cooldowns: HashMap<(SessionId, String), u64>,
    /// fishing bobbers out
    bobbers: Vec<fishing::Bobber>,
    /// lightning bolts shown for a second
    bolts: Vec<lightning::Bolt>,
    /// filled maps (images)
    maps: maps::Maps,
    /// redstone: pending updates, scheduled looks, pressed plates
    redstone: redstone::Redstone,
    /// players charging with a spear: where they were last tick
    spear_prev: HashMap<SessionId, [f32; 3]>,
    projectiles: Vec<projectiles::Projectile>,
    /// entities of plugins
    puppets: Vec<puppets::Puppet>,
    fireworks: Vec<fireworks::Firework>,
    /// sound handle of the record each jukebox plays, to stop it
    jukebox_sounds: HashMap<(usize, [i32; 3]), u64>,
    next_sound_handle: u64,
    /// positions whose block may have lost its support
    gravity_queue: Vec<(usize, [i32; 3])>,
    /// liquid blocks due to flow, with the tick they are due
    liquid_queue: HashMap<(usize, [i32; 3]), u64>,
    /// blocks are changing by themselves ("liquid", "growth", "fall"): plugins may refuse
    nature: Option<&'static str>,
    moderation: moderation::Moderation,
    next_entity_id: i64,
    ticks: u64,
    /// the tick of the last explosion, and what those of that tick took
    blasts: (u64, Duration),
    /// the last tick somebody came in, and the time that took
    entering: (u64, Duration),
    /// what came from who is still coming in, when a tick has no more time for it
    held: VecDeque<(SessionId, Vec<u8>, Instant)>,
    /// furnaces with something to do, by (world, position)
    furnaces: HashMap<(usize, [i32; 3]), furnace::FurnaceState>,
    /// brewing stands with something to do
    brewers: HashMap<(usize, [i32; 3]), brewing::BrewingState>,
    metrics: metrics::Metrics,
    recorder: Option<recorder::Recorder>,
    disk: &'static disk::Disk,
    /// blocks that react to random ticks
    growing: ceres_codec::FastSet<i32>,
    started_at: Instant,
    /// when the packet being handled reached the network thread
    now: Instant,
    /// lowercase names from ops.txt
    ops: HashSet<String>,
    /// groups and permissions (permissions.json)
    perms: permissions::Permissions,
    console: std::sync::mpsc::Receiver<String>,
    /// for the panel: all that can be typed
    commands: std::sync::Arc<crate::console::Commands>,
    /// and the memory of each world
    world_mb: Vec<f32>,
    /// worlds put in the folder while it runs
    arrivals: std::sync::mpsc::Receiver<arrivals::News>,
    /// commands about worlds that are still opening
    awaiting_world: Vec<worlds::AwaitingWorld>,
    software: String,
    /// resource packs sent to the players (resource_packs/)
    packs: Vec<crate::packs::Pack>,
    plugins: plugins::Plugins,
    /// blocks plugins changed by the section, and what they hold, to be told at the end of the tick
    written: plugins::Written,
    tiles_to_tell: Vec<(usize, [i32; 3], ceres_codec::nbt::Tag)>,
    next_form_id: u32,
}

pub(crate) type BySession<V> = FastMap<SessionId, V>;

const TICK: Duration = Duration::from_millis(50);

/// How long what players do waits before it goes to the others. With few it goes almost at once;
/// with many it goes together, or most of the work would be in tiny batches.
fn flush_gap(players: usize) -> Duration {
    Duration::from_micros(players as u64 * 25).clamp(Duration::from_millis(2), TICK)
}

impl Server {
    pub fn new(
        cfg: Config,
        gd: GameData,
        worlds: WorldManager,
        transports: Vec<Box<dyn Transport>>,
        auth_keys: crate::auth::SharedKeys,
        console: std::sync::mpsc::Receiver<String>,
    ) -> Self {
        let metrics_file = cfg.metrics.clone();
        Server {
            world_rules: HashMap::new(),
            default_rules: rules::WorldRules::from_config(&cfg),
            anticheat: anticheat::Mode::parse(&cfg.anticheat).unwrap_or(anticheat::Mode::Alert),
            block_kinds: Default::default(),
            tops: Default::default(),
            auth_keys,
            logins: Default::default(),
            proxy_values: std::collections::HashMap::new(),
            pending_logins: Vec::new(),
            cfg,
            gd: gd.into(),
            worlds,
            transports,
            owner: HashMap::new(),
            players: BySession::default(),
            by_entity: Default::default(),
            by_name: HashMap::new(),
            seen_packets: HashSet::new(),
            crowd: Default::default(),
            lot: 1,
            things: Default::default(),
            walked: Vec::new(),
            items: Vec::new(),
            falling: Vec::new(),
            xp_orbs: Vec::new(),
            mobs: Vec::new(),
            mobsys: Default::default(),
            mob_projectiles: Vec::new(),
            item_cooldowns: HashMap::new(),
            bobbers: Vec::new(),
            bolts: Vec::new(),
            maps: maps::Maps::default(),
            redstone: redstone::Redstone::default(),
            spear_prev: HashMap::new(),
            projectiles: Vec::new(),
            puppets: Vec::new(),
            fireworks: Vec::new(),
            jukebox_sounds: HashMap::new(),
            next_sound_handle: 1,
            gravity_queue: Vec::new(),
            liquid_queue: HashMap::new(),
            nature: None,
            moderation: moderation::Moderation::load(),
            next_entity_id: 1,
            ticks: 0,
            blasts: (0, Duration::ZERO),
            entering: (0, Duration::ZERO),
            held: VecDeque::new(),
            furnaces: HashMap::new(),
            brewers: HashMap::new(),
            metrics: metrics::Metrics::new(metrics_file.as_deref()),
            recorder: recorder::Recorder::from_env(),
            disk: disk::disk(),
            growing: Default::default(),
            started_at: Instant::now(),
            now: Instant::now(),
            ops: ops::load_ops(),
            perms: permissions::Permissions::load().unwrap_or_else(|e| {
                eprintln!("[Permissions] {e} (using only the default group until it is fixed and /perm reload)");
                permissions::Permissions::default_file()
            }),
            arrivals: arrivals::watch(std::path::PathBuf::from("worlds")),
            awaiting_world: Vec::new(),
            console,
            commands: Default::default(),
            world_mb: Vec::new(),
            software: format!("Ceres-RS {}", env!("CARGO_PKG_VERSION")),
            packs: crate::packs::load_all(),
            plugins: plugins::Plugins::default(),
            written: Default::default(),
            tiles_to_tell: Vec::new(),
            next_form_id: 1,
        }
    }

    pub fn run(&mut self) -> ! {
        let mut events = Vec::new();
        self.load_mobs();
        let (sources, errors) = plugins::build_all();
        self.load_plugins(sources, errors);
        let mut next_tick = Instant::now();
        let mut next_flush = next_tick;
        let mut pending = false;
        self.update_status();
        for t in self.transports.iter_mut() {
            t.wake(std::thread::current());
        }
        loop {
            let woke = Instant::now();
            pending |= crate::prof::time("packets", || self.held_events());
            for ti in 0..self.transports.len() {
                self.transports[ti].poll(&mut events);
                for e in &events {
                    if let NetEvent::Connected(sid, _, _) = e {
                        self.owner.insert(*sid, ti);
                    }
                }
                pending |= !events.is_empty();
                crate::prof::time("packets", || self.pending_events(&mut events));
            }
            pending |= self.poll_logins();
            if SHUTDOWN.load(std::sync::atomic::Ordering::SeqCst) {
                self.shutdown("O servidor foi desligado");
            }
            while let Ok(line) = self.console.try_recv() {
                self.run_command(commands::Sender::Console, &line);
                pending = true;
            }
            let now = Instant::now();
            let ticked = now >= next_tick;
            if ticked {
                let due = next_tick;
                next_tick += TICK;
                if now > next_tick + TICK * 20 {
                    next_tick = now + TICK; // we fell way behind, don't try to catch up
                }
                let start = Instant::now();
                self.tick();
                let took = start.elapsed();
                crate::prof::add("tick", took);
                self.metrics.tick(due, start, took.as_secs_f32() * 1000.0);
            }
            if ticked || (pending && now >= next_flush) {
                crate::prof::time("flush", || self.flush_players());
                pending = false;
                next_flush = Instant::now() + flush_gap(self.players.len());
            }
            self.metrics.worked(woke.elapsed(), ticked);
            if ticked && self.metrics.second_over() {
                self.end_second();
            }
            // the network threads wake this one when something arrives
            let next = if pending { next_tick.min(next_flush) } else { next_tick };
            std::thread::park_timeout(next.saturating_duration_since(Instant::now()));
        }
    }

    /// Who is coming in waits for the next tick when this one already spent enough with that: a full server
    /// that restarts gets everybody back at once, and those already playing must not feel it.
    fn must_wait(&self, sid: SessionId) -> bool {
        let coming = |p: &Player| matches!(p.state, State::ResourcePacks | State::PreSpawn);
        // (in order: what came after something that waits also waits)
        self.held.iter().any(|(s, ..)| *s == sid) || (self.no_more_entering() && self.players.get(&sid).is_some_and(coming))
    }

    /// What was waiting, while there is time for it in this tick.
    fn held_events(&mut self) -> bool {
        let any = !self.held.is_empty();
        while !self.no_more_entering() {
            let Some((sid, payload, came)) = self.held.pop_front() else { break };
            if !self.leaving(sid) {
                self.packet_in(sid, &payload, came);
            }
        }
        any
    }

    fn packet_in(&mut self, sid: SessionId, payload: &[u8], came: Instant) {
        if payload.len() > self.cfg.max_batch_bytes {
            eprintln!("[Net] session {sid}: oversized batch ({} bytes)", payload.len());
            self.kick(sid, "Pacote grande demais");
            return;
        }
        self.metrics.input(came.elapsed());
        self.now = came;
        if let Err(e) = self.handle_batch(sid, payload) {
            self.metrics.events().bad_packets += 1;
            let who = self.players.get(&sid).map(|p| p.name.clone()).unwrap_or_default();
            crate::logfile::log(&format!("[Net] session {sid} ({who}): {e}"));
            self.kick(sid, if e.starts_with("packet flood") { "§cVocê fez coisas demais por segundo e foi desconectado. Pode entrar de novo." } else { "Pacote inválido" });
        }
    }

    fn pending_events(&mut self, events: &mut Vec<NetEvent>) {
        for e in events.drain(..) {
            match e {
                NetEvent::Connected(sid, addr, transport_key) => {
                    println!("[Net] {addr} connected (session {sid})");
                    self.players.insert(
                        sid,
                        Player {
                            addr,
                            transport_key,
                            state: State::AwaitNetworkSettings,
                            compression: false,
                            protocol: protocol::PROTOCOL,
                            proxy_values: std::collections::HashMap::new(),
                            name: String::new(),
                            entity_id: 0,
                            world: self.worlds.default,
                            pos: [0.0; 3],
                            rot: [0.0; 3],
                            info: None,
                            inventory: Default::default(),
                            actor_state: Default::default(),
                            flying: false,
                            last_swing_tick: 0,
                            health: 20.0,
                            hunger: 20.0,
                            saturation: 5.0,
                            exhaustion: 0.0,
                            food_timer: 0,
                            eating: None,
                            done_eating: None,
                            effects: HashMap::new(),
                            absorption: 0.0,
                            fire_ticks: 0,
                            bow_since: None,
                            sleep_since: 0,
                            sleep_world: 0,
                            last_throw: 0,
                            xp_level: 0,
                            xp_points: 0,
                            dead: false,
                            hurt_cooldown: 0,
                            fall_start_y: None,
                            spawn_point: None,
                            gamemode: self.cfg.gamemode,
                            op: false,
                            teleport_to: None,
                            editing_sign: None,
                            last_skin_change: None,
                            breaking: None,
                            punching: None,
                            noclip: false,
                            riding: None,
                            move_forward: 0.0,
                            shield_cooldown: 0,
                            shield_block_cooldown: 0,
                            window_counter: 0,
                            radius: 0,
                            asked_radius: 0,
                            center: None,
                            sent: FastSet::default(),
                            queue: VecDeque::new(),
                            spawn_sent: false,
                            dimension: 0,
                            pkt_sec: 0,
                            pkt_count: 0,
                            cmd_count: 0,
                            pack_chunks_sent: HashSet::new(),
                            menu: None,
                            forms: HashMap::new(),
                            out: Default::default(),
                            close: None,
                            ciphers: None,
                            sidebar: None,
                            sidebar_want: None,
                            handshake_since: None,
                            ext: Default::default(),
                        },
                    );
                }
                // being kicked: what still comes is not read, or a flood would go on costing time and log lines
                NetEvent::Packet(sid, ..) if self.leaving(sid) => {}
                NetEvent::Packet(sid, payload, came) if self.must_wait(sid) => self.held.push_back((sid, payload, came)),
                NetEvent::Packet(sid, payload, came) => self.packet_in(sid, &payload, came),
                NetEvent::Disconnected(sid, reason) => {
                    if let Some(p) = self.players.get(&sid).filter(|p| !p.name.is_empty()) {
                        crate::logfile::log(&format!("[Game] {} left ({reason})", p.name));
                    }
                    self.held.retain(|(s, ..)| *s != sid);
                    self.drop_session(sid);
                }
            }
        }
    }

    fn transport(&mut self, sid: SessionId) -> Option<&mut Box<dyn Transport>> {
        let ti = *self.owner.get(&sid)?;
        self.transports.get_mut(ti)
    }

    /// Kicked, or never here: waits for the connection to close.
    fn leaving(&self, sid: SessionId) -> bool {
        self.players.get(&sid).is_none_or(|p| p.close.is_some())
    }

    /// One more command in this second. A macro of hundreds would cost everyone's tick, so the ones over the limit are not run.
    fn typed_too_many(&mut self, sid: SessionId) -> bool {
        let max = self.cfg.max_commands_per_sec;
        let Some(p) = self.players.get_mut(&sid).filter(|p| max > 0 && !p.op) else { return false };
        p.cmd_count += 1;
        if p.cmd_count == max + 1 {
            p.out.push(protocol::system_message("§cCalma! Comandos demais por segundo."));
        }
        p.cmd_count > max
    }

    pub(crate) fn kick(&mut self, sid: SessionId, msg: &str) {
        self.metrics.events().kicks += 1;
        if let Some(p) = self.players.get_mut(&sid) {
            crate::logfile::log(&format!("[Game] kicking {} ({}): {msg}", p.name, p.addr));
            p.out.push(protocol::disconnect(msg));
            p.close = Some(msg.to_string());
        }
    }

    /// Closes a session now, after sending what it still had to receive.
    pub(crate) fn close_session(&mut self, sid: SessionId) {
        if let Some(t) = self.transport(sid) {
            t.close(sid);
        }
        if let Some(p) = self.players.get(&sid) {
            crate::logfile::log(&format!("[Game] closed {} ({})", p.addr, p.close.clone().unwrap_or_default()));
        }
        self.drop_session(sid);
    }

    /// The session is over: the player is saved and leaves the world.
    fn drop_session(&mut self, sid: SessionId) {
        self.dismount(sid);
        self.close_container(sid, false);
        self.stop_sleeping(sid);
        self.stop_cracks(sid);
        self.forget_pictures(sid);
        if let Some(p) = self.players.remove(&sid) {
            self.metrics.events().leaves += u32::from(p.state == State::Spawned);
            self.by_entity.remove(&p.entity_id);
            let name = p.name.to_ascii_lowercase();
            if self.by_name.get(&name) == Some(&sid) {
                self.by_name.remove(&name);
            }
            self.on_left(sid, &p);
        }
        if let Some(rec) = &mut self.recorder {
            rec.over(sid);
        }
        self.owner.remove(&sid);
        self.update_status();
    }

    pub(crate) fn update_status(&mut self) {
        let online = self.players.values().filter(|p| p.state == State::Spawned).count();
        let (motd, max) = (self.cfg.motd.clone(), self.cfg.max_players);
        for t in self.transports.iter_mut() {
            t.set_status(&motd, online, max);
        }
    }

    pub(crate) fn metrics(&mut self) -> &mut metrics::Events {
        self.metrics.events()
    }

    fn handle_batch(&mut self, sid: SessionId, payload: &[u8]) -> Res<()> {
        let sec = self.started_at.elapsed().as_secs();
        let max_rate = self.cfg.max_packets_per_sec;
        let compression = {
            let Some(p) = self.players.get_mut(&sid) else { return Ok(()) };
            if p.pkt_sec != sec {
                p.pkt_sec = sec;
                p.pkt_count = 0;
                p.cmd_count = 0;
            }
            p.compression
        };
        // empty messages carry nothing and are not part of the encrypted stream (jolyne ignores them too)
        if payload.is_empty() {
            return Ok(());
        }
        let start = Instant::now();
        let decrypted;
        let payload = match self.players.get_mut(&sid).and_then(|p| p.ciphers.as_mut()) {
            Some(c) => {
                decrypted = c.recv.decrypt(payload).map_err(|e| format!("{e} ({} bytes)", payload.len()))?;
                &decrypted[..]
            }
            None => payload,
        };
        let packets = protocol::decode_batch(payload, compression)?;
        if let Some(p) = self.players.get_mut(&sid) {
            p.pkt_count = p.pkt_count.saturating_add(packets.len() as u32);
            if p.pkt_count > max_rate {
                return Err(format!("packet flood ({}/s > {max_rate}/s)", p.pkt_count));
            }
        }
        let mut before = Instant::now();
        crate::prof::add("packets: open", before - start);
        for pk in packets {
            let id = R::new(&pk).uvarint().map(|h| h & 0x3ff).unwrap_or(0);
            if let Some(rec) = &mut self.recorder {
                rec.packet(sid, self.players.get(&sid).filter(|p| p.state == State::Spawned).map(|p| p.protocol), id, &pk);
            }
            let done = self.handle_packet(sid, &pk);
            let after = Instant::now();
            self.metrics.packet(id, pk.len(), after - before);
            before = after;
            if let Err(e) = done {
                let file = crate::logfile::dump_packet(sid, &pk).unwrap_or_default();
                return Err(format!("packet 0x{id:02x} ({} bytes, saved to {file}): {e}", pk.len()));
            }
            if self.leaving(sid) {
                break; // kicked by what this one did
            }
        }
        Ok(())
    }
}

pub(crate) use arrivals::unpack as unpack_world;

/// Set by Ctrl+C; the main loop saves and exits.
pub static SHUTDOWN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Server {
    /// Saves every world and player, disconnects everyone and exits.
    pub(crate) fn shutdown(&mut self, reason: &str) -> ! {
        self.disable_all_plugins();
        println!("[Server] stopping: saving worlds and players...");
        self.save_worlds();
        for w in self.worlds.worlds.iter_mut() {
            let _ = w.save_level_dat();
        }
        let sids: Vec<SessionId> = self.players.keys().copied().collect();
        for sid in sids {
            self.kick(sid, reason);
        }
        self.flush_players();
        self.disk.flush();
        // the network threads send it
        std::thread::sleep(Duration::from_millis(300));
        println!("[Server] stopped");
        crate::console::stop();
        std::process::exit(0);
    }
}
