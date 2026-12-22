//! Rankup for Occator, made only with the plugin API: a mine per rank, selling, a pickaxe to
//! improve, a personal vault, plots of land and an economy other plugins can use.

mod config;

use ceres_plugin::*;
use config::Config;
use std::collections::HashMap;

const SECOND: u64 = 20;
const MINES: &str = "rankup_minas";
const PLOTS: &str = "rankup_terrenos";
/// a mine: this many blocks each way, dug from TOP down
const MINE_SIDE: i32 = 20;
const MINE_DEPTH: i32 = 12;
const TOP: i32 = 80;
/// blocks between two mines
const APART: i32 = 64;
/// path between two plots
const ROAD: i32 = 5;
/// the grass of a flat world
const FLOOR: i32 = 3;
const VAULT: u32 = 27;

#[derive(Clone)]
struct Account {
    money: u64,
    rank: usize,
    mined: u64,
    efficiency: u32,
    fortune: u32,
    auto_sell: bool,
    /// number of the plot, and who else may build there
    plot: Option<u32>,
    friends: Vec<String>,
}

impl Account {
    fn read(v: &Value) -> Account {
        let n = |k: &str| v[k].as_u64().unwrap_or(0);
        Account {
            money: n("money"),
            rank: n("rank") as usize,
            mined: n("mined"),
            efficiency: n("efficiency").max(1) as u32,
            fortune: n("fortune") as u32,
            auto_sell: v["auto_sell"] == true,
            plot: v["plot"].as_u64().map(|p| p as u32),
            friends: v["friends"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(String::from)).collect(),
        }
    }

    fn value(&self) -> Value {
        json!({
            "money": self.money, "rank": self.rank, "mined": self.mined, "efficiency": self.efficiency,
            "fortune": self.fortune, "auto_sell": self.auto_sell, "plot": self.plot, "friends": self.friends,
        })
    }
}

#[derive(Default)]
struct Mine {
    /// blocks taken since it was last filled, and when that was
    taken: u32,
    filled_at: u64,
}

#[derive(Default)]
struct Rankup {
    config: Config,
    accounts: HashMap<String, Account>,
    changed: bool,
    mines: Vec<Mine>,
    now: u64,
    /// player -> plot whose border they are seeing
    border: HashMap<String, u32>,
}

/// 1234567 -> 1.234.567
fn coins(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

fn mine_corner(rank: usize) -> [i32; 3] {
    [rank as i32 * APART, TOP - MINE_DEPTH + 1, 0]
}

fn in_mine(rank: usize, x: i32, y: i32, z: i32) -> bool {
    let [cx, cy, cz] = mine_corner(rank);
    (cx..cx + MINE_SIDE).contains(&x) && (cy..=TOP).contains(&y) && (cz..cz + MINE_SIDE).contains(&z)
}

impl Rankup {
    fn account(&mut self, name: &str) -> &mut Account {
        self.changed = true;
        self.accounts.entry(name.to_string()).or_insert_with(|| Account::read(&Value::Null))
    }

    fn look(&self, name: &str) -> Account {
        self.accounts.get(name).cloned().unwrap_or_else(|| Account::read(&Value::Null))
    }

    fn save(&mut self) {
        if std::mem::take(&mut self.changed) {
            let all: HashMap<&String, Value> = self.accounts.iter().map(|(n, a)| (n, a.value())).collect();
            if let Err(e) = Storage::write_json("contas.json", &json!(all)) {
                log(&e);
            }
        }
    }

    fn pay(&mut self, name: &str, price: u64) -> bool {
        let account = self.account(name);
        let enough = account.money >= price;
        if enough {
            account.money -= price;
        }
        enough
    }

    // ---- mines

    fn fill_mine(&mut self, rank: usize) {
        let world = World::new(MINES);
        let [x, y, z] = mine_corner(rank);
        let end = MINE_SIDE - 1;
        let mix: Vec<(&str, f64)> = self.config.ranks[rank].mine.iter().map(|(b, w)| (b.as_str(), *w)).collect();
        if let Err(e) = world.fill_mix([x, y, z], [x + end, TOP, z + end], &mix) {
            return log(&format!("mina {rank}: {e}"));
        }
        self.mines[rank] = Mine { taken: 0, filled_at: self.now };
        // nobody stays inside the rock
        for p in world.players() {
            let Some(i) = p.info() else { continue };
            let at = i.pos.map(|v| v.floor() as i32);
            if in_mine(rank, at[0], at[1], at[2]) {
                p.teleport_to(&world, [i.pos[0], TOP as f64 + 1.0, i.pos[2]], i.yaw, i.pitch);
            }
        }
    }

    fn build_mines(&mut self) -> Result<(), String> {
        let world = World::new(MINES);
        if !world.is_loaded() {
            World::load(MINES, false).or_else(|_| World::create(MINES, Generator::Void))?;
        }
        world.set(json!({"time": 6000, "daylight": false, "autosave": false}))?;
        world.set_rules(json!({"pvp": false, "hunger": false, "fall_damage": false, "random_ticks": false, "mob_spawning": false, "void_y": 0, "void_damage": 100}))?;
        for rank in 0..self.config.ranks.len() {
            let [x, y, z] = mine_corner(rank);
            let end = MINE_SIDE - 1;
            // a box of bedrock with a path around the top
            world.fill([x - 4, y - 1, z - 4], [x + end + 4, TOP, z + end + 4], "bedrock", None)?;
            world.fill([x - 4, TOP, z - 4], [x + end + 4, TOP, z + end + 4], "stone_bricks", None)?;
            for (a, b) in [([x - 5, z - 5], [x + end + 5, z - 5]), ([x - 5, z + end + 5], [x + end + 5, z + end + 5]), ([x - 5, z - 5], [x - 5, z + end + 5]), ([x + end + 5, z - 5], [x + end + 5, z + end + 5])] {
                world.fill([a[0], TOP, a[1]], [b[0], TOP + 6, b[1]], "barrier", None)?;
            }
            self.mines.push(Mine::default());
            self.fill_mine(rank);
        }
        Ok(())
    }

    fn go_to_lobby(&self, player: &Player) {
        player.set_gamemode(GameMode::Adventure);
        player.teleport_to_spawn();
        self.give_pickaxe(player);
    }

    fn go_to_mine(&mut self, player: &Player, rank: usize) {
        if rank > self.look(&player.name).rank {
            return player.send_message("§cSeu rank ainda não entra nessa mina.");
        }
        let [x, _, z] = mine_corner(rank);
        player.set_gamemode(GameMode::Survival);
        player.teleport_to(&World::new(MINES), [x as f64 + MINE_SIDE as f64 / 2.0, TOP as f64 + 1.0, z as f64 - 2.0], 0.0, 0.0);
        self.give_pickaxe(player);
        player.send_title(&format!("§aMina {}", self.config.ranks[rank].name), "");
    }

    fn give_pickaxe(&self, player: &Player) {
        let a = self.look(&player.name);
        let mut pickaxe = Item::new("iron_pickaxe").name("§r§bPicareta").unbreakable().lock(ItemLock::Inventory).keep_on_death();
        pickaxe = pickaxe.lore(&["§7Melhore com /picareta"]).tag(json!({"rankup": "picareta"})).enchant("efficiency", a.efficiency);
        if a.fortune > 0 {
            pickaxe = pickaxe.enchant("fortune", a.fortune);
        }
        let old = player.items().iter().position(|i| i.as_ref().is_some_and(|i| i.tag["rankup"] == "picareta"));
        match old {
            Some(slot) => player.set_item(Slot::Main(slot as u32), Some(&pickaxe)),
            None => _ = player.add_item(&pickaxe),
        }
    }

    // ---- selling

    /// Sells what has a price; the rest comes back.
    fn sell(&mut self, name: &str, items: Vec<Item>) -> (u64, Vec<Item>) {
        let (sold, rest): (Vec<Item>, Vec<Item>) = items.into_iter().partition(|i| i.tag.is_null() && self.config.prices.contains_key(&i.id));
        let total = sold.iter().map(|i| self.config.prices[&i.id] * i.count as u64).sum();
        self.account(name).money += total;
        (total, rest)
    }

    fn sell_inventory(&mut self, player: &Player) {
        let mut total = 0;
        for (slot, item) in player.items().into_iter().enumerate() {
            let Some(item) = item else { continue };
            let (money, rest) = self.sell(&player.name, vec![item]);
            if rest.is_empty() {
                player.set_item(Slot::Main(slot as u32), None);
                total += money;
            }
        }
        self.sold(player, total);
    }

    fn sold(&self, player: &Player, total: u64) {
        if total == 0 {
            return player.send_message("§cNada aí tem preço.");
        }
        player.send_message(&format!("§aVendido por §e{} moedas§a.", coins(total)));
        player.play_sound("random.orb", 1.0, 1.0);
    }

    // ---- ranks and pickaxe

    fn rank_up(&mut self, player: &Player, confirmed: bool) {
        let a = self.look(&player.name);
        let Some(next) = self.config.ranks.get(a.rank + 1) else { return player.send_message("§6Você já está no último rank.") };
        let (name, cost) = (next.name.clone(), next.cost);
        if a.money < cost {
            return player.send_message(&format!("§cFaltam §e{} moedas §cpara o rank {name}.", coins(cost - a.money)));
        }
        if !confirmed {
            let text = format!("Subir para §a{name}§r por §e{} moedas§r?\nVocê tem §e{}§r.", coins(cost), coins(a.money));
            return player.send_form("rankup", &Form::modal("Subir de Rank", &text, "Subir", "Agora não"));
        }
        self.pay(&player.name, cost);
        self.account(&player.name).rank += 1;
        broadcast(&format!("§a{} §7subiu para o rank §b{name}§7!", player.name));
        player.send_title("§a§lRANK UP", &format!("§b{name}"));
        player.play_sound("random.levelup", 1.0, 1.0);
        emit("rankup", json!({"player": player.name, "rank": name}));
    }

    fn upgrade_price(level: u32, base: u64) -> u64 {
        base * (level as u64 + 1).pow(2)
    }

    fn pickaxe_form(&self, player: &Player) {
        let a = self.look(&player.name);
        let line = |name: &str, level: u32, max: u32, base: u64| {
            if level >= max { format!("{name} {level}\nNo máximo") } else { format!("{name} {level} -> {}\n{} moedas", level + 1, coins(Self::upgrade_price(level, base))) }
        };
        let sell = if a.auto_sell { "Venda automática: ligada" } else { "Venda automática: desligada" };
        let form = Form::simple("Picareta", &format!("Moedas: §e{}", coins(a.money)))
            .button_image(&line("Eficiência", a.efficiency, 5, 200), "textures/items/iron_pickaxe")
            .button_image(&line("Fortuna", a.fortune, 3, 1_000), "textures/items/diamond")
            .button_image(sell, "textures/items/gold_ingot");
        player.send_form("picareta", &form);
    }

    fn upgrade(&mut self, player: &Player, button: u32) {
        let a = self.look(&player.name);
        let (level, max, base) = match button {
            0 => (a.efficiency, 5, 200),
            1 => (a.fortune, 3, 1_000),
            _ => {
                self.account(&player.name).auto_sell ^= true;
                return self.pickaxe_form(player);
            }
        };
        if level < max {
            if !self.pay(&player.name, Self::upgrade_price(level, base)) {
                return player.send_message("§cMoedas insuficientes.");
            }
            let account = self.account(&player.name);
            if button == 0 { account.efficiency += 1 } else { account.fortune += 1 }
            self.give_pickaxe(player);
            player.play_sound("random.anvil_use", 1.0, 1.2);
        }
        self.pickaxe_form(player);
    }

    // ---- vault

    fn open_vault(&self, player: &Player) {
        let mut menu = Menu::new("cofre", "Cofre", MenuSize::Chest);
        menu.free(0..VAULT);
        let saved = Storage::read_json(&format!("cofres/{}.json", player.name));
        for (slot, item) in saved.as_array().into_iter().flatten().enumerate() {
            if let Some(item) = Item::from_value(item) {
                menu.set(slot as u32, item);
            }
        }
        player.open_menu(&menu);
    }

    fn save_vault(&self, name: &str, items: &[Option<Item>]) {
        let list: Value = items.iter().map(|i| i.as_ref().map_or(Value::Null, Item::to_value)).collect();
        if let Err(e) = Storage::write_json(&format!("cofres/{name}.json"), &list) {
            log(&format!("cofre de {name}: {e}"));
        }
    }

    // ---- plots

    /// Corner of a plot, in a grid 32 wide.
    fn plot_corner(&self, plot: u32) -> [i32; 2] {
        let step = self.config.plot_size + ROAD;
        [(plot % 32) as i32 * step, (plot / 32) as i32 * step]
    }

    fn plot_at(&self, x: i32, z: i32) -> Option<u32> {
        let step = self.config.plot_size + ROAD;
        let inside = |v: i32| v >= 0 && v % step < self.config.plot_size;
        (inside(x) && inside(z) && x / step < 32).then(|| (z / step * 32 + x / step) as u32)
    }

    fn may_build(&self, player: &Player, x: i32, z: i32) -> bool {
        let Some(plot) = self.plot_at(x, z) else { return false };
        self.accounts.iter().any(|(owner, a)| a.plot == Some(plot) && (*owner == player.name || a.friends.contains(&player.name)))
    }

    fn go_to_plot(&mut self, player: &Player, owner: &str) {
        let world = World::new(PLOTS);
        if self.look(owner).plot.is_none() {
            if owner != player.name {
                return player.send_message("§cEssa pessoa não tem terreno.");
            }
            let free = self.accounts.values().filter_map(|a| a.plot).max().map_or(0, |p| p + 1);
            self.account(owner).plot = Some(free);
            player.send_message("§aEsse terreno agora é seu. Chame alguém com §f/terreno amigo <jogador>§a.");
        }
        let plot = self.look(owner).plot.unwrap_or(0);
        let [x, z] = self.plot_corner(plot);
        player.set_gamemode(GameMode::Survival);
        player.teleport_to(&world, [x as f64 + 1.5, FLOOR as f64 + 1.0, z as f64 + 1.5], -45.0, 0.0);
        self.border.remove(&player.name);
    }

    /// The border of the plot someone is in, drawn only for them.
    fn show_border(&mut self, player: &Player) {
        let here = player.info().filter(|i| i.world == PLOTS).and_then(|i| self.plot_at(i.pos[0].floor() as i32, i.pos[2].floor() as i32));
        if self.border.get(&player.name).copied() == here {
            return;
        }
        let ring = |plot: u32| -> Vec<[i32; 3]> {
            let [x, z] = self.plot_corner(plot);
            let end = self.config.plot_size;
            (-1..=end).flat_map(|i| [[x + i, FLOOR, z - 1], [x + i, FLOOR, z + end], [x - 1, FLOOR, z + i], [x + end, FLOOR, z + i]]).collect()
        };
        let mut blocks: Vec<([i32; 3], Option<&str>)> = Vec::new();
        if let Some(old) = self.border.get(&player.name).filter(|_| player.info().is_some_and(|i| i.world == PLOTS)) {
            blocks.extend(ring(*old).into_iter().map(|p| (p, None)));
        }
        if let Some(new) = here {
            blocks.extend(ring(new).into_iter().map(|p| (p, Some("gold_block"))));
        }
        player.show_blocks(&blocks);
        match here {
            Some(new) => self.border.insert(player.name.clone(), new),
            None => self.border.remove(&player.name),
        };
    }

    // ---- the rest

    fn sidebar(&self, player: &Player) {
        let a = self.look(&player.name);
        let rank = self.config.ranks.get(a.rank).map_or("?", |r| r.name.as_str());
        let mut lines = vec![format!("§fRank: §b{rank}"), format!("§fMoedas: §e{}", coins(a.money))];
        if let Some(next) = self.config.ranks.get(a.rank + 1) {
            let share = (a.money * 100 / next.cost.max(1)).min(100);
            lines.push(format!("§fPróximo: §a{} §7({share}%)", next.name));
        }
        lines.push(format!("§fMinerados: §a{}", coins(a.mined)));
        lines.push(format!("§fOnline: §a{}", online_players().len()));
        player.set_scoreboard("§6§lRANKUP", &lines.iter().map(String::as_str).collect::<Vec<_>>());
    }

    fn ranks_form(&self, player: &Player) {
        let mine = self.look(&player.name).rank;
        let form = self.config.ranks.iter().enumerate().fold(Form::simple("Minas", ""), |f, (i, r)| {
            let line = if i <= mine { "§2Aberta" } else { &format!("{} moedas", coins(r.cost)) };
            let main = r.mine.last().map_or("stone", |(b, _)| b.as_str());
            f.button_image(&format!("{}\n{line}", r.name), &format!("textures/blocks/{main}"))
        });
        player.send_form("minas", &form);
    }
}

impl Plugin for Rankup {
    fn on_enable(&mut self) {
        listen(&["block_change"]);
        self.config = Config::load();
        let saved = Storage::read_json("contas.json");
        self.accounts = saved.as_object().into_iter().flatten().map(|(n, a)| (n.clone(), Account::read(a))).collect();
        for lobby in World::loaded() {
            let _ = lobby.set_rules(json!({"pvp": false, "hunger": false, "fall_damage": false}));
        }
        let plots = World::load(PLOTS, true).or_else(|_| World::create(PLOTS, Generator::Flat));
        let ready = self.build_mines().and(plots).and_then(|w| {
            w.set_rules(json!({"pvp": false, "hunger": false, "mob_spawning": false, "explosions": false}))
        });
        if let Err(e) = ready {
            log(&format!("mundos: {e}"));
        }
        let commands = [
            Command::new("mina", "Vai para a mina").alias("minas").form(&[Param::int("rank").optional()]),
            Command::new("rankup", "Sobe de rank").form(&[]),
            Command::new("vender", "Vende tudo o que tem preço").form(&[Param::choice("como", &["tudo", "bau"]).optional()]),
            Command::new("picareta", "Melhora a picareta").form(&[]),
            Command::new("cofre", "Seu cofre").alias("pv").form(&[]),
            Command::new("terreno", "Seu terreno").form(&[]).form(&[Param::choice("acao", &["amigo", "remover", "visitar"]), Param::text("jogador")]),
            Command::new("lobby", "Volta ao lobby").alias("spawn").form(&[]),
            Command::new("moedas", "Quanto você tem").form(&[]),
            Command::new("pagar", "Manda moedas").form(&[Param::player("jogador"), Param::int("valor")]),
            Command::new("ricos", "Os mais ricos").form(&[]),
        ];
        for c in commands {
            if let Err(e) = c.register() {
                log(&e);
            }
        }
        schedule_repeating(SECOND as u32, SECOND as u32);
    }

    fn on_disable(&mut self) {
        self.save();
    }

    fn on_join(&mut self, player: &Player) {
        self.account(&player.name);
        self.go_to_lobby(player);
        self.sidebar(player);
    }

    fn on_quit(&mut self, player: &Player) {
        self.border.remove(&player.name);
    }

    fn on_command(&mut self, player: &Player, command: &str, args: &[String]) {
        let arg = |i: usize| args.get(i).map_or("", String::as_str);
        match command {
            "mina" if args.is_empty() => self.ranks_form(player),
            "mina" => match arg(0).parse::<usize>().ok().filter(|r| (1..=self.config.ranks.len()).contains(r)) {
                Some(rank) => self.go_to_mine(player, rank - 1),
                None => player.send_message("§cEssa mina não existe."),
            },
            "rankup" => self.rank_up(player, false),
            "lobby" => self.go_to_lobby(player),
            "vender" if arg(0) == "bau" => {
                let mut menu = Menu::new("venda", "Vender", MenuSize::Chest);
                menu.free(0..VAULT);
                player.open_menu(&menu);
            }
            "vender" => self.sell_inventory(player),
            "picareta" => self.pickaxe_form(player),
            "cofre" => self.open_vault(player),
            "terreno" => match arg(0) {
                "" => self.go_to_plot(player, &player.name),
                "visitar" => self.go_to_plot(player, arg(1)),
                action => {
                    let account = self.account(&player.name);
                    account.friends.retain(|f| f != arg(1));
                    if action == "amigo" {
                        account.friends.push(arg(1).to_string());
                    }
                    let what = if action == "amigo" { "pode" } else { "não pode mais" };
                    player.send_message(&format!("§f{} §7{what} construir no seu terreno.", arg(1)));
                }
            },
            "moedas" => player.send_message(&format!("§fVocê tem §e{} moedas§f.", coins(self.look(&player.name).money))),
            "pagar" => {
                let value = arg(1).parse::<u64>().unwrap_or(0);
                if value == 0 || arg(0) == player.name {
                    return player.send_message("§cEscolha outra pessoa e um valor maior que zero.");
                }
                if !self.pay(&player.name, value) {
                    return player.send_message("§cMoedas insuficientes.");
                }
                self.account(arg(0)).money += value;
                player.send_message(&format!("§aVocê mandou §e{} §apara {}.", coins(value), arg(0)));
                Player::new(arg(0)).send_message(&format!("§a{} mandou §e{} moedas§a.", player.name, coins(value)));
            }
            _ => {
                let mut list: Vec<(&String, u64)> = self.accounts.iter().map(|(n, a)| (n, a.money)).collect();
                list.sort_by_key(|(_, m)| std::cmp::Reverse(*m));
                let text: String = list.iter().take(10).enumerate().map(|(i, (n, m))| format!("§7{}. §f{n} §e{}\n", i + 1, coins(*m))).collect();
                player.send_form("info", &Form::simple("Mais Ricos", &text).button("Fechar"));
            }
        }
    }

    fn on_form(&mut self, player: &Player, form: &str, response: FormResponse) {
        match (form, response) {
            ("rankup", FormResponse::Modal(true)) => self.rank_up(player, true),
            ("minas", FormResponse::Button(n)) if (n as usize) < self.config.ranks.len() => self.go_to_mine(player, n as usize),
            ("picareta", FormResponse::Button(n)) => self.upgrade(player, n),
            _ => {}
        }
    }

    fn on_menu_items(&mut self, player: &Player, menu: &str, items: &[Option<Item>], closed: bool) {
        match menu {
            // kept at each change: nothing is lost whatever happens next
            "cofre" => self.save_vault(&player.name, items),
            "venda" if closed => {
                let list: Vec<Item> = items.iter().flatten().cloned().collect();
                if list.is_empty() {
                    return;
                }
                let (total, rest) = self.sell(&player.name, list);
                rest.iter().for_each(|i| player.give(i));
                self.sold(player, total);
            }
            _ => {}
        }
    }

    fn on_break_event(&mut self, event: &mut BreakEvent) {
        let (player, b) = (event.player.clone(), event.block.clone());
        if b.world == PLOTS {
            if !self.may_build(&player, b.x, b.z) {
                event.cancel();
                player.send_actionbar("§cEsse terreno não é seu");
            }
            return;
        }
        if b.world != MINES {
            // the lobby and whatever else: only who is in creative
            if player.info().is_none_or(|i| i.gamemode != GameMode::Creative) {
                event.cancel();
            }
            return;
        }
        let rank = (b.x / APART).max(0) as usize;
        if rank >= self.mines.len() || !in_mine(rank, b.x, b.y, b.z) {
            return event.cancel();
        }
        self.mines[rank].taken += 1;
        event.xp = 0;
        // nothing falls on the ground: sold at once, or straight to the inventory
        let mut drops = std::mem::take(&mut event.drops);
        let account = self.account(&player.name);
        account.mined += 1;
        if account.auto_sell {
            let (total, rest) = self.sell(&player.name, drops);
            if total > 0 {
                player.send_actionbar(&format!("§a+{total} moedas"));
            }
            drops = rest;
        }
        if drops.iter().any(|i| player.add_item(i) > 0) {
            player.send_actionbar("§cInventário cheio: use §f/vender");
        }
    }

    fn on_block_place(&mut self, player: &Player, block: &Block) -> bool {
        match block.world.as_str() {
            MINES => false,
            PLOTS => self.may_build(player, block.x, block.z),
            _ => player.info().is_some_and(|i| i.gamemode == GameMode::Creative),
        }
    }

    /// Chests, doors, levers... of a plot are its owner's and friends'.
    fn on_block_interact(&mut self, player: &Player, block: &Block) -> bool {
        block.world != PLOTS || self.may_build(player, block.x, block.z)
    }

    fn on_container_open(&mut self, player: &Player, block: &Block) -> bool {
        block.world != PLOTS || self.may_build(player, block.x, block.z)
    }

    /// Water and lava stay inside the plot.
    fn on_block_change(&mut self, block: &Block, _to: &str, cause: &str) -> bool {
        cause != "liquid" || block.world != PLOTS || self.plot_at(block.x, block.z).is_some()
    }

    /// The economy, for the other plugins: `call_plugin("Rankup", "moedas", {"player", "add"})`.
    fn on_request(&mut self, _from: &str, name: &str, data: &Value) -> Result<Value, String> {
        let player = data["player"].as_str().ok_or("falta player")?;
        match name {
            "moedas" => {
                let add = data["add"].as_i64().unwrap_or(0);
                if add != 0 {
                    let account = self.account(player);
                    account.money = account.money.checked_add_signed(add).ok_or("moedas insuficientes")?;
                }
                Ok(json!(self.look(player).money))
            }
            "rank" => Ok(json!(self.look(player).rank)),
            _ => Err(format!("não conheço {name}")),
        }
    }

    fn on_task(&mut self, _task: u32) {
        self.now += 1;
        let size = (MINE_SIDE * MINE_SIDE * MINE_DEPTH) as f64;
        for rank in 0..self.mines.len() {
            let m = &self.mines[rank];
            let old = m.taken > 0 && self.now - m.filled_at >= self.config.reset_minutes * 60;
            if old || m.taken as f64 / size >= self.config.reset_share {
                self.fill_mine(rank);
            }
        }
        for p in online_players() {
            self.sidebar(&p);
            self.show_border(&p);
        }
        if self.now % 60 == 0 {
            self.save();
        }
    }
}

ceres_plugin::plugin!(Rankup);
