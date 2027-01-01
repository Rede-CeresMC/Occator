//! The main lobby of a network of game modes: a character for each mode, jump pads, rankings and
//! a side board. Everything comes from `plugin_data/Lobby/config.json`; the numbers come from the
//! plugins of the modes, which answer the requests `online` and `top`.

mod editor;

use ceres_plugin::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};

const SECOND: u32 = 20;
/// who uses `/lobby editar`
pub const ADMIN: &str = "lobby.admin";

struct Npc {
    entity: Entity,
    title: String,
    subtitle: String,
    /// plugin that knows how many are playing
    mode: String,
    command: String,
    message: String,
    /// the model has a plate with the name and how many are playing
    plate: bool,
}

struct Top {
    entity: Entity,
    title: String,
    mode: String,
    stat: String,
    lines: u64,
}

/// One of the best players of a ranking, in person.
struct Statue {
    /// None: nobody has the place yet
    entity: Option<Entity>,
    who: String,
    def: Value,
}

struct Pad {
    from: [f64; 3],
    to: [f64; 3],
    forward: f64,
    up: f64,
}

#[derive(Default)]
struct Lobby {
    config: Value,
    world: String,
    npcs: Vec<Npc>,
    tops: Vec<Top>,
    /// floating texts, as written in the config
    texts: Vec<(Entity, String)>,
    statues: Vec<Statue>,
    /// list and item each admin is changing
    pads: Vec<Pad>,
    /// when each player was last thrown
    thrown: BTreeMap<String, u64>,
    /// side board each player is seeing
    boards: BTreeMap<String, String>,
    /// where the next part of the boards begins
    next_board: usize,
    boards_task: Option<u32>,
    /// who came last, and when
    received: (String, u64),
    seconds: u64,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn point(v: &Value) -> [f64; 3] {
    [0, 1, 2].map(|i| v[i].as_f64().unwrap_or(0.0))
}

fn is_builder(player: &Player) -> bool {
    player.info().is_some_and(|p| p.op && p.gamemode == GameMode::Creative)
}

/// File with the skin of someone who may become a statue.
fn skin_file(name: &str) -> String {
    format!("skin_{}", name.to_lowercase())
}

/// Staff in vanish, counted once a second by asking the core plugin.
static VANISHED: AtomicUsize = AtomicUsize::new(0);

/// How many are on the server, as far as the players may know.
fn here() -> usize {
    online_players().len().saturating_sub(VANISHED.load(Ordering::Relaxed))
}

/// How many are in a mode; None when its plugin is not here.
fn online(mode: &str) -> Option<u64> {
    if mode.is_empty() { None } else { call_plugin(mode, "online", Value::Null).ok()?.as_u64() }
}

/// Puts the numbers of now in a text: `{online}` is the whole server, `{online:BedWars}` a mode.
fn live(written: &str) -> String {
    let mut out = String::new();
    let mut rest = written;
    while let Some(at) = rest.find("{online") {
        let Some(len) = rest[at..].find('}') else { break };
        out += &rest[..at];
        match rest[at + 7..at + len].strip_prefix(':') {
            Some(mode) => out += &online(mode).unwrap_or(0).to_string(),
            None => out += &here().to_string(),
        }
        rest = &rest[at + len + 1..];
    }
    out + rest
}

impl Lobby {
    fn world(&self) -> World {
        World::new(self.world.clone())
    }

    fn spawn_all(&mut self) {
        let world = self.world();
        for n in self.config["npcs"].as_array().into_iter().flatten() {
            let (kind, plate) = (text(&n["type"]), n["plate"] == true);
            let look = match (kind.is_empty(), n["skin"].as_str()) {
                (false, _) => Entity::of_type(&kind).mark_variant(-1),
                (true, Some(saved)) if n["png"].is_null() => Entity::person_saved(saved),
                _ => Entity::person_png(&text(&n["png"]), false),
            };
            let look = look.seen_from(n["range"].as_f64().unwrap_or(128.0) as f32).scale(n["scale"].as_f64().unwrap_or(1.0) as f32).facing(n["yaw"].as_f64().unwrap_or(0.0) as f32, 0.0).name(&if plate { String::new() } else { text(&n["title"]) });
            match look.spawn(&world, point(&n["pos"])) {
                Ok(entity) => self.npcs.push(Npc {
                    entity,
                    title: text(&n["title"]),
                    subtitle: text(&n["subtitle"]),
                    mode: text(&n["mode"]),
                    command: text(&n["command"]),
                    message: text(&n["message"]),
                    plate,
                }),
                Err(e) => log(&format!("NPC {}: {e}", n["title"])),
            }
        }
        for t in self.config["tops"].as_array().into_iter().flatten() {
            match Entity::text(&text(&t["title"])).spawn(&world, point(&t["pos"])) {
                Ok(entity) => self.tops.push(Top {
                    entity,
                    title: text(&t["title"]),
                    mode: text(&t["mode"]),
                    stat: text(&t["stat"]),
                    lines: t["lines"].as_u64().unwrap_or(10),
                }),
                Err(e) => log(&format!("ranking {}: {e}", t["title"])),
            }
        }
        for t in self.config["texts"].as_array().into_iter().flatten() {
            let written = text(&t["text"]);
            match Entity::text(&live(&written)).spawn(&world, point(&t["pos"])) {
                Ok(entity) => self.texts.push((entity, written)),
                Err(e) => log(&format!("texto: {e}")),
            }
        }
        self.statues = self.config["statues"].as_array().into_iter().flatten().map(|d| Statue { entity: None, who: String::new(), def: d.clone() }).collect();
        if !self.statues.is_empty() {
            for p in online_players() {
                p.save_skin(&skin_file(&p.name));
            }
        }
        for p in self.config["pads"].as_array().into_iter().flatten() {
            self.pads.push(Pad { from: point(&p["from"]), to: point(&p["to"]), forward: p["forward"].as_f64().unwrap_or(2.0), up: p["up"].as_f64().unwrap_or(0.8) });
        }
        // the steps that matter here: into a pad, or falling out of the world
        let low = self.config["void_y"].as_f64().unwrap_or(-60.0).ceil() as i32;
        let cell = |p: [f64; 3]| p.map(|v| v.floor() as i32);
        self.pads.iter().fold(MoveWatch::new().below(&self.world, low), |w, p| w.area(&self.world, cell(p.from), cell(p.to))).set();
        log(&format!("{} NPCs, {} rankings, {} impulsos", self.npcs.len(), self.tops.len(), self.pads.len()));
    }

    /// Takes everything away, to build it again.
    fn clear_all(&mut self) {
        let npcs = self.npcs.drain(..).map(|n| n.entity);
        let tops = self.tops.drain(..).map(|t| t.entity);
        let statues = self.statues.drain(..).filter_map(|s| s.entity);
        for e in npcs.chain(tops).chain(statues).chain(self.texts.drain(..).map(|t| t.0)) {
            e.remove();
        }
        self.pads.clear();
    }

    /// Who holds each place now. The person only changes when the holder does.
    fn refresh_statues(&mut self) {
        let world = World::new(self.world.clone());
        for s in &mut self.statues {
            let rank = s.def["rank"].as_u64().unwrap_or(1).max(1) as usize;
            let rows = call_plugin(&text(&s.def["mode"]), "top", json!({"stat": s.def["stat"], "count": rank})).unwrap_or_default();
            let row = &rows[rank - 1];
            let who = text(&row[0]);
            let color = ["§6", "§f", "§c"].get(rank - 1).unwrap_or(&"§7");
            let name = format!("{color}§l{rank}º §r§f{}\n§e{} §7{}", if who.is_empty() { "ninguém ainda" } else { &who }, if row[1].is_null() { "0".into() } else { row[1].to_string() }, text(&s.def["label"]));
            if s.who != who || s.entity.is_none() {
                if let Some(e) = s.entity.take() {
                    e.remove();
                }
                let look = |b: EntityBuilder| b.scale(s.def["scale"].as_f64().unwrap_or(1.0) as f32).facing(s.def["yaw"].as_f64().unwrap_or(0.0) as f32, 0.0).name(&name);
                let saved = if who.is_empty() { Err(String::new()) } else { look(Entity::person_saved(&skin_file(&who))).spawn(&world, point(&s.def["pos"])) };
                // without a skin (nobody, or someone who has not come since) only the name stays
                s.entity = saved.or_else(|_| Entity::text(&name).spawn(&world, point(&s.def["pos"]))).ok();
                s.who = who;
            } else if let Some(e) = s.entity {
                e.set_name(&name);
            }
        }
    }

    /// Back to the lobby; whoever is in a match leaves it by the command of the mode.
    fn bring(&mut self, player: &Player) {
        let core = text(&self.config["core"]);
        let mode = if core.is_empty() { String::new() } else { text(&call_plugin(&core, "playing", json!({"player": player.name})).unwrap_or_default()) };
        match self.config["leave"][&mode].as_str() {
            Some(command) => player.run_command(command),
            None => self.receive(player),
        }
    }

    fn refresh_npcs(&self) {
        for (entity, written) in self.texts.iter().filter(|t| t.1.contains("{online")) {
            entity.set_name(&live(written));
        }
        for n in &self.npcs {
            if n.plate {
                n.entity.set_mark_variant(online(&n.mode).map_or(-1, |c| c.min(9999) as i32));
                continue;
            }
            let line = n.subtitle.replace("{online}", &online(&n.mode).unwrap_or(0).to_string());
            n.entity.set_name(&if line.is_empty() { n.title.clone() } else { format!("{}\n{line}", n.title) });
        }
    }

    fn refresh_tops(&self) {
        for t in &self.tops {
            let rows = call_plugin(&t.mode, "top", json!({"stat": t.stat, "count": t.lines}));
            let mut out = t.title.clone();
            match rows {
                Err(_) => out += "\n§7Em breve",
                Ok(v) if v.as_array().is_none_or(|l| l.is_empty()) => out += "\n§7Ninguém ainda: seja o primeiro!",
                Ok(v) => {
                    for (i, r) in v.as_array().into_iter().flatten().enumerate() {
                        let color = ["§6", "§f", "§c"].get(i).unwrap_or(&"§7");
                        out += &format!("\n{color}{}º §f{} §8- §e{}", i + 1, r[0].as_str().unwrap_or("?"), r[1]);
                    }
                }
            }
            t.entity.set_name(&out);
        }
    }

    /// `{online}`, `{ping}`, `{online:Mode}` and what the plugin in `core` says of the player when asked
    /// for `profile` (`{coins}`, `{group}`...), or the `defaults` of the board.
    fn fill(&self, line: &str, player: &Player, profile: &Value) -> String {
        let mut out = String::new();
        let mut rest = line;
        while let Some((before, after)) = rest.split_once('{') {
            out += before;
            let Some((key, end)) = after.split_once('}') else {
                out.push('{');
                rest = after;
                continue;
            };
            out += &match key {
                "online" => here().to_string(),
                "player" => player.name.clone(),
                "ping" => player.info().and_then(|i| i.ping).unwrap_or(0).to_string(),
                _ if key.starts_with("online:") => online(&key[7..]).unwrap_or(0).to_string(),
                _ => {
                    let own = &profile[key];
                    let v = if own.is_null() { &self.config["board"]["defaults"][key] } else { own };
                    v.as_str().map(String::from).unwrap_or_else(|| if v.is_null() { "0".into() } else { v.to_string() })
                }
            };
            rest = end;
        }
        out + rest
    }

    /// The boards of a part of who is here, a different one each time: with hundreds in the lobby the
    /// work is shared among the ticks.
    fn refresh_boards(&mut self) {
        let here = self.world().players();
        if here.is_empty() {
            return;
        }
        // everybody in some 3 seconds while they are few, in 10 when they are hundreds
        let some = if here.len() <= 30 { here.len().div_ceil(30) } else { here.len().div_ceil(100) };
        self.next_board %= here.len();
        for p in here.iter().cycle().skip(self.next_board).take(some) {
            self.refresh_board(p);
        }
        self.next_board += some;
    }

    fn refresh_board(&mut self, p: &Player) {
        let core = text(&self.config["core"]);
        let drawn = text(&self.config["board"]["plugin"]);
        // another plugin may draw the board; 0 is "use yours"
        if !drawn.is_empty() && call_plugin(&drawn, "show", json!({"player": p.name, "mode": "lobby", "place": "lobby", "values": {}})).is_ok_and(|v| v.as_u64() > Some(0)) {
            self.boards.remove(&p.name);
            return;
        }
        let profile = if core.is_empty() { Value::Null } else { call_plugin(&core, "profile", json!({"player": p.name})).unwrap_or_default() };
        let mut lines: Vec<String> = Vec::new();
        for l in self.config["board"]["lines"].as_array().into_iter().flatten() {
            let mut l = self.fill(l.as_str().unwrap_or_default(), p, &profile);
            // the game joins equal lines
            while lines.contains(&l) {
                l += "§r";
            }
            lines.push(l);
        }
        let all = lines.join("\n");
        if self.boards.get(&p.name) != Some(&all) {
            let l: Vec<&str> = lines.iter().map(String::as_str).collect();
            p.set_scoreboard(&text(&self.config["board"]["title"]), &l);
            self.boards.insert(p.name.clone(), all);
        }
    }

    /// The player is (again) in the lobby.
    fn receive(&mut self, player: &Player) {
        let s = &self.config["spawn"];
        player.teleport_to(&self.world(), point(s), s[3].as_f64().unwrap_or(0.0) as f32, 0.0);
        player.set_gamemode(GameMode::Adventure);
        let mut compass = Item::new(self.config["play_item"].as_str().unwrap_or("minecraft:compass")).name("§r§aEscolher Jogo");
        compass.tag = json!({"lobby": "play"});
        player.set_items(&[(Slot::Main(4), Some(&compass))]);
        for v in self.config["items"].as_array().into_iter().flatten() {
            let mut item = Item::new(v["id"].as_str().unwrap_or("minecraft:stone")).name(&format!("§r{}", v["name"].as_str().unwrap_or_default()));
            item.tag = json!({"lobby": v["command"]});
            player.set_item(Slot::Main(v["slot"].as_u64().unwrap_or(0).min(8) as u32), Some(&item));
        }
        self.boards.remove(&player.name);
        self.refresh_board(player);
        self.received = (player.name.clone(), now());
    }

    fn choose(&self, player: &Player) {
        // another plugin may draw this menu
        if let Some(command) = self.config["play_command"].as_str().filter(|c| !c.is_empty()) {
            return player.run_command(command);
        }
        let form = self.npcs.iter().fold(Form::simple("Escolher Jogo", ""), |f, n| {
            f.button(&match online(&n.mode) {
                Some(count) => format!("{}\n§r§8Jogando: {count}", n.title),
                None => format!("{}\n§r§8Em breve", n.title),
            })
        });
        player.send_form("play", &form);
    }

    fn enter(&self, player: &Player, npc: usize) {
        let Some(n) = self.npcs.get(npc) else { return };
        if n.command.is_empty() {
            player.send_message(&n.message);
        } else {
            player.run_command(&n.command);
        }
    }

    fn is_here(&self, player: &Player) -> bool {
        player.info().is_some_and(|p| p.world == self.world)
    }
}

impl Plugin for Lobby {
    fn on_enable(&mut self) {
        self.config = Storage::read_json("config.json");
        self.world = text(&self.config["world"]);
        if self.world.is_empty() {
            return log("falta plugin_data/Lobby/config.json (há um exemplo no README)");
        }
        let world = self.world();
        let rules = json!({"pvp": false, "hunger": false, "crafting": false, "explosions": false, "liquids": false, "random_ticks": false, "mob_spawning": false});
        if let Err(e) = world.set_rules(rules).and_then(|()| world.set(json!({"autosave": false, "daylight": false, "time": self.config["time"].as_u64().unwrap_or(1000)}))) {
            log(&e);
        }
        self.spawn_all();
        self.refresh_npcs();
        self.refresh_tops();
        self.refresh_statues();
        let go = Command::new("lobby", "Voltar ao lobby").alias("l").alias("hub").alias("spawn").form(&[Param::word("editar").optional()]);
        if let Err(e) = go.register() {
            log(&e);
        }
        listen(&["move"]);
        schedule_repeating(1, SECOND);
        self.boards_task = Some(schedule_repeating(2, 2));
        for p in self.world().players() {
            self.receive(&p);
        }
    }

    fn on_command(&mut self, player: &Player, _command: &str, args: &[String]) {
        match args.first().map(String::as_str) {
            Some("editar") if player.has_permission(ADMIN) => self.open_editor(player),
            Some("editar") => player.send_message("§cVocê não tem permissão para editar o lobby."),
            _ => self.bring(player),
        }
    }

    fn on_join(&mut self, player: &Player) {
        if !self.statues.is_empty() {
            player.save_skin(&skin_file(&player.name));
            // the statue wears what the player came with
            let mut shown = false;
            for s in self.statues.iter_mut().filter(|s| s.who == player.name) {
                s.who.clear();
                shown = true;
            }
            if shown {
                self.refresh_statues();
            }
        }
        // a mode may have sent them here already, in this same join
        if !(self.received.0 == player.name && now() < self.received.1 + 50) && self.is_here(player) {
            self.receive(player);
        }
    }

    fn on_quit(&mut self, player: &Player) {
        self.thrown.remove(&player.name);
        self.boards.remove(&player.name);
        // only the skins of who is shown are worth keeping
        if !self.statues.is_empty() {
            self.refresh_statues();
            if !self.statues.iter().any(|s| s.who == player.name) {
                Storage::delete(&skin_file(&player.name));
            }
        }
    }

    /// A mode sent someone back: `emit("lobby", {"player": name})`.
    fn on_plugin_event(&mut self, _from: &str, name: &str, data: &Value) {
        if name == "lobby" {
            if let Some(p) = online_players().into_iter().find(|p| data["player"] == p.name.as_str()) {
                self.receive(&p);
            }
        }
    }

    fn on_world_change(&mut self, player: &Player, _from: &str, _to: &str) {
        self.boards.remove(&player.name);
    }

    fn on_move(&mut self, player: &Player, _from: [f64; 3], to: [f64; 3]) -> bool {
        if to[1] < self.config["void_y"].as_f64().unwrap_or(-60.0) && self.is_here(player) {
            self.receive(player);
            return true;
        }
        let Some(pad) = self.pads.iter().find(|p| (0..3).all(|i| to[i].floor() >= p.from[i] && to[i].floor() <= p.to[i])) else { return true };
        let Some(info) = player.info().filter(|i| i.world == self.world) else { return true };
        let time = now();
        if self.thrown.get(&player.name).is_some_and(|t| time < t + 1500) {
            return true;
        }
        self.thrown.insert(player.name.clone(), time);
        let yaw = (info.yaw as f64).to_radians();
        player.launch([-yaw.sin() * pad.forward, pad.up, yaw.cos() * pad.forward], 5 * SECOND);
        player.play_sound("mob.blaze.shoot", 1.0, 1.0);
        true
    }

    fn on_entity_click(&mut self, player: &Player, entity: Entity, _attack: bool) {
        if let Some(n) = self.npcs.iter().position(|n| n.entity == entity) {
            self.enter(player, n);
        }
    }

    fn on_item_use(&mut self, player: &Player, _item: &str) -> bool {
        let tag = player.held_item().map(|it| it.tag["lobby"].clone()).unwrap_or_default();
        match tag.as_str() {
            None => return true,
            Some("play") => self.choose(player),
            Some(command) => player.run_command(command),
        }
        false
    }

    fn on_form(&mut self, player: &Player, form: &str, response: FormResponse) {
        if self.editor_answer(player, form, &response) {
            return;
        }
        if let FormResponse::Button(n) = response {
            if self.is_here(player) {
                self.enter(player, n as usize);
            }
        }
    }

    fn on_item_drop(&mut self, player: &Player, _item: &str) -> bool {
        !self.is_here(player) || is_builder(player)
    }

    fn on_block_break(&mut self, player: &Player, _block: &Block) -> bool {
        !self.is_here(player) || is_builder(player)
    }

    fn on_block_place(&mut self, player: &Player, _block: &Block) -> bool {
        !self.is_here(player) || is_builder(player)
    }

    fn on_block_interact(&mut self, player: &Player, _block: &Block) -> bool {
        !self.is_here(player) || is_builder(player)
    }

    fn on_container_open(&mut self, player: &Player, _block: &Block) -> bool {
        !self.is_here(player) || is_builder(player)
    }

    fn on_damage_event(&mut self, event: &mut DamageEvent) {
        let player = event.player.clone();
        if self.is_here(&player) {
            event.cancel();
            if event.cause == "void" {
                self.receive(&player);
            }
        }
    }

    fn on_task(&mut self, task: u32) {
        if Some(task) == self.boards_task {
            return self.refresh_boards();
        }
        self.seconds += 1;
        let core = text(&self.config["core"]);
        if !core.is_empty() {
            let hidden = call_plugin(&core, "vanished", json!({})).ok().and_then(|v| v.as_array().map(Vec::len)).unwrap_or(0);
            VANISHED.store(hidden, Ordering::Relaxed);
        }
        if self.seconds % 2 == 0 {
            self.refresh_npcs();
        }
        if self.seconds % 30 == 0 {
            self.refresh_tops();
            self.refresh_statues();
        }
    }
}

ceres_plugin::plugin!(Lobby);
