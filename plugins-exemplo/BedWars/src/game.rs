//! One match: from the cages to the winner. [`Game::tick`] runs every [`STEP`] ticks.

use crate::arena::{Arena, Color, Mode, Resource, Spot, cell, dist};
use crate::shop::{self, Buyer, Click, Favorites, Goods, Product, Tool};
use ceres_plugin::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Server ticks between two calls of [`Game::tick`].
pub const STEP: u64 = 2;
pub const SECOND: u64 = 20;
/// The shop does not repeat the same words to the same player sooner than this.
const SAME_MESSAGE: u64 = 5;

const RESPAWN_SECONDS: u32 = 5;
/// How loud a "levelup" is, for each five levels.
const LEVEL: i32 = 0x1000_0000;
/// to come back after the connection fell
const AWAY_SECONDS: u32 = 60;
/// The same when only one team is still here: it does not wait a whole minute for its victory.
const AWAY_ALONE_SECONDS: u32 = 15;
const SAFE_SECONDS: u64 = 5;
const ENDING_SECONDS: u32 = 8;
/// how long an eliminated team watches before going on to another match
const WATCH_SECONDS: u32 = 10;
/// a hit still counts as the cause of a death for this long
const HIT_MEMORY: u64 = 10 * SECOND;
const TRAP_RADIUS: f64 = 12.0;
const TRAP_REST: u64 = 30 * SECOND;
const EGG_BLOCKS: u32 = 50;
const EGG_REACH: f64 = 50.0;
const TNT_FUSE: u64 = 60;
/// between two fireballs
const FIREBALL_REST: u64 = 3 * SECOND;
/// how far a fireball pushes
const FIREBALL_RADIUS: f64 = 5.0;
/// how far any explosion is felt
const BLAST_REACH: f64 = 8.0;

/// (second of the match, what it is, name on the scoreboard)
const EVENTS: [(u32, Event, &str); 6] = [
    (180, Event::Faster(Resource::Diamond, 2, 300), "§bDiamante II"),
    (360, Event::Faster(Resource::Emerald, 2, 700), "§aEsmeralda II"),
    (540, Event::Faster(Resource::Diamond, 3, 160), "§bDiamante III"),
    (720, Event::Faster(Resource::Emerald, 3, 460), "§aEsmeralda III"),
    (1152, Event::BedsGone, "§cFim das Camas"),
    (2400, Event::End, "§eFim de Jogo"),
];

/// How the side board looks (`board` of config.json).
#[derive(Debug, Clone)]
pub struct Board {
    pub title: String,
    pub footer: String,
    /// after the name of a team with and without its bed
    pub bed: String,
    pub no_bed: String,
    /// hours of the date shown
    pub utc_offset: i64,
    /// a plugin that draws the board instead: it gets the values in the request `show`
    pub plugin: String,
}

impl Board {
    pub fn read(v: &Value) -> Board {
        let text = |k: &str, d: &str| v[k].as_str().unwrap_or(d).to_string();
        Board {
            plugin: text("plugin", ""),
            title: text("title", "§d§lBED WARS"),
            footer: text("footer", ""),
            bed: text("bed", "§a✔"),
            no_bed: text("no_bed", "§c✘"),
            utc_offset: v["utc_offset"].as_i64().unwrap_or(-3),
        }
    }
}

/// dd/mm/yyyy (Howard Hinnant's civil_from_days).
fn today(utc_offset: i64) -> String {
    let z = (now() as i64 / 1000 + utc_offset * 3600).div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{:02}/{month:02}/{}", doy - (153 * mp + 2) / 5 + 1, yoe + era * 400 + i64::from(month <= 2))
}

#[derive(Debug, Clone, Copy)]
enum Event {
    /// generators of a kind: level, ticks between drops
    Faster(Resource, u8, u64),
    BedsGone,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Phase {
    /// in the cages; the seconds left once there are enough players
    Waiting(Option<u32>),
    Running,
    Ending(u32),
    /// everyone left: the plugin drops it
    Over,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Life {
    Alive,
    /// seconds left
    Respawning(u32),
    /// the connection fell; seconds left to come back
    Away(u32),
    Out,
}

struct Member {
    player: Player,
    /// the name the others see
    shown: String,
    team: usize,
    /// which of the team's cages
    cage: usize,
    life: Life,
    armor: u8,
    tools: [u8; 2],
    kills: u32,
    finals: u32,
    beds: u32,
    /// who hit last, and when
    last_hit: Option<(String, u64)>,
    safe_until: u64,
    no_fall_until: u64,
    milk_until: u64,
    fly_until: u64,
    invisible_until: u64,
    /// special item -> tick it may be used again
    ready_at: HashMap<&'static str, u64>,
    /// open shop: category, or None for the upgrades one; and what is on the screen
    shop: Option<(Option<usize>, shop::Slots)>,
    /// the last thing the shop told them, and when
    shop_said: Option<(u64, String)>,
    favorites: Favorites,
    warned_at: u64,
    hearts: i32,
    /// seconds since the whole team is out
    out: u32,
}

struct Team {
    bed: bool,
    /// had players when the match started
    playing: bool,
    upgrades: [u8; 7],
    traps: Vec<usize>,
    trap_rest: u64,
}

struct Generator {
    text: Option<Entity>,
    /// left over from forges that give one and a half
    carry: f64,
    /// dropped in a base nobody plays in
    idle: u32,
}

struct Tnt {
    entity: Entity,
    pos: [f64; 3],
    fall: f64,
    at: u64,
    owner: String,
}

struct Egg {
    entity: Entity,
    owner: String,
    start: [f64; 3],
    last: [f64; 3],
    /// thrown straight up or down: a cross instead of a line
    cross: bool,
    path: Vec<[i32; 3]>,
    placed: u32,
}

pub struct Game {
    pub arena: Arena,
    pub world: World,
    pub phase: Phase,
    pub min_players: usize,
    countdown_from: u32,
    members: Vec<Member>,
    teams: Vec<Team>,
    generators: Vec<Generator>,
    /// level and ticks between drops of diamonds and emeralds
    diamond: (u8, u64),
    emerald: (u8, u64),
    npcs: Vec<(Entity, bool)>,
    /// texts over the chests
    signs: Vec<Entity>,
    /// blocks put by players: only these can be broken
    placed: HashMap<[i32; 3], String>,
    pads: HashSet<[i32; 3]>,
    tnt_placed: Vec<([i32; 3], String)>,
    tnts: Vec<Tnt>,
    eggs: Vec<Egg>,
    pub board: Board,
    pub now: u64,
    /// ticks since the match started
    clock: u64,
    beds_gone_at: Option<u64>,
    next_event: usize,
    /// started by an operator with a single team: it does not end by itself
    pub training: bool,
    /// statistics to add up: (player, what)
    /// an administrator said this match does not count
    pub no_stats: bool,
    pub results: Vec<(String, &'static str)>,
    /// told to the other plugins as it is (for effects)
    pub news: Vec<(&'static str, Value)>,
    /// player -> block of their cage, instead of the glass of the team; "entity:my:ship" is a model
    /// of a mod standing on the floor of the cage, with nobody seeing the walls; "design:" and seven
    /// blocks with commas (floor, pillar, wall, pane, slab, stairs, roof) is a little house
    pub cage_blocks: BTreeMap<String, String>,
    /// cages standing, what they are made of and the model of those that have one
    cages: Vec<(Spot, String, Option<Entity>)>,
    /// smaller deeds, for missions of other plugins: (player, what)
    pub deeds: Vec<(String, String)>,
    /// seconds without moving or turning the camera after which nobody goes on to another match by
    /// themselves; 0: everyone goes back to the lobby
    pub idle: f32,
    /// whose match is over: to another one, or back to the lobby
    pub leaving: Vec<Player>,
}

impl Game {
    pub fn open(arena: &Arena, min_players: usize, countdown: u32, rules: &Value) -> Result<Game, String> {
        let world = World::load(&arena.world, false)?;
        world.set_rules(json!({
            "pvp": true, "hunger": false, "random_ticks": false, "mob_spawning": false, "instant_respawn": true, "crafting": false,
            "void_y": arena.void_y,
        }))?;
        if rules.is_object() {
            world.set_rules(rules.clone())?;
        }
        world.set(json!({"time": 6000, "daylight": false}))?;
        world.clear_entities();
        let teams = arena.teams.iter().map(|_| Team { bed: true, playing: false, upgrades: [0; 7], traps: Vec::new(), trap_rest: 0 }).collect();
        let generators = arena.generators.iter().map(|_| Generator { text: None, carry: 0.0, idle: 0 }).collect();
        let mut game = Game {
            board: Board::read(&Value::Null),
            world,
            phase: Phase::Waiting(None),
            min_players: min_players.clamp(2, arena.max_players()),
            countdown_from: countdown,
            members: Vec::new(),
            teams,
            generators,
            diamond: (1, 460),
            emerald: (1, 1000),
            npcs: Vec::new(),
            signs: Vec::new(),
            placed: HashMap::new(),
            pads: HashSet::new(),
            tnt_placed: Vec::new(),
            tnts: Vec::new(),
            eggs: Vec::new(),
            now: 0,
            clock: 0,
            beds_gone_at: None,
            next_event: 0,
            training: false,
            no_stats: false,
            results: Vec::new(),
            news: Vec::new(),
            cage_blocks: BTreeMap::new(),
            cages: Vec::new(),
            deeds: Vec::new(),
            idle: 0.0,
            leaving: Vec::new(),
            arena: arena.clone(),
        };
        game.place_npcs();
        Ok(game)
    }

    // ---- who is in

    fn find(&self, player: &Player) -> Option<usize> {
        self.members.iter().position(|m| m.player == *player)
    }

    pub fn contains(&self, player: &Player) -> bool {
        self.find(player).is_some()
    }

    pub fn everyone(&self) -> Vec<Player> {
        self.members.iter().map(|m| m.player.clone()).collect()
    }

    pub fn players(&self) -> usize {
        self.members.len()
    }

    /// A match being played, for other plugins: where it is, who is alive and the places that matter
    /// (diamonds, emeralds, forges and beds of the teams playing), at ground level.
    pub fn map(&self) -> Option<Value> {
        if self.phase != Phase::Running {
            return None;
        }
        let plays = |t: usize| self.teams.get(t).is_some_and(|t| t.playing);
        let generators = self.arena.generators.iter().filter(|g| g.team.is_none_or(plays)).map(|g| g.pos);
        let beds = self.arena.teams.iter().enumerate().filter(|(i, _)| plays(*i)).map(|(_, t)| t.bed.map(|v| v as f64 + 0.5)).map(|p| [p[0], p[1] - 0.5, p[2]]);
        let alive: Vec<&str> = self.members.iter().filter(|m| matches!(m.life, Life::Alive)).map(|m| m.player.name.as_str()).collect();
        Some(json!({"world": self.arena.world, "players": alive, "places": generators.chain(beds).collect::<Vec<_>>()}))
    }

    pub fn has_room(&self) -> bool {
        matches!(self.phase, Phase::Waiting(_)) && self.members.len() < self.arena.max_players()
    }

    fn color(&self, i: usize) -> Color {
        self.arena.teams[self.members[i].team].color
    }

    fn label(&self, i: usize) -> String {
        format!("{}{}", self.color(i).code, self.members[i].shown)
    }

    fn did(&mut self, i: usize, what: &str) {
        self.deeds.push((self.members[i].player.name.clone(), what.into()));
    }

    fn say(&self, text: &str) {
        for m in &self.members {
            m.player.send_message(text);
        }
    }

    fn title(&self, title: &str, subtitle: &str) {
        for m in &self.members {
            m.player.send_title_timed(title, subtitle, 5, 50, 10);
        }
    }

    fn sound(&self, name: &str, pitch: f32) {
        for m in &self.members {
            m.player.play_sound(name, 1.0, pitch);
        }
    }

    fn team_members(&self, team: usize) -> impl Iterator<Item = &Member> {
        self.members.iter().filter(move |m| m.team == team)
    }

    fn standing(&self, team: usize) -> usize {
        self.team_members(team).filter(|m| m.life != Life::Out).count()
    }

    /// Teams and how many are in each, for the list to choose from.
    pub fn team_list(&self) -> Vec<String> {
        let size = self.arena.mode.team_size();
        self.arena.teams.iter().enumerate().map(|(t, s)| format!("{}{} §8({}/{size})", s.color.code, s.color.name, self.team_members(t).count())).collect()
    }

    /// Changes the team of someone still in the cages.
    pub fn change_team(&mut self, player: &Player, team: usize) {
        let Some(i) = self.find(player).filter(|_| matches!(self.phase, Phase::Waiting(_))) else { return };
        if team >= self.teams.len() || self.members[i].team == team {
            return;
        }
        if self.team_members(team).count() >= self.arena.mode.team_size() {
            return player.send_message("§cEsse time está cheio.");
        }
        self.free_cage(i);
        let shown = self.members.remove(i).shown;
        self.join(player, &shown, Some(team), true);
    }

    /// Team of someone in the match, while it has room.
    pub fn team_with_room(&self, name: &str) -> Option<usize> {
        let team = self.members.iter().find(|m| m.player.name == name)?.team;
        (self.team_members(team).count() < self.arena.mode.team_size()).then_some(team)
    }

    /// `shown`: the name the others see. `wanted`: a team, or the emptiest one. `moved`: was already here.
    pub fn join(&mut self, player: &Player, shown: &str, wanted: Option<usize>, moved: bool) -> bool {
        if !self.has_room() || self.find(player).is_some() {
            return false;
        }
        let size = self.arena.mode.team_size();
        let count = |t: usize| self.team_members(t).count();
        let emptiest = (0..self.teams.len()).filter(|t| count(*t) < size).min_by_key(|t| count(*t));
        let Some(team) = wanted.or(emptiest) else { return false };
        // the first cage of the team nobody is in
        let place = (0..size).find(|n| !self.team_members(team).any(|m| m.cage == *n)).unwrap_or(0);
        let cage = self.cage_spot(team, place);
        let spec = &self.arena.teams[team];
        let color = spec.color;
        let block = self.cage_blocks.get(&player.name).cloned().unwrap_or_else(|| color.block("stained_glass"));
        self.cage(cage, &block);
        fresh(player);
        player.set_gamemode(GameMode::Adventure);
        player.clear_ender_chest();
        player.teleport_to(&self.world, cage.pos, cage.yaw, cage.pitch);
        player.set(json!({"immobile": true, "nametag": format!("{}{shown}", color.code)}));
        player.set_item(Slot::Main(0), Some(&control("team", &color.block("wool"), "§aEscolher Time")));
        player.set_item(Slot::Main(8), Some(&control("leave", "minecraft:bed", "§cSair da Partida")));
        self.members.push(Member {
            player: player.clone(),
            shown: shown.into(),
            team,
            cage: place,
            life: Life::Alive,
            armor: 0,
            tools: [0; 2],
            kills: 0,
            finals: 0,
            beds: 0,
            last_hit: None,
            safe_until: 0,
            no_fall_until: 0,
            milk_until: 0,
            fly_until: 0,
            invisible_until: 0,
            ready_at: HashMap::new(),
            shop: None,
            shop_said: None,
            favorites: Favorites::load(&player.name),
            warned_at: 0,
            hearts: 0,
            out: 0,
        });
        if moved {
            self.say(&format!("{}{shown} §eagora é do time {}{}§e.", color.code, color.code, color.name));
            return true;
        }
        self.say(&format!("{}{shown} §eentrou §7({}/{})", color.code, self.members.len(), self.arena.max_players()));
        player.send_message(&format!("§fVocê está no time {}{}§f.", color.code, color.name));
        self.draw_board();
        true
    }

    /// The connection of a player ended. While the bed stands they lose this life only and may come back.
    pub fn disconnect(&mut self, player: &Player) {
        let Some(i) = self.find(player) else { return };
        let m = &self.members[i];
        if self.phase != Phase::Running || m.life == Life::Out || !self.teams[m.team].bed {
            return self.leave(player);
        }
        if m.life == Life::Alive {
            if let Some(k) = self.recent_hitter(i) {
                self.reward(k, i, false);
            }
            self.results.push((player.name.clone(), "deaths"));
            let m = &mut self.members[i];
            m.tools = lower(m.tools);
        }
        let m = &mut self.members[i];
        m.life = Life::Away(AWAY_SECONDS);
        m.last_hit = None;
        m.shop = None;
        self.hurry_away();
        let Life::Away(left) = self.members[i].life else { return };
        self.say(&format!("{} §7caiu do servidor e tem §e{left}s §7para voltar.", self.label(i)));
        self.draw_board();
    }

    /// Back after `disconnect`, in time: waits as after a death. False when there is no match to go back to.
    pub fn come_back(&mut self, player: &Player) -> bool {
        let Some(i) = self.find(player) else { return false };
        if self.phase != Phase::Running || !matches!(self.members[i].life, Life::Away(_)) {
            return false;
        }
        self.members[i].life = Life::Respawning(RESPAWN_SECONDS);
        self.members[i].hearts = 0;
        player.set(json!({"nametag": self.label(i)}));
        for m in &self.members {
            // a new connection sees everyone: hide the dead again
            if m.player != *player && m.life != Life::Alive {
                player.show(&m.player, false);
            }
        }
        self.wait_above(i);
        player.send_title_timed("§a§lDE VOLTA!", &format!("§fRessurgindo em §e{RESPAWN_SECONDS}§f segundos..."), 0, 25, 0);
        self.say(&format!("{} §avoltou para a partida.", self.label(i)));
        self.draw_board();
        true
    }

    /// One team left on the server: those who fell have less time to come back.
    fn hurry_away(&mut self) {
        let here = |t: usize| self.members.iter().any(|m| m.team == t && !matches!(m.life, Life::Out | Life::Away(_)));
        if (0..self.teams.len()).filter(|t| here(*t)).count() != 1 {
            return;
        }
        for m in &mut self.members {
            if let Life::Away(left) = &mut m.life {
                *left = (*left).min(AWAY_ALONE_SECONDS);
            }
        }
    }

    /// Without a bed there is nothing to come back to.
    fn drop_away(&mut self) {
        let gone: Vec<Player> = self
            .members
            .iter()
            .filter(|m| matches!(m.life, Life::Away(left) if left == 0 || !self.teams[m.team].bed))
            .map(|m| m.player.clone())
            .collect();
        for p in gone {
            self.leave(&p);
        }
    }

    /// The player leaves for good (asked to go to the lobby, or fell without a bed).
    pub fn leave(&mut self, player: &Player) {
        let Some(i) = self.find(player) else { return };
        let label = self.label(i);
        match self.phase {
            Phase::Waiting(_) => {
                self.say(&format!("{label} §esaiu §7({}/{})", self.members.len() - 1, self.arena.max_players()));
                self.free_cage(i);
                self.members.remove(i);
            }
            Phase::Running => {
                if self.members[i].life != Life::Out {
                    if let Some(k) = self.recent_hitter(i) {
                        self.reward(k, i, true);
                    }
                    self.say(&format!("{label} §7abandonou a partida."));
                }
                let team = self.members[i].team;
                let was_in = self.members[i].life != Life::Out;
                self.members.remove(i);
                if was_in {
                    self.after_loss(team);
                    self.hurry_away();
                }
            }
            _ => {
                self.members.remove(i);
            }
        }
        if self.members.is_empty() {
            self.phase = Phase::Over;
        }
        for m in &self.members {
            m.player.show(player, true);
        }
        player.clear_scoreboard();
    }

    pub fn close(&mut self) {
        for e in self.npcs.drain(..).map(|(e, _)| e).chain(self.signs.drain(..)) {
            e.remove();
        }
        for g in &mut self.generators {
            if let Some(t) = g.text.take() {
                t.remove();
            }
        }
        for t in self.tnts.drain(..) {
            t.entity.remove();
        }
        // nothing was saved: the map is as before the next time it is loaded
        if let Err(e) = self.world.unload() {
            log(&format!("{}: {e}", self.arena.name));
        }
    }

    // ---- cages

    fn cage_spot(&self, team: usize, place: usize) -> Spot {
        let spec = &self.arena.teams[team];
        spec.cages.get(place).copied().unwrap_or_else(|| {
            let mut s = spec.spawn;
            s.pos[1] += 4.0;
            s.pos[0] += place as f64 * 4.0;
            s
        })
    }

    /// Takes away the cage of somebody who leaves before the match.
    fn free_cage(&mut self, member: usize) {
        let m = &self.members[member];
        let spot = cell(self.cage_spot(m.team, m.cage).pos);
        if let Some(i) = self.cages.iter().position(|(c, ..)| cell(c.pos) == spot) {
            let (at, block, model) = self.cages.remove(i);
            self.uncage(at, &block, model);
        }
    }

    fn cage(&mut self, at: Spot, block: &str) {
        while let Some(i) = self.cages.iter().position(|(c, ..)| cell(c.pos) == cell(at.pos)) {
            let (at, old, model) = self.cages.remove(i);
            self.uncage(at, &old, model);
        }
        if let Some(parts) = design(block) {
            for (by, part) in parts {
                let at = moved(at, by);
                if let Err(e) = self.world.fill(at, at, &part, Some("minecraft:air")) {
                    log(&format!("cage {part}: {e}"));
                }
            }
            return self.cages.push((at, block.into(), None));
        }
        let mut model = None;
        let block = match block.strip_prefix("entity:") {
            Some(kind) => {
                let [x, y, z] = cell(at.pos).map(f64::from);
                // the origin of the model is the bottom of the floor
                match Entity::of_type(kind).facing(at.yaw, 0.0).spawn(&self.world, [x + 0.5, y - 1.0, z + 0.5]) {
                    Ok(e) => {
                        model = Some(e);
                        "minecraft:barrier"
                    }
                    Err(e) => {
                        log(&format!("cage {kind}: {e}"));
                        "minecraft:glass"
                    }
                }
            }
            None => block,
        };
        let _ = self.world.fill(moved(at, [-1, -1, -1]), moved(at, [1, 3, 1]), block, Some("minecraft:air"));
        let _ = self.world.fill(moved(at, [0, 0, 0]), moved(at, [0, 2, 0]), "minecraft:air", Some(block));
        self.cages.push((at, block.into(), model));
    }

    fn uncage(&self, at: Spot, block: &str, model: Option<Entity>) {
        if let Some(e) = model {
            e.remove();
        }
        if let Some(parts) = design(block) {
            for (by, part) in parts {
                let at = moved(at, by);
                let _ = self.world.fill(at, at, "minecraft:air", Some(part.split('[').next().unwrap_or(&part)));
            }
            return;
        }
        let _ = self.world.fill(moved(at, [-1, -1, -1]), moved(at, [1, 3, 1]), "minecraft:air", Some(block));
    }

    /// The models that have a "launch" animation (`animation.<id with a dot>.launch`) play it until the
    /// match starts; the others ignore it.
    fn launch_cages(&self) {
        for (player, kind) in &self.cage_blocks {
            let Some(kind) = kind.strip_prefix("entity:") else { continue };
            let Some(m) = self.members.iter().find(|m| m.player.name == *player) else { continue };
            let at = self.cage_spot(m.team, m.cage);
            if let Some((_, _, Some(e))) = self.cages.iter().find(|(c, ..)| cell(c.pos) == cell(at.pos)) {
                e.animate(&format!("animation.{}.launch", kind.replace(':', ".")));
            }
        }
    }

    // ---- the clock

    pub fn tick(&mut self) {
        self.now += STEP;
        let second = self.now % SECOND == 0;
        match self.phase {
            Phase::Waiting(left) if second => self.tick_waiting(left),
            Phase::Running => {
                self.clock += STEP;
                self.tick_tnt();
                self.tick_eggs();
                self.tick_pads();
                if second {
                    self.tick_second();
                }
            }
            Phase::Ending(left) if second => {
                if left == 0 {
                    self.phase = Phase::Over;
                    self.leaving.extend(self.members.iter().map(|m| m.player.clone()));
                    for m in &self.members {
                        for other in &self.members {
                            m.player.show(&other.player, true);
                        }
                    }
                } else {
                    self.phase = Phase::Ending(left - 1);
                    self.members.iter().filter(|_| left > 1).for_each(|m| self.tell_next(&m.player, left - 1));
                }
            }
            _ => {}
        }
    }

    fn tick_waiting(&mut self, left: Option<u32>) {
        let teams = (0..self.teams.len()).filter(|t| self.team_members(*t).count() > 0).count();
        let enough = self.members.len() >= self.min_players && teams >= 2;
        let left = match left {
            Some(_) if !enough && !self.training => {
                self.say("§cJogadores insuficientes. Contagem cancelada.");
                None
            }
            Some(0) => return self.start(),
            Some(n) => {
                if n <= 5 || n % 10 == 0 {
                    self.say(&format!("§eA partida começa em §c{n}§e segundo{}.", plural(n)));
                }
                if n == 4 {
                    self.launch_cages();
                }
                if n <= 5 {
                    self.title(&format!("§c{n}"), "§ePrepare-se!");
                }
                if n <= 10 {
                    // a pling that climbs to the start
                    let pitch = 0.5 + (10 - n) as f32 * 0.07;
                    let note = (12.0 + 12.0 * pitch.log2()).round() as i32;
                    for m in &self.members {
                        m.player.sound_event("note", 15 << 8 | note);
                    }
                }
                Some(n - 1)
            }
            None if enough => Some(self.countdown_from),
            None => None,
        };
        // full: no reason to wait any longer
        let full = self.members.len() == self.arena.max_players();
        self.phase = Phase::Waiting(left.map(|n| if full { n.min(5) } else { n }));
        self.draw_board();
    }

    /// An operator does not want to wait. With one team it is a training match.
    pub fn force(&mut self) -> bool {
        if !matches!(self.phase, Phase::Waiting(_)) || self.members.is_empty() {
            return false;
        }
        let first = self.members[0].team;
        self.training = self.members.iter().all(|m| m.team == first) || self.members.len() < self.min_players;
        self.phase = Phase::Waiting(Some(3));
        true
    }

    fn start(&mut self) {
        for (at, block, model) in std::mem::take(&mut self.cages) {
            self.uncage(at, &block, model);
        }
        for t in 0..self.teams.len() {
            self.teams[t].playing = self.team_members(t).count() > 0;
            if !self.teams[t].playing {
                self.teams[t].bed = false;
                self.remove_bed(t);
            }
        }
        // training may have become a real match while it counted
        self.training &= self.teams.iter().filter(|t| t.playing).count() < 2;
        self.phase = Phase::Running;
        self.title("§a§lPARTIDA INICIADA!", "§7Destrua as camas inimigas!");
        self.say("§aProteja sua cama e destrua as dos inimigos. §7Junte recursos na forja e compre na loja.");
        if self.training {
            self.say("§eTreino: sem adversários, a partida só acaba quando você sair (§f/bw sair§e).");
        }
        self.sound("random.levelup", 1.2);
        for i in 0..self.members.len() {
            self.results.push((self.members[i].player.name.clone(), "games"));
            self.enter(i, false);
        }
        self.draw_board();
    }

    /// Puts a living player in the base, with their gear.
    fn enter(&mut self, i: usize, again: bool) {
        let team = &self.arena.teams[self.members[i].team];
        let spot = if again { team.respawn } else { team.spawn };
        let m = &mut self.members[i];
        m.life = Life::Alive;
        m.safe_until = self.now + SAFE_SECONDS * SECOND;
        m.no_fall_until = 0;
        m.last_hit = None;
        m.invisible_until = 0;
        m.fly_until = 0;
        let player = m.player.clone();
        fresh(&player);
        player.teleport_to(&self.world, spot.pos, spot.yaw, spot.pitch);
        player.set(json!({"immobile": false}));
        player.set_gamemode(GameMode::Survival);
        for m in &self.members {
            m.player.show(&player, true);
        }
        self.dress(i);
        let mut gear = vec![(Slot::Main(0), self.sword(i, "minecraft:wooden_sword"))];
        for (tool, slot) in [(Tool::Pickaxe, 1), (Tool::Axe, 2)] {
            let tier = self.members[i].tools[tool as usize];
            if tier > 0 {
                gear.push((Slot::Main(slot), shop::tool_item(tool, tier)));
            }
        }
        let gear: Vec<(Slot, Option<&Item>)> = gear.iter().map(|(s, it)| (*s, Some(it))).collect();
        player.set_items(&gear);
    }

    fn sword(&self, i: usize, id: &str) -> Item {
        let level = self.teams[self.members[i].team].upgrades[shop::SHARPNESS] as u32;
        let sword = Item::new(id).unbreakable();
        if level > 0 { sword.enchant("sharpness", level) } else { sword }
    }

    /// The team's armor, as good as the player bought; none while invisible.
    fn dress(&self, i: usize) {
        let m = &self.members[i];
        let slots = [Slot::Helmet, Slot::Chestplate, Slot::Leggings, Slot::Boots];
        if m.invisible_until > self.now {
            m.player.set_items(&slots.map(|s| (s, None)));
            return;
        }
        let upgrades = &self.teams[m.team].upgrades;
        let material = ["leather", "chainmail", "iron", "diamond"][m.armor.min(3) as usize];
        let rgb = self.color(i).rgb;
        let pieces = ["helmet", "chestplate", "leggings", "boots"].map(|piece| {
            // the chest always shows the team
            let material = if piece == "chestplate" { "leather" } else { material };
            let mut it = Item::new(&format!("minecraft:{material}_{piece}")).unbreakable().lock(ItemLock::Slot);
            if material == "leather" {
                it = it.color(rgb);
            }
            if upgrades[shop::PROTECTION] > 0 {
                it = it.enchant("protection", upgrades[shop::PROTECTION] as u32);
            }
            if piece == "boots" && upgrades[shop::FEATHER] > 0 {
                it = it.enchant("feather_falling", upgrades[shop::FEATHER] as u32);
            }
            it
        });
        let set: Vec<(Slot, Option<&Item>)> = slots.into_iter().zip(&pieces).map(|(s, it)| (s, Some(it))).collect();
        m.player.set_items(&set);
    }

    // ---- once a second

    fn tick_second(&mut self) {
        while let Some((at, event, _)) = EVENTS.get(self.next_event).copied() {
            if self.clock < at as u64 * SECOND {
                break;
            }
            self.next_event += 1;
            self.happen(event);
            if self.phase != Phase::Running {
                return;
            }
        }
        self.tick_respawns();
        self.tick_dead();
        self.tick_out();
        if self.phase != Phase::Running {
            return;
        }
        let seen: Vec<Option<PlayerInfo>> =
            self.members.iter().map(|m| if m.life == Life::Alive { m.player.info() } else { None }).collect();
        self.tick_generators(&seen);
        self.tick_effects();
        self.tick_traps(&seen);
        self.tick_border(&seen);
        self.tick_sudden_death();
        for (m, info) in self.members.iter_mut().zip(&seen) {
            let Some(info) = info else { continue };
            let hearts = info.health.ceil() as i32;
            if m.hearts != hearts {
                m.hearts = hearts;
                m.player.set(json!({"score_tag": format!("§c{hearts} ❤")}));
            }
        }
        if self.phase == Phase::Running {
            self.draw_board();
        }
    }

    fn happen(&mut self, event: Event) {
        match event {
            Event::Faster(kind, level, every) => {
                if kind == Resource::Diamond { self.diamond = (level, every) } else { self.emerald = (level, every) }
                let what = format!("{}Geradores de {}", kind.color(), kind.name(1));
                self.say(&format!("{what} §eagora são nível §c{}§e!", roman(level)));
                self.title(&format!("{}§l{} {}", kind.color(), kind.name(1), roman(level)), "§eGeradores melhorados!");
                for m in &self.members {
                    m.player.sound_event("levelup", LEVEL * 3);
                }
            }
            Event::BedsGone => {
                for t in 0..self.teams.len() {
                    if std::mem::take(&mut self.teams[t].bed) {
                        self.remove_bed(t);
                    }
                }
                self.beds_gone_at = Some(self.clock);
                self.say("§c§lTodas as camas foram destruídas! §eA morte súbita começa em 1 minuto.");
                self.title("§c§lFIM DAS CAMAS!", "§eMorte súbita em 1 minuto!");
                self.sound("block.bell.hit", 0.9);
                self.drop_away();
            }
            Event::End => {
                let best = (0..self.teams.len()).max_by_key(|t| self.standing(*t)).filter(|t| self.standing(*t) > 0);
                // a tie has no winner
                let tied = best.is_some_and(|b| (0..self.teams.len()).any(|t| t != b && self.standing(t) == self.standing(b)));
                self.finish(best.filter(|_| !tied));
            }
        }
    }

    fn tick_respawns(&mut self) {
        for m in &mut self.members {
            if let Life::Away(left) = &mut m.life {
                *left = left.saturating_sub(1);
            }
        }
        self.drop_away();
        for i in 0..self.members.len() {
            let Life::Respawning(left) = self.members[i].life else { continue };
            if left > 1 {
                self.members[i].life = Life::Respawning(left - 1);
                self.members[i].player.send_title_timed("§c§lVOCÊ MORREU!", &format!("§fRessurgindo em §e{}§f segundo{}...", left - 1, plural(left - 1)), 0, 25, 0);
            } else {
                self.enter(i, true);
                self.world.sound_effect(self.arena.teams[self.members[i].team].respawn.pos, "enderman_teleport");
                self.members[i].player.send_title_timed("§a§lRESSURGIDO!", "§7Proteja sua cama!", 5, 30, 5);
            }
        }
    }

    fn tick_generators(&mut self, seen: &[Option<PlayerInfo>]) {
        let share = self.arena.mode != Mode::Solo;
        for g in 0..self.generators.len() {
            let spec = self.arena.generators[g].clone();
            let every = match spec.kind {
                Resource::Iron => 20,
                Resource::Gold => 80,
                Resource::Diamond => self.diamond.1,
                Resource::Emerald => self.emerald.1,
            };
            let due = self.clock % every < SECOND;
            let mut drops: Vec<(Resource, u32)> = Vec::new();
            match spec.team {
                Some(team) if matches!(spec.kind, Resource::Iron | Resource::Gold) => {
                    let forge = self.teams[team].upgrades[shop::FORGE];
                    if due {
                        let total = self.generators[g].carry + [1.0, 1.5, 1.5, 1.5, 3.0][forge as usize];
                        self.generators[g].carry = total.fract();
                        drops.push((spec.kind, total as u32));
                    }
                    if spec.kind == Resource::Iron {
                        let diamonds = if forge >= 4 { 80 } else { 120 };
                        let emeralds = if forge >= 4 { 140 } else { 200 };
                        if forge >= 2 && self.clock % diamonds == 0 {
                            drops.push((Resource::Diamond, 1));
                        }
                        if forge >= 3 && self.clock % emeralds == 0 {
                            drops.push((Resource::Emerald, 1));
                        }
                    }
                    if !self.teams[team].playing {
                        // an empty base still has something for who gets there, but not without end
                        let limit = if spec.kind == Resource::Iron { 40 } else { 10 };
                        drops.retain(|(_, n)| self.generators[g].idle + n <= limit);
                        self.generators[g].idle += drops.iter().map(|d| d.1).sum::<u32>();
                    }
                }
                _ if due => drops.push((spec.kind, 1)),
                _ => {}
            }
            for (kind, n) in drops {
                let item = Item::new(kind.item()).count(n);
                // teams: each one standing on the forge gets it
                let near: Vec<&Member> = if share && spec.team.is_some() {
                    let here = |info: &PlayerInfo| dist(info.pos, spec.pos) <= 2.0;
                    let mates = self.members.iter().zip(seen).filter(|(m, info)| Some(m.team) == spec.team && info.as_ref().is_some_and(here));
                    mates.map(|(m, _)| m).collect()
                } else {
                    Vec::new()
                };
                if near.is_empty() {
                    self.world.drop_item(spec.pos, &item, [0.0; 3]);
                }
                for m in near {
                    if m.player.add_item(&item) == 0 {
                        m.player.play_sound("random.pop", 0.4, 1.4);
                    }
                }
            }
            if let Some(text) = self.generators[g].text {
                text.set_name(&self.generator_text(spec.kind, every));
            }
        }
    }

    fn generator_text(&self, kind: Resource, every: u64) -> String {
        let level = if kind == Resource::Diamond { self.diamond.0 } else { self.emerald.0 };
        let left = ((every - self.clock % every).div_ceil(SECOND)) as u32;
        format!("§eNível §c{}\n{}Gerador de {}\n§eSpawna em §c{left}§e segundo{}", roman(level), kind.color(), kind.name(1), plural(left))
    }

    fn place_npcs(&mut self) {
        for (upgrades, spot) in self.arena.shops.clone() {
            let name = if upgrades { "§bLoja de Upgrades" } else { "§aLoja de Itens" };
            let npc = Entity::of_type("minecraft:villager_v2").name(name).facing(spot.yaw, spot.pitch).watching(6.0);
            match npc.spawn(&self.world, spot.pos) {
                Ok(npc) => self.npcs.push((npc, upgrades)),
                Err(e) => log(&format!("{}: lojista: {e}", self.arena.name)),
            }
        }
        for g in 0..self.generators.len() {
            let spec = &self.arena.generators[g];
            let (every, block) = match spec.kind {
                Resource::Diamond => (self.diamond.1, "bedwars:diamond_generator"),
                Resource::Emerald => (self.emerald.1, "bedwars:emerald_generator"),
                _ => continue,
            };
            let [x, y, z] = spec.pos;
            if let Ok(block) = Entity::of_type(block).scale(0.5).spawn(&self.world, [x, y + 2.3, z]) {
                self.npcs.push((block, false));
            }
            self.generators[g].text = Entity::text(&self.generator_text(spec.kind, every)).spawn(&self.world, [x, y + 3.15, z]).ok();
        }
        for [x, y, z] in &self.arena.chests {
            let at = [*x as f64 + 0.5, *y as f64 + 1.25, *z as f64 + 0.5];
            self.signs.extend(Entity::text("§eBATA PARA\n§eDEPOSITAR").spawn(&self.world, at));
        }
    }

    fn tick_effects(&mut self) {
        for i in 0..self.members.len() {
            let m = &self.members[i];
            if m.life != Life::Alive {
                continue;
            }
            let upgrades = self.teams[m.team].upgrades;
            // often enough never to run out, rarely enough for regeneration to work between two
            if self.clock % (10 * SECOND) == 0 {
                if upgrades[shop::HASTE] > 0 {
                    m.player.add_effect("haste", upgrades[shop::HASTE] as u32, Some(15), false);
                }
                if upgrades[shop::REGENERATION] > 0 {
                    m.player.add_effect("regeneration", 1, Some(15), false);
                }
            }
            if m.fly_until != 0 && m.fly_until <= self.now {
                m.player.set(json!({"flying": false, "may_fly": false}));
                self.members[i].fly_until = 0;
                self.members[i].no_fall_until = self.now + 5 * SECOND;
            }
            if self.members[i].invisible_until != 0 && self.members[i].invisible_until <= self.now {
                self.reveal(i);
            }
        }
    }

    fn reveal(&mut self, i: usize) {
        self.members[i].invisible_until = 0;
        self.members[i].player.remove_effect("invisibility");
        self.dress(i);
    }

    fn tick_traps(&mut self, seen: &[Option<PlayerInfo>]) {
        for i in 0..self.members.len() {
            let Some(info) = seen.get(i).and_then(|s| s.as_ref()) else { continue };
            if self.members[i].milk_until > self.now {
                continue;
            }
            for t in 0..self.teams.len() {
                let team = &self.teams[t];
                if t == self.members[i].team || !team.bed || team.traps.is_empty() || team.trap_rest > self.now {
                    continue;
                }
                if dist(info.pos, self.arena.teams[t].bed.map(f64::from)) <= TRAP_RADIUS {
                    self.spring(t, i);
                }
            }
        }
    }

    fn spring(&mut self, team: usize, intruder: usize) {
        let trap = self.teams[team].traps.remove(0);
        self.teams[team].trap_rest = self.now + TRAP_REST;
        let victim = self.members[intruder].player.clone();
        match trap {
            shop::TRAP_BLIND => {
                victim.add_effect("blindness", 1, Some(8), false);
                victim.add_effect("slowness", 1, Some(8), false);
            }
            shop::TRAP_COUNTER => {
                for m in self.team_members(team).filter(|m| m.life == Life::Alive) {
                    m.player.add_effect("speed", 2, Some(15), false);
                    m.player.add_effect("jump_boost", 2, Some(15), false);
                }
            }
            shop::TRAP_FATIGUE => victim.add_effect("mining_fatigue", 1, Some(6), false),
            _ => self.reveal(intruder),
        }
        let color = self.color(intruder);
        for m in self.team_members(team) {
            m.player.send_title_timed(
                "§c§lARMADILHA ATIVADA!",
                &format!("§f{}: time {}{}", shop::TRAPS[trap].name, color.code, color.name),
                5,
                50,
                10,
            );
        }
        for m in &self.members {
            m.player.sound_effect("orb");
        }
        victim.send_message(&format!("§cVocê disparou uma armadilha: §f{}§c!", shop::TRAPS[trap].name));
        if let Some(info) = victim.info() {
            self.world.sound_effect(info.pos, "blaze_shoot");
        }
    }

    fn tick_border(&mut self, seen: &[Option<PlayerInfo>]) {
        for (i, info) in seen.iter().enumerate() {
            let Some(info) = info else { continue };
            if !self.outside(info.pos[0], info.pos[2]) || self.members.get(i).is_none_or(|m| m.life != Life::Alive) {
                continue;
            }
            if self.members[i].warned_at + 5 * SECOND <= self.now {
                self.members[i].warned_at = self.now;
                self.members[i].player.send_message("§cVocê saiu dos limites da arena. Volte!");
            }
            self.hurt(i, 2.0, None, "border");
        }
    }

    fn outside(&self, x: f64, z: f64) -> bool {
        let [cx, cz] = self.arena.center;
        (x - cx).abs() > self.arena.radius || (z - cz).abs() > self.arena.radius
    }

    fn tick_sudden_death(&mut self) {
        let Some(start) = self.beds_gone_at else { return };
        let since = self.clock - start;
        if since < 60 * SECOND || since % (6 * SECOND) != 0 {
            return;
        }
        let level = (since / (60 * SECOND)) as u32;
        if since % (60 * SECOND) == 0 {
            self.title("§c§lMORTE SÚBITA", &format!("§eNível {level}: §c{level} ❤ §ea cada 6 segundos"));
        }
        for i in 0..self.members.len() {
            if self.phase == Phase::Running && self.members[i].life == Life::Alive {
                self.hurt(i, level as f32 * 2.0, None, "sudden_death");
            }
        }
    }

    // ---- scoreboard

    /// Another plugin draws the board (`plugin` of `board`). False: it is not there, or did not want to.
    fn show_board(&self, i: usize, m: &Member) -> bool {
        let clock = |seconds: u64| format!("{}:{:02}", seconds / 60, seconds % 60);
        let own = self.color(i);
        let (place, values) = match self.phase {
            Phase::Waiting(left) => ("espera", json!({
                "start": left.map_or("--".into(), |n| format!("{n}s")), "start_part": left.map_or(0.0, |n| (n as f32 / 20.0).min(1.0)), "people": self.members.len(), "max": self.arena.max_players(),
                "map": self.arena.name, "team": format!("{}{}", own.code, own.name), "team_key": own.key,
            })),
            Phase::Running => {
                let teams: Vec<Value> = self.teams.iter().enumerate().filter(|(_, t)| t.playing).map(|(t, team)| {
                    let c = self.arena.teams[t].color;
                    json!({"key": c.key, "code": c.code, "name": c.name, "alive": self.standing(t), "bed": team.bed, "own": t == m.team})
                }).collect();
                let now = self.clock / SECOND;
                let (next, time, part) = match (self.beds_gone_at, EVENTS.get(self.next_event)) {
                    (Some(start), _) => {
                        let left = 60 - (self.clock - start) / SECOND % 60;
                        ("Morte Súbita".to_string(), format!("{left}s"), 1.0 - left as f32 / 60.0)
                    }
                    (None, Some((at, _, name))) => {
                        let before = self.next_event.checked_sub(1).map_or(0, |n| EVENTS[n].0 as u64);
                        let left = (*at as u64).saturating_sub(now);
                        (name.chars().skip(2).collect(), clock(left), 1.0 - left as f32 / (*at as u64 - before).max(1) as f32)
                    }
                    _ => (String::new(), String::new(), 0.0),
                };
                ("jogo", json!({
                    "team_list": teams, "team_size": self.arena.mode.team_size(), "team_key": own.key, "bed": if self.teams[m.team].bed { "§aInteira" } else { "§cQuebrada" }, "next": next, "next_time": time, "next_part": format!("{part:.2}"),
                    "kills": m.kills, "finals": m.finals, "beds": m.beds, "map": self.arena.name,
                }))
            }
            _ => ("fim", json!({"result": "§eFim"})),
        };
        call_plugin(&self.board.plugin, "show", json!({"player": m.player.name, "mode": "bedwars", "place": place, "values": values})).is_ok_and(|v| v.as_u64() > Some(0))
    }


    fn draw_board(&self) {
        let clock = |seconds: u64| format!("{}:{:02}", seconds / 60, seconds % 60);
        for (i, m) in self.members.iter().enumerate() {
            if !self.board.plugin.is_empty() && self.show_board(i, m) {
                continue;
            }
            let mut lines: Vec<String> = Vec::new();
            match self.phase {
                Phase::Waiting(left) => {
                    lines.push(format!("§7{}", today(self.board.utc_offset)));
                    lines.push("§8 ".into());
                    lines.push(format!("§fFila: §e{}", self.arena.mode.name().to_uppercase()));
                    lines.push(format!("§fJogadores: §b{}§7/§b{}", self.members.len(), self.arena.max_players()));
                    lines.push(format!("§fTime: {}{}", self.color(i).code, self.color(i).name));
                    lines.push("§8  ".into());
                    lines.push(match left {
                        Some(n) => format!("§fComeça em: §a{n}s"),
                        None => "§7Aguardando partida...".into(),
                    });
                }
                _ => {
                    lines.push(format!("§7{}", self.arena.name));
                    lines.push("§8 ".into());
                    for (t, team) in self.teams.iter().enumerate().filter(|(_, t)| t.playing) {
                        let (alive, own, c) = (self.standing(t), t == m.team, self.arena.teams[t].color);
                        if alive == 0 {
                            continue;
                        }
                        let mark = if team.bed { &self.board.bed } else { &self.board.no_bed };
                        let left = if !own && !team.bed { format!(" §7(§f{alive}§7)") } else { String::new() };
                        lines.push(format!("{}{} {mark}{left}{}", c.code, c.name, if own { " §6VOCÊ" } else { "" }));
                    }
                    lines.push("§8  ".into());
                    let next = EVENTS.get(self.next_event).map(|(at, e, name)| (e, name, (*at as u64).saturating_sub(self.clock / SECOND)));
                    lines.push(match (self.phase, self.beds_gone_at, next) {
                        (Phase::Running, Some(start), _) => {
                            let since = (self.clock - start) / SECOND;
                            let level = if since < 60 { String::new() } else { format!(" Nv.{}", since / 60) };
                            format!("§c☠ Morte Súbita{level}: §f{}s", 60 - since % 60)
                        }
                        (Phase::Running, None, Some((Event::BedsGone, _, left))) => format!("§cDestr. Camas: §f{}", clock(left)),
                        (Phase::Running, None, Some((_, name, left))) => format!("{name} em: §f{}", clock(left)),
                        _ => "§7Fim de Jogo".into(),
                    });
                }
            }
            if !self.board.footer.is_empty() {
                lines.push("§8   ".into());
                lines.push(self.board.footer.clone());
            }
            let lines: Vec<&str> = lines.iter().map(String::as_str).take(15).collect();
            m.player.set_scoreboard(&self.board.title, &lines);
        }
    }

    // ---- blocks

    /// Why a player may not build here.
    fn forbidden(&self, [x, y, z]: [i32; 3]) -> Option<&'static str> {
        if y > self.arena.build_max_y {
            return Some("§cVocê chegou à altura máxima de construção.");
        }
        if self.outside(x as f64, z as f64) {
            return Some("§cVocê chegou ao limite da arena.");
        }
        let near = |p: [f64; 3], r: f64| {
            let d = ((x as f64 - p[0].floor()).powi(2) + (z as f64 - p[2].floor()).powi(2)).sqrt();
            d <= r && (y as f64 - p[1]).abs() <= 6.0
        };
        if self.arena.generators.iter().any(|g| near(g.pos, if g.team.is_some() { 3.0 } else { 1.5 })) {
            return Some("§cVocê não pode construir perto de um gerador.");
        }
        if self.arena.shops.iter().any(|(_, s)| near(s.pos, 2.0)) {
            return Some("§cVocê não pode construir perto da loja.");
        }
        let feet = |s: &Spot| cell(s.pos);
        if self.arena.teams.iter().any(|t| [feet(&t.spawn), feet(&t.respawn)].iter().any(|f| x == f[0] && z == f[2] && (0..3).contains(&(y - f[1])))) {
            return Some("§cVocê não pode construir onde se ressurge.");
        }
        None
    }

    pub fn on_place(&mut self, player: &Player, block: &Block) -> bool {
        let Some(i) = self.find(player) else { return false };
        if self.phase != Phase::Running || self.members[i].life != Life::Alive {
            return false;
        }
        let at = [block.x, block.y, block.z];
        if let Some(why) = self.forbidden(at) {
            player.send_message(why);
            return false;
        }
        self.placed.insert(at, block.name.clone());
        if block.name == "minecraft:tnt" {
            self.tnt_placed.push((at, player.name.clone()));
            self.did(i, "item_tnt");
        }
        self.pads.remove(&at);
        if block.name == "minecraft:diamond_block" && player.held_item().is_some_and(|it| it.tag["bw"] == "launchpad") {
            self.pads.insert(at);
        }
        true
    }

    pub fn on_break(&mut self, player: &Player, block: &Block) -> bool {
        let Some(i) = self.find(player) else { return false };
        if self.phase != Phase::Running || self.members[i].life != Life::Alive {
            return false;
        }
        let at = [block.x, block.y, block.z];
        if block.name == "minecraft:bed" {
            self.break_bed(i, at);
            // the bed is taken out here, so that it drops nothing
            return false;
        }
        if self.placed.remove(&at).is_none() {
            player.send_actionbar("§cVocê só pode quebrar blocos colocados por jogadores.");
            return false;
        }
        self.pads.remove(&at);
        true
    }

    fn break_bed(&mut self, i: usize, at: [i32; 3]) {
        let owner = self.arena.teams.iter().position(|t| {
            let d: [i32; 3] = std::array::from_fn(|k| (t.bed[k] - at[k]).abs());
            d[1] <= 1 && d[0] + d[2] <= 1
        });
        let Some(team) = owner.filter(|t| self.teams[*t].bed) else { return };
        if team == self.members[i].team {
            self.members[i].player.send_message("§cEssa é a sua cama! Proteja-a.");
            return;
        }
        self.teams[team].bed = false;
        // the bed is gone when others hear about it: they are told how it lay
        let (mid, yaw) = self.bed_lay(team);
        self.remove_bed(team);
        self.news.push(("bed_broken", json!({
            "game": "bedwars", "player": self.members[i].player.name, "world": self.world.name, "pos": self.arena.teams[team].bed,
            "mid": mid, "yaw": yaw, "color": self.arena.teams[team].color.dye_number(),
        })));
        self.members[i].beds += 1;
        self.results.push((self.members[i].player.name.clone(), "beds"));
        if self.members[i].milk_until > self.now {
            self.did(i, "bed_break_with_milk");
        }
        let c = self.arena.teams[team].color;
        self.say(&format!("§f§lCAMA DESTRUÍDA! §r§7A cama do time {}{} §7foi destruída por {}§7!", c.code, c.name, self.label(i)));
        for m in &self.members {
            if m.team == team {
                m.player.send_title_timed("§c§lCAMA DESTRUÍDA!", "§fVocê não vai mais ressurgir!", 5, 60, 10);
            }
            m.player.play_sound("mob.ghast.charge", 1.0, 1.0);
        }
        self.drop_away();
        self.draw_board();
    }

    /// The middle of a bed, on the ground, and the way its head points.
    fn bed_lay(&self, team: usize) -> ([f64; 3], f32) {
        let [x, y, z] = self.arena.teams[team].bed;
        let found = [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().find_map(|(dx, dz)| {
            let block = self.world.block_state(x + dx, y, z + dz).filter(|b| b.starts_with("minecraft:bed["))?;
            let turn = block.split("direction=").nth(1)?.chars().next()?.to_digit(10)? as usize % 4;
            // south, west, north, east
            let (hx, hz) = [(0.0, 0.5), (-0.5, 0.0), (0.0, -0.5), (0.5, 0.0)][turn];
            let side = if block.contains("head_piece_bit=true") || block.contains("head_piece_bit=1") { -1.0 } else { 1.0 };
            Some(([f64::from(x + dx) + 0.5 + hx * side, f64::from(y), f64::from(z + dz) + 0.5 + hz * side], turn as f32 * 90.0))
        });
        found.unwrap_or(([f64::from(x) + 0.5, f64::from(y), f64::from(z) + 0.5], 0.0))
    }

    fn remove_bed(&self, team: usize) {
        let [x, y, z] = self.arena.teams[team].bed;
        for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
            if self.world.block(x + dx, y, z + dz).as_deref() == Some("minecraft:bed") {
                let _ = self.world.set_block(x + dx, y, z + dz, "minecraft:air");
            }
        }
    }

    /// A hit on a chest puts what is in the hand in it. False: the hit does not mine the block.
    pub fn on_punch(&mut self, player: &Player, block: &Block) -> bool {
        let Some(i) = self.find(player) else { return true };
        if self.phase != Phase::Running || self.members[i].life != Life::Alive {
            return false;
        }
        let ender = block.name == "minecraft:ender_chest";
        if !ender && block.name != "minecraft:chest" && block.name != "minecraft:trapped_chest" {
            return true;
        }
        let Some(held) = player.held_item().filter(|it| !stays(&it.id) && it.lock.is_none()) else { return true };
        let left = if ender { player.add_ender_item(&held) } else { self.world.add_to_container(block.x, block.y, block.z, &held) };
        if left == held.count {
            player.send_actionbar("§cEsse baú está cheio.");
            return false;
        }
        let slot = Slot::Main(player.info().map_or(0, |info| info.raw["held_slot"].as_u64().unwrap_or(0) as u32));
        let rest = (left > 0).then(|| held.clone().count(left));
        player.set_item(slot, rest.as_ref());
        player.play_sound("random.pop", 0.7, 1.2);
        false
    }

    /// A click on a block of the map. Doors, trapdoors, beds... stay as they are.
    pub fn on_interact(&mut self, player: &Player, block: &Block) -> bool {
        let Some(i) = self.find(player) else { return false };
        if self.phase != Phase::Running || self.members[i].life != Life::Alive {
            return false;
        }
        let kind = block.name.trim_start_matches("minecraft:");
        if kind == "bed" || ["door", "trapdoor", "fence_gate", "button", "lever"].iter().any(|k| kind.ends_with(k)) {
            // still possible to build against a bed
            return kind == "bed" && player.held_item().is_some() && player.info().is_some_and(|p| p.sneaking);
        }
        if kind == "chest" || kind == "trapped_chest" {
            let at = [block.x, block.y, block.z].map(f64::from);
            let near = |t: &usize| dist(self.arena.teams[*t].spawn.pos, at);
            let owner = (0..self.teams.len()).min_by(|a, b| near(a).total_cmp(&near(b))).unwrap_or(0);
            if owner != self.members[i].team && self.standing(owner) > 0 {
                player.send_message("§cVocê só pode abrir este baú depois de eliminar o time dono dele.");
                return false;
            }
        }
        true
    }

    // ---- damage

    fn recent_hitter(&self, i: usize) -> Option<usize> {
        let (name, at) = self.members[i].last_hit.as_ref()?;
        if at + HIT_MEMORY < self.now {
            return None;
        }
        self.members.iter().position(|m| m.player.name == *name && m.life != Life::Out)
    }

    pub fn on_damage(&mut self, e: &mut DamageEvent) {
        let Some(i) = self.find(&e.player) else { return };
        if self.phase != Phase::Running || self.members[i].life != Life::Alive {
            return e.cancel();
        }
        if e.cause == "void" {
            e.cancel();
            let killer = self.recent_hitter(i);
            return self.die(i, killer, "void");
        }
        let attacker = e.attacker.as_ref().and_then(|a| self.find(a)).filter(|a| *a != i);
        if let Some(a) = attacker {
            if self.members[a].team == self.members[i].team || self.members[a].life != Life::Alive {
                return e.cancel();
            }
            // whoever attacks gives the protection up
            self.members[a].safe_until = 0;
        }
        let m = &self.members[i];
        if m.safe_until > self.now || (e.cause == "fall" && m.no_fall_until > self.now) {
            return e.cancel();
        }
        if e.projectile.is_some() {
            let shield = self.teams[m.team].upgrades[shop::SHIELD] as f32;
            e.amount *= 1.0 - 0.25 * shield;
            e.final_amount *= 1.0 - 0.25 * shield;
        }
        if let Some(a) = attacker {
            self.members[i].last_hit = Some((self.members[a].player.name.clone(), self.now));
            if self.members[i].invisible_until > self.now {
                self.members[i].player.send_message("§cVocê apanhou e perdeu a invisibilidade.");
                self.reveal(i);
            }
        }
        if e.is_lethal() {
            e.cancel();
            let killer = attacker.or_else(|| self.recent_hitter(i));
            self.die(i, killer, &e.cause.clone());
        }
    }

    /// Damage dealt by the match itself.
    fn hurt(&mut self, i: usize, amount: f32, by: Option<usize>, cause: &str) {
        if self.members[i].safe_until > self.now && cause != "border" {
            return;
        }
        let player = self.members[i].player.clone();
        let Some(info) = player.info() else { return };
        if let Some(by) = by {
            self.members[i].last_hit = Some((self.members[by].player.name.clone(), self.now));
        }
        if amount >= info.health + info.absorption {
            let killer = by.or_else(|| self.recent_hitter(i));
            self.die(i, killer, cause);
        } else if cause == "sudden_death" || cause == "border" {
            player.set_health(info.health - amount);
        } else {
            player.damage(amount, by.map(|b| self.members[b].player.clone()).as_ref());
        }
    }

    fn reward(&mut self, killer: usize, victim: usize, last: bool) {
        let name = self.members[killer].player.name.clone();
        self.members[killer].kills += 1;
        self.results.push((name.clone(), "kills"));
        let fallen = &self.members[victim].player;
        if let Some(p) = fallen.info() {
            self.news.push(("slain", json!({"game": "bedwars", "player": name, "victim": fallen.name, "world": self.world.name, "pos": p.pos, "last": last})));
        }
        let has = |effect: &str| self.members[killer].player.info().is_some_and(|p| p.raw["effects"].to_string().contains(effect));
        let (jump, speed, hidden) = (has("jump_boost"), has("speed"), self.members[killer].invisible_until > self.now);
        for (yes, what) in [(jump, "kill_with_jump"), (speed, "kill_with_speed"), (hidden, "kill_with_invis"), (jump && last, "final_kill_with_jump")] {
            if yes {
                self.did(killer, what);
            }
        }
        if last {
            self.members[killer].finals += 1;
            self.results.push((name, "finals"));
        }
        let player = &self.members[killer].player;
        for r in Resource::ALL {
            let n = self.members[victim].player.count_item(r.item());
            if n > 0 {
                player.give_many(r.item(), n);
                player.send_message(&format!("{}+{n} {}", r.color(), r.name(n)));
            }
        }
        player.play_sound("random.orb", 1.0, 1.0);
    }

    pub fn kill(&mut self, player: &Player, cause: &str) {
        if let Some(i) = self.find(player) {
            let killer = self.recent_hitter(i);
            self.die(i, killer, cause);
        }
    }

    /// The player loses this life. Never through the server's own death: no screen, no drops.
    pub fn die(&mut self, i: usize, killer: Option<usize>, cause: &str) {
        if self.phase != Phase::Running || self.members[i].life != Life::Alive {
            return;
        }
        let team = self.members[i].team;
        let last = !self.teams[team].bed;
        let how = match (cause, killer.is_some()) {
            ("void", true) => "foi jogado no vazio por",
            ("void", false) => "caiu no vazio",
            ("explosion" | "tnt", true) => "foi explodido por",
            ("explosion" | "tnt", false) => "explodiu",
            ("projectile", true) => "foi flechado por",
            ("fall", true) => "foi derrubado por",
            ("fall", false) => "caiu de muito alto",
            ("fire" | "lava", false) => "queimou até a morte",
            (_, true) => "foi morto por",
            _ => "morreu",
        };
        let by = killer.map(|k| format!(" {}", self.label(k))).unwrap_or_default();
        self.say(&format!("{} §7{how}{by}§7.{}", self.label(i), if last { " §b§lABATE FINAL!" } else { "" }));
        if let Some(k) = killer {
            self.reward(k, i, last);
        }
        self.results.push((self.members[i].player.name.clone(), "deaths"));

        let m = &mut self.members[i];
        m.life = if last { Life::Out } else { Life::Respawning(RESPAWN_SECONDS) };
        m.last_hit = None;
        m.shop = None;
        m.tools = lower(m.tools);
        let player = m.player.clone();
        if let Some(info) = player.info() {
            self.world.sound_of(info.pos, "player", "fall.big");
        }
        self.wait_above(i);
        player.add_effect("blindness", 1, Some(2), false);
        if last {
            self.watch(i);
            player.send_title_timed("§c§lGAME OVER!", "§7Você foi eliminado.", 5, 60, 10);
            player.send_message("§7Sua cama foi destruída. Assista à partida ou use os itens para sair.");
            self.after_loss(team);
        } else {
            player.send_title_timed("§c§lVOCÊ MORREU!", &format!("§fRessurgindo em §e{RESPAWN_SECONDS}§f segundos..."), 0, 25, 0);
        }
        self.draw_board();
    }

    /// In the base, as nobody: flies, unseen, and nothing touches them. Not a spectator: the walls
    /// of the map still stop them and they have an inventory.
    fn wait_above(&self, i: usize) {
        let m = &self.members[i];
        let spot = self.arena.teams[m.team].respawn;
        fresh(&m.player);
        m.player.set(json!({"immobile": false}));
        m.player.teleport_to(&self.world, [spot.pos[0], spot.pos[1] + 1.0, spot.pos[2]], spot.yaw, spot.pitch);
        for other in self.members.iter().filter(|o| o.player != m.player) {
            other.player.show(&m.player, false);
        }
        haunt(&m.player);
    }

    /// The dead do not leave the arena.
    fn tick_dead(&mut self) {
        for m in self.members.iter().filter(|m| matches!(m.life, Life::Respawning(_) | Life::Out)) {
            let Some(info) = m.player.info() else { continue };
            if info.world == self.world.name && (info.pos[1] < self.arena.void_y || self.outside(info.pos[0], info.pos[2])) {
                let spot = self.arena.teams[m.team].respawn;
                m.player.teleport_to(&self.world, [spot.pos[0], spot.pos[1] + 1.0, spot.pos[2]], spot.yaw, spot.pitch);
                haunt(&m.player);
            }
        }
    }

    /// An eliminated player: flies, unseen, touches nothing.
    fn watch(&self, i: usize) {
        let player = &self.members[i].player;
        haunt(player);
        player.set_items(&[
            (Slot::Main(0), Some(&control("watch", "minecraft:compass", "§b§lTeleportar para Jogador"))),
            (Slot::Main(4), Some(&control("again", "minecraft:paper", "§a§lJogar Novamente"))),
            (Slot::Main(8), Some(&control("quit", "minecraft:bed", "§c§lVoltar ao Lobby"))),
        ]);
    }

    fn after_loss(&mut self, team: usize) {
        if self.phase != Phase::Running {
            return;
        }
        if self.standing(team) == 0 && self.teams[team].playing {
            let c = self.arena.teams[team].color;
            if std::mem::take(&mut self.teams[team].bed) {
                self.remove_bed(team);
            }
            self.say(&format!("§c§lTIME ELIMINADO! §r§7O time {}{} §7está fora.", c.code, c.name));
            self.sound("respawn_anchor.deplete", 1.0);
        }
        let alive: Vec<usize> = (0..self.teams.len()).filter(|t| self.standing(*t) > 0).collect();
        if alive.len() <= 1 && !(self.training && alive.len() == 1) {
            self.finish(alive.first().copied());
        }
    }

    /// The seconds left: whoever is standing still is told they are going back to the lobby.
    fn tell_next(&self, player: &Player, left: u32) {
        let here = player.info().is_some_and(|i| i.idle < self.idle);
        player.send_actionbar(&match (self.idle > 0.0, here) {
            (false, _) => format!("§fVoltando ao lobby em §e{left}s"),
            (_, true) => format!("§fPróxima partida em §a{left}s"),
            _ => format!("§cMexa-se para jogar a próxima: §e{left}s"),
        });
    }

    /// An eliminated team does not wait for the end of the match.
    fn tick_out(&mut self) {
        for i in 0..self.members.len() {
            if self.idle == 0.0 || self.members[i].life != Life::Out || self.members[i].out > WATCH_SECONDS || self.standing(self.members[i].team) > 0 {
                continue;
            }
            self.members[i].out += 1;
            match WATCH_SECONDS - self.members[i].out.min(WATCH_SECONDS) {
                0 if self.members[i].out == WATCH_SECONDS => self.leaving.push(self.members[i].player.clone()),
                0 => {}
                left => self.tell_next(&self.members[i].player, left),
            }
        }
    }

    fn finish(&mut self, winner: Option<usize>) {
        if self.phase != Phase::Running {
            return;
        }
        self.phase = Phase::Ending(ENDING_SECONDS);
        match winner {
            Some(t) => {
                let c = self.arena.teams[t].color;
                self.say(&format!("§6§lFIM DE JOGO! §r§eO time {}{} §evenceu a partida!", c.code, c.name));
            }
            None => self.say("§6§lFIM DE JOGO! §r§eA partida empatou."),
        }
        let mut best: Vec<(&str, u32)> = self.members.iter().map(|m| (m.shown.as_str(), m.kills)).filter(|b| b.1 > 0).collect();
        best.sort_by_key(|b| std::cmp::Reverse(b.1));
        for (place, (name, kills)) in best.iter().take(3).enumerate() {
            self.say(&format!("§e{}º §f{name} §7- §a{kills} abate{}", place + 1, plural(*kills)));
        }
        for i in 0..self.members.len() {
            let m = &self.members[i];
            let won = Some(m.team) == winner;
            if won {
                self.results.push((m.player.name.clone(), "wins"));
            }
            let title = match winner {
                Some(_) if won => "§a§lVITÓRIA",
                Some(_) => "§c§lDERROTA",
                None => "§e§lEMPATE",
            };
            m.player.close_windows();
            let about = winner.map_or("§7Ninguém venceu desta vez".into(), |t| format!("§fTime {}{}", self.arena.teams[t].color.code, self.arena.teams[t].color.name));
            m.player.send_title_timed(title, &about, 5, 80, 20);
            m.player.play_sound(if won { "random.levelup" } else { "beacon.deactivate" }, if won { 0.92 } else { 0.7 }, 1.0);
            m.player.clear_inventory();
            if let Life::Respawning(_) = m.life {
                let spot = self.arena.teams[m.team].respawn;
                m.player.teleport_to(&self.world, spot.pos, spot.yaw, spot.pitch);
            }
            self.watch(i);
            self.members[i].shop = None;
        }
        self.draw_board();
    }

    // ---- chat

    /// `name`: how the name shows in the chat (group, clan...).
    pub fn chat(&self, player: &Player, name: &str, message: &str) {
        let Some(i) = self.find(player) else { return };
        let (me, c) = (&self.members[i], self.color(i));
        let out = self.phase == Phase::Running && me.life == Life::Out;
        let global = message.starts_with('!') || self.arena.mode == Mode::Solo || self.phase != Phase::Running;
        let text = message.strip_prefix('!').unwrap_or(message).trim();
        if text.is_empty() {
            return;
        }
        let tag = match (out, global) {
            (true, _) => "§8[Espectador]".to_string(),
            (_, true) => format!("{}[{}]", c.code, c.name),
            _ => format!("{}[Time]", c.code),
        };
        for m in &self.members {
            if (out && m.life == Life::Out) || (!out && (global || m.team == me.team)) {
                m.player.send_message(&format!("{tag} §f{name}§7: §f{text}"));
            }
        }
    }

    // ---- shop

    pub fn click_npc(&mut self, player: &Player, npc: Entity) {
        let Some((_, upgrades)) = self.npcs.iter().find(|(e, _)| *e == npc).copied() else { return };
        let Some(i) = self.find(player) else { return };
        if self.phase == Phase::Running && self.members[i].life == Life::Alive && self.is_shop(npc) {
            self.open_shop(i, if upgrades { None } else { Some(0) });
        }
    }

    /// The blocks over the generators are entities too, but sell nothing.
    fn is_shop(&self, npc: Entity) -> bool {
        self.npcs.iter().position(|(e, _)| *e == npc).is_some_and(|n| n < self.arena.shops.len())
    }

    pub fn open_shop_for(&mut self, player: &Player, upgrades: bool) {
        if let Some(i) = self.find(player).filter(|i| self.phase == Phase::Running && self.members[*i].life == Life::Alive) {
            self.open_shop(i, if upgrades { None } else { Some(0) });
        }
    }

    fn open_shop(&mut self, i: usize, category: Option<usize>) {
        self.members[i].player.sound_effect("click");
        let slots = self.shop_slots(i, category);
        let title = if category.is_some() { "§8Loja de Itens" } else { "§8Upgrades" };
        let mut menu = Menu::new("shop", title, MenuSize::DoubleChest);
        for (slot, _, item) in &slots {
            menu.set(*slot, item.clone());
        }
        self.members[i].player.open_menu(&menu);
        self.members[i].shop = Some((category, slots));
    }

    pub fn close_shop(&mut self, player: &Player) {
        if let Some(i) = self.find(player) {
            let m = &mut self.members[i];
            m.shop = None;
            (m.favorites.editing, m.favorites.pending) = (false, None);
        }
    }

    fn buyer(&self, i: usize) -> Buyer {
        let m = &self.members[i];
        Buyer { wallet: Resource::ALL.map(|r| m.player.count_item(r.item())), armor: m.armor, tools: m.tools }
    }

    fn shop_slots(&self, i: usize, category: Option<usize>) -> shop::Slots {
        let team = &self.teams[self.members[i].team];
        match category {
            Some(c) => shop::item_shop(c, &self.color(i), &self.buyer(i), &self.members[i].favorites),
            None => shop::upgrade_shop(&team.upgrades, &team.traps, &self.buyer(i)),
        }
    }

    fn redraw_shop(&mut self, i: usize, category: Option<usize>) {
        let new = self.shop_slots(i, category);
        let m = &mut self.members[i];
        let Some((_, old)) = m.shop.take() else { return };
        shop::redraw(&m.player, &old, &new);
        m.shop = Some((category, new));
    }

    pub fn on_click(&mut self, player: &Player, slot: u32) {
        let Some(i) = self.find(player) else { return };
        if self.phase != Phase::Running || self.members[i].life != Life::Alive {
            return player.close_menu();
        }
        let Some((mut category, slots)) = self.members[i].shop.clone() else { return };
        let Some(click) = slots.iter().find(|(n, _, _)| *n == slot).and_then(|(_, c, _)| *c) else { return };
        let silent = match click {
            Click::Category(c) => {
                category = Some(c);
                true
            }
            _ => {
                let m = &mut self.members[i];
                match m.favorites.click(&m.player, category, slot, click) {
                    Some(page) => {
                        category = page;
                        true
                    }
                    None => false,
                }
            }
        };
        if silent {
            player.play_sound("random.click", 0.5, 1.2);
            return self.redraw_shop(i, category);
        }
        let done = match click {
            Click::Buy(product) => self.buy(i, &product),
            Click::Upgrade(u) => self.buy_upgrade(i, u),
            Click::Trap(t) => self.buy_trap(i, t),
            _ => return,
        };
        match done {
            Err(why) => {
                let why = format!("§c{why}");
                if self.shop_says(i, &why) {
                    player.send_message(&why);
                    player.sound_effect("door_bump");
                }
            }
            Ok(()) if matches!(click, Click::Upgrade(_)) => player.sound_event("levelup", LEVEL * 2),
            Ok(()) => {
                let text = match click {
                    Click::Buy(p) if matches!(p.goods, Goods::Armor(_)) => "§aArmadura permanente melhorada.",
                    Click::Buy(p) if matches!(p.goods, Goods::Tool(_)) => "§aFerramenta melhorada.",
                    _ => "§aCompra realizada.",
                };
                if self.shop_says(i, text) {
                    if matches!(click, Click::Buy(_)) {
                        player.send_message(text);
                    }
                    player.sound_effect("orb");
                }
            }
        }
        self.redraw_shop(i, category);
        // teammates looking at the same upgrades see them change
        if category.is_none() {
            for j in 0..self.members.len() {
                if j != i && self.members[j].team == self.members[i].team && matches!(self.members[j].shop, Some((None, _))) {
                    self.redraw_shop(j, None);
                }
            }
        }
    }

    /// Whether to tell the player this now: who clicks many times a second buys with each click, but
    /// does not need the same message and sound for all of them.
    fn shop_says(&mut self, i: usize, text: &str) -> bool {
        let m = &mut self.members[i];
        let again = m.shop_said.as_ref().is_some_and(|(at, said)| said == text && self.now < at + SAME_MESSAGE);
        if !again {
            m.shop_said = Some((self.now, text.to_string()));
        }
        !again
    }

    fn pay(&self, i: usize, prices: &[shop::Price]) -> Result<(), String> {
        let buyer = self.buyer(i);
        if let Some((n, r)) = prices.iter().find(|p| !buyer.can_pay(**p)) {
            let missing = n - buyer.wallet[*r as usize];
            return Err(format!("Faltam {}{missing} {}§c.", r.color(), r.name(missing)));
        }
        for (n, r) in prices {
            self.members[i].player.take_item(r.item(), *n);
        }
        Ok(())
    }

    fn buy(&mut self, i: usize, product: &Product) -> Result<(), String> {
        let buyer = self.buyer(i);
        let price = product.price_for(&buyer).ok_or("Você já tem isso, ou melhor.")?;
        let player = self.members[i].player.clone();
        let find = |test: &dyn Fn(&str) -> bool| player.items().iter().position(|it| it.as_ref().is_some_and(|it| test(&it.id)));
        match product.goods {
            Goods::Armor(tier) => {
                self.pay(i, &[price])?;
                self.members[i].armor = tier;
                self.dress(i);
            }
            Goods::Tool(tool) => {
                let old = find(&|id| id.ends_with(if tool == Tool::Pickaxe { "_pickaxe" } else { "_axe" }));
                let free = player.items().iter().position(Option::is_none);
                let slot = old.or(free).ok_or("Seu inventário está cheio.")?;
                self.pay(i, &[price])?;
                let tier = self.members[i].tools[tool as usize] + 1;
                self.members[i].tools[tool as usize] = tier;
                player.set_item(Slot::Main(slot as u32), Some(&shop::tool_item(tool, tier)));
            }
            Goods::Sword(id) => {
                let best = player.items().iter().flatten().map(|it| shop::sword_tier(&it.id)).max().unwrap_or(0);
                if best >= shop::sword_tier(id) {
                    return Err("Você já tem uma espada igual ou melhor.".into());
                }
                let old = find(&|id| shop::sword_tier(id) > 0);
                let free = player.items().iter().position(Option::is_none);
                let slot = old.or(free).ok_or("Seu inventário está cheio.")?;
                self.pay(i, &[price])?;
                player.set_item(Slot::Main(slot as u32), Some(&self.sword(i, id)));
            }
            _ => {
                let item = product.item(&self.color(i), &buyer);
                self.pay(i, &[price])?;
                let left = player.add_item(&item);
                if left == item.count {
                    player.give_many(price.1.item(), price.0);
                    return Err("Seu inventário está cheio.".into());
                }
                if left > 0 {
                    player.give(&item.count(left));
                }
            }
        }
        Ok(())
    }

    fn buy_upgrade(&mut self, i: usize, u: usize) -> Result<(), String> {
        let team = self.members[i].team;
        let upgrade = &shop::UPGRADES[u];
        let (name, prices) = upgrade.levels.get(self.teams[team].upgrades[u] as usize).ok_or("Essa melhoria já está no máximo.")?;
        self.pay(i, prices)?;
        self.teams[team].upgrades[u] += 1;
        self.did(i, "upgrade_any");
        match u {
            shop::FORGE => self.did(i, "upgrade_forge"),
            shop::PROTECTION => self.did(i, "upgrade_protection"),
            _ => {}
        }
        if shop::UPGRADES.iter().zip(&self.teams[team].upgrades).all(|(all, have)| *have as usize >= all.levels.len()) {
            self.did(i, "upgrade_all_match");
        }
        let label = self.label(i);
        for m in self.team_members(team) {
            m.player.send_message(&format!("{label} §acomprou §6{name} §apara o time."));
        }
        let level = self.teams[team].upgrades[u] as u32;
        for j in 0..self.members.len() {
            if self.members[j].team != team || self.members[j].life != Life::Alive {
                continue;
            }
            let player = self.members[j].player.clone();
            match u {
                shop::PROTECTION | shop::FEATHER => self.dress(j),
                shop::HASTE => player.add_effect("haste", level, Some(15), false),
                shop::REGENERATION => player.add_effect("regeneration", 1, Some(15), false),
                shop::SHARPNESS => {
                    for (slot, it) in player.items().iter().enumerate() {
                        if let Some(it) = it.as_ref().filter(|it| shop::sword_tier(&it.id) > 0) {
                            player.set_item(Slot::Main(slot as u32), Some(&self.sword(j, &it.id)));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn buy_trap(&mut self, i: usize, trap: usize) -> Result<(), String> {
        let team = self.members[i].team;
        let traps = &self.teams[team].traps;
        if traps.contains(&trap) {
            return Err("Essa armadilha já está na fila.".into());
        }
        if traps.len() >= shop::MAX_TRAPS {
            return Err("A fila de armadilhas está cheia.".into());
        }
        self.pay(i, &[shop::TRAP_PRICE])?;
        self.teams[team].traps.push(trap);
        self.did(i, "buy_trap");
        let label = self.label(i);
        for m in self.team_members(team) {
            m.player.send_message(&format!("{label} §aarmou §6{}§a.", shop::TRAPS[trap].name));
        }
        Ok(())
    }

    // ---- special items

    /// A special item was used; `key` is what [`shop`] wrote in its tag.
    pub fn use_special(&mut self, player: &Player, key: &str) {
        let Some(i) = self.find(player) else { return };
        if self.phase != Phase::Running || self.members[i].life != Life::Alive {
            return;
        }
        let (key, rest) = match key {
            "fireball" => ("fireball", FIREBALL_REST / SECOND),
            "bridge_egg" => ("bridge_egg", 1),
            "slingshot" => ("slingshot", 5),
            "phantom" => ("phantom", 10),
            "tracker" => ("tracker", 1),
            _ => return,
        };
        let ready = self.members[i].ready_at.get(key).copied().unwrap_or(0);
        if ready > self.now {
            if rest > 3 {
                player.send_actionbar(&format!("§cEspere §e{}s §cpara usar de novo.", (ready - self.now).div_ceil(SECOND)));
            }
            return;
        }
        let Some(info) = player.info() else { return };
        self.members[i].ready_at.insert(key, self.now + rest * SECOND);
        let dir = look(info.yaw, info.pitch);
        match key {
            "fireball" => {
                player.shoot_with_gravity("fireball", 1.5, 0.002);
                self.members[i].no_fall_until = self.now + 5 * SECOND;
                self.members[i].safe_until = 0;
            }
            "bridge_egg" => {
                let Some(entity) = player.shoot_with_gravity("egg", 1.5, 0.005) else { return };
                let cross = info.pitch.abs() >= 80.0;
                self.eggs.push(Egg { entity, owner: player.name.clone(), start: info.pos, last: info.pos, cross, path: Vec::new(), placed: 0 });
            }
            "slingshot" => {
                let up = dir[1].max(0.4);
                let len = (dir[0].powi(2) + up * up + dir[2].powi(2)).sqrt();
                player.launch([dir[0] / len * 1.7, up / len * 1.7, dir[2] / len * 1.7], 100);
                self.members[i].no_fall_until = self.now + 5 * SECOND;
                self.world.sound_effect(info.pos, "blaze_shoot");
            }
            "phantom" => {
                player.set(json!({"may_fly": true, "flying": true}));
                self.members[i].fly_until = self.now + 3 * SECOND;
                player.send_message("§6Phantom §f» §bVoando por §e3 segundos§b!");
            }
            _ => {
                self.did(i, "item_tracker");
                return self.track(i, &info);
            }
        }
        self.did(i, &format!("item_{key}"));
        use_one(player);
    }

    /// Says where the nearest enemy is.
    fn track(&self, i: usize, me: &PlayerInfo) {
        let foes = self.members.iter().filter(|m| m.team != self.members[i].team && m.life == Life::Alive);
        let near = foes.filter_map(|m| Some((m, m.player.info()?))).min_by(|a, b| dist(a.1.pos, me.pos).total_cmp(&dist(b.1.pos, me.pos)));
        let player = &self.members[i].player;
        let Some((foe, at)) = near else { return player.send_actionbar("§cNenhum inimigo por perto.") };
        let angle = (-(at.pos[0] - me.pos[0])).atan2(at.pos[2] - me.pos[2]).to_degrees() as f32;
        let turn = (angle - me.yaw).rem_euclid(360.0);
        let arrow = ["⬆", "⬈", "➡", "⬊", "⬇", "⬋", "⬅", "⬉"][((turn + 22.5) / 45.0) as usize % 8];
        let c = self.arena.teams[foe.team].color;
        player.send_actionbar(&format!("{}{} §e{arrow} §f{} blocos", c.code, foe.shown, dist(at.pos, me.pos) as u32));
    }

    /// A special drink was finished. True when it was one of ours.
    pub fn drink(&mut self, player: &Player, key: &str) -> bool {
        let Some(i) = self.find(player).filter(|i| self.members[*i].life == Life::Alive) else { return true };
        match key {
            "speed" => player.add_effect("speed", 2, Some(45), false),
            "jump" => player.add_effect("jump_boost", 5, Some(45), false),
            "invisibility" => {
                player.add_effect("invisibility", 1, Some(30), false);
                self.members[i].invisible_until = self.now + 30 * SECOND;
                self.dress(i);
            }
            "magic_milk" => {
                self.members[i].milk_until = self.now + 30 * SECOND;
                player.send_message("§aAs armadilhas não vão perceber você por 30 segundos.");
            }
            "checkpoint" => {
                let spot = self.arena.teams[self.members[i].team].respawn;
                player.teleport_to(&self.world, spot.pos, spot.yaw, spot.pitch);
                self.world.sound_effect(spot.pos, "enderman_teleport");
            }
            _ => return false,
        }
        self.did(i, match key {
            "magic_milk" => "item_milk",
            "checkpoint" => "item_checkpoint",
            "speed" => "item_speed_potion",
            _ => "item_potion",
        });
        use_one(player);
        true
    }

    fn tick_pads(&mut self) {
        if self.pads.is_empty() {
            return;
        }
        for i in 0..self.members.len() {
            if self.members[i].life != Life::Alive || self.members[i].ready_at.get("pad").is_some_and(|t| *t > self.now) {
                continue;
            }
            let Some(info) = self.members[i].player.info() else { continue };
            let [x, y, z] = cell(info.pos);
            if !self.pads.contains(&[x, y - 1, z]) {
                continue;
            }
            let flat = look(info.yaw, 0.0);
            self.members[i].player.launch([flat[0] * 1.6, 1.3, flat[2] * 1.6], 100);
            self.did(i, "item_launchpad");
            self.members[i].no_fall_until = self.now + 5 * SECOND;
            self.members[i].ready_at.insert("pad", self.now + 30);
            self.world.sound_effect(info.pos, "blaze_shoot");
        }
    }

    // ---- TNT and explosions

    fn tick_tnt(&mut self) {
        for (at, owner) in std::mem::take(&mut self.tnt_placed) {
            if self.world.block(at[0], at[1], at[2]).as_deref() != Some("minecraft:tnt") {
                continue;
            }
            self.placed.remove(&at);
            let _ = self.world.set_block(at[0], at[1], at[2], "minecraft:air");
            let pos = [at[0] as f64 + 0.5, at[1] as f64, at[2] as f64 + 0.5];
            let tnt = Entity::of_type("minecraft:tnt").fuse(TNT_FUSE as u32).name("§c3.0").spawn(&self.world, pos);
            if let Ok(entity) = tnt {
                self.world.sound_effect(pos, "fuse");
                self.tnts.push(Tnt { entity, pos, fall: 0.0, at: self.now + TNT_FUSE, owner });
            }
        }
        for mut t in std::mem::take(&mut self.tnts) {
            if t.at <= self.now {
                t.entity.remove();
                let owner = self.members.iter().position(|m| m.player.name == t.owner);
                let middle = [t.pos[0], t.pos[1] + 0.49, t.pos[2]];
                self.blast(middle);
                self.push_from_tnt(middle, owner);
                continue;
            }
            // it falls like the real one
            let below = cell([t.pos[0], t.pos[1] - 0.05, t.pos[2]]);
            if self.world.block(below[0], below[1], below[2]).is_none_or(|b| b == "minecraft:air") {
                t.fall = (t.fall + 0.16).min(1.5);
                let floor = below[1] as f64;
                t.pos[1] = (t.pos[1] - t.fall).max(floor);
                t.entity.move_to(t.pos, 0.0, 0.0);
            } else {
                t.fall = 0.0;
            }
            t.entity.set_name(&format!("§c{:.1}", (t.at - self.now) as f64 / SECOND as f64));
            self.tnts.push(t);
        }
    }

    /// Enemies are hurt and pushed; the owner's side only flies, where it looks.
    fn push_from_tnt(&mut self, at: [f64; 3], owner: Option<usize>) {
        const RADIUS: f64 = 5.0;
        for i in 0..self.members.len() {
            if self.phase != Phase::Running || self.members[i].life != Life::Alive {
                continue;
            }
            let Some(info) = self.members[i].player.info() else { continue };
            let d = dist(info.pos, at);
            if d > BLAST_REACH {
                continue;
            }
            // its own push, and then the one of the explosion
            let mut push = [0.0; 3];
            if d <= RADIUS && owner.is_some_and(|o| self.members[o].team == self.members[i].team) {
                let flat = look(info.yaw, 0.0);
                push = [flat[0] * 1.6, 0.55, flat[2] * 1.6];
            } else if d <= RADIUS && owner.is_some() {
                let near = 1.0 - d / RADIUS;
                self.hurt(i, (7.0 * near) as f32, owner, "tnt");
                let out = away(at, info.pos).map(|c| c * 1.2 * near);
                push = [out[0], out[1].max(0.3), out[2]];
            }
            if self.members[i].life == Life::Alive {
                let safe = self.members[i].safe_until > self.now;
                self.throw(i, self.blast_push(at, info.pos, push, !safe));
            }
        }
    }

    /// True when the projectile was one of the match's own: it does nothing else.
    pub fn on_hit(&mut self, e: &ProjectileHitEvent) -> bool {
        if let Some(n) = self.eggs.iter().position(|egg| egg.entity == e.entity) {
            let mut egg = self.eggs.remove(n);
            self.lay(&mut egg, None);
            return true;
        }
        if e.projectile != "fireball" || self.phase != Phase::Running {
            return false;
        }
        self.blast(e.pos);
        let shooter = self.find(&e.player);
        for i in 0..self.members.len() {
            if self.members[i].life != Life::Alive {
                continue;
            }
            let Some(info) = self.members[i].player.info() else { continue };
            let d = dist(info.pos, e.pos);
            if d > BLAST_REACH {
                continue;
            }
            let safe = self.members[i].safe_until > self.now;
            // the explosion pushes first, and the fireball on top of it
            let mut push = self.blast_push(e.pos, info.pos, [0.0; 3], !safe);
            if Some(i) == shooter {
                // the fireball jump: along the way it was shot
                if d <= FIREBALL_RADIUS {
                    let flat = (e.motion[0].powi(2) + e.motion[2].powi(2)).sqrt();
                    let aim = if flat < 0.0002 { [0.0, 1.0] } else { [e.motion[0] / flat, e.motion[2] / flat] };
                    push = [push[0] + aim[0] * 1.95, push[1] + 0.55, push[2] + aim[1] * 1.95];
                }
                self.throw(i, push);
                continue;
            }
            if d <= FIREBALL_RADIUS {
                let out = away(e.pos, info.pos).map(|c| c * 1.5 * (1.0 - d / FIREBALL_RADIUS));
                push = [push[0] + out[0], push[1] + out[1].max(0.3), push[2] + out[2]];
            }
            self.throw(i, push);
            if shooter.is_some_and(|s| self.members[s].team != self.members[i].team) {
                self.members[i].last_hit = Some((e.player.name.clone(), self.now));
            }
        }
        true
    }

    /// How an explosion of force 4 throws someone who was going to move `before`: the hit (0.4 away
    /// and up, halving what they had) and then the blast, less with distance and behind blocks.
    fn blast_push(&self, at: [f64; 3], feet: [f64; 3], before: [f64; 3], hit: bool) -> [f64; 3] {
        let d = dist(feet, at);
        let mut push = before;
        let (x, z) = (feet[0] - at[0], feet[2] - at[2]);
        let flat = (x * x + z * z).sqrt();
        if hit && flat > 0.0 {
            push = [push[0] / 2.0 + x / flat * 0.4, (push[1] / 2.0 + 0.4).min(0.4), push[2] / 2.0 + z / flat * 0.4];
        }
        let force = (1.0 - d / BLAST_REACH).max(0.0) * self.exposure(at, feet);
        let out = away(at, feet);
        std::array::from_fn(|k| push[k] + out[k] * force)
    }

    /// How much of a player an explosion sees, 0 to 1.
    fn exposure(&self, at: [f64; 3], feet: [f64; 3]) -> f64 {
        let mut known: HashMap<[i32; 3], bool> = HashMap::new();
        let points = [0.1, 0.6, 1.2, 1.7].map(|up| [feet[0], feet[1] + up, feet[2]]);
        let seen = points.iter().filter(|p| {
            let steps = (dist(at, **p) / 0.3).ceil().max(1.0) as u32;
            (0..steps).all(|s| {
                let here = cell(std::array::from_fn(|k| at[k] + (p[k] - at[k]) * s as f64 / steps as f64));
                !*known.entry(here).or_insert_with(|| self.world.block(here[0], here[1], here[2]).is_some_and(|n| strength(&n) > 0.0))
            })
        });
        seen.count() as f64 / points.len() as f64
    }

    /// Throws a player, keeping what is left of their protection against falls.
    fn throw(&self, i: usize, push: [f64; 3]) {
        let m = &self.members[i];
        m.player.launch(push, m.no_fall_until.saturating_sub(self.now) as u32);
    }

    /// Breaks the blocks players put around `at`. The map, glass and what is behind it stay.
    fn blast(&mut self, at: [f64; 3]) {
        const POWER: f64 = 4.0;
        self.world.explode(at, &Explosion { power: POWER as f32, breaks_blocks: false, damage: 0.0, knockback: 0.0, drops: Some(0.0), ..Explosion::default() });
        let mut known: HashMap<[i32; 3], f64> = HashMap::new();
        let mut gone = Vec::new();
        for (block, name) in &self.placed {
            let middle = block.map(|c| c as f64 + 0.5);
            let d = dist(middle, at);
            if d > POWER * 1.8 || strength(name) >= 1000.0 {
                continue;
            }
            // walk there losing force in what is on the way
            let steps = (d / 0.3).ceil().max(1.0);
            let (mut force, mut reached) = (POWER, false);
            for s in 0..=steps as u32 {
                let here = cell(std::array::from_fn(|k| at[k] + (middle[k] - at[k]) * s as f64 / steps));
                let resist = *known.entry(here).or_insert_with(|| {
                    let name = self.placed.get(&here).cloned().or_else(|| self.world.block(here[0], here[1], here[2]));
                    name.map_or(0.0, |n| strength(&n))
                });
                if resist > 0.0 || here == *block {
                    force -= (resist / 5.0 + 0.3) * 0.3;
                }
                if force <= 0.0 {
                    break;
                }
                if here == *block {
                    reached = true;
                    break;
                }
                force -= 0.225;
            }
            if reached {
                gone.push(*block);
            }
        }
        for b in gone {
            let name = self.placed.remove(&b);
            self.pads.remove(&b);
            let _ = self.world.set_block(b[0], b[1], b[2], "minecraft:air");
            if name.as_deref() == Some("minecraft:tnt") {
                // one TNT lights the next; it is put back and picked up by the next tick
                let _ = self.world.set_block(b[0], b[1], b[2], "minecraft:tnt");
                self.tnt_placed.push((b, String::new()));
            }
        }
    }

    // ---- bridge egg

    fn tick_eggs(&mut self) {
        for mut egg in std::mem::take(&mut self.eggs) {
            let Some((_, pos)) = egg.entity.position() else {
                self.lay(&mut egg, None);
                continue;
            };
            // the egg leaves from the eyes, the bridge from the feet
            let pos = [pos[0], pos[1] - 1.62, pos[2]];
            let steps = (dist(egg.last, pos) * 4.0).ceil().max(1.0) as u32;
            for s in 0..steps {
                let c = cell(std::array::from_fn(|k| egg.last[k] + (pos[k] - egg.last[k]) * s as f64 / steps as f64));
                if !egg.path.contains(&c) && dist(c.map(f64::from), egg.start) <= EGG_REACH {
                    egg.path.push(c);
                }
            }
            egg.last = pos;
            self.lay(&mut egg, Some(pos));
            if egg.placed >= EGG_BLOCKS || dist(pos, egg.start) > EGG_REACH {
                egg.entity.remove();
            } else {
                self.eggs.push(egg);
            }
        }
    }

    /// Puts the blocks the egg already left behind (all of them when it is gone).
    fn lay(&mut self, egg: &mut Egg, now_at: Option<[f64; 3]>) {
        let Some(owner) = self.members.iter().find(|m| m.player.name == egg.owner) else { return };
        let (team, wool) = (owner.team, self.arena.teams[owner.team].color.block("wool"));
        let far = |c: &[i32; 3]| now_at.is_none_or(|p| dist(c.map(|v| v as f64 + 0.5), p) >= 3.0);
        let ready: Vec<[i32; 3]> = egg.path.iter().filter(|c| far(c)).copied().collect();
        egg.path.retain(|c| !ready.contains(c));
        let around: &[(i32, i32)] = if egg.cross { &[(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] } else { &[(0, 0)] };
        for c in ready {
            for (dx, dz) in around {
                let at = [c[0] + dx, c[1], c[2] + dz];
                if egg.placed >= EGG_BLOCKS || self.forbidden(at).is_some() {
                    continue;
                }
                if self.world.block(at[0], at[1], at[2]).as_deref() == Some("minecraft:air") && self.world.set_block(at[0], at[1], at[2], &wool).is_ok() {
                    self.placed.insert(at, wool.clone());
                    egg.placed += 1;
                    if egg.placed % 4 == 1 {
                        for m in self.team_members(team) {
                            m.player.play_sound("random.pop", 0.3, 1.0);
                        }
                    }
                }
            }
        }
    }

    // ---- watching

    pub fn is_out(&self, player: &Player) -> bool {
        self.phase != Phase::Running || self.find(player).is_none_or(|i| self.members[i].life == Life::Out)
    }

    /// Names of who can be watched, coloured.
    pub fn alive_names(&self) -> Vec<(Player, String)> {
        (0..self.members.len()).filter(|i| self.members[*i].life == Life::Alive).map(|i| (self.members[i].player.clone(), self.label(i))).collect()
    }

    pub fn may_drop(&self, player: &Player, item: &str) -> bool {
        let alive = self.phase == Phase::Running && self.find(player).is_some_and(|i| self.members[i].life == Life::Alive);
        // gear that comes back on its own stays with who has it
        alive && item != "minecraft:wooden_sword" && !is_tool(item)
    }

    /// Sets the clock (operators, to try the late events).
    pub fn skip_to(&mut self, second: u32) {
        self.clock = self.clock.max(second as u64 * SECOND);
    }
}

fn is_tool(item: &str) -> bool {
    item.ends_with("_pickaxe") || item.ends_with("_axe")
}

/// What a hit on a chest does not put in it.
fn stays(item: &str) -> bool {
    item.ends_with("_sword") || is_tool(item)
}

/// How hard a block is to blow up (hardness x 5; endless for what never breaks).
fn strength(block: &str) -> f64 {
    let kind = block.trim_start_matches("minecraft:");
    match kind {
        "air" => 0.0,
        "ladder" => 2.0,
        "slime" => 0.1,
        "sponge" | "wet_sponge" => 3.0,
        "end_stone" => 45.0,
        "oak_planks" => 15.0,
        "obsidian" | "bedrock" | "water" | "flowing_water" => 5000.0,
        k if k.ends_with("stained_glass") => 5000.0,
        k if k.contains("sandstone") || k.ends_with("wool") => 4.0,
        _ => 30.0,
    }
}

/// Axe and pickaxe go back one step, never below the first.
fn lower(tools: [u8; 2]) -> [u8; 2] {
    tools.map(|t| if t > 1 { t - 1 } else { t })
}

/// A player with nothing on: no items, effects, flight or fire, and full health.
pub fn fresh(player: &Player) {
    player.close_windows();
    player.clear_inventory();
    player.clear_effects();
    player.set(json!({
        "max_health": 20, "health": 20, "absorption": 0, "hunger": 20, "fire_ticks": 0, "invisible": false,
        "flying": false, "may_fly": false, "xp_level": 0, "ghost": false,
    }));
}

/// Someone out of the match for a while or for good: plays as in survival, but flies, unseen, and
/// is in nobody's way.
fn haunt(player: &Player) {
    player.set_gamemode(GameMode::Survival);
    player.set(json!({"ghost": true, "may_fly": true, "flying": true, "invisible": true, "immobile": false}));
}

thread_local! {
    /// `icons` of the config: another item for each of these ({"leave": "mymod:door"})
    pub static ICONS: RefCell<Value> = const { RefCell::new(Value::Null) };
}

/// An item that does something instead of being an item.
pub fn control(key: &str, id: &str, name: &str) -> Item {
    let id = ICONS.with_borrow(|v| v[key].as_str().unwrap_or(id).to_string());
    Item::new(&id).name(&format!("§r{name}")).lore(&["§7Use para escolher"]).lock(ItemLock::Slot).tag(json!({"bw": key}))
}

/// Takes one of the item in hand.
fn use_one(player: &Player) {
    let (Some(held), Some(info)) = (player.held_item(), player.info()) else { return };
    let slot = Slot::Main(info.raw["held_slot"].as_u64().unwrap_or(0) as u32);
    if held.count <= 1 {
        player.set_item(slot, None);
    } else {
        let n = held.count - 1;
        player.set_item(slot, Some(&held.count(n)));
    }
}

fn look(yaw: f32, pitch: f32) -> [f64; 3] {
    let (y, p) = ((yaw as f64).to_radians(), (pitch as f64).to_radians());
    [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]
}

fn away(from: [f64; 3], to: [f64; 3]) -> [f64; 3] {
    let d = dist(from, to);
    if d < 0.01 { [0.0, 1.0, 0.0] } else { std::array::from_fn(|k| (to[k] - from[k]) / d) }
}

fn plural(n: u32) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn roman(n: u8) -> &'static str {
    ["", "I", "II", "III"][n.min(3) as usize]
}

/// More than one stack at a time.
trait GiveMany {
    fn give_many(&self, id: &str, n: u32);
}

impl GiveMany for Player {
    fn give_many(&self, id: &str, mut n: u32) {
        while n > 0 {
            let some = n.min(64);
            self.give(&Item::new(id).count(some));
            n -= some;
        }
    }
}

/// The blocks of a "design:" cage and where each goes, from the feet of the player: a whole floor,
/// pillars in the corners, glass and then panes between them, a roof of stairs and slabs.
fn design(kind: &str) -> Option<Vec<([i32; 3], String)>> {
    let parts: Vec<&str> = kind.strip_prefix("design:")?.split(',').collect();
    let &[floor, pillar, wall, pane, slab, stairs, roof] = parts.as_slice() else {
        log(&format!("cage {kind}: seven blocks are needed"));
        return Some(Vec::new());
    };
    let mut out = Vec::new();
    for y in -1..=2 {
        for (x, z) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))) {
            let block = match (y, x * x + z * z) {
                (-1, _) => floor,
                (2, 0) => roof,
                (2, 1) => slab,
                (2, _) => stairs,
                (_, 0) => continue, // where the player is
                (0, 1) => wall,
                (_, 1) => pane,
                _ => pillar,
            };
            out.push(([x, y, z], block.into()));
        }
    }
    Some(out)
}

fn moved(at: Spot, by: [i32; 3]) -> [i32; 3] {
    let c = cell(at.pos);
    std::array::from_fn(|i| c[i] + by[i])
}
