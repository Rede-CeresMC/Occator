//! Practice for Occator, made only with the plugin API: FFA per mode, duels by queue or challenge,
//! ELO, combat tag, sidebar and ranking.

mod mode;
mod stats;

use ceres_plugin::*;
use mode::{FLOOR, Mode, Win, build_arena, fresh};
use stats::Stats;
use std::collections::HashMap;

/// ticks between two passes of the clock
const STEP: u64 = 5;
const SECOND: u64 = 20;
const COMBAT: u64 = 10 * SECOND;
const PROTECTION: u64 = 3 * SECOND;
const PEARL_WAIT: u32 = 15 * 20;
const FFA_HALF: i32 = 32;
const DUEL_HALF: i32 = 20;
const RING_HALF: i32 = 6;
/// blocks between two duel arenas
const APART: i32 = 160;
/// the "slot" of the FFA floor
const FFA: i32 = -1;
const MAX_DUEL: u64 = 10 * 60 * SECOND;

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Countdown(u64),
    Fight(u64),
    /// over: everyone leaves at this tick
    Over(u64),
}

struct Duel {
    mode: usize,
    slot: i32,
    fighters: [Player; 2],
    hits: [u32; 2],
    phase: Phase,
}

impl Duel {
    fn side(&self, player: &Player) -> Option<usize> {
        self.fighters.iter().position(|p| p == player)
    }
}

#[derive(Default)]
struct Practice {
    modes: Vec<Mode>,
    stats: Stats,
    now: u64,
    /// player -> mode of the FFA they are in
    ffa: HashMap<String, usize>,
    /// player -> mode of the duel they wait for
    queue: HashMap<String, usize>,
    duels: Vec<Duel>,
    /// floors already built: (mode, slot of the duel or FFA)
    built: Vec<(usize, i32)>,
    /// who was challenged -> (who challenged, mode, until)
    challenges: HashMap<String, (Player, usize, u64)>,
    /// player -> (last enemy, until)
    combat: HashMap<String, (Player, u64)>,
    protected: HashMap<String, u64>,
    /// who each player is picking an opponent for the form
    choosing: HashMap<String, Player>,
}

fn control(key: &str, id: &str, name: &str) -> Item {
    Item::new(id).name(&format!("§r{name}")).lore(&["§7Use para abrir"]).lock(ItemLock::Slot).tag(json!({"practice": key}))
}

impl Practice {
    fn duel_of(&self, player: &Player) -> Option<usize> {
        self.duels.iter().position(|d| d.side(player).is_some())
    }

    fn busy(&self, player: &Player) -> bool {
        self.ffa.contains_key(&player.name) || self.duel_of(player).is_some()
    }

    fn mode_named(&self, name: &str) -> Option<usize> {
        self.modes.iter().position(|m| m.key.eq_ignore_ascii_case(name))
    }

    fn lobby(&mut self, player: &Player) {
        self.ffa.remove(&player.name);
        self.combat.remove(&player.name);
        self.protected.remove(&player.name);
        fresh(player);
        player.set_gamemode(GameMode::Adventure);
        player.set(json!({"score_tag": null}));
        player.teleport_to_spawn();
        self.lobby_items(player);
    }

    fn lobby_items(&self, player: &Player) {
        player.clear_inventory();
        let duel = match self.queue.get(&player.name) {
            Some(m) => control("unqueue", "minecraft:red_dye", &format!("§cSair da Fila §7({})", self.modes[*m].name)),
            None => control("duel", "minecraft:iron_sword", "§bDuelos"),
        };
        player.set_items(&[
            (Slot::Main(0), Some(&control("ffa", "minecraft:diamond_sword", "§aFFA"))),
            (Slot::Main(1), Some(&duel)),
            (Slot::Main(7), Some(&control("profile", "minecraft:name_tag", "§eMeu Perfil"))),
            (Slot::Main(8), Some(&control("ranking", "minecraft:nether_star", "§6Ranking"))),
        ]);
    }

    // ---- FFA

    fn join_ffa(&mut self, player: &Player, mode: usize) {
        if self.busy(player) {
            return player.send_message("§cVolte ao lobby primeiro: §f/lobby");
        }
        if !self.modes[mode].ffa {
            return player.send_message("§cEsse modo só existe em duelo.");
        }
        self.queue.remove(&player.name);
        self.ffa.insert(player.name.clone(), mode);
        self.enter_ffa(player);
    }

    fn enter_ffa(&mut self, player: &Player) {
        let Some(&m) = self.ffa.get(&player.name) else { return };
        let mode = &self.modes[m];
        let world = match mode.world("ffa") {
            Ok(w) => w,
            Err(e) => {
                log(&e);
                player.send_message("§cEsse FFA não abriu. Avise a equipe.");
                return self.lobby(player);
            }
        };
        if !self.built.contains(&(m, FFA)) {
            match build_arena(&world, 0, FFA_HALF, false, "smooth_stone") {
                Ok(()) => self.built.push((m, FFA)),
                Err(e) => log(&e),
            }
        }
        // the free place farthest from the others
        let others: Vec<[f64; 3]> = world.players().iter().filter(|p| *p != player).filter_map(|p| p.info()).map(|i| i.pos).collect();
        let spot = |_| [random_f64() * 50.0 - 25.0, FLOOR as f64 + 1.0, random_f64() * 50.0 - 25.0];
        let room = |p: &[f64; 3]| others.iter().map(|o| (o[0] - p[0]).hypot(o[2] - p[2])).fold(f64::MAX, f64::min);
        let pos = (0..12).map(spot).max_by(|a, b| room(a).total_cmp(&room(b))).unwrap_or([0.5, 65.0, 0.5]);
        player.teleport_to(&world, pos, (pos[0].atan2(-pos[2])).to_degrees() as f32, 0.0);
        player.set_gamemode(GameMode::Adventure);
        mode.equip(player);
        self.combat.remove(&player.name);
        self.protected.insert(player.name.clone(), self.now + PROTECTION);
    }

    fn died_in_ffa(&mut self, player: &Player, killer: Option<Player>) {
        let Some(&mode) = self.ffa.get(&player.name) else { return };
        let killer = killer.or_else(|| self.enemy_of(player)).filter(|k| k != player && self.ffa.get(&k.name) == Some(&mode));
        let streak = self.stats.kill(killer.as_ref().map(|k| k.name.as_str()), &player.name);
        let text = match &killer {
            Some(k) => {
                let left = k.info().map_or(0.0, |i| i.health);
                // the winner is ready for the next one
                self.modes[mode].equip(k);
                self.combat.remove(&k.name);
                k.play_sound("random.orb", 1.0, 1.2);
                k.send_actionbar(&format!("§aVocê matou {} §7| §fSequência: §e{streak}", player.name));
                format!("§c{} §7foi morto por §a{} §7({left:.0} de vida)", player.name, k.name)
            }
            None => format!("§c{} §7caiu", player.name),
        };
        for p in self.ffa_players(mode) {
            p.send_message(&text);
            if streak >= 5 && streak % 5 == 0 {
                p.send_message(&format!("§6{} está com {streak} abates seguidos!", killer.as_ref().map_or("", |k| k.name.as_str())));
            }
        }
    }

    fn ffa_players(&self, mode: usize) -> Vec<Player> {
        self.ffa.iter().filter(|(_, m)| **m == mode).map(|(n, _)| Player::new(n.as_str())).collect()
    }

    fn enemy_of(&self, player: &Player) -> Option<Player> {
        self.combat.get(&player.name).filter(|(_, until)| *until > self.now).map(|(p, _)| p.clone())
    }

    // ---- duels

    fn join_queue(&mut self, player: &Player, mode: usize) {
        if self.busy(player) {
            return player.send_message("§cVolte ao lobby primeiro: §f/lobby");
        }
        let elo = |s: &Self, n: &str| s.stats.get(n, &format!("elo_{}", s.modes[mode].key));
        let mine = elo(self, &player.name);
        // the one waiting with the closest ELO
        let rival = self.queue.iter().filter(|(n, m)| **m == mode && **n != player.name).map(|(n, _)| n.clone());
        match rival.min_by_key(|n| (elo(self, n) - mine).abs()) {
            Some(rival) => self.start_duel(mode, [Player::new(rival), player.clone()]),
            None => {
                self.queue.insert(player.name.clone(), mode);
                self.lobby_items(player);
                player.send_message(&format!("§aVocê está na fila de {}.", self.modes[mode].name));
            }
        }
    }

    fn leave_queue(&mut self, player: &Player) {
        if self.queue.remove(&player.name).is_some() {
            self.lobby_items(player);
            player.send_message("§cVocê saiu da fila.");
        }
    }

    fn challenge(&mut self, player: &Player, target: &Player, mode: usize) {
        if player == target {
            return player.send_message("§cEscolha outra pessoa.");
        }
        if self.busy(player) || self.busy(target) {
            return player.send_message("§cVocês dois precisam estar no lobby.");
        }
        // they had challenged us to the same: that is a yes
        if self.challenges.get(&player.name).is_some_and(|(who, m, until)| who == target && *m == mode && *until > self.now) {
            return self.accept(player);
        }
        self.challenges.insert(target.name.clone(), (player.clone(), mode, self.now + 30 * SECOND));
        let name = &self.modes[mode].name;
        player.send_message(&format!("§aDesafio de {name} enviado a {}.", target.name));
        target.send_message(&format!("§e{} desafiou você para {name}. §fUse §a/aceitar§f em 30 segundos.", player.name));
        target.send_toast("Desafio", &format!("{}: {name}", player.name));
    }

    fn accept(&mut self, player: &Player) {
        match self.challenges.remove(&player.name).filter(|(_, _, until)| *until > self.now) {
            Some((who, mode, _)) if who.is_online() && !self.busy(&who) && !self.busy(player) => self.start_duel(mode, [who, player.clone()]),
            Some(_) => player.send_message("§cQuem desafiou não está mais livre."),
            None => player.send_message("§cNinguém desafiou você."),
        }
    }

    fn start_duel(&mut self, mode: usize, fighters: [Player; 2]) {
        let ring = self.modes[mode].win == Win::Ring;
        let slot = (0..).find(|s| !self.duels.iter().any(|d| d.mode == mode && d.slot == *s)).unwrap_or(0);
        let x = slot * APART;
        let half = if ring { RING_HALF } else { DUEL_HALF };
        let ready = self.modes[mode].world("duel").and_then(|w| {
            if !self.built.contains(&(mode, slot)) {
                build_arena(&w, x, half, ring, if ring { "white_concrete" } else { "polished_andesite" })?;
                self.built.push((mode, slot));
            }
            Ok(w)
        });
        let world = match ready {
            Ok(w) => w,
            Err(e) => {
                log(&e);
                fighters.iter().for_each(|p| p.send_message("§cA arena não abriu. Avise a equipe."));
                return;
            }
        };
        let side = if ring { 3.0 } else { 14.0 };
        for (i, p) in fighters.iter().enumerate() {
            self.queue.remove(&p.name);
            let (z, yaw) = if i == 0 { (-side, 0.0) } else { (side, 180.0) };
            player_to(p, &world, [x as f64 + 0.5, FLOOR as f64 + 1.0, z + 0.5], yaw);
            self.modes[mode].equip(p);
            p.set(json!({"immobile": true}));
            let rival = &fighters[1 - i];
            let elo = self.stats.get(&rival.name, &format!("elo_{}", self.modes[mode].key));
            p.send_message(&format!("§e{} §7contra §f{} §7({elo} de ELO)", self.modes[mode].name, rival.name));
        }
        self.duels.push(Duel { mode, slot, fighters, hits: [0; 2], phase: Phase::Countdown(self.now + 5 * SECOND) });
    }

    fn end_duel(&mut self, i: usize, loser: Option<usize>) {
        let (now, d) = (self.now, &mut self.duels[i]);
        if matches!(d.phase, Phase::Over(_)) {
            return;
        }
        d.phase = Phase::Over(now + 3 * SECOND);
        let (mode, fighters) = (d.mode, d.fighters.clone());
        let Some(loser) = loser else {
            fighters.iter().for_each(|p| p.send_title("§eEmpate", "§7O tempo acabou"));
            return;
        };
        let (won, lost) = (&fighters[1 - loser], &fighters[loser]);
        let left = won.info().map_or(0.0, |p| p.health);
        let points = self.stats.duel(&won.name, &lost.name, &self.modes[mode].key);
        won.send_title("§a§lVITÓRIA", &format!("§a+{points} de ELO"));
        lost.send_title("§c§lDERROTA", &format!("§c-{points} de ELO"));
        won.play_sound("random.levelup", 1.0, 1.0);
        for p in [won, lost] {
            p.set(json!({"health": 20, "immobile": false, "fire_ticks": 0}));
            p.send_message(&format!("§a{} §7venceu §c{} §7no {} §7({left:.0} de vida)", won.name, lost.name, self.modes[mode].name));
        }
        lost.clear_inventory();
        lost.set_gamemode(GameMode::Spectator);
    }

    // ---- clock

    fn tick_duels(&mut self) {
        let mut i = 0;
        while i < self.duels.len() {
            let d = &mut self.duels[i];
            match d.phase {
                Phase::Countdown(until) if self.now >= until => {
                    d.phase = Phase::Fight(self.now);
                    for p in &d.fighters {
                        p.set(json!({"immobile": false}));
                        p.send_title("§a§lLUTEM!", "");
                        p.play_sound("random.orb", 1.0, 2.0);
                    }
                }
                Phase::Countdown(until) if (until - self.now) % SECOND == 0 => {
                    for p in &d.fighters {
                        p.send_title(&format!("§e{}", (until - self.now) / SECOND), "");
                        p.play_sound("random.click", 1.0, 1.0);
                    }
                }
                Phase::Fight(since) if self.now >= since + MAX_DUEL => self.end_duel(i, None),
                Phase::Over(at) if self.now >= at => {
                    let d = self.duels.swap_remove(i);
                    d.fighters.iter().filter(|p| p.is_online()).for_each(|p| self.lobby(p));
                    continue;
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn sidebar(&self, player: &Player) {
        let Some(info) = player.info() else { return };
        let ping = info.ping.map_or("--".into(), |p| p.to_string());
        let st = |k: &str| self.stats.get(&player.name, k);
        let mut lines: Vec<String> = Vec::new();
        if let Some(d) = self.duel_of(player).map(|i| &self.duels[i]) {
            let me = d.side(player).unwrap_or(0);
            let rival = &d.fighters[1 - me];
            lines.push(format!("§fModo: §a{}", self.modes[d.mode].name));
            lines.push(format!("§fRival: §c{}", rival.name));
            if let Phase::Fight(since) = d.phase {
                let s = (self.now - since) / SECOND;
                lines.push(format!("§fTempo: §e{}:{:02}", s / 60, s % 60));
            }
            if let Win::Hits(goal) = self.modes[d.mode].win {
                lines.push(format!("§fGolpes: §a{} §7x §c{} §7de {goal}", d.hits[me], d.hits[1 - me]));
            }
            lines.push(format!("§fPing: §a{ping} §7x §c{}", rival.info().and_then(|i| i.ping).map_or("--".into(), |p| p.to_string())));
        } else if let Some(m) = self.ffa.get(&player.name) {
            lines.push(format!("§fModo: §a{} FFA", self.modes[*m].name));
            lines.push(format!("§fJogando: §a{}", self.ffa_players(*m).len()));
            lines.push(format!("§fAbates: §a{} §7| §fMortes: §c{}", st("kills"), st("deaths")));
            lines.push(format!("§fSequência: §e{}", st("streak")));
            if let Some((enemy, until)) = self.combat.get(&player.name).filter(|(_, u)| *u > self.now) {
                lines.push(format!("§cCombate: {} §7({}s)", enemy.name, (until - self.now).div_ceil(SECOND)));
            }
            lines.push(format!("§fPing: §a{ping}"));
        } else {
            lines.push(format!("§fOnline: §a{}", online_players().len()));
            lines.push(format!("§fNo FFA: §a{}", self.ffa.len()));
            lines.push(format!("§fEm duelo: §a{}", self.duels.len() * 2));
            if let Some(m) = self.queue.get(&player.name) {
                lines.push(format!("§eFila: {}", self.modes[*m].name));
            }
            lines.push(format!("§fPing: §a{ping}"));
        }
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        player.set_scoreboard("§b§lPRACTICE", &lines);
        if self.busy(player) {
            player.set(json!({"score_tag": format!("§f{:.0} §c❤ §7| §f{ping}ms", info.health)}));
        }
    }

    // ---- screens

    fn open(&mut self, player: &Player, key: &str) {
        match key {
            "ffa" => {
                let form = self.modes.iter().enumerate().filter(|(_, m)| m.ffa).fold(Form::simple("FFA", ""), |f, (i, m)| {
                    f.button_image(&format!("{}\n{} jogando", m.name, self.ffa_players(i).len()), &m.icon)
                });
                player.send_form("ffa", &form);
            }
            "duel" => {
                let form = self.modes.iter().enumerate().fold(Form::simple("Duelos", ""), |f, (i, m)| {
                    let waiting = self.queue.values().filter(|q| **q == i).count();
                    let fighting = self.duels.iter().filter(|d| d.mode == i).count() * 2;
                    f.button_image(&format!("{}\n{waiting} na fila, {fighting} lutando", m.name), &m.icon)
                });
                player.send_form("duel", &form);
            }
            "unqueue" => self.leave_queue(player),
            "profile" => self.profile(player, &player.name),
            "ranking" => {
                let list = |title: &str, key: &str| {
                    let rows: String = self.stats.top(key).iter().enumerate().map(|(i, (n, v))| format!("§7{}. §f{n} §a{v}\n", i + 1)).collect();
                    if rows.is_empty() { String::new() } else { format!("§e{title}\n{rows}\n") }
                };
                let mut text = list("Abates no FFA", "kills") + &list("Maior sequência", "best_streak");
                for m in &self.modes {
                    text += &list(&format!("ELO de {}", m.name), &format!("elo_{}", m.key));
                }
                if text.is_empty() {
                    text = "§7Ninguém lutou ainda.\n".into();
                }
                player.send_form("info", &Form::simple("Ranking", &text).button("Fechar"));
            }
            _ => {}
        }
    }

    fn profile(&self, player: &Player, name: &str) {
        let st = |k: &str| self.stats.get(name, k);
        let mut text = format!(
            "§fAbates: §a{}\n§fMortes: §c{}\n§fMaior sequência: §e{}\n\n§fDuelos vencidos: §a{}\n§fDuelos perdidos: §c{}\n\n",
            st("kills"), st("deaths"), st("best_streak"), st("wins"), st("losses"),
        );
        for m in &self.modes {
            text += &format!("§fELO de {}: §b{}\n", m.name, st(&format!("elo_{}", m.key)));
        }
        player.send_form("info", &Form::simple(name, &text).button("Fechar"));
    }
}

fn player_to(player: &Player, world: &World, pos: [f64; 3], yaw: f32) {
    player.set_gamemode(GameMode::Adventure);
    player.teleport_to(world, pos, yaw, 0.0);
}

impl Plugin for Practice {
    fn on_enable(&mut self) {
        self.modes = Mode::load();
        self.stats = Stats::load();
        let keys: Vec<&str> = self.modes.iter().map(|m| m.key.as_str()).collect();
        let mode = || Param::choice("modo", &keys);
        let commands = [
            Command::new("ffa", "Entra no FFA").form(&[mode().optional()]),
            Command::new("duelo", "Entra na fila de duelos").alias("fila").form(&[mode().optional()]),
            Command::new("desafiar", "Desafia alguém para um duelo").form(&[Param::player("jogador"), mode().optional()]),
            Command::new("aceitar", "Aceita o último desafio").form(&[]),
            Command::new("lobby", "Volta ao lobby").alias("sair").form(&[]),
            Command::new("perfil", "Números de um jogador").form(&[Param::text("jogador").optional()]),
            Command::new("ranking", "Os melhores").form(&[]),
        ];
        for c in commands {
            if let Err(e) = c.register() {
                log(&e);
            }
        }
        schedule_repeating(1, STEP as u32);
        for p in online_players() {
            self.lobby(&p);
        }
    }

    fn on_disable(&mut self) {
        self.stats.save();
        for p in online_players() {
            p.clear_scoreboard();
        }
    }

    fn on_join(&mut self, player: &Player) {
        self.lobby(player);
    }

    fn on_quit(&mut self, player: &Player) {
        if let Some(i) = self.duel_of(player) {
            let side = self.duels[i].side(player);
            self.end_duel(i, side);
        } else if self.enemy_of(player).is_some() {
            // leaving in the middle of a fight is dying
            self.died_in_ffa(player, None);
        }
        for list in [&mut self.ffa, &mut self.queue] {
            list.remove(&player.name);
        }
        self.combat.remove(&player.name);
        self.protected.remove(&player.name);
        self.challenges.remove(&player.name);
        self.choosing.remove(&player.name);
    }

    fn on_command(&mut self, player: &Player, command: &str, args: &[String]) {
        let mode = |i: usize| args.get(i).and_then(|k| self.mode_named(k));
        match command {
            "ffa" => match mode(0) {
                Some(m) => self.join_ffa(player, m),
                None => self.open(player, "ffa"),
            },
            "duelo" => match mode(0) {
                Some(m) => self.join_queue(player, m),
                None => self.open(player, "duel"),
            },
            "desafiar" => match mode(1) {
                Some(m) => self.challenge(player, &Player::new(&args[0]), m),
                None => {
                    self.choosing.insert(player.name.clone(), Player::new(&args[0]));
                    let form = self.modes.iter().fold(Form::simple(&format!("Desafiar {}", args[0]), ""), |f, m| f.button_image(&m.name, &m.icon));
                    player.send_form("challenge", &form);
                }
            },
            "aceitar" => self.accept(player),
            "lobby" => {
                if let Some(i) = self.duel_of(player) {
                    let side = self.duels[i].side(player);
                    return self.end_duel(i, side);
                }
                self.queue.remove(&player.name);
                self.lobby(player);
            }
            "perfil" => self.profile(player, args.first().unwrap_or(&player.name)),
            _ => self.open(player, command),
        }
    }

    fn on_any_command(&mut self, player: &Player, _line: &str) -> bool {
        let Some(enemy) = self.enemy_of(player).filter(|_| self.ffa.contains_key(&player.name)) else { return true };
        player.send_message(&format!("§cVocê está em combate com {}.", enemy.name));
        false
    }

    fn on_form(&mut self, player: &Player, form: &str, response: FormResponse) {
        let FormResponse::Button(n) = response else { return };
        let n = n as usize;
        match form {
            "ffa" => {
                let chosen = self.modes.iter().enumerate().filter(|(_, m)| m.ffa).map(|(i, _)| i).nth(n);
                if let Some(m) = chosen {
                    self.join_ffa(player, m);
                }
            }
            "duel" if n < self.modes.len() => self.join_queue(player, n),
            "challenge" if n < self.modes.len() => {
                if let Some(target) = self.choosing.remove(&player.name).filter(Player::is_online) {
                    self.challenge(player, &target, n);
                }
            }
            _ => {}
        }
    }

    fn on_item_use(&mut self, player: &Player, item: &str) -> bool {
        let Some(held) = player.held_item() else { return true };
        if let Some(key) = held.tag["practice"].as_str() {
            self.open(player, key);
            return false;
        }
        let mode = self.ffa.get(&player.name).copied().or_else(|| self.duel_of(player).map(|i| self.duels[i].mode));
        let Some(mode) = mode else { return true };
        let waiting = self.duel_of(player).is_some_and(|i| !matches!(self.duels[i].phase, Phase::Fight(_)));
        if waiting {
            return false;
        }
        if item == "minecraft:mushroom_stew" && self.modes[mode].soup {
            if let Some(info) = player.info().filter(|i| i.health < i.max_health) {
                player.set_health((info.health + 7.0).min(info.max_health));
                let slot = info.raw["held_slot"].as_u64().unwrap_or(0) as u32;
                player.set_item(Slot::Main(slot), Some(&Item::new("bowl")));
            }
            return false;
        }
        true
    }

    fn on_launch(&mut self, player: &Player, projectile: &str) -> bool {
        if projectile == "ender_pearl" {
            player.set_cooldown("ender_pearl", PEARL_WAIT);
        }
        true
    }

    fn on_item_drop(&mut self, player: &Player, _item: &str) -> bool {
        // bowls and empty bottles may go, but only during a fight
        self.busy(player) && player.held_item().is_some_and(|i| i.id == "minecraft:bowl")
    }

    fn on_damage_event(&mut self, event: &mut DamageEvent) {
        let player = event.player.clone();
        if let Some(i) = self.duel_of(&player) {
            let d = &mut self.duels[i];
            let side = d.side(&player).unwrap_or(0);
            if !matches!(d.phase, Phase::Fight(_)) {
                return event.cancel();
            }
            if event.cause == "void" {
                event.cancel();
                return self.end_duel(i, Some(side));
            }
            let Some(rival) = event.attacker.as_ref().and_then(|a| d.side(a)).filter(|a| *a != side) else {
                if event.attacker.is_some() {
                    event.cancel();
                }
                return;
            };
            match self.modes[d.mode].win {
                Win::Kill => {}
                Win::Ring => event.harmless = true,
                Win::Hits(goal) => {
                    event.harmless = true;
                    d.hits[rival] += 1;
                    if d.hits[rival] >= goal {
                        self.end_duel(i, Some(side));
                    }
                }
            }
            return;
        }
        if !self.ffa.contains_key(&player.name) {
            event.cancel();
            if event.cause == "void" {
                player.teleport_to_spawn();
            }
            return;
        }
        let Some(attacker) = event.attacker.clone().filter(|a| *a != player) else { return };
        self.protected.remove(&attacker.name);
        if self.protected.get(&player.name).is_some_and(|until| *until > self.now) {
            attacker.send_actionbar("§eProteção de entrada");
            return event.cancel();
        }
        let until = self.now + COMBAT;
        self.combat.insert(player.name.clone(), (attacker.clone(), until));
        self.combat.insert(attacker.name.clone(), (player, until));
    }

    fn on_death(&mut self, event: &mut DeathEvent) {
        let player = event.player.clone();
        if let Some(i) = self.duel_of(&player) {
            event.cancel();
            let side = self.duels[i].side(&player);
            self.end_duel(i, side);
        } else if self.ffa.contains_key(&player.name) {
            event.cancel();
            self.died_in_ffa(&player, event.killer.clone());
            self.enter_ffa(&player);
        }
    }

    fn on_block_interact(&mut self, player: &Player, _block: &Block) -> bool {
        !player.name.is_empty() && player.info().is_some_and(|i| i.gamemode == GameMode::Creative)
    }

    fn on_task(&mut self, _task: u32) {
        self.now += STEP;
        self.tick_duels();
        if self.now % SECOND == 0 {
            online_players().iter().for_each(|p| self.sidebar(p));
            self.challenges.retain(|_, (_, _, until)| *until > self.now);
        }
        if self.now % (60 * SECOND) == 0 {
            self.stats.save();
        }
    }
}

ceres_plugin::plugin!(Practice);
