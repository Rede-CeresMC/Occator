//! What is sold, for how much, and how it looks. Nothing here changes the match: a click gives the
//! [`Click`] and the match does it.

use crate::arena::{Color, Resource, Resource::*};
use ceres_plugin::{Item, Storage, Value, json};
use std::collections::BTreeMap;

pub type Price = (u32, Resource);

/// What the player gets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Goods {
    /// a block, dyed with the team's colour when the id starts with "team_"
    Block(&'static str),
    Sword(&'static str),
    /// enchantments
    Gear(&'static str, &'static [(&'static str, u32)]),
    /// permanent armor: 1 chainmail, 2 iron, 3 diamond
    Armor(u8),
    /// permanent tool that gets better with each purchase
    Tool(Tool),
    /// an item with a use of its own (its key is in the item's tag)
    Special(&'static str, &'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Pickaxe,
    Axe,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Product {
    pub name: &'static str,
    pub goods: Goods,
    pub count: u32,
    pub price: Price,
    pub about: &'static str,
}

const fn p(name: &'static str, goods: Goods, count: u32, price: Price, about: &'static str) -> Product {
    Product { name, goods, count, price, about }
}

use Goods::*;

pub struct Category {
    pub name: &'static str,
    pub icon: &'static str,
    pub products: &'static [Product],
}

/// The first one is made of what each player chose ([`Favorites`]).
pub const CATEGORIES: [Category; 7] = [
    Category { name: "§e§lFavoritos", icon: "minecraft:nether_star", products: &[] },
    Category {
        name: "§a§lBlocos",
        icon: "team_wool",
        products: &[
            p("Lã", Block("team_wool"), 16, (4, Iron), ""),
            p("Vidro Antiexplosão", Block("team_stained_glass"), 4, (12, Iron), ""),
            p("Pedra do End", Block("minecraft:end_stone"), 12, (18, Iron), ""),
            p("Escada", Block("minecraft:ladder"), 8, (4, Iron), ""),
            p("Obsidiana", Block("minecraft:obsidian"), 4, (4, Emerald), ""),
            p("Arenito", Block("minecraft:sandstone"), 16, (8, Iron), ""),
            p("Pedregulho", Block("minecraft:cobblestone"), 16, (8, Iron), ""),
            p("Tábuas de Carvalho", Block("minecraft:oak_planks"), 16, (4, Gold), "Ótimo bloco para se proteger de picaretas."),
            p("Escadas de Arenito", Block("minecraft:sandstone_stairs"), 4, (2, Iron), ""),
            p("Blocos de Slime", Block("minecraft:slime"), 8, (8, Iron), ""),
        ],
    },
    Category {
        name: "§c§lArmas",
        icon: "minecraft:iron_sword",
        products: &[
            p("Espada de Pedra", Sword("minecraft:stone_sword"), 1, (10, Iron), ""),
            p("Espada de Ferro", Sword("minecraft:iron_sword"), 1, (7, Gold), ""),
            p("Espada de Diamante", Sword("minecraft:diamond_sword"), 1, (4, Emerald), ""),
            p("Bastão de Knockback", Gear("minecraft:stick", &[("knockback", 3)]), 1, (5, Gold), ""),
            p("Arco", Gear("minecraft:bow", &[]), 1, (12, Gold), ""),
            p("Arco com Força", Gear("minecraft:bow", &[("power", 1)]), 1, (24, Gold), ""),
            p("Arco com Força e Impacto", Gear("minecraft:bow", &[("power", 1), ("punch", 1)]), 1, (6, Emerald), ""),
            p("Flechas", Gear("minecraft:arrow", &[]), 16, (2, Gold), ""),
        ],
    },
    Category {
        name: "§b§lArmadura",
        icon: "minecraft:chainmail_chestplate",
        products: &[
            p("Armadura de Cota de Malha", Armor(1), 1, (30, Iron), ""),
            p("Armadura de Ferro", Armor(2), 1, (12, Gold), ""),
            p("Armadura de Diamante", Armor(3), 1, (6, Emerald), ""),
        ],
    },
    Category {
        name: "§e§lFerramentas",
        icon: "minecraft:iron_pickaxe",
        products: &[
            p("Picareta", Tool(self::Tool::Pickaxe), 1, (10, Iron), ""),
            p("Machado", Tool(self::Tool::Axe), 1, (10, Iron), ""),
            p("Tesoura", Gear("minecraft:shears", &[]), 1, (20, Iron), ""),
            p("Rastreador", Special("tracker", "minecraft:compass"), 1, (1, Emerald), "Localize o time inimigo."),
            p("Balde de Água", Gear("minecraft:water_bucket", &[]), 1, (3, Gold), ""),
        ],
    },
    Category {
        name: "§d§lPoções",
        icon: "minecraft:cauldron",
        products: &[
            p("Poção de Velocidade", Special("speed", "minecraft:potion"), 1, (1, Emerald), "Velocidade II por 45 segundos."),
            p("Poção de Pulo", Special("jump", "minecraft:potion"), 1, (1, Emerald), "Supersalto V por 45 segundos."),
            p("Poção de Invisibilidade", Special("invisibility", "minecraft:potion"), 1, (2, Emerald), "30 segundos, ou até você apanhar."),
            p("Leite Mágico", Special("magic_milk", "minecraft:milk_bucket"), 1, (4, Gold), "30 segundos sem ativar armadilhas."),
        ],
    },
    Category {
        name: "§7§lEspeciais",
        icon: "minecraft:fire_charge",
        products: &[
            p("Maçã Dourada", Gear("minecraft:golden_apple", &[]), 1, (3, Gold), ""),
            p("TNT", Block("minecraft:tnt"), 1, (4, Gold), ""),
            p("Pérola do Ender", Gear("minecraft:ender_pearl", &[]), 1, (2, Emerald), ""),
            p("Esponja", Block("minecraft:sponge"), 4, (2, Gold), ""),
            p("Bola de Fogo", Special("fireball", "minecraft:fire_charge"), 1, (40, Iron), ""),
            p("Estilingue", Special("slingshot", "minecraft:magma_cream"), 1, (8, Gold), "Dê um leve impulso para você mesmo."),
            p("Maçã Encantada", Gear("minecraft:enchanted_golden_apple", &[]), 1, (40, Emerald), ""),
            p("Phantom", Special("phantom", "minecraft:feather"), 1, (60, Iron), "Crie asas e voe por 3 segundos."),
            p("Ovo Ponte", Special("bridge_egg", "minecraft:egg"), 1, (1, Emerald), "Utilize este ovo para criar uma ponte."),
            p("Checkpoint", Special("checkpoint", "minecraft:honey_bottle"), 1, (4, Diamond), "Consuma o frasco de mel e volte para sua base"),
            p("Launchpad", Special("launchpad", "minecraft:diamond_block"), 1, (1, Diamond), "Pise para se impulsionar"),
        ],
    },
];

/// Slots of the products: three rows of seven, one row below the categories.
pub const PLACES: [u32; 21] = [19, 20, 21, 22, 23, 24, 25, 28, 29, 30, 31, 32, 33, 34, 37, 38, 39, 40, 41, 42, 43];
const MANAGE: u32 = 49;

/// What a player put in each slot of the first page, kept between matches.
#[derive(Debug, Clone, Default)]
pub struct Favorites {
    pub slots: BTreeMap<u32, String>,
    /// clicks on the products choose favorites instead of buying
    pub editing: bool,
    /// chosen, waiting for its slot
    pub pending: Option<Product>,
}

const FAVORITES: &str = "favorites.json";

impl Favorites {
    pub fn load(player: &str) -> Favorites {
        let all = Storage::read_json(FAVORITES);
        let saved = all[player].as_object();
        let slots = match saved {
            Some(s) => s.iter().filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_string()))).filter(|(k, _)| PLACES.contains(k)).collect(),
            // a page to start with
            None => ["Lã", "Espada de Pedra", "Armadura de Cota de Malha", "Picareta", "Arco", "Bola de Fogo", "TNT"]
                .into_iter()
                .chain(["Pedra do End", "Espada de Ferro", "Armadura de Ferro", "Machado", "Flechas", "Maçã Dourada", "Pérola do Ender"])
                .zip(PLACES)
                .map(|(name, slot)| (slot, name.to_string()))
                .collect(),
        };
        Favorites { slots, editing: false, pending: None }
    }

    pub fn rename(from: &str, to: &str) {
        let mut all = Storage::read_json(FAVORITES);
        if let Some(f) = all.as_object_mut().and_then(|o| o.remove(from)) {
            all[to] = f;
            let _ = Storage::write_json(FAVORITES, &all);
        }
    }

    pub fn save(&self, player: &str) {
        let mut all = Storage::read_json(FAVORITES);
        if !all.is_object() {
            all = json!({});
        }
        all[player] = self.slots.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<Value>();
        let _ = Storage::write_json(FAVORITES, &all);
    }
}

impl Favorites {
    /// A click while choosing favorites: the page to show, `None` when it was not about them.
    pub fn click(&mut self, player: &ceres_plugin::Player, page: Option<usize>, slot: u32, click: Click) -> Option<Option<usize>> {
        match click {
            Click::Buy(product) if self.editing => {
                let first_page = page == Some(0);
                let there = if first_page { Some(slot) } else { self.slots.iter().find(|(_, name)| *name == product.name).map(|(slot, _)| *slot) };
                if let Some(slot) = there {
                    self.slots.remove(&slot);
                    self.save(&player.name);
                    player.send_message(if first_page { "§eFavorito removido desse slot." } else { "§eItem removido dos favoritos." });
                } else if self.slots.len() >= PLACES.len() {
                    player.send_message("§cLimite de favoritos atingido.");
                } else {
                    self.pending = Some(product);
                    player.send_message("§aItem selecionado! Escolha um slot vazio na aba Favoritos.");
                }
                Some(Some(0))
            }
            Click::Free => {
                if let Some(product) = self.pending.take() {
                    self.slots.insert(slot, product.name.to_string());
                    self.save(&player.name);
                    player.send_message("§aFavorito salvo no slot selecionado.");
                }
                Some(page)
            }
            Click::Manage => {
                if self.pending.take().is_some() {
                    player.send_message("§eSeleção de favorito cancelada.");
                } else {
                    self.editing = !self.editing;
                }
                Some(page)
            }
            _ => None,
        }
    }
}

/// Changes only the slots that look different.
pub fn redraw(player: &ceres_plugin::Player, old: &Slots, new: &Slots) {
    for slot in 0..ceres_plugin::MenuSize::DoubleChest.slots() {
        let at = |s: &Slots| s.iter().find(|(n, _, _)| *n == slot).map(|(_, _, it)| it.clone());
        let item = at(new);
        if item != at(old) {
            player.set_menu_item(slot, item.as_ref());
        }
    }
}

fn product_named(name: &str) -> Option<&'static Product> {
    CATEGORIES.iter().flat_map(|c| c.products).find(|p| p.name == name)
}

/// Wood, stone, iron, diamond.
const TOOL_PRICES: [Price; 4] = [(10, Iron), (20, Iron), (6, Gold), (6, Emerald)];
const TOOL_WOOD: [&str; 4] = ["wooden", "stone", "iron", "diamond"];
const TOOL_NAMES: [&str; 4] = ["Madeira", "Pedra", "Ferro", "Diamante"];

pub fn tool_item(tool: Tool, tier: u8) -> Item {
    let kind = if tool == Tool::Pickaxe { "pickaxe" } else { "axe" };
    Item::new(&format!("minecraft:{}_{kind}", TOOL_WOOD[tier.clamp(1, 4) as usize - 1])).unbreakable()
}

pub fn sword_tier(id: &str) -> u8 {
    match id.trim_start_matches("minecraft:") {
        "wooden_sword" => 1,
        "stone_sword" => 2,
        "iron_sword" => 3,
        "diamond_sword" => 4,
        _ => 0,
    }
}

impl Product {
    /// Price now: tools cost more each time. None: nothing better to buy.
    pub fn price_for(&self, buyer: &Buyer) -> Option<Price> {
        match self.goods {
            Tool(t) => TOOL_PRICES.get(buyer.tools[t as usize] as usize).copied(),
            Armor(tier) if buyer.armor >= tier => None,
            _ => Some(self.price),
        }
    }

    /// The item delivered (tools: the next one).
    pub fn item(&self, color: &Color, buyer: &Buyer) -> Item {
        match self.goods {
            Block(id) => Item::new(&team_id(id, color)),
            Sword(id) => Item::new(id).unbreakable(),
            Gear(id, enchants) => {
                let it = enchants.iter().fold(Item::new(id), |it, (e, l)| it.enchant(e, *l));
                if matches!(id, "minecraft:bow" | "minecraft:shears") { it.unbreakable() } else { it }
            }
            Armor(tier) => Item::new(["minecraft:chainmail_boots", "minecraft:iron_boots", "minecraft:diamond_boots"][tier as usize - 1]),
            Tool(t) => tool_item(t, (buyer.tools[t as usize] + 1).min(4)),
            Special(key, id) => Item::new(id).name(&format!("§r§6{}", self.name)).lore(&[&format!("§7{}", self.about)]).tag(json!({"bw": key})),
        }
        .count(self.count)
    }
}

fn team_id(id: &str, color: &Color) -> String {
    match id.strip_prefix("team_") {
        Some(kind) => color.block(kind),
        None => id.to_string(),
    }
}

/// What the shop needs to know about who is buying.
#[derive(Debug, Clone, Default)]
pub struct Buyer {
    /// iron, gold, diamond, emerald
    pub wallet: [u32; 4],
    pub armor: u8,
    /// pickaxe, axe
    pub tools: [u8; 2],
}

impl Buyer {
    pub fn can_pay(&self, (n, what): Price) -> bool {
        self.wallet[what as usize] >= n
    }
}

/// What a slot of an open shop does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Click {
    Category(usize),
    Buy(Product),
    Upgrade(usize),
    Trap(usize),
    /// the book: choosing favorites on or off
    Manage,
    /// an empty slot of the favorites
    Free,
}

pub type Slots = Vec<(u32, Option<Click>, Item)>;

fn price_text((n, what): Price) -> String {
    let (mark, name) = match what {
        Iron => ("●", "Ferro"),
        Gold => ("●", "Ouro"),
        Diamond => ("◆", "Diamante"),
        Emerald => ("◆", "Esmeralda"),
    };
    format!("{}{n} {mark} {name}", what.color())
}

fn with_lore(item: Item, lore: &[String]) -> Item {
    item.lore(&lore.iter().map(String::as_str).collect::<Vec<_>>())
}

/// How a product looks in the shop; the click, unless there is nothing better to buy.
fn offer(product: &Product, color: &Color, buyer: &Buyer, favorite: bool) -> (Option<Click>, Item) {
    let mut name = product.name.to_string();
    if let Goods::Tool(t) = product.goods {
        name = format!("{name} de {}", TOOL_NAMES[(buyer.tools[t as usize] as usize).min(3)]);
    }
    if product.count > 1 {
        name = format!("{name} x{}", product.count);
    }
    let icon = product.item(color, buyer).name(&format!("§r§f§l{name}"));
    let Some(price) = product.price_for(buyer) else {
        return (None, icon.lore(&["", "§a§lMAXIMIZADO"]));
    };
    let mut lore = vec![String::new()];
    if !product.about.is_empty() {
        lore.extend([format!("§7{}", product.about), String::new()]);
    }
    lore.extend([format!("§7Custo: {}", price_text(price)), String::new()]);
    lore.push(if buyer.can_pay(price) { "§a§l► Clique para comprar!" } else { "§c§l✘ Recursos insuficientes" }.into());
    if favorite {
        lore.extend([String::new(), "§e★ Compra rápida".into()]);
    }
    (Some(Click::Buy(*product)), with_lore(icon, &lore))
}

/// The items shop: categories on top, products below.
pub fn item_shop(category: usize, color: &Color, buyer: &Buyer, favorites: &Favorites) -> Slots {
    let mut out: Slots = Vec::new();
    for (i, c) in CATEGORIES.iter().enumerate() {
        let icon = Item::new(&team_id(c.icon, color)).name(&format!("§r{}", c.name));
        let icon = if i == category { icon.glint().lore(&["", "§a§l▶ Categoria Ativa"]) } else { icon.lore(&["", "§7Clique para abrir"]) };
        out.push((i as u32 + 1, Some(Click::Category(i)), icon));
    }
    if category == 0 {
        for slot in PLACES {
            match favorites.slots.get(&slot).and_then(|n| product_named(n)) {
                Some(product) => {
                    let (mut click, mut icon) = offer(product, color, buyer, true);
                    if favorites.editing {
                        let mut lore = icon.lore.clone();
                        lore.extend([String::new(), "§cClique para remover deste slot".into()]);
                        icon = with_lore(icon, &lore);
                        click = Some(Click::Buy(*product));
                    }
                    out.push((slot, click, icon));
                }
                None if favorites.editing => {
                    let mut lore = vec!["", "§7Slot disponível para favorito."];
                    if favorites.pending.is_some() {
                        lore.push("§aClique para salvar aqui");
                    }
                    out.push((slot, Some(Click::Free), Item::new("minecraft:light_blue_dye").name("§r§8Slot Vazio").lore(&lore)));
                }
                None => {}
            }
        }
    } else {
        for (product, slot) in CATEGORIES[category].products.iter().zip(PLACES) {
            let (click, icon) = offer(product, color, buyer, false);
            out.push((slot, click, icon));
        }
    }
    let book = Item::new("minecraft:book");
    let book = match &favorites.pending {
        Some(p) => with_lore(
            book.name("§r§e§lSelecionando Slot").glint(),
            &["", &format!("§7Item pendente: §f{}", p.name), "§7Abra a aba §eFavoritos §7e clique", "§7em um slot vazio para salvar.", "", "§cClique para cancelar seleção"].map(String::from),
        ),
        None => {
            let how = ["§7Clique em um item para preparar", "§7e depois escolha o slot em Favoritos.", "", "§7Clique em item favorito para remover.", ""];
            let (name, before, after): (_, &[&str], _) = if favorites.editing {
                ("§r§a§lModo Favoritar: ON", &[""], "§eClique para desativar")
            } else {
                ("§r§b§lGerenciar Favoritos", &["", "§7Modo Favoritar: §cOFF", "", "§7Com Modo Favoritar em §aON§7:"], "§eClique para ativar")
            };
            let lore: Vec<&str> = before.iter().copied().chain(how).chain([after]).collect();
            let book = if favorites.editing { book.glint() } else { book };
            book.name(name).lore(&lore)
        }
    };
    out.push((MANAGE, Some(Click::Manage), book));
    out
}

pub struct Upgrade {
    pub icon: &'static str,
    pub about: &'static str,
    pub levels: &'static [(&'static str, &'static [Price])],
}

pub const SHARPNESS: usize = 0;
pub const PROTECTION: usize = 1;
pub const REGENERATION: usize = 2;
pub const FEATHER: usize = 3;
pub const SHIELD: usize = 4;
pub const FORGE: usize = 5;
pub const HASTE: usize = 6;

pub const UPGRADES: [Upgrade; 7] = [
    Upgrade {
        icon: "minecraft:iron_sword",
        about: "Afia as espadas de todo o time.",
        levels: &[("Afiação I", &[(4, Diamond)]), ("Afiação II", &[(16, Diamond)])],
    },
    Upgrade {
        icon: "minecraft:iron_chestplate",
        about: "Proteção em toda a armadura do time.",
        levels: &[
            ("Proteção I", &[(2, Diamond)]),
            ("Proteção II", &[(4, Diamond)]),
            ("Proteção III", &[(8, Diamond)]),
            ("Proteção IV", &[(16, Diamond)]),
        ],
    },
    Upgrade {
        icon: "minecraft:golden_apple",
        about: "O time se regenera o tempo todo.",
        levels: &[("Regeneração", &[(6, Emerald)])],
    },
    Upgrade {
        icon: "minecraft:feather",
        about: "Quedas machucam menos o time.",
        levels: &[("Peso Pena I", &[(3, Diamond)]), ("Peso Pena II", &[(6, Diamond)])],
    },
    Upgrade {
        icon: "minecraft:shield",
        about: "Flechas machucam menos o time.",
        levels: &[("Escudo I (25%)", &[(4, Diamond)]), ("Escudo II (50%)", &[(16, Diamond)])],
    },
    Upgrade {
        icon: "minecraft:furnace",
        about: "A forja da sua ilha rende mais.",
        levels: &[
            ("Forja I (+50%)", &[(2, Diamond)]),
            ("Forja II (Diamantes)", &[(4, Diamond)]),
            ("Forja III (Esmeraldas)", &[(6, Diamond), (2, Emerald)]),
            ("Forja IV (+200%)", &[(8, Diamond), (4, Emerald)]),
        ],
    },
    Upgrade {
        icon: "minecraft:iron_pickaxe",
        about: "O time quebra blocos mais rápido.",
        levels: &[("Pressa I", &[(2, Diamond)]), ("Pressa II", &[(4, Diamond)])],
    },
];

pub struct Trap {
    pub name: &'static str,
    pub icon: &'static str,
    pub about: &'static str,
}

pub const TRAP_PRICE: Price = (1, Diamond);
pub const MAX_TRAPS: usize = 3;
pub const TRAP_BLIND: usize = 0;
pub const TRAP_COUNTER: usize = 1;
pub const TRAP_FATIGUE: usize = 2;

/// The last one, the alarm, shows who comes in invisible.
pub const TRAPS: [Trap; 4] = [
    Trap { name: "Armadilha Padrão", icon: "minecraft:string", about: "Cega e desacelera o invasor por 8 segundos." },
    Trap { name: "Contra-Ataque", icon: "minecraft:rabbit_hide", about: "Dá Velocidade II e Impulso de Salto II ao seu time por 15 segundos." },
    Trap { name: "Fadiga do Minerador", icon: "minecraft:wooden_pickaxe", about: "Aplica Fadiga de Mineração no invasor por 6 segundos." },
    Trap { name: "Alarme", icon: "minecraft:bell", about: "Remove a invisibilidade do invasor ao entrar na base." },
];

const UPGRADE_PLACES: [u32; 7] = [20, 21, 22, 23, 24, 29, 30];
const TRAP_PLACES: [u32; 4] = [31, 32, 33, 40];
const QUEUE_PLACES: [u32; MAX_TRAPS] = [48, 49, 50];

/// The upgrades shop: upgrades, traps, and the traps waiting.
pub fn upgrade_shop(levels: &[u8; 7], traps: &[usize], buyer: &Buyer) -> Slots {
    let mut out: Slots = Vec::new();
    let priced = |(n, what): &Price| {
        let name = if *what == Diamond { "diamantes" } else { "esmeraldas" };
        format!("{}{n} {name}", what.color())
    };
    let action = |prices: &[Price], buy: &str| match prices.iter().find(|p| !buyer.can_pay(**p)) {
        None => format!("§a{buy}"),
        Some((_, what)) => format!("§cVocê não tem {} o suficiente.", what.name(2)),
    };
    for ((i, u), slot) in UPGRADES.iter().enumerate().zip(UPGRADE_PLACES) {
        let level = levels[i] as usize;
        let mut lore = vec![format!("§7{}", u.about), String::new()];
        for (l, (name, prices)) in u.levels.iter().enumerate() {
            let cost = prices.iter().map(priced).collect::<Vec<_>>().join(" §7+ ");
            lore.push(format!("§fNível {}: §e{name}§7, {cost}", l + 1));
        }
        lore.push(String::new());
        let next = u.levels.get(level);
        let name = match next {
            Some((name, prices)) => {
                lore.push(action(prices, "Comprar upgrade"));
                format!("§r§f§l{name}")
            }
            None => {
                lore.push("§a§lMAXIMIZADO".into());
                format!("§r§a§l{}", u.levels[u.levels.len() - 1].0)
            }
        };
        let mut icon = with_lore(Item::new(u.icon).count(level.max(1) as u32).name(&name), &lore);
        if level > 0 {
            icon = icon.glint();
        }
        out.push((slot, next.map(|_| Click::Upgrade(i)), icon));
    }
    for ((i, t), slot) in TRAPS.iter().enumerate().zip(TRAP_PLACES) {
        let mut lore = vec![format!("§7{}", t.about), String::new(), format!("§7Custo: {}", priced(&TRAP_PRICE)), String::new()];
        lore.push(if traps.contains(&i) {
            "§cEssa armadilha já está na fila.".into()
        } else if traps.len() >= MAX_TRAPS {
            "§cA fila de armadilhas está cheia.".into()
        } else {
            action(&[TRAP_PRICE], "Comprar armadilha")
        });
        out.push((slot, Some(Click::Trap(i)), with_lore(Item::new(t.icon).name(&format!("§r§f§l{}", t.name)), &lore)));
    }
    for (i, slot) in QUEUE_PLACES.into_iter().enumerate() {
        let item = match traps.get(i) {
            Some(t) => Item::new(TRAPS[*t].icon).glint().name(&format!("§r§e§l[{}] {}", i + 1, TRAPS[*t].name)),
            None => Item::new("minecraft:gunpowder").name("§r§7Vazia"),
        };
        out.push((slot, None, item.count(i as u32 + 1).lore(&[&format!("§8Posição {} na fila", i + 1)])));
    }
    out
}
