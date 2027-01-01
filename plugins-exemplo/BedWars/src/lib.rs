//! BedWars for Occator, made only with the plugin API: queues, cages, forges, shops, upgrades,
//! traps, special items, spectators and statistics. The arenas come from
//! `plugin_data/BedWars/arenas.json` and the maps from `worlds/`; no map is ever changed on disk.

mod arena;
mod game;
mod shop;

use arena::{Arena, Mode};
use ceres_plugin::*;
use game::{Board, Game, Phase, SECOND, STEP, control, fresh};
use std::collections::BTreeMap;

#[derive(Default)]
struct BedWars {
    arenas: Vec<Arena>,
    games: Vec<Game>,
    config: Config,
    /// player -> what they did, all matches together
    stats: BTreeMap<String, BTreeMap<String, u64>>,
    stats_changed: bool,
    ticks: u64,
    /// so that the maps take turns
    turn: usize,
    /// world of the next match of each mode, opened ahead
    ready: BTreeMap<Mode, String>,
    /// mode each player is choosing a map of
    choosing: BTreeMap<String, Mode>,
    /// who is choosing favorites out of a match: the page and what is on it
    editing: BTreeMap<String, (usize, shop::Favorites, shop::Slots)>,
    /// the world players are born in: outside of it, whoever is not in a match is not ours
    home: String,
}

struct Config {
    min_players: Option<usize>,
    countdown: u32,
    lobby_items: bool,
    /// seconds without moving or turning the camera after which nobody goes on to another match by
    /// themselves; 0: every match ends in the lobby
    idle: f32,
    rules: Value,
    board: Value,
    /// a plugin that takes care of the players: asked for `party`, `chat` and `display`
    core: String,
    /// a command to run instead of opening the menu of modes and maps, for servers with a screen of their own
    menu_command: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config { min_players: Some(2), countdown: 20, lobby_items: true, idle: 30.0, rules: Value::Null, board: Value::Null, core: String::new(), menu_command: None }
    }
}

/// colour of the bed of each mode
const MODE_BEDS: [u32; 3] = [14, 4, 11];

impl BedWars {
    fn game_of(&mut self, player: &Player) -> Option<&mut Game> {
        self.games.iter_mut().find(|g| g.contains(player))
    }

    /// The item shop out of a match: nothing is sold, the clicks choose the favorites.
    fn edit_favorites(&mut self, player: &Player) {
        if self.game_of(player).is_some() || !self.is_ours(player) {
            return player.send_message("§cVolte ao lobby para mudar seus favoritos.");
        }
        let mut f = shop::Favorites::load(&player.name);
        f.editing = true;
        let slots = favorites_page(0, &f);
        let mut menu = Menu::new("favorites", "§8Favoritos da Loja", MenuSize::DoubleChest);
        for (slot, _, item) in &slots {
            menu.set(*slot, item.clone());
        }
        player.open_menu(&menu);
        self.editing.insert(player.name.clone(), (0, f, slots));
    }

    fn favorites_click(&mut self, player: &Player, slot: u32) {
        let Some((page, f, slots)) = self.editing.get_mut(&player.name) else { return };
        let Some(click) = slots.iter().find(|s| s.0 == slot).and_then(|s| s.1) else { return };
        match click {
            shop::Click::Category(c) => *page = c,
            // always choosing here: the book only gives up on what is waiting
            shop::Click::Manage if f.pending.is_none() => return,
            _ => *page = f.click(player, Some(*page), slot, click).flatten().unwrap_or(*page),
        }
        let new = favorites_page(*page, f);
        shop::redraw(player, slots, &new);
        *slots = new;
        player.play_sound("random.click", 0.5, 1.2);
    }

    fn load(&mut self) {
        let c = Storage::read_json("config.json");
        if c.is_null() {
            let _ = Storage::write_json("config.json", &json!({"min_players": 2, "countdown": 20, "lobby_items": true, "rules": {}}));
        } else {
            game::ICONS.replace(c["icons"].clone());
            self.config = Config {
                min_players: c["min_players"].as_u64().map(|n| n as usize),
                countdown: c["countdown"].as_u64().unwrap_or(20).max(1) as u32,
                lobby_items: c["lobby_items"] != false,
                idle: c["idle"].as_f64().unwrap_or(30.0) as f32,
                rules: c["rules"].clone(),
                board: c["board"].clone(),
                core: c["core"].as_str().unwrap_or_default().to_string(),
                menu_command: c["menu_command"].as_str().filter(|m| !m.is_empty()).map(String::from),
            };
        }
        self.arenas.clear();
        for v in Storage::read_json("arenas.json")["arenas"].as_array().into_iter().flatten() {
            match Arena::read(v) {
                Ok(a) => self.arenas.push(a),
                Err(e) => log(&e),
            }
        }
        self.stats = serde_stats(&Storage::read_json("stats.json"));
        log(&format!("{} arenas carregadas", self.arenas.len()));
    }

    fn arenas_of(&self, mode: Mode) -> Vec<&Arena> {
        self.arenas.iter().filter(|a| a.mode == mode).collect()
    }

    /// Asks the plugin that takes care of the players, when there is one.
    fn ask_core(&self, request: &str, data: Value) -> Option<Value> {
        if self.config.core.is_empty() { None } else { call_plugin(&self.config.core, request, data).ok() }
    }

    /// In a match of another plugin.
    fn is_elsewhere(&mut self, player: &Player) -> bool {
        self.game_of(player).is_none() && self.ask_core("playing", json!({"player": player.name})).is_some_and(|m| m.is_string())
    }

    /// Not in a match, and in the lobby.
    fn is_ours(&self, player: &Player) -> bool {
        player.info().is_some_and(|p| p.world == self.home)
    }

    /// The leader of a party takes everyone along; the others wait for the leader.
    fn play(&mut self, player: &Player, mode: Mode, map: Option<&str>) {
        if self.is_elsewhere(player) {
            return player.send_message("§cVocê já está em outra partida. Saia dela primeiro.");
        }
        let party = self.ask_core("party", json!({"player": player.name})).unwrap_or_default();
        let members: Vec<Player> = party["members"].as_array().into_iter().flatten().filter_map(|m| m.as_str().map(Player::new)).collect();
        if members.len() < 2 {
            return self.play_alone(player, mode, map, None);
        }
        if party["leader"] != player.name.as_str() {
            return player.send_message("§cSó o líder da party pode entrar em partidas.");
        }
        self.play_alone(player, mode, map, None);
        for m in members.into_iter().filter(|m| m != player && m.is_online()) {
            if self.is_elsewhere(&m) || self.game_of(&m).is_some_and(|g| !g.is_out(&m)) {
                player.send_message(&format!("§e{}§c já está em outra partida.", m.name));
            } else if self.game_of(player).is_some() {
                self.play_alone(&m, mode, map, Some(player));
            }
        }
    }

    /// Puts the player in the fullest match still waiting (or the one of `with`), or opens a new one.
    /// The arena of the next match of this mode, opened in the background while this one is played.
    fn open_ahead(&mut self, mode: Mode) {
        let busy = |a: &Arena| self.games.iter().any(|g| g.arena.world == a.world) || self.ready.values().any(|w| *w == a.world);
        let free: Vec<&Arena> = self.arenas.iter().filter(|a| a.mode == mode && !busy(a)).collect();
        let Some(next) = free.get((self.turn + 1) % free.len().max(1)) else { return };
        if World::prepare(&next.world).is_ok() {
            self.ready.insert(mode, next.world.clone());
        }
    }

    fn play_alone(&mut self, player: &Player, mode: Mode, map: Option<&str>, with: Option<&Player>) {
        if let Some(g) = self.game_of(player) {
            if !g.is_out(player) {
                return player.send_message("§cVocê já está em uma partida. Use §f/bw sair§c para deixá-la.");
            }
            g.leave(player);
        }
        let fits = |a: &Arena| a.mode == mode && map.is_none_or(|m| m.eq_ignore_ascii_case(&a.name));
        let waiting = (0..self.games.len()).filter(|g| self.games[*g].has_room() && fits(&self.games[*g].arena));
        let friend = with.and_then(|w| self.games.iter().position(|g| g.has_room() && g.contains(w)));
        let game = match friend.or_else(|| waiting.max_by_key(|g| self.games[*g].players())) {
            Some(g) => g,
            None => {
                let busy = |a: &Arena| self.games.iter().any(|g| g.arena.world == a.world);
                let free: Vec<Arena> = self.arenas.iter().filter(|a| fits(a) && !busy(a)).cloned().collect();
                if free.is_empty() {
                    let any = self.arenas.iter().any(fits);
                    player.send_message(if any { "§cTodas as arenas estão em jogo. Tente de novo em instantes." } else { "§cNenhuma arena para esse modo ou mapa." });
                    return self.lobby(player);
                }
                self.turn += 1;
                // the one that was opened ahead, if it was for this
                let ready = free.iter().find(|a| self.ready.get(&mode) == Some(&a.world));
                if ready.is_some() {
                    self.ready.remove(&mode);
                }
                let arena = ready.unwrap_or(&free[self.turn % free.len()]);
                let min = self.config.min_players.unwrap_or(arena.max_players() / 2);
                match Game::open(arena, min, self.config.countdown, &self.config.rules) {
                    Ok(mut g) => {
                        g.board = Board::read(&self.config.board);
                        g.idle = self.config.idle;
                        // the work of each second of the matches falls on different ticks
                        let taken = |slot: &u64| self.games.iter().filter(|g| (g.now - self.ticks) % SECOND == slot * STEP).count();
                        g.now = self.ticks + (0..SECOND / STEP).min_by_key(taken).unwrap_or(0) * STEP;
                        self.games.push(g);
                        self.open_ahead(mode);
                    }
                    Err(e) => {
                        log(&format!("{}: {e}", arena.name));
                        player.send_message("§cEsse mapa não abriu. Avise a equipe.");
                        return self.lobby(player);
                    }
                }
                self.games.len() - 1
            }
        };
        let shown = self.ask_core("display", json!({"player": player.name})).and_then(|d| d["name"].as_str().map(String::from));
        let team = with.and_then(|w| self.games[game].team_with_room(&w.name));
        if let Some(block) = self.ask_core("cage", json!({"player": player.name})).as_ref().and_then(Value::as_str) {
            self.games[game].cage_blocks.insert(player.name.clone(), block.into());
        }
        emit("enter", json!({"player": player.name, "mode": "BedWars"}));
        if !self.games[game].join(player, shown.as_deref().unwrap_or(&player.name), team, false) {
            player.send_message("§cA partida acabou de encher. Tente de novo.");
            self.lobby(player);
        }
    }

    fn lobby(&self, player: &Player) {
        fresh(player);
        player.clear_scoreboard();
        player.set(json!({"immobile": false, "nametag": null, "score_tag": null}));
        player.set_gamemode(GameMode::Adventure);
        player.set_spawn(None);
        player.teleport_to_spawn();
        if self.config.lobby_items {
            player.set_items(&[
                (Slot::Main(0), Some(&control("play", "minecraft:compass", "§aJogar BedWars"))),
                (Slot::Main(8), Some(&control("stats", "minecraft:book", "§eMinhas Estatísticas"))),
            ]);
        }
        // whoever takes care of the lobby gives the rest
        emit("lobby", json!({"player": player.name}));
    }

    fn open_menu(&mut self, player: &Player) {
        match &self.config.menu_command {
            Some(command) => player.run_command(command),
            None => self.choose(player, Mode::Solo, true),
        }
    }

    /// Modes on top, maps of the chosen one below.
    fn choose(&mut self, player: &Player, mode: Mode, open: bool) {
        self.choosing.insert(player.name.clone(), mode);
        let mut menu = Menu::new("play", "Jogar BedWars", MenuSize::Chest);
        for (i, m) in Mode::ALL.into_iter().enumerate() {
            let playing: usize = self.games.iter().filter(|g| g.arena.mode == m).map(Game::players).sum();
            let mut icon = Item::new("minecraft:bed").meta(MODE_BEDS[i]).name(&format!("§r§e{}", m.name())).lore(&[
                &format!("§7{} por time", m.team_size()),
                &format!("§7Jogando agora: §a{playing}"),
                if m == mode { "§aClique para jogar em qualquer mapa" } else { "§eClique para ver os mapas" },
            ]);
            if m == mode {
                icon = icon.glint();
            }
            menu.set(2 + i as u32 * 2, icon);
        }
        for (i, a) in self.arenas_of(mode).into_iter().take(18).enumerate() {
            let (block, state) = match self.games.iter().find(|g| g.arena.world == a.world) {
                None => ("minecraft:lime_concrete", "§aLivre".to_string()),
                Some(g) if g.has_room() => ("minecraft:yellow_concrete", format!("§eAguardando: {}/{}", g.players(), a.max_players())),
                Some(_) => ("minecraft:red_concrete", "§cEm jogo".to_string()),
            };
            let lore = [state.as_str(), &format!("§7{} times, até {} jogadores", a.teams.len(), a.max_players())];
            menu.set(9 + i as u32, Item::new(block).name(&format!("§r§f{}", a.name)).lore(&lore));
        }
        if open {
            player.open_menu(&menu);
        } else {
            for slot in 0..27 {
                player.set_menu_item(slot, menu.items.iter().find(|(s, _)| *s == slot).map(|(_, it)| it));
            }
        }
    }

    fn show_stats(&self, player: &Player) {
        let empty = BTreeMap::new();
        let s = self.stats.get(&player.name).unwrap_or(&empty);
        let n = |k: &str| s.get(k).copied().unwrap_or(0);
        let ratio = |a: u64, b: u64| a as f64 / b.max(1) as f64;
        let text = format!(
            "§fPartidas: §a{}\n§fVitórias: §a{} §7({:.0}%)\n\n§fAbates: §a{}\n§fMortes: §a{} §7({:.2} por morte)\n§fAbates finais: §a{}\n§fCamas destruídas: §a{}\n",
            n("games"), n("wins"), ratio(n("wins"), n("games")) * 100.0, n("kills"), n("deaths"), ratio(n("kills"), n("deaths")), n("finals"), n("beds"),
        );
        player.send_form("stats", &Form::simple("Estatísticas do BedWars", &text).button("Fechar"));
    }

    fn control(&mut self, player: &Player, key: &str) {
        match key {
            "play" => self.open_menu(player),
            "stats" => self.show_stats(player),
            "leave" => self.go(player),
            "quit" => player.send_form("quit", &Form::modal("Voltar ao Lobby", "Deseja mesmo sair da partida?", "§cSair", "§aFicar")),
            "again" => {
                let Some(mode) = self.game_of(player).map(|g| g.arena.mode) else { return };
                self.play(player, mode, None);
            }
            "team" => {
                let Some(g) = self.game_of(player) else { return };
                let form = g.team_list().iter().fold(Form::simple("Escolher Time", ""), |f, t| f.button(t));
                player.send_form("team", &form);
            }
            "watch" => {
                let Some(g) = self.game_of(player) else { return };
                let alive = g.alive_names();
                let form = alive.iter().fold(Form::simple("Assistir", "Quem você quer acompanhar?"), |f, (_, label)| f.button(label));
                player.send_form("watch", &form.data(json!(alive.iter().map(|(p, _)| &p.name).collect::<Vec<_>>())));
            }
            _ => {
                if let Some(g) = self.game_of(player) {
                    g.use_special(player, key);
                }
            }
        }
    }

    /// The match is over for the player: whoever is active goes straight to another one of the same
    /// mode (a leader takes the party along), and the others go back to the lobby.
    fn follow(&mut self, player: &Player, game: usize) {
        if !self.games[game].contains(player) {
            return;
        }
        let party = self.ask_core("party", json!({"player": player.name})).unwrap_or_default();
        let many = party["members"].as_array().is_some_and(|m| m.len() > 1);
        if many && self.games[game].phase == Phase::Running {
            return; // watches the friends until the end
        }
        let leads = !many || party["leader"] == player.name.as_str();
        if leads && player.info().is_some_and(|i| i.idle < self.config.idle) {
            self.play(player, self.games[game].arena.mode, None);
        }
        if self.games[game].contains(player) {
            self.go(player);
        }
    }

    /// Out of the match, if any, and to the lobby.
    fn go(&mut self, player: &Player) {
        if let Some(g) = self.game_of(player) {
            g.leave(player);
        }
        self.lobby(player);
    }

    fn save_stats(&mut self) {
        if std::mem::take(&mut self.stats_changed) {
            let _ = Storage::write_json("stats.json", &json!(self.stats));
        }
    }
}

fn serde_stats(v: &Value) -> BTreeMap<String, BTreeMap<String, u64>> {
    let one = |v: &Value| v.as_object().into_iter().flatten().map(|(k, n)| (k.clone(), n.as_u64().unwrap_or(0))).collect();
    v.as_object().into_iter().flatten().map(|(name, s)| (name.clone(), one(s))).collect()
}

/// Items whose use is ours when they have our tag.
const OURS: [&str; 8] = [
    "minecraft:fire_charge", "minecraft:magma_cream", "minecraft:feather", "minecraft:egg", "minecraft:compass", "minecraft:paper",
    "minecraft:book", "minecraft:bed",
];

impl Plugin for BedWars {
    /// The core tells when someone comes back with another gamertag.
    fn on_plugin_event(&mut self, _from: &str, name: &str, data: &Value) {
        if let ("renamed", Some(from), Some(to)) = (name, data["from"].as_str(), data["to"].as_str()) {
            if let Some(s) = self.stats.remove(from) {
                self.stats.insert(to.into(), s);
                self.stats_changed = true;
            }
            shop::Favorites::rename(from, to);
        }
    }

    fn on_enable(&mut self) {
        self.home = World::loaded().first().map(|w| w.name.clone()).unwrap_or_default();
        self.load();
        let maps = Param::message("mapa").optional();
        let commands = [
            Command::new("bw", "BedWars: jogar, sair e ver seus números")
                .alias("bedwars")
                .form(&[])
                .form(&[Param::word("jogar"), Param::choice("modo", &["solo", "dupla", "squad"]).optional(), maps])
                .form(&[Param::word("sair")])
                .form(&[Param::word("favoritos")])
                .form(&[Param::word("stats")]),
            Command::new("bwfav", "BedWars: seus favoritos da loja").form(&[]),
            Command::new("bwadmin", "BedWars: testar e conduzir partidas")
                .permission("bedwars.admin")
                .form(&[Param::word("iniciar")])
                .form(&[Param::word("semstats")])
                .form(&[Param::word("tempo"), Param::int("segundo")])
                .form(&[Param::word("loja"), Param::word("melhorias").optional()]),
        ];
        for c in commands {
            if let Err(e) = c.register() {
                log(&e);
            }
        }
        schedule_repeating(1, STEP as u32);
        listen(&["block_punch"]);
        if self.config.lobby_items {
            for w in World::loaded() {
                let _ = w.set_rules(json!({"crafting": false}));
            }
        }
        for p in online_players() {
            self.lobby(&p);
        }
        for mode in [Mode::Solo, Mode::Duos, Mode::Squads] {
            self.open_ahead(mode);
        }
    }

    fn on_disable(&mut self) {
        self.save_stats();
        for mut g in std::mem::take(&mut self.games) {
            for p in g.everyone() {
                self.lobby(&p);
            }
            g.close();
        }
    }

    fn on_join(&mut self, player: &Player) {
        if let Some(g) = self.game_of(player) {
            if g.come_back(player) {
                // for the others, it is a new player: say again where they are
                return emit("enter", json!({"player": player.name, "mode": "BedWars"}));
            }
            g.leave(player);
        }
        self.lobby(player);
    }

    /// `rooms`: every arena, for a screen of maps: `id`, `world`, `mode` (solo, duplas, squad), `state` (free, waiting, playing), `players` and `max`.
    /// `online`: how many are in matches. `matches`: the ones being played ([`Game::map`]). `top` (`stat`, `count`): the best of a statistic
    /// (`kills`, `deaths`, `wins`, `finals`, `beds`), as `[[name, number]]`.
    fn on_request(&mut self, _from: &str, name: &str, data: &Value) -> Result<Value, String> {
        match name {
            "online" => Ok(json!(self.games.iter().map(Game::players).sum::<usize>())),
            "rooms" => {
                let room = |a: &Arena| {
                    let game = self.games.iter().find(|g| g.arena.world == a.world);
                    let here = game.filter(|g| g.arena.mode == a.mode);
                    let state = match game {
                        None => "free",
                        Some(_) if here.is_some_and(Game::has_room) => "waiting",
                        Some(_) => "playing",
                    };
                    json!({"id": a.name, "world": a.world, "mode": a.mode.name().to_lowercase(), "state": state, "players": here.map_or(0, Game::players), "max": a.max_players()})
                };
                Ok(json!(self.arenas.iter().map(room).collect::<Vec<_>>()))
            }
            "matches" => Ok(json!(self.games.iter().filter_map(Game::map).collect::<Vec<_>>())),
            "top" => {
                let stat = data["stat"].as_str().unwrap_or("wins");
                let mut all: Vec<(&String, u64)> = self.stats.iter().filter_map(|(n, s)| Some((n, *s.get(stat)?))).filter(|(_, v)| *v > 0).collect();
                all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
                all.truncate(data["count"].as_u64().unwrap_or(10) as usize);
                Ok(json!(all))
            }
            _ => Err(format!("unknown request {name}")),
        }
    }

    fn on_quit(&mut self, player: &Player) {
        self.choosing.remove(&player.name);
        self.editing.remove(&player.name);
        if let Some(g) = self.game_of(player) {
            g.disconnect(player);
        }
    }

    fn on_command(&mut self, player: &Player, command: &str, args: &[String]) {
        if command == "bwfav" {
            return self.edit_favorites(player);
        }
        let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or_default();
        match arg(0) {
            "jogar" => match Mode::parse(arg(1)) {
                Some(mode) => self.play(player, mode, args.get(2).map(String::as_str)),
                None => self.open_menu(player),
            },
            "sair" => self.go(player),
            "stats" => self.show_stats(player),
            "iniciar" => {
                if !self.game_of(player).is_some_and(Game::force) {
                    player.send_message("§cEntre em uma partida que ainda não começou.");
                }
            }
            "tempo" => {
                let Some(g) = self.game_of(player) else { return player.send_message("§cEntre em uma partida primeiro.") };
                match arg(1).parse() {
                    Ok(second) => {
                        g.skip_to(second);
                        player.send_message(&format!("§aA partida foi para o segundo {second}."));
                    }
                    Err(_) => player.send_message("§cO segundo precisa ser um número a partir de 0."),
                }
            }
            "favoritos" => self.edit_favorites(player),
            "semstats" => match self.game_of(player) {
                Some(g) => {
                    g.no_stats = !g.no_stats;
                    player.send_message(if g.no_stats { "§eEsta partida não vai contar nas estatísticas." } else { "§aEsta partida volta a contar nas estatísticas." });
                }
                None => player.send_message("§cEntre em uma partida primeiro."),
            },
            "loja" => {
                let Some(g) = self.game_of(player) else { return player.send_message("§cEntre em uma partida primeiro.") };
                g.open_shop_for(player, arg(1) == "melhorias");
            }
            _ => self.open_menu(player),
        }
    }

    fn on_menu_click(&mut self, player: &Player, menu: &str, slot: u32) {
        if menu == "favorites" {
            return self.favorites_click(player, slot);
        }
        if menu == "shop" {
            if let Some(g) = self.game_of(player) {
                g.on_click(player, slot);
            }
            return;
        }
        let mode = self.choosing.get(&player.name).copied().unwrap_or(Mode::Solo);
        match slot {
            2 | 4 | 6 => {
                let clicked = Mode::ALL[(slot as usize - 2) / 2];
                if clicked == mode {
                    player.close_menu();
                    self.play(player, mode, None);
                } else {
                    self.choose(player, clicked, false);
                }
            }
            9.. => {
                let Some(name) = self.arenas_of(mode).get(slot as usize - 9).map(|a| a.name.clone()) else { return };
                player.close_menu();
                self.play(player, mode, Some(&name));
            }
            _ => {}
        }
    }

    fn on_menu_close(&mut self, player: &Player, menu: &str) {
        if menu == "favorites" {
            self.editing.remove(&player.name);
        }
        if menu == "shop" {
            if let Some(g) = self.game_of(player) {
                g.close_shop(player);
            }
        }
    }

    fn on_form(&mut self, player: &Player, form: &str, response: FormResponse) {
        if form == "quit" && response == FormResponse::Modal(true) {
            return self.go(player);
        }
        let FormResponse::Button(n) = response else { return };
        let Some(g) = self.game_of(player) else { return };
        if form == "team" {
            return g.change_team(player, n as usize);
        }
        if form != "watch" || !g.is_out(player) {
            return;
        }
        let wanted = form_data()[n as usize].clone();
        if let Some(info) = g.alive_names().iter().find(|(p, _)| wanted == p.name.as_str()).and_then(|(p, _)| p.info()) {
            player.teleport_to(&World::new(info.world), info.pos, info.yaw, info.pitch);
        }
    }

    fn on_entity_click(&mut self, player: &Player, entity: Entity, _attack: bool) {
        if let Some(g) = self.game_of(player) {
            g.click_npc(player, entity);
        }
    }

    fn on_block_punch(&mut self, player: &Player, block: &Block) -> bool {
        self.game_of(player).is_none_or(|g| g.on_punch(player, block))
    }

    fn on_item_use(&mut self, player: &Player, item: &str) -> bool {
        // `icons` of the config can turn a control into any other item
        let ours = OURS.contains(&item) || item.ends_with("_wool") || game::ICONS.with_borrow(|v| v.as_object().is_some_and(|m| m.values().any(|id| id == item)));
        if !ours {
            return true;
        }
        let Some(key) = player.held_item().and_then(|it| it.tag["bw"].as_str().map(String::from)) else { return true };
        self.control(player, &key);
        false
    }

    fn on_consume(&mut self, player: &Player, item: &Item) -> bool {
        let apple = match item.id.as_str() {
            "minecraft:golden_apple" => "item_golden_apple",
            "minecraft:enchanted_golden_apple" => "item_enchanted_apple",
            _ => "",
        };
        if !apple.is_empty() {
            if let Some(g) = self.game_of(player) {
                g.deeds.push((player.name.clone(), apple.into()));
            }
        }
        let Some(key) = item.tag["bw"].as_str() else { return true };
        !self.game_of(player).is_some_and(|g| g.drink(player, key))
    }

    fn on_item_drop(&mut self, player: &Player, item: &str) -> bool {
        match self.game_of(player) {
            Some(g) => g.may_drop(player, item),
            None => !self.is_ours(player) || is_builder(player),
        }
    }

    fn on_block_place(&mut self, player: &Player, block: &Block) -> bool {
        match self.game_of(player) {
            Some(g) => g.on_place(player, block),
            None => !self.is_ours(player) || is_builder(player),
        }
    }

    fn on_block_break(&mut self, player: &Player, block: &Block) -> bool {
        match self.game_of(player) {
            Some(g) => g.on_break(player, block),
            None => !self.is_ours(player) || is_builder(player),
        }
    }

    fn on_block_interact(&mut self, player: &Player, block: &Block) -> bool {
        match self.game_of(player) {
            Some(g) => g.on_interact(player, block),
            None => !self.is_ours(player) || is_builder(player),
        }
    }

    fn on_damage_event(&mut self, event: &mut DamageEvent) {
        let player = event.player.clone();
        if let Some(g) = self.game_of(&player) {
            return g.on_damage(event);
        }
        if self.is_ours(&player) {
            event.cancel();
            if event.cause == "void" {
                player.teleport_to_spawn();
            }
        }
    }

    fn on_death(&mut self, event: &mut DeathEvent) {
        // only by other ways than damage (/kill)
        let player = event.player.clone();
        if let Some(g) = self.game_of(&player) {
            g.kill(&player, &event.cause);
        } else if self.is_ours(&player) {
            player.teleport_to_spawn();
        } else {
            return;
        }
        event.cancel();
    }

    fn on_projectile_hit(&mut self, event: &mut ProjectileHitEvent) {
        let player = event.player.clone();
        if self.game_of(&player).is_some_and(|g| g.on_hit(event)) {
            event.cancel();
        }
    }

    fn on_chat(&mut self, player: &Player, message: &str) -> bool {
        if self.game_of(player).is_none() {
            return true;
        }
        let (mut name, mut text) = (player.name.clone(), message.to_string());
        if let Some(said) = self.ask_core("chat", json!({"player": player.name, "message": message})) {
            // null: muted, or it went to another channel
            let (Some(n), Some(t)) = (said["name"].as_str(), said["text"].as_str()) else { return false };
            (name, text) = (n.to_string(), t.to_string());
        }
        if let Some(g) = self.game_of(player) {
            g.chat(player, &name, &text);
        }
        false
    }

    fn on_task(&mut self, _task: u32) {
        self.ticks += STEP;
        for i in 0..self.games.len() {
            self.games[i].tick();
            if self.games[i].no_stats {
                self.games[i].deeds.clear();
                self.games[i].results.clear();
            }
            for (player, what) in std::mem::take(&mut self.games[i].deeds) {
                emit("metric", json!({"game": "bedwars", "player": player, "metric": format!("bedwars_{what}")}));
            }
            for (event, data) in std::mem::take(&mut self.games[i].news) {
                emit(event, data);
            }
            for (name, what) in std::mem::take(&mut self.games[i].results) {
                let event = match what {
                    "kills" => "kill",
                    "deaths" => "death",
                    "wins" => "win",
                    "games" => "played",
                    _ => "stat",
                };
                emit(event, json!({"game": "bedwars", "player": name, "stat": what}));
                let metric = match what {
                    "kills" => "kill",
                    "finals" => "final_kill",
                    "beds" => "bed_break",
                    "wins" => "win",
                    _ => "",
                };
                if !metric.is_empty() {
                    emit("metric", json!({"game": "bedwars", "player": name, "metric": format!("bedwars_{metric}")}));
                }
                *self.stats.entry(name).or_default().entry(what.into()).or_default() += 1;
                self.stats_changed = true;
            }
            for p in std::mem::take(&mut self.games[i].leaving) {
                self.follow(&p, i);
            }
        }
        for g in self.games.extract_if(.., |g| g.phase == Phase::Over) {
            let mut g = g;
            g.close();
        }
        if self.ticks % 600 == 0 {
            self.save_stats();
        }
    }
}

/// The shop as someone with everything would see it.
fn favorites_page(page: usize, f: &shop::Favorites) -> shop::Slots {
    let rich = shop::Buyer { wallet: [999; 4], ..Default::default() };
    shop::item_shop(page, &arena::COLORS[0], &rich, f)
}

/// Who may change the lobby.
fn is_builder(player: &Player) -> bool {
    player.info().is_some_and(|p| p.op && p.gamemode == GameMode::Creative)
}

ceres_plugin::plugin!(BedWars);
