//! Plugin used by tools/plugin_api_test.py: exercises forms, scoreboard, bossbar, tasks and the
//! cancellable events.

use ceres_plugin::*;

#[derive(Default)]
struct Teste {
    task: u32,
    runs: u32,
    /// what the events do now (/modo)
    mode: String,
}

impl Teste {
    /// /modo vigia: says it; /modo nega: refuses it
    fn watch(&self, player: &Player, what: &str) -> bool {
        if self.mode == "vigia" {
            player.send_message(what);
        }
        self.mode != "nega"
    }
}

impl Plugin for Teste {
    fn on_enable(&mut self) {
        listen(&["mob_spawn", "mob_hurt", "mob_death", "xp", "smelt", "brew", "pickup", "move", "toggle", "held_item", "swing", "inventory", "heal", "effect", "block_change", "drive"]);
        register_command("formteste", "Teste de formulário");
        register_command("formcampos", "Teste de formulário com campos");
        register_command("placar", "Teste de scoreboard e bossbar");
        register_command("placar2", "Teste de scoreboard por diferença");
        register_command("modo", "O que os eventos fazem");
        register_command("tipos", "Teste dos tipos da API");
        register_command("api", "Pedido direto à API (JSON)");
        register_command("tarefa", "Teste de tarefa repetida");
        let clan = Command::new("clan", "Teste de parâmetros")
            .alias("c")
            .form(&[Param::word("criar"), Param::text("nome"), Param::int("cor").optional()])
            .form(&[Param::word("convidar"), Param::player("jogador")])
            .form(&[Param::word("base"), Param::position("lugar"), Param::message("aviso").optional()]);
        clan.register().unwrap();
        Command::new("cofre", "Só com permissão").permission("teste.cofre").register().unwrap();
        Command::new("worlds", "No lugar do comando do servidor").replace_builtin().register().unwrap();
        register_command("say", "Não vale: o do servidor ganha");
    }

    fn on_command(&mut self, player: &Player, command: &str, args: &[String]) {
        match command {
            "formteste" => player.send_form("botoes", &Form::simple("Teste", "Escolha").button("Zero").button("Um")),
            "formcampos" => player.send_form(
                "campos",
                &Form::custom("Campos").input("Nome", "seu nome", "").toggle("Ligado", false).slider("Valor", 0.0, 10.0, 1.0, 5.0),
            ),
            "placar" => {
                player.set_scoreboard("§6Ceres", &["Linha um", "Linha dois", "Linha um"]);
                player.set_bossbar("§cChefe", 0.5, BossBarColor::Red);
                player.send_actionbar("§aBarra");
            }
            "placar2" => {
                // many updates in one tick: only the last one counts, and only its changed line goes out
                for n in 0..5 {
                    player.set_scoreboard("§6Ceres", &["Linha um", &format!("Mudou {n}"), "Linha um"]);
                }
            }
            "clan" | "cofre" | "worlds" | "say" => player.send_message(&format!("{command} {}", args.join("|"))),
            "modo" => self.mode = args.join(" "),
            "tipos" => {
                let result = typed_api(player);
                player.send_message(&format!("tipos {}", result.err().unwrap_or("certo".into())));
            }
            "api" => {
                let request = args.join(" ").parse().unwrap_or(Value::Null);
                player.send_message(&format!("api {}", call(request)));
            }
            "tarefa" => {
                self.runs = 0;
                self.task = schedule_repeating(10, 10);
            }
            _ => {}
        }
    }

    fn on_entity_hit(&mut self, hit: &EntityHit) {
        if let Some(p) = online_players().first() {
            let by = hit.player.as_ref().map(|p| p.name.clone()).or(hit.by.map(|e| e.id().to_string()));
            self.watch(p, &format!("acertou {} {} {:?} {:?} {:.1} {:.2}", hit.entity.id(), hit.cause, hit.projectile, by, hit.final_damage, hit.knockback[1]));
        }
    }

    fn on_projectile_hit(&mut self, e: &mut ProjectileHitEvent) {
        if let (Some(p), Some(shooter)) = (online_players().first(), e.shooter) {
            self.watch(p, &format!("tiro de {}", shooter.id()));
        }
    }

    fn on_packet(&mut self, e: &PacketEvent) -> bool {
        // Animate: action, entity...
        log(&format!("pacote {:#x} de {}: {} bytes, primeiro {:?}", e.id, e.player.name, e.data.len(), e.reader().u8()));
        e.player.send_packet(0x09, &PacketWriter::new().bool(false).u8(0).u8(0).string("texto cru").string("").string("").bool(false));
        false
    }

    fn on_skin_change(&mut self, player: &Player) -> bool {
        log(&format!("{} trocou de skin", player.name));
        true
    }

    fn on_teleport(&mut self, e: &TeleportEvent) -> bool {
        self.watch(&e.player, &format!("teleport {} {} {:.0}", e.cause, e.to_world, e.to[0]))
    }

    fn on_world_change(&mut self, player: &Player, from: &str, to: &str) {
        self.watch(player, &format!("mundo {from} {to}"));
    }

    fn on_any_command(&mut self, player: &Player, line: &str) -> bool {
        // the way out of the mode stays open
        line.starts_with("modo") || line.starts_with("api") || self.watch(player, &format!("comando {line}"))
    }

    fn on_gamemode(&mut self, player: &Player, from: GameMode, to: GameMode) -> bool {
        self.watch(player, &format!("modo {from:?} {to:?}"))
    }

    fn on_container_open(&mut self, player: &Player, block: &Block) -> bool {
        self.watch(player, &format!("abre {} {} {} {}", block.name, block.x, block.y, block.z))
    }

    fn on_container_close(&mut self, player: &Player, block: &Block) {
        self.watch(player, &format!("fecha {}", block.name));
    }

    fn on_launch(&mut self, player: &Player, projectile: &str) -> bool {
        self.watch(player, &format!("atira {projectile}"))
    }

    fn on_heal(&mut self, event: &mut HealEvent) {
        if self.mode == "cura" {
            event.amount = 3.0;
        } else if !self.watch(&event.player, &format!("cura {} {}", event.cause, event.amount)) {
            event.cancel();
        }
    }

    fn on_bucket(&mut self, player: &Player, block: &Block, fill: bool) -> bool {
        self.watch(player, &format!("balde {} {fill}", block.name))
    }

    fn on_block_change(&mut self, block: &Block, to: &str, cause: &str) -> bool {
        // nobody in particular: whoever is online hears it
        online_players().first().is_none_or(|p| self.watch(p, &format!("sozinho {cause} {} {to}", block.name)))
    }

    fn on_book(&mut self, player: &Player, pages: &[String], title: Option<&str>) -> bool {
        self.watch(player, &format!("livro {} {title:?}", pages.join("|")))
    }

    fn on_effect(&mut self, player: &Player, effect: &str, level: u32, seconds: Option<u32>) -> bool {
        self.watch(player, &format!("efeito {effect} {level} {seconds:?}"))
    }

    fn on_effect_end(&mut self, player: &Player, effect: &str) {
        self.watch(player, &format!("fim {effect}"));
    }

    fn on_world_load(&mut self, world: &str) {
        log(&format!("mundo ligado: {world}"));
    }

    fn on_world_unload(&mut self, world: &str) {
        log(&format!("mundo desligado: {world}"));
    }

    fn on_block_interact(&mut self, player: &Player, block: &Block) -> bool {
        self.mode != "vigia" || self.watch(player, &format!("clica {}", block.name))
    }

    fn on_console_command(&mut self, command: &str, args: &[String]) {
        broadcast(&format!("console {command} {}", args.join("|")));
    }

    fn on_request(&mut self, from: &str, name: &str, data: &Value) -> Result<Value, String> {
        match name {
            "soma" => Ok(json!({"de": from, "soma": data["a"].as_i64().unwrap_or(0) + data["b"].as_i64().unwrap_or(0)})),
            _ => Err("não sei".into()),
        }
    }

    fn on_http(&mut self, request: u32, response: &HttpResponse) {
        broadcast(&format!("http {request} {} {} {:?}", response.status, response.body, response.error));
    }

    fn on_sql(&mut self, request: u32, r: &SqlResult) {
        broadcast(&format!("sql {request} {} {} {:?} {:?}", Value::Array(r.rows.clone()), r.affected, r.insert_id, r.error));
    }

    fn on_task(&mut self, task: u32) {
        if task == self.task {
            self.runs += 1;
            broadcast(&format!("tarefa {}", self.runs));
            if self.runs == 2 {
                cancel_task(task);
            }
        }
    }

    fn on_form(&mut self, player: &Player, form: &str, response: FormResponse) {
        let text = match response {
            FormResponse::Closed => "fechado".to_string(),
            FormResponse::Button(i) => format!("botao {i}"),
            FormResponse::Modal(b) => format!("modal {b}"),
            FormResponse::Custom(v) => format!("campos {}", Value::Array(v)),
        };
        player.send_message(&format!("form {form}: {text}"));
    }

    fn on_damage_event(&mut self, event: &mut DamageEvent) {
        match self.mode.as_str() {
            "escudo" => event.amount = 1.0,
            "imune" => event.cancel(),
            _ => {}
        }
    }

    fn on_death(&mut self, event: &mut DeathEvent) {
        match self.mode.as_str() {
            "salva" => event.cancel(),
            "arena" => {
                event.message = Some(format!("{} tombou", event.player.name));
                event.keep_inventory = true;
                event.instant_respawn = true;
            }
            _ => {}
        }
    }

    fn on_respawn(&mut self, event: &mut RespawnEvent) {
        if self.mode == "arena" {
            event.pos = [300.5, 90.0, 300.5];
        }
    }

    fn on_respawned(&mut self, player: &Player) {
        if self.mode == "arena" {
            player.add_item(&Item::new("golden_apple"));
        }
    }

    fn on_mob_spawn(&mut self, mob: &Mob) -> bool {
        if self.watching() {
            broadcast(&format!("nasce {} em {}", mob.kind, mob.world));
        }
        self.mode != "tranca"
    }

    fn on_mob_hurt(&mut self, event: &mut MobHurtEvent) {
        if self.watching() {
            let by = event.attacker.as_ref().map_or("ninguém", |p| &p.name);
            broadcast(&format!("machuca {} {} {} por {by}", event.mob.entity.id(), event.cause, event.amount));
        }
        match self.mode.as_str() {
            "tranca" => event.cancel(),
            "mata" => event.amount = 1000.0,
            _ => {}
        }
    }

    fn on_mob_death(&mut self, event: &mut MobDeathEvent) {
        if self.mode == "mata" {
            broadcast(&format!("morre {} por {}", event.mob.kind, event.killer.as_ref().map_or("ninguém", |p| &p.name)));
            event.drops = vec![Item::new("minecraft:emerald").count(7)];
            event.xp = 33;
        }
    }

    fn on_xp(&mut self, event: &mut XpEvent) {
        match self.mode.as_str() {
            "tranca" => event.cancel(),
            "mata" => event.amount *= 2,
            _ => {}
        }
    }

    fn on_enchant(&mut self, player: &Player, item: &Item, level: u32) -> bool {
        self.watch(player, &format!("encanta {} {} {level}", item.id, item.enchants.len()))
    }

    fn on_bed(&mut self, player: &Player, block: &Block) -> bool {
        self.watch(player, &format!("deita {}", block.name))
    }

    fn on_smelt(&mut self, block: &Block, item: &Item, result: &Item) -> bool {
        if self.watching() {
            broadcast(&format!("funde {} {} em {}", block.x, item.id, result.id));
        }
        self.mode != "tranca"
    }

    fn on_brew(&mut self, _block: &Block, ingredient: &Item, bottles: &[Item]) -> bool {
        if self.watching() {
            broadcast(&format!("prepara {} em {}", ingredient.id, bottles.len()));
        }
        true
    }

    fn on_entity_arrive(&mut self, entity: Entity, reached: bool) {
        broadcast(&format!("chegou {} {reached}", entity.id()));
    }

    fn on_drive(&mut self, player: &Player, entity: Entity, keys: &Drive) {
        player.send_message(&format!("dirige {} {} {} {} {:.0}", entity.id(), keys.side, keys.forward, keys.jump, keys.yaw));
        if let Some((_, [x, y, z])) = entity.position().filter(|_| keys.forward > 0.0) {
            entity.move_to([x + 1.0, y, z], 90.0, 0.0);
        }
    }

    fn on_stand_up(&mut self, player: &Player, entity: Entity) {
        broadcast(&format!("desceu {} {}", player.name, entity.id()));
    }

    fn on_emote(&mut self, _player: &Player, emote: &str) -> bool {
        broadcast(&format!("emote {emote}"));
        self.mode != "nega"
    }

    fn on_entity_click(&mut self, player: &Player, entity: Entity, attack: bool) {
        entity.set_name("clicado");
        player.send_message(&format!("clique {} {attack}", entity.id()));
    }

    fn on_pickup(&mut self, _player: &Player, item: &Item) -> bool {
        item.id != "minecraft:bedrock"
    }

    fn on_login(&mut self, event: &mut LoginEvent) {
        if event.name == "BotBanido" {
            event.refuse("§cBanido pelo plugin");
        }
    }

    // /modo olha: every one of these is told in the chat; /modo tranca: refused as well
    fn on_move(&mut self, player: &Player, from: [f64; 3], to: [f64; 3]) -> bool {
        if self.watching() {
            player.send_message(&format!("move {:.0} {:.0}", from[0].floor(), to[0].floor()));
        }
        self.mode != "tranca"
    }

    fn on_toggle(&mut self, player: &Player, action: &str, on: bool) -> bool {
        if self.watching() {
            player.send_message(&format!("toggle {action} {on}"));
        }
        self.mode != "tranca"
    }

    fn on_held_item(&mut self, player: &Player, slot: u32, item: Option<&Item>) -> bool {
        if self.watching() {
            player.send_message(&format!("held {slot} {}", item.map_or("nada", |i| &i.id)));
        }
        self.mode != "tranca"
    }

    fn on_swing(&mut self, player: &Player) {
        if self.watching() {
            player.send_message("swing");
        }
    }

    fn on_inventory_move(&mut self, event: &InventoryMove) -> bool {
        if self.watching() {
            let id = event.item.as_ref().map_or("nada", |i| &i.id);
            event.player.send_message(&format!("inventory {id} x{} {:?} {:?}", event.count, event.from, event.to));
        }
        self.mode != "tranca"
    }

    fn on_craft(&mut self, player: &Player, item: &Item) -> bool {
        if self.watching() {
            player.send_message(&format!("craft {} x{}", item.id, item.count));
        }
        self.mode != "tranca"
    }

    fn on_sign(&mut self, event: &mut SignEvent) {
        if self.mode == "tranca" {
            event.cancel();
        } else {
            event.text = event.text.replace("feio", "****");
        }
    }

    fn on_cheat(&mut self, _player: &Player, check: &str, _detail: &str, _score: f32) -> bool {
        self.mode != format!("perdoa {check}")
    }

    fn on_chat(&mut self, _player: &Player, message: &str) -> bool {
        !message.contains("proibido")
    }

    fn on_block_break(&mut self, _player: &Player, block: &Block) -> bool {
        block.name != "minecraft:gold_block"
    }

    fn on_block_place(&mut self, _player: &Player, block: &Block) -> bool {
        block.name != "minecraft:diamond_block" || block.world == "Cubes"
    }
}

impl Teste {
    fn watching(&self) -> bool {
        self.mode == "olha" || self.mode == "tranca"
    }
}

/// The typed side of the API: Err says what did not work.
fn typed_api(player: &Player) -> Result<(), String> {
    fn check(ok: bool, what: &str) -> Result<(), String> {
        if ok { Ok(()) } else { Err(what.to_string()) }
    }
    player.set_gamemode(GameMode::Adventure);
    let info = player.info().ok_or("info")?;
    check(info.gamemode == GameMode::Adventure && info.name_ok(player), "gamemode")?;
    let near = [info.pos[0], info.pos[1] + 1.0, info.pos[2]];
    let far = [near[0] + 100.0, near[1], near[2]];
    World::new(&info.world).particles(&[Particle::dust(0xff8800, near), Particle::new("minecraft:totem_particle", near), Particle::block("stone", near), Particle::new("flame", far)]);
    let sword = Item::new("minecraft:iron_sword").name("Tipada").enchant("sharpness", 2).tag(json!({"kit": 7}));
    let boots = Item::new("minecraft:leather_boots").color(0x00ff00).unbreakable();
    player.clear_inventory();
    player.set_items(&[(Slot::Main(2), Some(&sword)), (Slot::Boots, Some(&boots))]);
    check(player.item(Slot::Main(2)) == Some(sword), "item igual")?;
    check(player.item(Slot::Boots).is_some_and(|b| b.color == Some(0x00ff00) && b.unbreakable), "bota")?;
    check(player.add_item(&Item::new("emerald").count(5)) == 0 && player.take_item("emerald", 3), "esmeraldas")?;
    check(player.count_item("emerald") == 2 && !player.take_item("emerald", 3), "preco")?;

    let mut image = Image::new(2, 1);
    image.set_pixel(0, 0, [255, 0, 0, 255]);
    image.set_pixel(1, 0, [0, 0, 255, 255]);
    let here = World::new(&info.world);
    let wall = [info.pos[0] as i32, info.pos[1] as i32 + 3, info.pos[2] as i32];
    here.hang_picture("bandeira", &image, wall, Facing::South, [2, 1])?;
    let frame = here.block_state(wall[0] + 1, wall[1], wall[2]).unwrap_or_default();
    check(frame.contains("facing_direction=3") && frame.contains("item_frame_map_bit"), &frame)?;
    check(Item::picture("bandeira 0 0", &Image::new(128, 128))?.id == "minecraft:filled_map", "mapa")?;
    for x in 0..2 {
        here.set_block(wall[0] + x, wall[1], wall[2], "air")?;
    }
    player.camera_at(near, CameraLook::At(far), 0.5);
    player.camera_own();
    player.show_hud(&Hud::ALL, true);

    let map = World::create("tipos_mapa", Generator::Void)?;
    map.fill([0, 70, 0], [4, 70, 4], "red_wool", None)?;
    map.unload()?;
    let map = map.copy_to("tipos_jogo")?;
    let map = World::load(&map.name, false)?;
    map.set_rules(json!({"pvp": false}))?;
    map.set_block(2, 70, 2, "air")?;
    check(map.block(2, 70, 2).as_deref() == Some("minecraft:air"), "bloco")?;
    map.reset()?;
    check(map.block(2, 70, 2).as_deref() == Some("minecraft:red_wool"), "reset")?;
    check(player.teleport_to(&map, [2.5, 71.0, 2.5], 0.0, 0.0) && map.players() == [player.clone()], "teleporte")?;
    map.unload()?;
    map.delete()?;
    World::new("tipos_mapa").delete()?;

    Storage::write_json("jogadores/teste.json", &json!({"vitorias": 3}))?;
    check(Storage::read_json("jogadores/teste.json")["vitorias"] == 3, "arquivo")?;
    check(Storage::list("jogadores") == ["teste.json"], "lista")?;
    check(Storage::write("../fora.txt", "x").is_err() && Storage::write("/tmp/fora.txt", "x").is_err(), "fora da pasta")?;
    Storage::delete("jogadores/teste.json");
    check(Storage::read("jogadores/teste.json").is_none(), "apagar")
}

trait Same {
    fn name_ok(&self, player: &Player) -> bool;
}

impl Same for PlayerInfo {
    fn name_ok(&self, player: &Player) -> bool {
        self.raw["name"] == player.name.as_str()
    }
}

ceres_plugin::plugin!(Teste);
