//! Commands typed by players (CommandRequest) or on the server console, with target selectors
//! (@s, @p, @a, @r) and full administration, gameplay, world and UI commands.

use super::*;
use ceres_protocol::{CommandSpec, ItemDesc, Param, ParamType, level_event, title_type, window};
use ceres_world::{Weather, extra_data};

const EYE_HEIGHT: f32 = 1.62;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sender {
    Player(SessionId),
    Console,
}

fn parse_gamemode(s: &str) -> Option<(i32, &'static str)> {
    Some(match s.to_ascii_lowercase().as_str() {
        "survival" | "s" | "0" => (0, "Sobrevivência"),
        "creative" | "c" | "1" => (1, "Criativo"),
        "adventure" | "a" | "2" => (2, "Aventura"),
        "spectator" | "sp" | "3" | "6" => (6, "Espectador"),
        _ => return None,
    })
}

fn parse_difficulty(s: &str) -> Option<(i32, &'static str)> {
    Some(match s.to_ascii_lowercase().as_str() {
        "peaceful" | "p" | "0" => (0, "Pacífico"),
        "easy" | "e" | "1" => (1, "Fácil"),
        "normal" | "n" | "2" => (2, "Normal"),
        "hard" | "h" | "3" => (3, "Difícil"),
        _ => return None,
    })
}

/// "~", "~5", "-3.5" relative to `base`.
fn coord(s: &str, base: f32) -> Option<f32> {
    match s.strip_prefix('~') {
        Some("") => Some(base),
        Some(rest) => rest.parse::<f32>().ok().map(|v| base + v),
        None => s.parse::<f32>().ok().filter(|v| v.is_finite()),
    }
}

impl Server {
    /// Built-in commands plus the ones of enabled plugins.
    pub(crate) fn command_list(&self) -> (Vec<CommandSpec>, Vec<(String, Vec<String>)>) {
        let (mut commands, mut enums) = self.builtin_commands();
        self.add_plugin_commands(&mut commands, &mut enums);
        (commands, enums)
    }

    pub(crate) fn is_builtin_command(&self, name: &str) -> bool {
        matches!(name, "?" | "status" | "anticheat" | "save" | "perms") || self.builtin_names().contains(name)
    }

    /// Always the same: asked for each command typed, and for each one of a list sent.
    fn builtin_names(&self) -> &'static HashSet<String> {
        static NAMES: std::sync::OnceLock<HashSet<String>> = std::sync::OnceLock::new();
        NAMES.get_or_init(|| self.builtin_commands().0.into_iter().map(|c| c.name).collect())
    }

    fn builtin_commands(&self) -> (Vec<CommandSpec>, Vec<(String, Vec<String>)>) {
        use ParamType as T;
        let worlds: Vec<String> = self.worlds.folders();
        let enums = vec![
            (
                "GameMode".to_string(),
                ["survival", "creative", "adventure", "spectator", "s", "c", "a", "sp"].map(String::from).to_vec(),
            ),
            ("World".to_string(), worlds),
            ("TimingsAction".to_string(), vec!["save".to_string()]),
            ("TimeSet".to_string(), vec!["set".to_string()]),
            ("TimeSpec".to_string(), ["day", "noon", "sunset", "night", "midnight", "sunrise"].map(String::from).to_vec()),
            ("Weather".to_string(), ["clear", "rain", "thunder"].map(String::from).to_vec()),
            ("Difficulty".to_string(), ["peaceful", "easy", "normal", "hard"].map(String::from).to_vec()),
            ("TitleAction".to_string(), ["title", "subtitle", "actionbar", "clear"].map(String::from).to_vec()),
            ("WhitelistOp".to_string(), ["on", "off", "add", "remove", "list"].map(String::from).to_vec()),
            ("GameRule".to_string(), ["dodaylightcycle", "keepinventory", "pvp"].map(String::from).to_vec()),
            ("Enchant".to_string(), durability::ENCHANT_NAMES.iter().map(|n| n.to_string()).collect()),
            ("Effect".to_string(), effects::EFFECT_NAMES.iter().map(|(n, _)| n.to_string()).collect()),
        ];
        let cmd = |name: &str, description: &str, overloads: Vec<Vec<Param>>| CommandSpec {
            name: name.into(),
            description: description.into(),
            overloads,
        };
        let commands = vec![
            cmd("help", "Lista os comandos", vec![vec![]]),
            cmd("list", "Mostra quem está online", vec![vec![]]),
            cmd("worlds", "Lista os mundos carregados", vec![vec![]]),
            cmd("timings", "Mostra quanto cada plugin gasta (segundos, ou save para gravar um arquivo)", vec![vec![Param::opt("segundos", T::Int)], vec![Param::new("save", T::Enum("TimingsAction".into()))]]),
            cmd("tps", "Mostra o TPS e estatísticas do servidor", vec![vec![]]),
            cmd("metrics", "Desempenho em detalhe: tick, CPU, rede, ping e pacotes", vec![vec![Param::opt("segundos", T::Int)]]),
            cmd("ac", "Anti-cheat: modo (off, alert, on) e pontos dos jogadores", vec![vec![Param::opt("modo", T::String)]]),
            cmd("say", "Manda uma mensagem para todos", vec![vec![Param::new("mensagem", T::Message)]]),
            cmd(
                "gamemode",
                "Muda o modo de jogo",
                vec![vec![Param::new("modo", T::Enum("GameMode".into())), Param::opt("jogador", T::Target)]],
            ),
            cmd(
                "tp",
                "Teleporta",
                vec![
                    vec![Param::new("destino", T::Position)],
                    vec![Param::new("destino", T::Target)],
                    vec![Param::new("jogador", T::Target), Param::new("destino", T::Position)],
                    vec![Param::new("jogador", T::Target), Param::new("destino", T::Target)],
                ],
            ),
            cmd(
                "give",
                "Dá um item a um jogador",
                vec![vec![
                    Param::new("jogador", T::Target),
                    Param::new("item", T::String),
                    Param::opt("quantidade", T::Int),
                    Param::opt("meta", T::Int),
                ]],
            ),
            cmd("clear", "Limpa o inventário", vec![vec![Param::opt("jogador", T::Target)]]),
            cmd("kill", "Mata um jogador", vec![vec![Param::opt("jogador", T::Target)]]),
            cmd(
                "summon",
                "Cria um mob",
                vec![vec![Param::new("mob", T::Enum("Mob".into())), Param::opt("posicao", T::Position)]],
            ),
            cmd(
                "noclip",
                "Atravessar blocos e voar sem sair do modo de jogo",
                vec![vec![Param::opt("estado", T::String), Param::opt("jogador", T::Target)]],
            ),
            cmd(
                "enchant",
                "Encanta o item na mão",
                vec![vec![
                    Param::new("jogador", T::Target),
                    Param::new("encantamento", T::Enum("Enchant".into())),
                    Param::opt("nivel", T::Int),
                ]],
            ),
            cmd(
                "xp",
                "Dá experiência (pontos, ou níveis com L no fim: 5L)",
                vec![vec![Param::new("quantidade", T::String), Param::opt("jogador", T::Target)]],
            ),
            cmd(
                "effect",
                "Dá ou remove efeitos",
                vec![
                    vec![
                        Param::new("jogador", T::Target),
                        Param::new("efeito", T::Enum("Effect".into())),
                        Param::opt("segundos", T::Int),
                        Param::opt("nivel", T::Int),
                        Param::opt("esconderParticulas", T::String),
                    ],
                    vec![Param::new("jogador", T::Target), Param::new("clear", T::String)],
                ],
            ),
            cmd(
                "world",
                "Vai para outro mundo (load/unload <nome> abre e fecha; copy <nome> <novo> copia; create <nome> [flat|void] cria)",
                vec![
                    vec![Param::new("mundo", T::Enum("World".into())), Param::opt("jogador", T::Target)],
                    vec![
                        // also any world name: one copied to the folder now is not in the list above
                        Param::new("subcomando", T::String),
                        Param::opt("nome", T::String),
                        Param::opt("tipo", T::String),
                    ],
                ],
            ),
            cmd(
                "time",
                "Muda a hora do mundo",
                vec![
                    vec![Param::new("hora", T::Enum("TimeSpec".into()))],
                    vec![Param::new("ticks", T::Int)],
                    vec![Param::new("mudar", T::Enum("TimeSet".into())), Param::new("hora", T::Enum("TimeSpec".into()))],
                    vec![Param::new("mudar", T::Enum("TimeSet".into())), Param::new("ticks", T::Int)],
                ],
            ),
            cmd(
                "weather",
                "Muda o clima do mundo",
                vec![vec![Param::new("clima", T::Enum("Weather".into())), Param::opt("segundos", T::Int)]],
            ),
            cmd(
                "difficulty",
                "Muda a dificuldade do servidor",
                vec![vec![Param::new("dificuldade", T::Enum("Difficulty".into()))]],
            ),
            cmd("setworldspawn", "Define o spawn do mundo", vec![vec![Param::opt("pos", T::Position)]]),
            cmd(
                "spawnpoint",
                "Define o spawn pessoal de um jogador",
                vec![vec![Param::opt("jogador", T::Target), Param::opt("pos", T::Position)]],
            ),
            cmd(
                "gamerule",
                "Altera regras do jogo",
                vec![vec![Param::new("regra", T::Enum("GameRule".into())), Param::opt("valor", T::String)]],
            ),
            cmd(
                "title",
                "Exibe título ou actionbar na tela",
                vec![vec![
                    Param::new("jogador", T::Target),
                    Param::new("tipo", T::Enum("TitleAction".into())),
                    Param::opt("texto", T::Message),
                ]],
            ),
            cmd(
                "toast",
                "Envia uma notificação toast",
                vec![vec![
                    Param::new("jogador", T::Target),
                    Param::new("titulo", T::String),
                    Param::new("mensagem", T::Message),
                ]],
            ),
            cmd(
                "transfer",
                "Transfere jogador para outro servidor",
                vec![vec![
                    Param::new("jogador", T::Target),
                    Param::new("endereco", T::String),
                    Param::opt("porta", T::Int),
                ]],
            ),
            cmd(
                "kick",
                "Expulsa um jogador do servidor",
                vec![vec![Param::new("jogador", T::Target), Param::opt("motivo", T::Message)]],
            ),
            cmd(
                "ban",
                "Bane um jogador",
                vec![vec![Param::new("jogador", T::String), Param::opt("motivo", T::Message)]],
            ),
            cmd("pardon", "Desbane um jogador", vec![vec![Param::new("jogador", T::String)]]),
            cmd("banlist", "Lista os jogadores banidos", vec![vec![]]),
            cmd(
                "whitelist",
                "Gerencia a whitelist",
                vec![vec![Param::new("acao", T::Enum("WhitelistOp".into())), Param::opt("jogador", T::String)]],
            ),
            cmd("save-all", "Salva todos os mundos", vec![vec![]]),
            cmd("backup", "Faz um backup dos mundos e jogadores agora (ou lista os backups)", vec![vec![], vec![Param::new("acao", T::Enum("BackupOp".into()))]]),
            cmd("stop", "Salva e desliga o servidor", vec![vec![]]),
            cmd("op", "Dá permissão de operador", vec![vec![Param::new("jogador", T::Target)]]),
            cmd(
                "perm",
                "Gerencia grupos e permissões",
                vec![vec![
                    Param::new("tipo", T::Enum("PermOp".into())),
                    Param::opt("nome", T::String),
                    Param::opt("acao", T::String),
                    Param::opt("valor", T::String),
                    Param::opt("valor2", T::String),
                ]],
            ),
            cmd("deop", "Tira a permissão de operador", vec![vec![Param::new("jogador", T::Target)]]),
            cmd("plugins", "Lista os plugins", vec![vec![]]),
            cmd("reload", "Recarrega (e recompila) os plugins sem desligar o servidor", vec![vec![]]),
            cmd(
                "plugin",
                "Liga ou desliga um plugin",
                vec![vec![Param::new("acao", T::Enum("PluginOp".into())), Param::new("nome", T::String)]],
            ),
        ];
        let mut enums = enums;
        enums.push(("PluginOp".to_string(), ["enable", "disable"].map(String::from).to_vec()));
        enums.push(("BackupOp".to_string(), vec!["list".to_string()]));
        enums.push(("PermOp".to_string(), ["group", "user", "check", "reload"].map(String::from).to_vec()));
        enums.push(("Mob".to_string(), self.summonable_names()));
        (commands, enums)
    }

    pub(crate) fn send_available_commands(&mut self, sid: SessionId) {
        let (commands, enums) = self.command_list();
        let visible: Vec<CommandSpec> = commands
            .into_iter()
            .filter(|c| self.may_run(Sender::Player(sid), &c.name))
            .collect();
        let pk = protocol::available_commands(&visible, &enums);
        if let Some(p) = self.players.get_mut(&sid) {
            p.out.push(pk);
        }
        self.refresh_shortcuts(sid);
    }

    /// Who may not be an operator but has `occator.shortcuts` gets the chat of one. The game only
    /// draws the shortcuts: each is a command, and asks for its own permission.
    pub(crate) fn refresh_shortcuts(&mut self, sid: SessionId) {
        let Some(name) = self.players.get(&sid).filter(|p| matches!(p.state, State::PreSpawn | State::Spawned)).map(|p| p.name.clone()) else { return };
        let has = self.resolved_of(&name).has("occator.shortcuts");
        let Some(p) = self.players.get_mut(&sid) else { return };
        if std::mem::replace(&mut p.ext.shortcuts, has) == has || p.op {
            return;
        }
        let abilities = protocol::update_abilities(&self.abilities_of(&self.players[&sid]));
        if let Some(p) = self.players.get_mut(&sid) {
            p.out.push(abilities);
        }
    }

    pub(crate) fn broadcast_available_commands(&mut self) {
        let sids: Vec<SessionId> =
            self.players.iter().filter(|(_, p)| p.state == State::Spawned).map(|(&sid, _)| sid).collect();
        for sid in sids {
            self.send_available_commands(sid);
        }
    }

    pub(crate) fn reply(&mut self, to: Sender, msg: &str) {
        match to {
            // the console turns the codes into colours, or leaves them out
            Sender::Console => println!("{msg}"),
            Sender::Player(sid) => {
                if let Some(p) = self.players.get_mut(&sid) {
                    p.out.push(protocol::system_message(msg));
                }
            }
        }
    }

    /// The game completes a player with the name in the list; a plugin may have put another there
    /// (a disguise): back to the real one.
    fn with_real_names(&self, line: &str) -> String {
        let mut shown = Vec::new();
        for p in self.players.values().filter(|p| p.state == State::Spawned) {
            let Some(info) = p.info.as_ref().filter(|i| i.name != p.name) else { continue };
            // a name that really is of someone means that one
            if !self.players.values().any(|q| q.name.eq_ignore_ascii_case(&info.name)) {
                shown.push((info.name.clone(), p.name.clone()));
            }
        }
        // "Ana Lua" before "Ana"
        shown.sort_by_key(|(look, _)| std::cmp::Reverse(look.len()));
        shown.iter().fold(line.to_string(), |line, (look, real)| replace_name(&line, look, real))
    }

    fn find_player(&self, name: &str) -> Option<SessionId> {
        let name = name.trim_start_matches('@').to_ascii_lowercase();
        let spawned = || self.players.iter().filter(|(_, p)| p.state == State::Spawned);
        spawned()
            .find(|(_, p)| p.name.to_ascii_lowercase() == name)
            .or_else(|| spawned().find(|(_, p)| p.name.to_ascii_lowercase().starts_with(&name)))
            .map(|(sid, _)| *sid)
    }

    /// Resolves selectors (`@s`, `@p`, `@a`, `@r`) or a player name into matching online sessions.
    pub(crate) fn resolve_targets(&mut self, sender: Sender, arg: Option<&str>) -> Vec<SessionId> {
        let spawned_sids = |srv: &Server| -> Vec<SessionId> {
            srv.players.iter().filter(|(_, p)| p.state == State::Spawned).map(|(&sid, _)| sid).collect()
        };
        match arg {
            None | Some("@s") => match sender {
                Sender::Player(sid) => vec![sid],
                Sender::Console => {
                    self.reply(sender, "§cO console precisa dizer qual jogador.");
                    Vec::new()
                }
            },
            Some("@a") => {
                let all = spawned_sids(self);
                if all.is_empty() {
                    self.reply(sender, "§cNenhum jogador online.");
                }
                all
            }
            Some("@r") => {
                let all = spawned_sids(self);
                if all.is_empty() {
                    self.reply(sender, "§cNenhum jogador online.");
                    Vec::new()
                } else {
                    let idx = (rand::random::<u32>() as usize) % all.len();
                    vec![all[idx]]
                }
            }
            Some("@p") => match sender {
                Sender::Player(me_sid) => {
                    let Some((world, pos)) = self.players.get(&me_sid).map(|p| (p.world, p.pos)) else {
                        return Vec::new();
                    };
                    self.players
                        .iter()
                        .filter(|(_, p)| p.state == State::Spawned && p.world == world)
                        .min_by(|(_, a), (_, b)| {
                            let da: f32 = (0..3).map(|i| (a.pos[i] - pos[i]).powi(2)).sum();
                            let db: f32 = (0..3).map(|i| (b.pos[i] - pos[i]).powi(2)).sum();
                            da.total_cmp(&db)
                        })
                        .map(|(&sid, _)| vec![sid])
                        .unwrap_or_default()
                }
                Sender::Console => spawned_sids(self).into_iter().take(1).collect(),
            },
            Some(name) => match self.find_player(name) {
                Some(sid) => vec![sid],
                None => {
                    self.reply(sender, &format!("§cJogador não encontrado: {name}"));
                    Vec::new()
                }
            },
        }
    }

    fn target(&mut self, sender: Sender, arg: Option<&str>) -> Option<SessionId> {
        self.resolve_targets(sender, arg).into_iter().next()
    }

    pub(crate) fn set_gamemode(&mut self, sid: SessionId, mode: i32) {
        let Some(p) = self.players.get(&sid) else { return };
        if p.gamemode != mode && p.state == State::Spawned {
            let ev = serde_json::json!({"event": "gamemode", "player": p.name, "from": p.gamemode, "to": mode});
            if !self.plugins_allow(ev) {
                return;
            }
        }
        let Some(p) = self.players.get_mut(&sid) else { return };
        let hands = (p.gamemode == 6) != (mode == 6); // spectators show none
        p.gamemode = mode;
        if mode != 1 && mode != 6 {
            p.flying = false;
        }
        p.out.push(protocol::set_player_game_type(mode));
        let eid = p.entity_id;
        let abilities = protocol::update_abilities(&self.abilities_of(self.players.get(&sid).unwrap()));
        self.players.get_mut(&sid).unwrap().out.push(abilities.clone());
        // the others must know too: their client refuses to attack a player it thinks is in creative
        self.tell_watchers(sid, &protocol::update_player_game_type(mode, eid));
        self.tell_watchers(sid, &abilities);
        if hands {
            self.broadcast_equipment(sid);
        }
    }

    /// Moves a player to `feet` in their current world.
    pub(crate) fn teleport(&mut self, sid: SessionId, feet: [f32; 3]) {
        self.dismount(sid);
        self.close_container(sid, true);
        self.stop_sleeping(sid);
        let Some(p) = self.players.get_mut(&sid) else { return };
        let from = p.pos;
        p.pos = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
        p.ext.step = None; // the teleport tells
        p.ext.trail.jump(self.lot, feet);
        p.teleport_to = Some(p.pos);
        p.fall_start_y = None;
        let (eid, pos, rot) = (p.entity_id, p.pos, p.rot);
        let pk = protocol::move_player(eid, pos, rot[0], rot[1], rot[2], 2, false);
        p.out.push(pk.clone());
        self.tell_watchers(sid, &pk);
        // the game takes only the place from that one for another player; this one turns them
        self.tell_watchers(sid, &protocol::move_entity(eid, pos, rot[0], rot[1], rot[2], true));
        self.update_view(sid);
        if (0..3).any(|i| (from[i] - pos[i]).abs() > 16.0) {
            self.appear(sid);
        }
        self.follow_menu(sid);
    }

    /// Moves a player to another loaded world, at its safe spawn.
    pub(crate) fn switch_world(&mut self, sid: SessionId, world: usize) {
        self.switch_world_at(sid, world, None);
    }

    /// Moves a player to another loaded world, at `feet` (None: its safe spawn).
    pub(crate) fn switch_world_at(&mut self, sid: SessionId, world: usize, feet: Option<[f32; 3]>) {
        if self.players.get(&sid).is_some_and(|p| p.world != world) {
            self.dismount(sid);
        }
        self.stop_cracks(sid);
        self.stop_sleeping(sid);
        self.close_menu(sid, true, true);
        let Some(p) = self.players.get(&sid) else { return };
        let old = p.world;
        if old == world {
            return;
        }
        self.disappear(sid);
        self.leave_things(sid);
        let mut gone: Vec<i64> = self.mobs.iter().filter(|m| m.world == old).map(|m| m.entity_id).collect();
        gone.extend(self.puppets.iter().filter(|o| o.world == old).map(|o| o.eid));

        let spawn = self.worlds.worlds[world].safe_spawn(&self.gd);
        let feet = feet.unwrap_or([spawn[0] as f32 + 0.5, spawn[1] as f32, spawn[2] as f32 + 0.5]);
        self.close_container(sid, true);
        let time = self.worlds.worlds[world].time as i32;
        let daylight = self.worlds.worlds[world].do_daylight_cycle;
        let p = self.players.get_mut(&sid).unwrap();
        p.ext.guard.moved_by_server(40);
        for e in gone {
            p.out.push(protocol::remove_actor(e));
        }
        p.out.push(protocol::level_event(level_event::STOP_THUNDER, [0.0; 3], 0));
        p.out.push(protocol::level_event(level_event::STOP_RAIN, [0.0; 3], 0));
        // another dimension (nether or end worlds): the client switches with its loading screen
        let dimension = self.worlds.worlds[world].bedrock_dimension();
        let p = self.players.get_mut(&sid).unwrap();
        if p.dimension != dimension {
            let at = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
            p.out.push(protocol::change_dimension(dimension as i32, at, false));
            p.dimension = dimension;
        } else {
            // same dimension: the client keeps the terrain of the old world and would show it on the
            // horizon of the new one. It is emptied before the chunk publisher moves, because chunks
            // out of its range are not accepted; the ones about to be sent again are left alone.
            let (x, z, r) = ((feet[0].floor() as i32) >> 4, (feet[2].floor() as i32) >> 4, p.radius.max(0));
            for (cx, cz) in p.sent.iter().filter(|(cx, cz)| (cx - x).pow(2) + (cz - z).pow(2) > r * r) {
                p.out.push(ceres_world::empty_chunk(*cx, *cz, dimension));
            }
        }
        p.world = world;
        (p.ext.preview, p.ext.preview_next, p.ext.preview_moved) = (None, None, false);
        p.sent.clear();
        p.queue.clear();
        p.ext.far.clear();
        p.ext.bare.clear();
        p.ext.bossbar = None; // shown again by the next update, whatever the client kept
        p.center = None;
        p.fall_start_y = None;
        p.pos = [feet[0], feet[1] + EYE_HEIGHT, feet[2]];
        p.out.push(protocol::daylight_cycle(daylight));
        p.out.push(protocol::set_time(time));
        p.out.push(protocol::set_world_spawn(spawn));
        self.sync_recipes(sid);
        self.show_players_in_world(sid);
        self.fit_radius(sid, false);
        self.teleport(sid, feet);
        let ev = serde_json::json!({
            "event": "world_change", "player": self.players[&sid].name,
            "from": self.worlds.worlds[old].folder, "to": self.worlds.worlds[world].folder,
        });
        self.plugin_event_all(ev);
    }

    /// `//wand` is the command `/wand` of a plugin; any other slash at the start is only how commands are
    /// typed. `/wand` is taken for it too when nothing is called `wand`.
    fn without_slash<'a>(&self, line: &'a str) -> &'a str {
        let bare = line.trim_start_matches('/');
        let start = line.len() - bare.len();
        if start == 0 {
            return line;
        }
        let name = bare.split_whitespace().next().unwrap_or_default().to_ascii_lowercase();
        let double = self.plugin_command(&format!("/{name}")).is_some();
        if double && (start > 1 || (self.plugin_command(&name).is_none() && !self.is_builtin_command(&name))) { &line[start - 1..] } else { bare }
    }

    pub(crate) fn run_command(&mut self, sender: Sender, line: &str) {
        let line = self.without_slash(line.trim());
        let Some(name) = line.split_whitespace().next().map(|s| s.to_ascii_lowercase()) else { return };
        if let Sender::Player(sid) = sender {
            if let Some(p) = self.players.get(&sid) {
                println!("[Command] {}: /{line}", p.name);
            }
            if !self.command_allowed(sid, line) {
                return;
            }
        }
        if let Some(command) = self.plugin_command(&name) {
            let rest = line[name.len()..].trim_start();
            return self.run_plugin_command(sender, &name, rest, command);
        }
        self.run_builtin(sender, line);
    }

    /// One of the server's own commands, after the plugins had their say.
    pub(crate) fn run_builtin(&mut self, sender: Sender, line: &str) {
        let line = &self.with_real_names(line);
        let mut args = arguments(line, |name| self.players.values().any(|p| p.name.eq_ignore_ascii_case(name))).into_iter();
        let Some(name) = args.next().map(|s| s.to_ascii_lowercase()) else { return };
        let args: Vec<&str> = args.collect();
        let node = match name.as_str() {
            "?" => "help",
            "status" => "tps",
            "anticheat" => "ac",
            "save" => "save-all",
            "perms" => "perm",
            "gm" => "gamemode",
            "teleport" => "tp",
            "mv" => "world",
            "unban" => "pardon",
            n => n,
        };
        if !self.can_use_command(sender, node) {
            self.reply(sender, "§cVocê não tem permissão para usar este comando.");
            return;
        }
        match name.as_str() {
            "plugins" | "reload" | "plugin" => self.plugin_admin_command(sender, &name, &args),
            "help" | "?" => {
                let (commands, _) = self.command_list();
                let list: Vec<String> = commands
                    .iter()
                    .filter(|c| self.may_run(sender, &c.name))
                    .map(|c| format!("§e/{}§r - {}", c.name, c.description))
                    .collect();
                self.reply(sender, &format!("§6Comandos:\n{}", list.join("\n")));
            }
            "list" => {
                // a player gets the names of the player list (a disguise), and nobody in vanish
                let asks = if let Sender::Player(sid) = sender { Some(sid) } else { None };
                let shown = |p: &&Player| p.state == State::Spawned && !asks.is_some_and(|sid| self.secret(sid, p));
                let name = |p: &Player| p.info.as_ref().filter(|_| asks.is_some()).map_or(&p.name, |i| &i.name).clone();
                let names: Vec<String> = self.players.values().filter(shown).map(name).collect();
                self.reply(
                    sender,
                    &format!("§6Online ({}/{}):§r {}", names.len(), self.cfg.max_players, names.join(", ")),
                );
            }
            "worlds" => {
                let list: Vec<String> = self
                    .worlds
                    .worlds
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| w.is_open())
                    .map(|(i, w)| {
                        let n = self.players.values().filter(|p| p.world == i && p.state == State::Spawned).count();
                        format!(
                            "§e{}§r ({} jogador{}, {} chunks, em {} {})",
                            w.folder,
                            n,
                            if n == 1 { "" } else { "es" },
                            w.loaded_chunk_count(),
                            w.spawn[0],
                            w.spawn[2]
                        )
                    })
                    .collect();
                self.reply(sender, &format!("§6Mundos:§r {}", list.join(", ")));
                let closed: Vec<String> = self.worlds.folders().into_iter().filter(|f| self.world_index(f).is_none()).collect();
                if !closed.is_empty() {
                    self.reply(sender, &format!("§7Fechados (/world <nome> abre): {}", closed.join(", ")));
                }
            }
            "ac" => self.cmd_anticheat(sender, &args),
            "metrics" => self.cmd_metrics(sender, &args),
            "timings" => self.cmd_timings(sender, &args),
            "tps" | "status" => {
                let line = self.status_line();
                self.reply(sender, &line);
            }
            "say" => {
                let who = match sender {
                    Sender::Console => "Servidor".to_string(),
                    Sender::Player(sid) => self.players.get(&sid).map(|p| p.name.clone()).unwrap_or_default(),
                };
                let msg = protocol::system_message(&format!("§d[{who}] {}", args.join(" ")));
                self.broadcast(&msg, |_, _| true);
                println!("[{who}] {}", args.join(" "));
            }
            "gamemode" | "gm" => {
                let Some((mode, label)) = args.first().and_then(|m| parse_gamemode(m)) else {
                    return self.reply(sender, "§cUso: /gamemode <survival|creative|adventure|spectator> [jogador]");
                };
                let targets = self.resolve_targets(sender, args.get(1).copied());
                for target in targets {
                    self.set_gamemode(target, mode);
                    let tname = self.players[&target].name.clone();
                    self.reply(Sender::Player(target), &format!("§aSeu modo de jogo agora é {label}."));
                    if sender != Sender::Player(target) {
                        self.reply(sender, &format!("§aModo de jogo de {tname} agora é {label}."));
                    }
                }
            }
            "tp" | "teleport" => self.cmd_tp(sender, &args),
            "give" => self.cmd_give(sender, &args),
            "clear" => {
                let targets = self.resolve_targets(sender, args.first().copied());
                for target in targets {
                    let tname = if let Some(p) = self.players.get_mut(&target) {
                        p.inventory.clear();
                        p.name.clone()
                    } else {
                        continue;
                    };
                    self.sync_full_inventory(target);
                    self.broadcast_equipment(target);
                    self.reply(Sender::Player(target), "§aSeu inventário foi limpo.");
                    if sender != Sender::Player(target) {
                        self.reply(sender, &format!("§aInventário de {tname} limpo."));
                    }
                }
            }
            "noclip" => {
                let state = args.first().map(|s| s.to_ascii_lowercase());
                let targets = self.resolve_targets(sender, args.get(1).copied());
                if targets.is_empty() {
                    return self.reply(sender, "§cNenhum jogador encontrado.");
                }
                for t in targets {
                    let Some(p) = self.players.get_mut(&t) else { continue };
                    let on = match state.as_deref() {
                        Some("on") | Some("true") | Some("ligar") => true,
                        Some("off") | Some("false") | Some("desligar") => false,
                        _ => !p.noclip,
                    };
                    p.noclip = on;
                    // flying keeps a no-clip player from falling through the ground
                    p.flying = on || (p.flying && (p.gamemode == 1 || p.gamemode == 6));
                    p.fall_start_y = None;
                    let abilities = self.abilities_of(&self.players[&t]);
                    let p = self.players.get_mut(&t).unwrap();
                    p.out.push(protocol::update_abilities(&abilities));
                    let msg = if on { "§aNoClip ligado: você atravessa blocos e pode voar." } else { "§eNoClip desligado." };
                    p.out.push(protocol::system_message(msg));
                }
                self.reply(sender, "§aNoClip atualizado.");
            }
            "enchant" => {
                let usage = "§cUso: /enchant <jogador> <encantamento> [nível 1-32767]";
                let (Some(target), Some(what)) = (args.first(), args.get(1)) else { return self.reply(sender, usage) };
                let name = what.strip_prefix("minecraft:").unwrap_or(what).to_ascii_lowercase();
                let id = durability::ENCHANT_NAMES
                    .iter()
                    .position(|n| *n == name)
                    .or_else(|| name.parse::<usize>().ok().filter(|i| *i < durability::ENCHANT_NAMES.len()));
                let Some(id) = id else { return self.reply(sender, "§cEncantamento desconhecido.") };
                let Ok(level) = args.get(2).map_or(Ok(1), |s| s.parse::<i16>()) else { return self.reply(sender, usage) };
                let level = level.max(1);
                let targets = self.resolve_targets(sender, Some(target));
                let mut done = 0;
                for t in targets {
                    let Some(p) = self.players.get_mut(&t) else { continue };
                    let slot = (p.inventory.held_slot as usize).min(8);
                    let mut item = p.inventory.main[slot].clone();
                    if item.is_empty() {
                        continue;
                    }
                    durability::set_enchant(&mut item, id as i16, level);
                    p.inventory.set_main(slot, item);
                    p.out.push(protocol::inventory_slot(window::INVENTORY as u32, slot as u32, &p.inventory.main[slot]));
                    self.broadcast_equipment(t);
                    done += 1;
                }
                if done == 0 {
                    return self.reply(sender, "§cNinguém com item na mão.");
                }
                self.reply(sender, &format!("§a{} {level} aplicado.", durability::ENCHANT_NAMES[id]));
            }
            "xp" => {
                let usage = "§cUso: /xp <quantidade>[L] [jogador]";
                let Some(amount) = args.first() else { return self.reply(sender, usage) };
                let (levels, number) = match amount.strip_suffix(['L', 'l']) {
                    Some(n) => (true, n),
                    None => (false, *amount),
                };
                let Ok(value) = number.parse::<i64>() else { return self.reply(sender, usage) };
                let value = value.clamp(-1_000_000, 1_000_000);
                let targets = self.resolve_targets(sender, args.get(1).copied());
                if targets.is_empty() {
                    return self.reply(sender, "§cNenhum jogador encontrado.");
                }
                for t in targets {
                    if levels {
                        self.add_xp_levels(t, value);
                    } else {
                        self.add_xp(t, value);
                    }
                }
                let what = if levels { "níveis" } else { "pontos de experiência" };
                self.reply(sender, &format!("§a{value} {what} dados."));
            }
            "effect" => {
                let usage = "§cUso: /effect <jogador> <efeito|clear> [segundos] [nível 0-255] [true]";
                let (Some(target), Some(what)) = (args.first(), args.get(1)) else { return self.reply(sender, usage) };
                let targets = self.resolve_targets(sender, Some(target));
                if targets.is_empty() {
                    return self.reply(sender, "§cNenhum jogador encontrado.");
                }
                if what.eq_ignore_ascii_case("clear") {
                    for t in targets {
                        self.clear_effects(t);
                    }
                    return self.reply(sender, "§aEfeitos removidos.");
                }
                let Some(id) = effects::effect_id(what) else { return self.reply(sender, "§cEfeito desconhecido.") };
                let seconds = match args.get(2).map(|s| s.parse::<u32>()) {
                    None => Some(30),
                    Some(Ok(0)) => {
                        for t in targets {
                            self.remove_effect(t, id);
                        }
                        return self.reply(sender, &format!("§aEfeito {} removido.", effects::effect_name(id)));
                    }
                    Some(Ok(s)) => Some(s),
                    Some(Err(_)) if args[2].eq_ignore_ascii_case("infinite") => None,
                    Some(Err(_)) => return self.reply(sender, usage),
                };
                let Ok(level) = args.get(3).map_or(Ok(0), |s| s.parse::<u8>()) else { return self.reply(sender, usage) };
                let particles = !args.get(4).is_some_and(|s| s.eq_ignore_ascii_case("true"));
                for t in targets {
                    self.add_effect(t, id, level, seconds, particles);
                }
                self.reply(sender, &format!("§aEfeito {} {} aplicado.", effects::effect_name(id), level + 1));
            }
            "summon" => self.cmd_summon(sender, &args),
            "kill" => {
                let targets = self.resolve_targets(sender, args.first().copied());
                for target in targets {
                    let Some(tname) = self.players.get(&target).map(|p| p.name.clone()) else { continue };
                    self.kill_player(target, &format!("§c{tname} morreu"), combat::Source::of("command"));
                }
            }
            "world" | "mv" => {
                if args.first().is_some_and(|s| s.eq_ignore_ascii_case("create")) {
                    let usage = "§cUso: /world create <nome> [normal [semente] | java [overworld|nether|end] [semente] | flat [camadas] | void]\n\
                                 §7camadas: de baixo para cima, ex.: bedrock,2*dirt,grass_block";
                    let Some(wname) = args.get(1) else {
                        return self.reply(sender, usage);
                    };
                    let clean: String =
                        wname.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-').collect();
                    if clean.is_empty() {
                        return self.reply(sender, "§cNome de mundo inválido.");
                    }
                    use ceres_world::generator;
                    let kind = args.get(2).map(|s| s.to_ascii_lowercase()).unwrap_or_else(|| "flat".into());
                    let extra = args.get(3).copied();
                    let wgen = match kind.as_str() {
                        "void" => ceres_world::Generator::None,
                        "flat" | "plano" => {
                            let layers = match extra {
                                Some(text) => match generator::parse_layers(text) {
                                    Some(l) if l.iter().all(|(n, _)| self.gd.default_block(n).is_some()) => l,
                                    _ => return self.reply(sender, "§cCamadas inválidas (bloco desconhecido?). Ex.: bedrock,2*dirt,grass_block"),
                                },
                                None => generator::default_flat_layers(),
                            };
                            ceres_world::Generator::Flat { layers, biome: 1, bottom: 0 }
                        }
                        "normal" => {
                            // a number, or any text (hashed), or random
                            let seed = match extra {
                                Some(s) => s.parse::<i64>().unwrap_or_else(|_| {
                                    s.bytes().fold(0i64, |h, b| h.wrapping_mul(31).wrapping_add(b as i64))
                                }),
                                None => rand::random::<i64>(),
                            };
                            ceres_world::Generator::Normal { seed }
                        }
                        "java" => {
                            // Java Edition generation from data/worldgen (Terralith, Incendium...)
                            let dimension = match extra.map(|s| s.to_ascii_lowercase()).as_deref() {
                                None | Some("overworld") | Some("normal") => "minecraft:overworld",
                                Some("nether") | Some("the_nether") => "minecraft:the_nether",
                                Some("end") | Some("the_end") => "minecraft:the_end",
                                Some(other) => return self.reply(sender, &format!("§cDimensão desconhecida: {other} (overworld, nether ou end)")),
                            };
                            let seed = match args.get(4) {
                                Some(s) => s.parse::<i64>().unwrap_or_else(|_| s.bytes().fold(0i64, |h, b| h.wrapping_mul(31).wrapping_add(b as i64))),
                                None => rand::random::<i64>(),
                            };
                            ceres_world::Generator::Java { dimension: dimension.to_string(), seed }
                        }
                        _ => return self.reply(sender, usage),
                    };
                    let label = match &wgen {
                        ceres_world::Generator::Normal { seed } => format!("normal, semente {seed}"),
                        ceres_world::Generator::Java { dimension, seed } => format!("Java {dimension}, semente {seed}"),
                        ceres_world::Generator::None => "void".into(),
                        _ => "flat".into(),
                    };
                    match self.worlds.create_world(&clean, &wgen, &self.gd) {
                        Ok(_) => {
                            self.world_news(&clean, true);
                            self.broadcast_available_commands();
                            self.reply(sender, &format!("§aMundo \"{clean}\" ({label}) criado! Use /world {clean}"));
                        }
                        Err(e) => self.reply(sender, &format!("§cFalha ao criar mundo: {e}")),
                    }
                    return;
                }
                if let [word, from, to] = &args[..]
                    && word.eq_ignore_ascii_case("copy")
                {
                    let to = arrivals::plain_name(to);
                    let done = self.worlds.folders().into_iter().find(|f| f.eq_ignore_ascii_case(from)).ok_or_else(|| "não existe essa pasta em worlds/".to_string());
                    return match done.and_then(|from| self.worlds.copy_world(&from, &to)) {
                        Ok(()) => {
                            self.broadcast_available_commands();
                            self.reply(sender, &format!("§aMundo {from} copiado para {to}. Use /world {to}"))
                        }
                        Err(e) => self.reply(sender, &format!("§cNão deu para copiar: {e}")),
                    };
                }
                let Some(wname) = args.first() else {
                    return self.reply(sender, "§cUso: /world <mundo> [jogador] | /world load|unload <mundo> | /world copy <mundo> <nome> | /world create <nome> [normal|flat|void]");
                };
                // `load` and `unload` are also fine names for a world: they count only with a name after
                if let (true, Some(name)) = (wname.eq_ignore_ascii_case("unload"), args.get(1)) {
                    let Some(wi) = self.world_index(name) else {
                        return self.reply(sender, &format!("§cO mundo {name} não está aberto. Veja /worlds"));
                    };
                    let folder = self.worlds.worlds[wi].folder.clone();
                    match self.unload_world(wi) {
                        Ok(()) => self.reply(sender, &format!("§aMundo {folder} fechado: a pasta dele já pode ser trocada.")),
                        Err(e) => self.reply(sender, &format!("§cNão deu para fechar {folder}: {e}")),
                    }
                    return self.broadcast_available_commands();
                }
                let only_load = wname.eq_ignore_ascii_case("load") && args.len() > 1;
                let wname = if only_load { &args[1] } else { wname };
                let wi = match self.world_for_command(wname, sender, line) {
                    Ok(Some(wi)) => wi,
                    Ok(None) => return,
                    Err(e) => return self.reply(sender, &format!("§cNão deu para abrir {wname}: {e}. Veja /worlds")),
                };
                if only_load {
                    let folder = self.worlds.worlds[wi].folder.clone();
                    return self.reply(sender, &format!("§aMundo {folder} aberto! Use /world {folder}"));
                }
                let targets = self.resolve_targets(sender, args.get(1).copied());
                let folder = self.worlds.worlds[wi].folder.clone();
                let mut sent = Vec::new();
                for target in targets {
                    let spawn = self.worlds.worlds[wi].safe_spawn(&self.gd);
                    let feet = [spawn[0] as f32 + 0.5, spawn[1] as f32, spawn[2] as f32 + 0.5];
                    if !self.teleport_allowed(target, wi, feet, "command") {
                        continue;
                    }
                    self.switch_world(target, wi);
                    self.reply(Sender::Player(target), &format!("§aVocê foi para o mundo {folder}."));
                    if sender != Sender::Player(target) {
                        sent.extend(self.players.get(&target).map(|p| p.name.clone()));
                    }
                }
                if !sent.is_empty() {
                    self.reply(sender, &format!("§aMundo {folder}: {}.", sent.join(", ")));
                }
            }
            "time" => {
                let spec = if args.first() == Some(&"set") { args.get(1) } else { args.first() };
                let time = match spec.copied() {
                    Some("day") => 1000,
                    Some("noon") => 6000,
                    Some("sunset") => 12000,
                    Some("night") => 13000,
                    Some("midnight") => 18000,
                    Some("sunrise") => 23000,
                    Some(n) => match n.parse::<i64>() {
                        Ok(v) => v,
                        Err(_) => return self.reply(sender, "§cUso: /time <day|noon|sunset|night|midnight|sunrise|ticks>"),
                    },
                    None => return self.reply(sender, "§cUso: /time <day|noon|sunset|night|midnight|sunrise|ticks>"),
                };
                let world = self.sender_world(sender);
                self.worlds.worlds[world].time = time;
                self.worlds.worlds[world].mark_level_dat_dirty();
                self.tell_world(world, &protocol::set_time(time as i32));
                self.reply(sender, &format!("§aHora definida para {time}."));
            }
            "weather" => {
                let Some(kind) = args.first() else {
                    return self.reply(sender, "§cUso: /weather <clear|rain|thunder> [segundos]");
                };
                let secs: u32 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(300).clamp(1, 86400);
                let world = self.sender_world(sender);
                let (w, label) = match kind.to_ascii_lowercase().as_str() {
                    "clear" | "sun" => (Weather::Clear, "limpo"),
                    "rain" => (Weather::Rain, "chuva"),
                    "thunder" => (Weather::Thunder, "tempestade"),
                    _ => return self.reply(sender, "§cUso: /weather <clear|rain|thunder> [segundos]"),
                };
                self.worlds.worlds[world].weather = w;
                self.worlds.worlds[world].weather_ticks = if w == Weather::Clear { 0 } else { secs * 20 };
                match w {
                    Weather::Clear => {
                        self.broadcast(&protocol::level_event(level_event::STOP_THUNDER, [0.0; 3], 0), |_, p| {
                            p.world == world
                        });
                        self.broadcast(&protocol::level_event(level_event::STOP_RAIN, [0.0; 3], 0), |_, p| {
                            p.world == world
                        });
                    }
                    Weather::Rain => {
                        self.broadcast(&protocol::level_event(level_event::STOP_THUNDER, [0.0; 3], 0), |_, p| {
                            p.world == world
                        });
                        self.broadcast(&protocol::level_event(level_event::START_RAIN, [0.0; 3], 65535), |_, p| {
                            p.world == world
                        });
                    }
                    Weather::Thunder => {
                        self.broadcast(&protocol::level_event(level_event::START_RAIN, [0.0; 3], 65535), |_, p| {
                            p.world == world
                        });
                        self.broadcast(&protocol::level_event(level_event::START_THUNDER, [0.0; 3], 65535), |_, p| {
                            p.world == world
                        });
                    }
                }
                self.reply(sender, &format!("§aClima alterado para {label}."));
            }
            "difficulty" => {
                let Some((diff, label)) = args.first().and_then(|d| parse_difficulty(d)) else {
                    return self.reply(sender, "§cUso: /difficulty <peaceful|easy|normal|hard>");
                };
                self.cfg.difficulty = diff;
                self.broadcast(&protocol::set_difficulty(diff as u32), |_, _| true);
                self.reply(sender, &format!("§aDificuldade alterada para {label}."));
            }
            "setworldspawn" => {
                let (world, pos) = match (args.len(), sender) {
                    (0, Sender::Player(sid)) => {
                        let Some(p) = self.players.get(&sid) else { return };
                        (
                            p.world,
                            [p.pos[0].floor() as i32, (p.pos[1] - EYE_HEIGHT).round() as i32, p.pos[2].floor() as i32],
                        )
                    }
                    (3, _) => {
                        let base = match sender {
                            Sender::Player(sid) => self
                                .players
                                .get(&sid)
                                .map(|p| [p.pos[0], p.pos[1] - EYE_HEIGHT, p.pos[2]])
                                .unwrap_or_default(),
                            Sender::Console => [0.0; 3],
                        };
                        let (Some(x), Some(y), Some(z)) =
                            (coord(args[0], base[0]), coord(args[1], base[1]), coord(args[2], base[2]))
                        else {
                            return self.reply(sender, "§cUso: /setworldspawn [x y z]");
                        };
                        (self.sender_world(sender), [x.floor() as i32, y.floor() as i32, z.floor() as i32])
                    }
                    _ => return self.reply(sender, "§cUso: /setworldspawn [x y z]"),
                };
                self.worlds.worlds[world].spawn = pos;
                let _ = self.worlds.worlds[world].save_level_dat();
                self.tell_world(world, &protocol::set_world_spawn(pos));
                self.reply(sender, &format!("§aSpawn do mundo definido para {} {} {}.", pos[0], pos[1], pos[2]));
            }
            "spawnpoint" => {
                let target = match args.len() {
                    0 => self.target(sender, None),
                    1 | 4 => self.target(sender, Some(args[0])),
                    _ => return self.reply(sender, "§cUso: /spawnpoint [jogador] [x y z]"),
                };
                let Some(target) = target else { return };
                let Some(p) = self.players.get(&target) else { return };
                let world = p.world;
                let base = [p.pos[0], p.pos[1] - EYE_HEIGHT, p.pos[2]];
                let pos = if args.len() == 4 {
                    let (Some(x), Some(y), Some(z)) =
                        (coord(args[1], base[0]), coord(args[2], base[1]), coord(args[3], base[2]))
                    else {
                        return self.reply(sender, "§cUso: /spawnpoint [jogador] [x y z]");
                    };
                    [x.floor() as i32, y.floor() as i32, z.floor() as i32]
                } else {
                    [base[0].floor() as i32, base[1].round() as i32, base[2].floor() as i32]
                };
                let tname = if let Some(p) = self.players.get_mut(&target) {
                    p.spawn_point = Some((world, pos));
                    p.out.push(protocol::set_player_spawn(pos));
                    p.name.clone()
                } else {
                    return;
                };
                if let Some(p) = self.players.get(&target) {
                    self.save_player_state_of(p);
                }
                self.reply(sender, &format!("§aSpawnpoint de {tname} definido para {} {} {}.", pos[0], pos[1], pos[2]));
            }
            "gamerule" => {
                let Some(rule) = args.first() else {
                    return self.reply(sender, "§cUso: /gamerule <doDaylightCycle|keepInventory|pvp> [true|false]");
                };
                let world = self.sender_world(sender);
                let val_opt = args.get(1).map(|v| matches!(v.to_ascii_lowercase().as_str(), "true" | "on" | "1"));
                match rule.to_ascii_lowercase().as_str() {
                    "dodaylightcycle" => {
                        if let Some(v) = val_opt {
                            let w = &mut self.worlds.worlds[world];
                            w.do_daylight_cycle = v;
                            w.mark_level_dat_dirty();
                            let time = w.time as i32;
                            self.tell_world(world, &protocol::daylight_cycle(v));
                            self.tell_world(world, &protocol::set_time(time));
                        }
                        self.reply(
                            sender,
                            &format!("§adoDaylightCycle = {}", self.worlds.worlds[world].do_daylight_cycle),
                        );
                    }
                    r => {
                        // keepInventory and keep_inventory are the same rule
                        let same = |a: &str| a.replace('_', "") == r.replace('_', "");
                        let all = self.rules(world).to_json();
                        let Some(key) = all.as_object().and_then(|o| o.keys().find(|k| same(k)).cloned()) else {
                            let names: Vec<String> = all.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
                            return self.reply(sender, &format!("§cRegra desconhecida. Disponíveis: doDaylightCycle, {}", names.join(", ")));
                        };
                        if let Some(raw) = args.get(1) {
                            let value = match raw.parse::<f64>() {
                                Ok(n) if all[&key].is_number() => serde_json::json!(n),
                                _ => serde_json::json!(val_opt == Some(true)),
                            };
                            let mut rules = *self.rules(world);
                            rules.apply(&serde_json::json!({key.clone(): value}));
                            self.world_rules.insert(world, rules);
                        }
                        self.reply(sender, &format!("§a{key} = {}", self.rules(world).to_json()[&key]));
                    }
                }
            }
            "title" => {
                if args.len() < 2 {
                    return self.reply(sender, "§cUso: /title <jogador> <title|subtitle|actionbar|clear> [texto]");
                }
                let targets = self.resolve_targets(sender, Some(args[0]));
                let text = args[2..].join(" ");
                let pk = match args[1].to_ascii_lowercase().as_str() {
                    "clear" => Some(protocol::set_title(title_type::CLEAR, "", 0, 0, 0)),
                    "subtitle" => Some(protocol::set_title(title_type::SUBTITLE, &text, 10, 70, 20)),
                    "actionbar" => Some(protocol::set_title(title_type::ACTIONBAR, &text, 10, 70, 20)),
                    _ => None,
                };
                for t in targets {
                    match (&pk, self.players.get_mut(&t)) {
                        (Some(pk), Some(p)) => p.out.push(pk.clone()),
                        _ => self.show_title(t, text.clone(), String::new(), [10, 70, 20]),
                    }
                }
                self.reply(sender, "§aTítulo enviado.");
            }
            "toast" => {
                if args.len() < 3 {
                    return self.reply(sender, "§cUso: /toast <jogador> <titulo> <mensagem>");
                }
                let targets = self.resolve_targets(sender, Some(args[0]));
                let pk = protocol::toast_request(args[1], &args[2..].join(" "));
                for t in targets {
                    if let Some(p) = self.players.get_mut(&t) {
                        p.out.push(pk.clone());
                    }
                }
                self.reply(sender, "§aToast enviado.");
            }
            "transfer" => {
                if args.len() < 2 {
                    return self.reply(sender, "§cUso: /transfer <jogador> <endereco> [porta]");
                }
                let port: u16 = args.get(2).and_then(|p| p.parse().ok()).unwrap_or(19132);
                let targets = self.resolve_targets(sender, Some(args[0]));
                let pk = protocol::transfer(args[1], port);
                for t in targets {
                    if let Some(p) = self.players.get_mut(&t) {
                        p.out.push(pk.clone());
                    }
                }
                self.reply(sender, &format!("§aTransferindo para {}:{port}.", args[1]));
            }
            "kick" => {
                let Some(who) = args.first() else {
                    return self.reply(sender, "§cUso: /kick <jogador> [motivo]");
                };
                let reason = if args.len() > 1 { args[1..].join(" ") } else { "Expulso por um operador".into() };
                let targets = self.resolve_targets(sender, Some(who));
                for t in targets {
                    let tname = self.players.get(&t).map(|p| p.name.clone()).unwrap_or_default();
                    self.kick(t, &format!("§c{reason}"));
                    self.reply(sender, &format!("§a{tname} foi expulso ({reason})."));
                }
            }
            "ban" => {
                let Some(pname) = args.first() else {
                    return self.reply(sender, "§cUso: /ban <jogador> [motivo]");
                };
                let reason = if args.len() > 1 { args[1..].join(" ") } else { "Banido por um operador".into() };
                self.moderation.banned_players.insert(pname.to_ascii_lowercase(), reason.clone());
                self.moderation.save_bans();
                if let Some(sid) = self.find_player(pname) {
                    self.kick(sid, &format!("§cVocê foi banido: {reason}"));
                }
                self.reply(sender, &format!("§a{pname} foi banido ({reason})."));
            }
            "pardon" | "unban" => {
                let Some(pname) = args.first() else {
                    return self.reply(sender, "§cUso: /pardon <jogador>");
                };
                if self.moderation.banned_players.remove(&pname.to_ascii_lowercase()).is_some() {
                    self.moderation.save_bans();
                    self.reply(sender, &format!("§a{pname} foi desbanido."));
                } else {
                    self.reply(sender, &format!("§c{pname} não estava banido."));
                }
            }
            "banlist" => {
                let mut list: Vec<&String> = self.moderation.banned_players.keys().collect();
                list.sort();
                let joined = list.into_iter().cloned().collect::<Vec<_>>().join(", ");
                self.reply(sender, &format!("§6Banidos ({}):§r {}", self.moderation.banned_players.len(), joined));
            }
            "whitelist" => {
                let Some(op) = args.first() else {
                    return self.reply(sender, "§cUso: /whitelist <on|off|add|remove|list> [jogador]");
                };
                match op.to_ascii_lowercase().as_str() {
                    "on" => {
                        self.cfg.white_list = true;
                        self.reply(sender, "§aWhitelist ativada.");
                    }
                    "off" => {
                        self.cfg.white_list = false;
                        self.reply(sender, "§eWhitelist desativada.");
                    }
                    "add" => {
                        let Some(p) = args.get(1) else {
                            return self.reply(sender, "§cUso: /whitelist add <jogador>");
                        };
                        self.moderation.whitelist.insert(p.to_ascii_lowercase());
                        self.moderation.save_whitelist();
                        self.reply(sender, &format!("§a{p} adicionado à whitelist."));
                    }
                    "remove" => {
                        let Some(p) = args.get(1) else {
                            return self.reply(sender, "§cUso: /whitelist remove <jogador>");
                        };
                        self.moderation.whitelist.remove(&p.to_ascii_lowercase());
                        self.moderation.save_whitelist();
                        self.reply(sender, &format!("§e{p} removido da whitelist."));
                    }
                    "list" => {
                        let mut names: Vec<String> = self.moderation.whitelist.iter().cloned().collect();
                        names.sort();
                        self.reply(
                            sender,
                            &format!(
                                "§6Whitelist ({}, {}):§r {}",
                                if self.cfg.white_list { "ativa" } else { "inativa" },
                                names.len(),
                                names.join(", ")
                            ),
                        );
                    }
                    _ => self.reply(sender, "§cUso: /whitelist <on|off|add|remove|list> [jogador]"),
                }
            }
            "backup" => self.backup_command(sender, &args),
            "perm" | "perms" => self.perm_command(sender, &args),
            "save-all" | "save" => {
                self.save_worlds();
                for w in self.worlds.worlds.iter_mut() {
                    let _ = w.save_level_dat();
                }
                self.reply(sender, "§aMundos e jogadores salvos.");
            }
            "stop" => {
                self.reply(sender, "§cDesligando o servidor...");
                self.shutdown("O servidor foi desligado");
            }
            "op" | "deop" => self.op_command(sender, name == "op", &args),
            _ => self.reply(sender, &format!("§cComando desconhecido: /{name}. Use /help")),
        }
    }

    fn sender_world(&self, sender: Sender) -> usize {
        match sender {
            Sender::Player(sid) => self.players.get(&sid).map(|p| p.world).unwrap_or(self.worlds.default),
            Sender::Console => self.worlds.default,
        }
    }

    fn cmd_give(&mut self, sender: Sender, args: &[&str]) {
        if args.len() < 2 {
            return self.reply(sender, "§cUso: /give <jogador> <item> [quantidade] [meta]");
        }
        let Some(info) = self.gd.find_item(args[1]).cloned() else {
            return self.reply(sender, &format!("§cItem desconhecido: {}", args[1]));
        };
        let count: u16 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(1).clamp(1, 2304);
        let meta: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(0);
        let targets = self.resolve_targets(sender, Some(args[0]));
        for target in targets {
            let item = ItemDesc {
                id: info.id,
                count,
                meta,
                stack_id: 0,
                block_runtime_id: info.block_runtime_id,
                extra: extra_data(None),
            };
            let Some(p) = self.players.get_mut(&target) else { continue };
            let tname = p.name.clone();
            let (changed, leftover) = p.inventory.add_item(item.clone(), &self.gd);
            for s in &changed {
                let idx = *s as usize;
                p.out.push(protocol::inventory_slot(window::INVENTORY as u32, idx as u32, &p.inventory.main[idx]));
            }
            let held_touched = changed.contains(&p.inventory.held_slot);
            if held_touched {
                self.broadcast_equipment(target);
            }
            if leftover > 0 {
                let mut rem = item;
                rem.count = leftover;
                self.drop_from_player(target, rem);
            }
            self.reply(sender, &format!("§aDado {count}x {} para {tname}.", info.name));
        }
    }

    fn cmd_tp(&mut self, sender: Sender, args: &[&str]) {
        let usage = "§cUso: /tp <x y z> | /tp <jogador> | /tp <jogador> <x y z|jogador>";
        let (targets, rest): (Vec<SessionId>, &[&str]) = match args.len() {
            1 | 3 => (self.resolve_targets(sender, None), args),
            2 | 4 => (self.resolve_targets(sender, Some(args[0])), &args[1..]),
            _ => return self.reply(sender, usage),
        };
        for who in targets {
            let base = self.players.get(&who).map(|p| [p.pos[0], p.pos[1] - EYE_HEIGHT, p.pos[2]]).unwrap_or_default();
            let mut world = self.players.get(&who).map_or(0, |p| p.world);
            let feet = if rest.len() == 3 {
                match (coord(rest[0], base[0]), coord(rest[1], base[1]), coord(rest[2], base[2])) {
                    (Some(x), Some(y), Some(z)) => [x, y, z],
                    _ => return self.reply(sender, usage),
                }
            } else {
                let Some(dest) = self.target(sender, Some(rest[0])) else { return };
                let (dest_world, dpos) = match self.players.get(&dest) {
                    Some(p) => (p.world, [p.pos[0], p.pos[1] - EYE_HEIGHT, p.pos[2]]),
                    None => return,
                };
                world = dest_world;
                dpos
            };
            if !self.teleport_allowed(who, world, feet, "command") {
                continue;
            }
            if self.players.get(&who).is_some_and(|p| p.world != world) {
                self.switch_world_at(who, world, Some(feet));
            } else {
                self.teleport(who, feet);
            }
            let name = self.players.get(&who).map(|p| p.name.clone()).unwrap_or_default();
            self.reply(sender, &format!("§aTeleportado {name} para {:.1} {:.1} {:.1}.", feet[0], feet[1], feet[2]));
        }
    }
}

/// Removes § colour codes for the console.
pub(crate) fn strip_colors(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut skip = false;
    for c in s.chars() {
        if skip {
            skip = false;
        } else if c == '§' {
            skip = true;
        } else {
            out.push(c);
        }
    }
    out
}

/// The name a player has in the list. The game completes commands (`@`) and mentions with it, and
/// puts it between quotes when it is not a plain word: only a name goes there, never the colors, the
/// rank, the clan or a second line around it. Another name (a disguise) stays.
pub(crate) fn listed_name(text: &str, real: &str) -> String {
    let icon = |c: char| ('\u{e000}'..='\u{f8ff}').contains(&c);
    let plain: String = strip_colors(text).chars().filter(|c| !icon(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let (low, name) = (plain.to_lowercase(), real.to_lowercase());
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let decorated = low
        .match_indices(&name)
        .any(|(at, _)| !part(low[..at].chars().next_back()) && !part(low[at + name.len()..].chars().next()));
    if plain.is_empty() || decorated { real.to_string() } else { plain }
}

/// The words of a command; the name of a player may be in quotes, with spaces.
fn arguments(line: &str, is_player: impl Fn(&str) -> bool) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() {
        let name = rest.strip_prefix('"').and_then(|r| r.split_once('"')).filter(|(n, r)| is_player(n) && r.chars().next().is_none_or(char::is_whitespace));
        let (word, after) = name.unwrap_or_else(|| rest.split_at(rest.find(char::is_whitespace).unwrap_or(rest.len())));
        out.push(word);
        rest = after.trim_start();
    }
    out
}

/// Puts `real` where `look` stands as a whole argument, in quotes or not.
fn replace_name(line: &str, look: &str, real: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find(look) {
        let (mut before, mut after) = (&rest[..at], &rest[at + look.len()..]);
        if let (Some(b), Some(a)) = (before.strip_suffix('"'), after.strip_prefix('"')) {
            (before, after) = (b, a);
        }
        let starts = before.chars().next_back().or(out.chars().next_back()).is_none_or(char::is_whitespace);
        let whole = starts && after.chars().next().is_none_or(char::is_whitespace);
        out.push_str(before);
        match whole {
            true if real.contains(' ') => out.push_str(&format!("\"{real}\"")),
            true => out.push_str(real),
            false => out.push_str(&rest[before.len()..rest.len() - after.len()]),
        }
        rest = after;
    }
    out + rest
}

#[cfg(test)]
mod name_tests {
    use super::{arguments, listed_name, replace_name};

    #[test]
    fn names_of_the_list_become_real() {
        let look = "\u{e101} §dDFare5§r [ABC]";
        assert_eq!(replace_name(&format!("tp \"Eu\" \"{look}\""), look, "DFare5"), "tp \"Eu\" DFare5");
        assert_eq!(replace_name(&format!("op {look}"), look, "D Fare"), "op \"D Fare\"");
        assert_eq!(replace_name(&format!("op \"{look}\""), look, "D Fare"), "op \"D Fare\"");
        // only a whole argument
        assert_eq!(replace_name("op Anabel", "Ana", "Bia"), "op Anabel");
        assert_eq!(replace_name("w Ana Ana xAna", "Ana", "Bia"), "w Bia Bia xAna");
    }

    #[test]
    fn only_a_name_in_the_list() {
        for text in ["Ana", "ANA", "§cAna", "\u{e101} §dAna§r §7[ABC§r§7]", "[YT] Ana", "\u{e102} §7Nível 3§r\n§vAna", "", " §r", "\u{e101}"] {
            assert_eq!(listed_name(text, "Ana"), "Ana", "{text:?}");
        }
        assert_eq!(listed_name("\u{e101} §dD  Fare§r", "D Fare"), "D Fare");
        // a disguise, even one that has the real name inside
        assert_eq!(listed_name("§7Steve", "Ana"), "Steve");
        assert_eq!(listed_name("Banana_9", "Ana"), "Banana_9");
        assert_eq!(listed_name("Ana_9", "Ana"), "Ana_9");
    }

    #[test]
    fn quotes_around_a_player() {
        let is = |n: &str| n == "D Fare" || n == "Ana";
        assert_eq!(arguments("tp \"D Fare\"  \"Ana\"", is), ["tp", "D Fare", "Ana"]);
        assert_eq!(arguments("say \"oi gente\" ok", is), ["say", "\"oi", "gente\"", "ok"]);
        assert_eq!(arguments("", is), [""; 0]);
    }
}
