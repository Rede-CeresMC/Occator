//! What is sold, for how much, and how it looks. Nothing here changes the match: a click gives the
//! [`Click`] and the match does it.

use crate::arena::{Color, Resource, Resource::*};
use ceres_plugin::{Item, json};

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

pub const WOOL: Product = p("Lã", Block("team_wool"), 16, (4, Iron), "Rápida de quebrar, ótima para pontes.");
const TNT: Product = p("TNT", Block("minecraft:tnt"), 1, (4, Gold), "Acende sozinha ao ser colocada.");
const FIREBALL: Product = p("Bola de Fogo", Special("fireball", "minecraft:fire_charge"), 1, (40, Iron), "Empurra quem estiver perto e quebra blocos.");
const APPLE: Product = p("Maçã Dourada", Gear("minecraft:golden_apple", &[]), 1, (3, Gold), "Recupera a vida.");
const STONE_SWORD: Product = p("Espada de Pedra", Sword("minecraft:stone_sword"), 1, (10, Iron), "");
const IRON_SWORD: Product = p("Espada de Ferro", Sword("minecraft:iron_sword"), 1, (7, Gold), "");
const CHAIN: Product = p("Armadura de Malha", Armor(1), 1, (30, Iron), "Permanente: não se perde ao morrer.");
const IRON_ARMOR: Product = p("Armadura de Ferro", Armor(2), 1, (12, Gold), "Permanente: não se perde ao morrer.");
const PICKAXE: Product = p("Picareta", Tool(self::Tool::Pickaxe), 1, (10, Iron), "Permanente: melhora a cada compra.");
const AXE: Product = p("Machado", Tool(self::Tool::Axe), 1, (10, Iron), "Permanente: melhora a cada compra.");
const SHEARS: Product = p("Tesoura", Gear("minecraft:shears", &[]), 1, (20, Iron), "Corta lã num instante.");
const PLANKS: Product = p("Tábuas de Carvalho", Block("minecraft:oak_planks"), 16, (4, Gold), "Boas contra picaretas.");
const END_STONE: Product = p("Pedra do End", Block("minecraft:end_stone"), 12, (18, Iron), "Aguenta explosões.");
const BOW: Product = p("Arco", Gear("minecraft:bow", &[]), 1, (12, Gold), "");
const ARROWS: Product = p("Flechas", Gear("minecraft:arrow", &[]), 16, (2, Gold), "");
const LADDER: Product = p("Escada de Mão", Block("minecraft:ladder"), 8, (4, Iron), "");
const SPEED: Product = p("Poção de Velocidade", Special("speed", "minecraft:potion"), 1, (1, Emerald), "Velocidade II por 45 segundos.");
const BRIDGE_EGG: Product = p("Ovo Ponte", Special("bridge_egg", "minecraft:egg"), 1, (1, Emerald), "Cria uma ponte por onde passa.");

pub struct Category {
    pub name: &'static str,
    pub icon: &'static str,
    pub products: &'static [Product],
}

pub const CATEGORIES: [Category; 7] = [
    Category {
        name: "§eCompra Rápida",
        icon: "minecraft:nether_star",
        products: &[
            WOOL, PLANKS, END_STONE, LADDER, STONE_SWORD, IRON_SWORD, CHAIN, IRON_ARMOR, PICKAXE, AXE, SHEARS, BOW, ARROWS, APPLE,
            FIREBALL, TNT, SPEED, BRIDGE_EGG,
        ],
    },
    Category {
        name: "§aBlocos",
        icon: "team_wool",
        products: &[
            WOOL,
            p("Pedregulho", Block("minecraft:cobblestone"), 16, (8, Iron), ""),
            p("Arenito", Block("minecraft:sandstone"), 16, (8, Iron), ""),
            PLANKS,
            END_STONE,
            p("Vidro Antiexplosão", Block("team_stained_glass"), 4, (12, Iron), "Explosões não quebram nem atravessam."),
            p("Obsidiana", Block("minecraft:obsidian"), 4, (4, Emerald), "A melhor defesa de cama."),
            p("Escadas de Arenito", Block("minecraft:sandstone_stairs"), 4, (2, Iron), ""),
            LADDER,
            p("Blocos de Slime", Block("minecraft:slime"), 8, (8, Iron), "Anulam a queda."),
        ],
    },
    Category {
        name: "§cArmas",
        icon: "minecraft:iron_sword",
        products: &[
            STONE_SWORD,
            IRON_SWORD,
            p("Espada de Diamante", Sword("minecraft:diamond_sword"), 1, (4, Emerald), ""),
            p("Bastão de Repulsão", Gear("minecraft:stick", &[("knockback", 3)]), 1, (5, Gold), "Joga o inimigo longe."),
            BOW,
            p("Arco com Força", Gear("minecraft:bow", &[("power", 1)]), 1, (24, Gold), ""),
            p("Arco com Força e Impacto", Gear("minecraft:bow", &[("power", 1), ("punch", 1)]), 1, (6, Emerald), ""),
            ARROWS,
        ],
    },
    Category {
        name: "§bArmadura",
        icon: "minecraft:chainmail_chestplate",
        products: &[CHAIN, IRON_ARMOR, p("Armadura de Diamante", Armor(3), 1, (6, Emerald), "Permanente: não se perde ao morrer.")],
    },
    Category {
        name: "§eFerramentas",
        icon: "minecraft:iron_pickaxe",
        products: &[
            PICKAXE,
            AXE,
            SHEARS,
            p("Rastreador", Special("tracker", "minecraft:compass"), 1, (1, Emerald), "Mostra o inimigo mais próximo."),
            p("Balde de Água", Gear("minecraft:water_bucket", &[]), 1, (3, Gold), "Protege a cama de explosões."),
        ],
    },
    Category {
        name: "§dPoções",
        icon: "minecraft:brewing_stand",
        products: &[
            SPEED,
            p("Poção de Salto", Special("jump", "minecraft:potion"), 1, (1, Emerald), "Supersalto V por 45 segundos."),
            p("Poção de Invisibilidade", Special("invisibility", "minecraft:potion"), 1, (2, Emerald), "30 segundos, ou até você apanhar."),
            p("Leite Mágico", Special("magic_milk", "minecraft:milk_bucket"), 1, (4, Gold), "30 segundos sem disparar armadilhas."),
        ],
    },
    Category {
        name: "§6Especiais",
        icon: "minecraft:fire_charge",
        products: &[
            APPLE,
            TNT,
            p("Pérola do Ender", Gear("minecraft:ender_pearl", &[]), 1, (2, Emerald), ""),
            p("Esponja", Block("minecraft:sponge"), 4, (2, Gold), "Seca a água em volta."),
            FIREBALL,
            p("Estilingue", Special("slingshot", "minecraft:magma_cream"), 1, (8, Gold), "Lança você para onde olha."),
            p("Maçã Encantada", Gear("minecraft:enchanted_golden_apple", &[]), 1, (40, Emerald), ""),
            p("Phantom", Special("phantom", "minecraft:feather"), 1, (60, Iron), "Voe por 3 segundos."),
            BRIDGE_EGG,
            p("Checkpoint", Special("checkpoint", "minecraft:honey_bottle"), 1, (4, Diamond), "Beba para voltar à sua base."),
            p("Plataforma de Impulso", Special("launchpad", "minecraft:diamond_block"), 1, (1, Diamond), "Pise nela para ser lançado."),
        ],
    },
];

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
}

pub type Slots = Vec<(u32, Option<Click>, Item)>;

fn price_text((n, what): Price) -> String {
    format!("{}{n} {}", what.color(), what.name(n))
}

/// Slots of `n` things in the rows from `first_row` on, centred: one row up to 9, else two.
fn centred(n: usize, first_row: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let top = if n > 5 { n.div_ceil(2) } else { n };
    for (row, k) in [(first_row, top), (first_row + 1, n - top)] {
        let start = row * 9 + (9 - k as u32) / 2;
        // an even row leaves its hole in the middle, so both sides match
        out.extend((0..k as u32).map(|i| start + i + u32::from(k % 2 == 0 && i >= k as u32 / 2)));
    }
    out
}

fn wallet_row(buyer: &Buyer) -> impl Iterator<Item = (u32, Option<Click>, Item)> + '_ {
    Resource::ALL.into_iter().zip([19, 21, 23, 25]).map(|(r, slot)| {
        let n = buyer.wallet[r as usize];
        (slot, None, Item::new(r.item()).count(n.max(1)).name(&format!("§r{}{n} {}", r.color(), r.name(n))).lore(&["§7Seus recursos"]))
    })
}

/// The items shop: categories on top, products below.
pub fn item_shop(category: usize, color: &Color, buyer: &Buyer) -> Slots {
    let mut out: Slots = Vec::new();
    for (i, c) in CATEGORIES.iter().enumerate() {
        let mut icon = Item::new(&team_id(c.icon, color)).name(&format!("§r{}", c.name));
        icon = if i == category { icon.glint().lore(&["§a▶ Aberta"]) } else { icon.lore(&["§7Clique para abrir"]) };
        out.push((i as u32 + 1, Some(Click::Category(i)), icon));
    }
    let products = CATEGORIES[category].products;
    for (product, slot) in products.iter().zip(centred(products.len(), 1)) {
        let price = product.price_for(buyer);
        let mut name = product.name.to_string();
        if let Goods::Tool(t) = product.goods {
            name = format!("{name} de {}", TOOL_NAMES[(buyer.tools[t as usize] as usize).min(3)]);
        }
        if product.count > 1 {
            name = format!("{name} x{}", product.count);
        }
        let mut lore = Vec::new();
        if !product.about.is_empty() {
            lore.push(format!("§7{}", product.about));
        }
        let affordable = price.is_some_and(|p| buyer.can_pay(p));
        match price {
            None => lore.push("§a§lVOCÊ JÁ TEM".into()),
            Some(price) => {
                lore.push(format!("§7Preço: {}", price_text(price)));
                lore.push(if affordable { "§aClique para comprar".into() } else { "§cRecursos insuficientes".into() });
            }
        }
        let lines: Vec<&str> = lore.iter().map(String::as_str).collect();
        let icon = product.item(color, buyer).name(&format!("§r{}{name}", if affordable { "§a" } else { "§c" })).lore(&lines);
        out.push((slot, Some(Click::Buy(*product)), icon));
    }
    if products.len() <= 5 {
        out.extend(wallet_row(buyer));
    }
    out
}

pub struct Upgrade {
    pub name: &'static str,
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
        name: "Afiação",
        icon: "minecraft:iron_sword",
        about: "Afia as espadas de todo o time.",
        levels: &[("Afiação I", &[(4, Diamond)]), ("Afiação II", &[(16, Diamond)])],
    },
    Upgrade {
        name: "Armadura Reforçada",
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
        name: "Regeneração",
        icon: "minecraft:golden_apple",
        about: "O time se regenera o tempo todo.",
        levels: &[("Regeneração", &[(6, Emerald)])],
    },
    Upgrade {
        name: "Peso Pena",
        icon: "minecraft:feather",
        about: "Quedas machucam menos o time.",
        levels: &[("Peso Pena I", &[(3, Diamond)]), ("Peso Pena II", &[(6, Diamond)])],
    },
    Upgrade {
        name: "Escudo",
        icon: "minecraft:shield",
        about: "Flechas machucam menos o time.",
        levels: &[("Escudo I (25%)", &[(4, Diamond)]), ("Escudo II (50%)", &[(16, Diamond)])],
    },
    Upgrade {
        name: "Forja",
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
        name: "Apressado",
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
pub const TRAP_ALARM: usize = 2;

pub const TRAPS: [Trap; 4] = [
    Trap { name: "Armadilha Cegante", icon: "minecraft:string", about: "Cega e deixa lento o invasor por 8 segundos." },
    Trap { name: "Contra-Ofensiva", icon: "minecraft:rabbit_hide", about: "Velocidade e salto para o seu time por 15 segundos." },
    Trap { name: "Alarme", icon: "minecraft:bell", about: "Revela o invasor invisível." },
    Trap { name: "Fadiga do Minerador", icon: "minecraft:wooden_pickaxe", about: "O invasor quebra blocos devagar por 6 segundos." },
];

/// Traps cost one more for each one waiting.
pub fn trap_price(waiting: usize) -> Price {
    (TRAP_PRICE.0 + waiting as u32, TRAP_PRICE.1)
}

/// The upgrades shop: upgrades, traps, and the traps waiting.
pub fn upgrade_shop(levels: &[u8; 7], traps: &[usize], buyer: &Buyer) -> Slots {
    let mut out: Slots = Vec::new();
    let footer = |prices: &[Price]| {
        let text = prices.iter().map(|p| price_text(*p)).collect::<Vec<_>>().join(" §7+ ");
        let ok = prices.iter().all(|p| buyer.can_pay(*p));
        (format!("§7Preço: {text}"), if ok { "§aClique para comprar" } else { "§cRecursos insuficientes" })
    };
    for (i, u) in UPGRADES.iter().enumerate() {
        let level = levels[i] as usize;
        let mut lore = vec![format!("§7{}", u.about)];
        for (l, (name, _)) in u.levels.iter().enumerate() {
            lore.push(format!("{}{name}", if l < level { "§a✔ " } else { "§8- §7" }));
        }
        match u.levels.get(level) {
            Some((_, prices)) => {
                let (price, action) = footer(prices);
                lore.extend([price, action.into()]);
            }
            None => lore.push("§a§lNÍVEL MÁXIMO".into()),
        }
        let lines: Vec<&str> = lore.iter().map(String::as_str).collect();
        let mut icon = Item::new(u.icon).count(level.max(1) as u32).name(&format!("§r§e{}", u.name)).lore(&lines);
        if level > 0 {
            icon = icon.glint();
        }
        out.push((i as u32 + 1, Some(Click::Upgrade(i)), icon));
    }
    for (i, t) in TRAPS.iter().enumerate() {
        let mut lore = vec![format!("§7{}", t.about)];
        if traps.contains(&i) {
            lore.push("§a§lJÁ ESTÁ ARMADA".into());
        } else if traps.len() >= MAX_TRAPS {
            lore.push("§cSeu time já tem 3 armadilhas".into());
        } else {
            let (price, action) = footer(&[trap_price(traps.len())]);
            lore.extend([price, action.into()]);
        }
        let lines: Vec<&str> = lore.iter().map(String::as_str).collect();
        out.push((10 + i as u32 * 2, Some(Click::Trap(i)), Item::new(t.icon).name(&format!("§r§c{}", t.name)).lore(&lines)));
    }
    for i in 0..MAX_TRAPS {
        let item = match traps.get(i) {
            Some(t) => Item::new(TRAPS[*t].icon).glint().name(&format!("§r§a{}ª armadilha: {}", i + 1, TRAPS[*t].name)),
            None => Item::new("minecraft:gunpowder").name(&format!("§r§8{}ª armadilha: vazia", i + 1)),
        };
        out.push((20 + i as u32 * 2, None, item.count(i as u32 + 1).lore(&["§7Disparam nesta ordem"])));
    }
    out
}
