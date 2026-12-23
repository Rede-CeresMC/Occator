//! Mods: new items, blocks and mobs described in `mods/<Mod>/mod.json`, with their textures.
//!
//! The server registers them next to the vanilla ones, builds the resource pack the players need
//! and sends it by itself: there is nothing to write twice. What an item or a block *does* beyond
//! the numbers of its file (damage, hardness, food...) is up to the plugins, which see it by name
//! like any other.

use serde_json::{Map, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::OnceLock;

mod network;
pub(crate) use network::category_number;
mod pack;

pub const DIR: &str = "mods";

/// Network ids of the mod items: right after the vanilla ones, in the order they are loaded.
const FIRST_ITEM_ID: i16 = 2000;
/// Block ids of the data-driven blocks added by the server; the client expects them from here on.
pub(crate) const FIRST_BLOCK_ID: i32 = 10000;
/// State of the blocks that turn to the player who places them (2 north, 3 south, 4 west, 5 east).
pub(crate) const FACING: &str = "occator:facing";

#[derive(Clone, Debug, Default)]
pub struct ModFood {
    pub hunger: f32,
    pub saturation: f32,
    pub ticks: u64,
    pub always: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ModTool {
    /// "pickaxe", "axe", "shovel", "hoe", "shears" or "sword"
    pub kind: String,
    /// "wooden", "stone", "copper", "iron", "golden", "diamond" or "netherite"
    pub level: String,
    pub speed: Option<f32>,
}

#[derive(Clone, Debug, Default)]
pub struct ModArmor {
    /// 0 head, 1 chest, 2 legs, 3 feet
    pub slot: usize,
    pub points: i32,
    /// texture on the body
    pub texture: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct ModItem {
    pub id: String,
    pub name: String,
    pub texture: String,
    pub stack: u8,
    pub damage: Option<f32>,
    pub durability: Option<u32>,
    pub glint: bool,
    pub hand: bool,
    pub offhand: bool,
    pub tool: Option<ModTool>,
    pub armor: Option<ModArmor>,
    pub food: Option<ModFood>,
    /// burning time in a furnace, in ticks
    pub fuel: Option<u32>,
    pub category: String,
    pub tags: Vec<String>,
    /// mob a use on the ground creates
    pub spawns: Option<String>,
    pub(crate) net_id: i16,
}

#[derive(Clone, Debug)]
pub struct ModDrop {
    pub item: String,
    pub min: u32,
    pub max: u32,
    /// 0 to 1
    pub chance: f32,
}

#[derive(Clone, Debug, Default)]
pub struct ModBlock {
    pub id: String,
    pub name: String,
    /// (face or "*", texture)
    pub textures: Vec<(String, String)>,
    pub hardness: f32,
    pub tool: Option<String>,
    pub level: Option<String>,
    pub explosion_proof: bool,
    pub light: u8,
    pub transparent: bool,
    pub solid: bool,
    pub rotates: bool,
    pub friction: f32,
    /// "cube", "cross" or a geometry identifier
    pub model: String,
    /// min and max corners, in pixels (0 to 16)
    pub shape: Option<[f32; 6]>,
    pub sound: String,
    pub category: String,
    /// None = the block itself
    pub drops: Option<Vec<ModDrop>>,
    pub(crate) net_id: i32,
}

#[derive(Clone, Debug, Default)]
pub struct ModEntity {
    pub id: String,
    pub name: String,
    /// vanilla (or behaviour pack) mob whose behaviour it copies
    pub based_on: Option<String>,
    pub health: Option<f32>,
    pub damage: Option<f32>,
    pub speed: Option<f32>,
    pub size: Option<[f32; 2]>,
    pub scale: Option<f32>,
    pub burns: Option<bool>,
    pub drops: Option<Vec<ModDrop>>,
    /// a whole entity definition in the behaviour pack format, instead of `based_on`
    pub behavior: Option<Value>,
    pub texture: String,
    /// "humanoid", "quadruped", "block" (a cube) or a geometry identifier
    pub model: String,
    /// seconds each turn takes, for the "block" model
    pub spin: Option<f32>,
}

/// A resource pack made for one mod.
pub struct ModPack {
    pub name: String,
    pub files: Vec<(String, Vec<u8>)>,
}

#[derive(Default)]
pub struct Mods {
    pub names: Vec<String>,
    pub items: Vec<ModItem>,
    pub blocks: Vec<ModBlock>,
    pub entities: Vec<ModEntity>,
    /// in the format of recipes.json
    pub(crate) recipes: Vec<Value>,
    pub packs: Vec<ModPack>,
    pub errors: Vec<String>,
    item_index: HashMap<String, usize>,
    block_index: HashMap<String, usize>,
    entity_index: HashMap<String, usize>,
}

static MODS: OnceLock<Mods> = OnceLock::new();

/// Makes these the mods of the server. Only the first call counts (it happens once, at boot).
pub fn install(mods: Mods) -> &'static Mods {
    MODS.get_or_init(|| mods)
}

pub fn get() -> &'static Mods {
    MODS.get_or_init(Mods::default)
}

pub fn item(name: &str) -> Option<&'static ModItem> {
    let m = get();
    m.item_index.get(name).map(|i| &m.items[*i])
}

pub fn block(name: &str) -> Option<&'static ModBlock> {
    let m = get();
    m.block_index.get(name).map(|i| &m.blocks[*i])
}

pub fn entity(name: &str) -> Option<&'static ModEntity> {
    let m = get();
    m.entity_index.get(name).map(|i| &m.entities[*i])
}

/// Reads one object of the file, complaining about keys it does not know (usually a typo).
struct Fields<'a> {
    map: &'a Map<String, Value>,
    at: String,
    errors: &'a mut Vec<String>,
}

impl<'a> Fields<'a> {
    fn new(v: &'a Value, at: String, known: &[&str], errors: &'a mut Vec<String>) -> Option<Fields<'a>> {
        let Some(map) = v.as_object() else {
            errors.push(format!("{at}: expected an object {{...}}"));
            return None;
        };
        for k in map.keys().filter(|k| !known.contains(&k.as_str()) && !k.starts_with("//")) {
            errors.push(format!("{at}: unknown field \"{k}\" (known: {})", known.join(", ")));
        }
        Some(Fields { map, at, errors })
    }
    fn wrong(&mut self, key: &str, want: &str) {
        self.errors.push(format!("{}: \"{key}\" must be {want}", self.at));
    }
    fn num(&mut self, key: &str, lo: f64, hi: f64) -> Option<f64> {
        let v = self.map.get(key)?;
        match v.as_f64().filter(|n| *n >= lo && *n <= hi) {
            Some(n) => Some(n),
            None => {
                self.wrong(key, &format!("a number from {lo} to {hi}"));
                None
            }
        }
    }
    fn flag(&mut self, key: &str) -> Option<bool> {
        let v = self.map.get(key)?;
        if v.as_bool().is_none() {
            self.wrong(key, "true or false");
        }
        v.as_bool()
    }
    fn text(&mut self, key: &str) -> Option<String> {
        let v = self.map.get(key)?;
        if v.as_str().is_none() {
            self.wrong(key, "a text");
        }
        v.as_str().map(str::to_string)
    }
    fn one_of(&mut self, key: &str, allowed: &[&str]) -> Option<String> {
        let s = self.text(key)?;
        if allowed.contains(&s.as_str()) {
            return Some(s);
        }
        self.wrong(key, &format!("one of {}", allowed.join(", ")));
        None
    }
}

const TOOLS: [&str; 6] = ["pickaxe", "axe", "shovel", "hoe", "shears", "sword"];
const LEVELS: [&str; 7] = ["wooden", "stone", "copper", "iron", "golden", "diamond", "netherite"];
const CATEGORIES: [&str; 4] = ["construction", "nature", "equipment", "items"];
const FACES: [&str; 8] = ["*", "up", "down", "north", "south", "east", "west", "side"];

/// "ruby" -> "mymod:ruby"; names that already have a namespace stay.
fn full_id(ns: &str, id: &str) -> String {
    if id.contains(':') { id.to_string() } else { format!("{ns}:{id}") }
}

fn valid_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn drops_of(v: Option<&Value>, ns: &str, at: &str, errors: &mut Vec<String>) -> Option<Vec<ModDrop>> {
    let v = v?;
    let Some(list) = v.as_array() else {
        errors.push(format!("{at}: \"drops\" must be a list, like [{{\"item\": \"ruby\", \"min\": 1, \"max\": 3}}]"));
        return None;
    };
    let mut out = Vec::new();
    for d in list {
        if let Some(name) = d.as_str() {
            out.push(ModDrop { item: full_id(ns, name), min: 1, max: 1, chance: 1.0 });
            continue;
        }
        let Some(mut f) = Fields::new(d, format!("{at}.drops"), &["item", "min", "max", "chance"], errors) else { continue };
        let Some(item) = f.text("item") else {
            f.wrong("item", "there");
            continue;
        };
        let min = f.num("min", 0.0, 64.0).unwrap_or(1.0) as u32;
        let max = f.num("max", 0.0, 64.0).unwrap_or(min.max(1) as f64) as u32;
        let chance = f.num("chance", 0.0, 1.0).unwrap_or(1.0) as f32;
        out.push(ModDrop { item: full_id(ns, &item), min: min.min(max), max, chance });
    }
    Some(out)
}

fn item_of(v: &Value, ns: &str, id: &str, at: String, errors: &mut Vec<String>) -> Option<ModItem> {
    let known = [
        "name", "texture", "stack", "damage", "durability", "glint", "hand", "offhand", "tool", "armor", "food", "fuel", "category",
        "tags", "spawns",
    ];
    let mut f = Fields::new(v, at.clone(), &known, errors)?;
    let mut it = ModItem {
        id: full_id(ns, id),
        name: f.text("name").unwrap_or_else(|| id.replace('_', " ")),
        texture: f.text("texture").unwrap_or_else(|| id.to_string()),
        damage: f.num("damage", 0.0, 1000.0).map(|n| n as f32),
        durability: f.num("durability", 1.0, 32000.0).map(|n| n as u32),
        glint: f.flag("glint").unwrap_or(false),
        offhand: f.flag("offhand").unwrap_or(false),
        fuel: f.num("fuel", 0.05, 100_000.0).map(|s| (s * 20.0) as u32),
        spawns: f.text("spawns").map(|s| full_id(ns, &s)),
        ..Default::default()
    };
    let hand = f.flag("hand");
    let stack = f.num("stack", 1.0, 64.0).map(|n| n as u8);
    let category = f.one_of("category", &CATEGORIES);
    if let Some(t) = v.get("tags") {
        match t.as_array() {
            Some(a) => it.tags = a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            None => f.wrong("tags", "a list of texts"),
        }
    }
    if let Some(t) = v.get("tool") {
        if let Some(mut t) = Fields::new(t, format!("{at}.tool"), &["type", "level", "speed"], errors) {
            match t.one_of("type", &TOOLS) {
                Some(kind) => {
                    it.tool = Some(ModTool {
                        kind,
                        level: t.one_of("level", &LEVELS).unwrap_or_else(|| "iron".into()),
                        speed: t.num("speed", 0.1, 1000.0).map(|n| n as f32),
                    })
                }
                None if t.map.contains_key("type") => {}
                None => t.wrong("type", &format!("one of {}", TOOLS.join(", "))),
            }
        }
    }
    if let Some(a) = v.get("armor") {
        if let Some(mut a) = Fields::new(a, format!("{at}.armor"), &["slot", "points", "texture"], errors) {
            const SLOTS: [&str; 4] = ["head", "chest", "legs", "feet"];
            match a.one_of("slot", &SLOTS) {
                Some(s) => {
                    it.armor = Some(ModArmor {
                        slot: SLOTS.iter().position(|x| *x == s).unwrap_or(0),
                        points: a.num("points", 0.0, 20.0).unwrap_or(0.0) as i32,
                        texture: a.text("texture"),
                    })
                }
                None if a.map.contains_key("slot") => {}
                None => a.wrong("slot", "one of head, chest, legs, feet"),
            }
        }
    }
    if let Some(fd) = v.get("food") {
        if let Some(mut fd) = Fields::new(fd, format!("{at}.food"), &["hunger", "saturation", "seconds", "always"], errors) {
            let hunger = fd.num("hunger", 0.0, 20.0).unwrap_or(1.0) as f32;
            it.food = Some(ModFood {
                hunger,
                saturation: fd.num("saturation", 0.0, 20.0).map(|n| n as f32).unwrap_or(hunger * 0.6),
                ticks: (fd.num("seconds", 0.05, 60.0).unwrap_or(1.6) * 20.0).round() as u64,
                always: fd.flag("always").unwrap_or(false),
            });
        }
    }
    let gear = it.tool.is_some() || it.armor.is_some() || it.durability.is_some();
    it.stack = stack.unwrap_or(if gear { 1 } else { 64 });
    if it.durability.is_some() && it.stack > 1 {
        errors.push(format!("{at}: an item with durability cannot stack, using \"stack\": 1"));
        it.stack = 1;
    }
    it.hand = hand.unwrap_or(it.tool.is_some() || (it.damage.is_some() && it.armor.is_none()));
    it.category = category.unwrap_or_else(|| if gear || it.damage.is_some() { "equipment" } else { "items" }.into());
    Some(it)
}

fn block_of(v: &Value, ns: &str, id: &str, at: String, errors: &mut Vec<String>) -> Option<ModBlock> {
    let known = [
        "name", "texture", "hardness", "tool", "level", "explosion_proof", "light", "transparent", "solid", "rotates", "friction",
        "model", "shape", "sound", "category", "drops",
    ];
    let drops = drops_of(v.get("drops"), ns, &at, errors);
    let mut f = Fields::new(v, at, &known, errors)?;
    let model = f.text("model").unwrap_or_else(|| "cube".into());
    let mut textures = Vec::new();
    match v.get("texture") {
        None => textures.push(("*".to_string(), id.to_string())),
        Some(Value::String(s)) => textures.push(("*".to_string(), s.clone())),
        Some(Value::Object(o)) => {
            for (face, t) in o {
                match (FACES.contains(&face.as_str()) || (model != "cube" && model != "cross"), t.as_str()) {
                    (true, Some(t)) if face == "side" => {
                        for side in ["north", "south", "east", "west"] {
                            textures.push((side.to_string(), t.to_string()));
                        }
                    }
                    (true, Some(t)) => textures.push((face.clone(), t.to_string())),
                    _ => f.wrong("texture", &format!("a text or {{face: texture}} with the faces {}", FACES.join(", "))),
                }
            }
            // the client also needs one for the faces left out (and the breaking particles)
            if !textures.iter().any(|(face, _)| face == "*") {
                let first = textures.first().map(|t| t.1.clone()).unwrap_or_else(|| id.to_string());
                textures.push(("*".into(), first));
            }
        }
        Some(_) => f.wrong("texture", "a text or an object with one texture per face"),
    }
    let shape = match v.get("shape") {
        None => None,
        Some(s) => {
            let n: Vec<f32> = s.as_array().map(|a| a.iter().filter_map(|x| x.as_f64().map(|n| n as f32)).collect()).unwrap_or_default();
            match <[f32; 6]>::try_from(n) {
                Ok(b) if (0..3).all(|i| b[i] >= 0.0 && b[i] < b[i + 3] && b[i + 3] <= 16.0) => Some(b),
                _ => {
                    f.wrong("shape", "[x1, y1, z1, x2, y2, z2] in pixels, from 0 to 16");
                    None
                }
            }
        }
    };
    let cross = model == "cross";
    Some(ModBlock {
        id: full_id(ns, id),
        name: f.text("name").unwrap_or_else(|| id.replace('_', " ")),
        textures,
        hardness: f.num("hardness", -1.0, 10_000.0).unwrap_or(if cross { 0.0 } else { 1.5 }) as f32,
        tool: f.one_of("tool", &TOOLS[..5]),
        level: f.one_of("level", &LEVELS),
        explosion_proof: f.flag("explosion_proof").unwrap_or(false),
        light: f.num("light", 0.0, 15.0).unwrap_or(0.0) as u8,
        transparent: f.flag("transparent").unwrap_or(model != "cube"),
        solid: f.flag("solid").unwrap_or(!cross),
        rotates: f.flag("rotates").unwrap_or(false),
        friction: f.num("friction", 0.0, 1.0).unwrap_or(0.4) as f32,
        sound: f.text("sound").unwrap_or_else(|| if cross { "grass" } else { "stone" }.into()),
        category: f.one_of("category", &CATEGORIES).unwrap_or_else(|| "construction".into()),
        model,
        shape,
        drops,
        net_id: 0,
    })
}

fn entity_of(v: &Value, dir: &Path, ns: &str, id: &str, at: String, errors: &mut Vec<String>) -> Option<ModEntity> {
    let known = ["name", "based_on", "behavior", "health", "damage", "speed", "size", "scale", "burns", "drops", "texture", "model", "spin"];
    let drops = drops_of(v.get("drops"), ns, &at, errors);
    let mut f = Fields::new(v, at.clone(), &known, errors)?;
    let size = match v.get("size") {
        None => None,
        Some(s) => match (s[0].as_f64(), s[1].as_f64()) {
            (Some(w), Some(h)) if w > 0.0 && h > 0.0 => Some([w as f32, h as f32]),
            _ => {
                f.wrong("size", "[width, height] in blocks");
                None
            }
        },
    };
    let mut e = ModEntity {
        id: full_id(ns, id),
        name: f.text("name").unwrap_or_else(|| id.replace('_', " ")),
        based_on: f.text("based_on").map(|b| if b.contains(':') { b } else { format!("minecraft:{b}") }),
        health: f.num("health", 1.0, 100_000.0).map(|n| n as f32),
        damage: f.num("damage", 0.0, 1000.0).map(|n| n as f32),
        speed: f.num("speed", 0.0, 10.0).map(|n| n as f32),
        scale: f.num("scale", 0.01, 100.0).map(|n| n as f32),
        burns: f.flag("burns"),
        texture: f.text("texture").unwrap_or_else(|| id.to_string()),
        model: f.text("model").unwrap_or_else(|| "humanoid".into()),
        spin: f.num("spin", 0.1, 600.0).map(|n| n as f32),
        size,
        drops,
        behavior: None,
    };
    if let Some(file) = f.text("behavior") {
        let path = dir.join(&file);
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())) {
            Ok(v) if !file.contains("..") => e.behavior = Some(v),
            Ok(_) => errors.push(format!("{at}: bad path {file}")),
            Err(x) => errors.push(format!("{at}: {file}: {x}")),
        }
    }
    if e.based_on.is_none() && e.behavior.is_none() && (e.model == "block" || e.model.starts_with("geometry.")) {
        // only for show
        let v = serde_json::json!({"format_version": "1.21.0", "minecraft:entity": {"description": {"identifier": e.id}, "components": {}}});
        e.behavior = Some(v);
    }
    if e.based_on.is_none() && e.behavior.is_none() {
        errors.push(format!("{at}: needs \"based_on\" (like \"zombie\") or \"behavior\""));
        return None;
    }
    Some(e)
}

/// A recipe of the file in the format of recipes.json.
fn recipe_of(v: &Value, ns: &str, n: usize, at: String, errors: &mut Vec<String>) -> Option<Value> {
    let f = Fields::new(v, at.clone(), &["result", "count", "shape", "keys", "items", "smelt", "in"], errors)?;
    // names without a namespace are of the mod when it has them; "#tag" is any item of the tag
    let ingredient = |v: &Value| -> Option<Value> {
        let s = v.as_str()?;
        Some(match s.strip_prefix('#') {
            Some(tag) => serde_json::json!({"type": "item_tag", "count": 1, "itemTag": if tag.contains(':') { tag.to_string() } else { format!("minecraft:{tag}") }}),
            None => serde_json::json!({"type": "name", "count": 1, "itemId": full_id(ns, s), "auxValue": -1}),
        })
    };
    let Some(result) = v["result"].as_str() else {
        f.errors.push(format!("{at}: needs \"result\""));
        return None;
    };
    let output = serde_json::json!([{"id": full_id(ns, result), "count": v["count"].as_u64().unwrap_or(1).clamp(1, 64)}]);
    let id = format!("{ns}:recipe_{n}");
    if let Some(from) = v.get("smelt") {
        let furnace = v["in"].as_str().unwrap_or("furnace");
        if !["furnace", "blast_furnace", "smoker", "campfire"].contains(&furnace) {
            f.errors.push(format!("{at}: \"in\" must be furnace, blast_furnace, smoker or campfire"));
            return None;
        }
        return Some(serde_json::json!({"id": id, "type": 3, "input": [ingredient(from)?], "output": output, "block": furnace, "priority": 0}));
    }
    if let Some(shape) = v["shape"].as_array() {
        let mut keys = Map::new();
        for (k, i) in v["keys"].as_object().into_iter().flatten() {
            keys.insert(k.clone(), ingredient(i)?);
        }
        let rows: Vec<&str> = shape.iter().filter_map(|r| r.as_str()).collect();
        let used = rows.iter().flat_map(|r| r.chars()).filter(|c| *c != ' ');
        if let Some(missing) = used.clone().find(|c| !keys.contains_key(&c.to_string())) {
            f.errors.push(format!("{at}: the shape uses \"{missing}\", which is not in \"keys\""));
            return None;
        }
        if rows.is_empty() || rows.len() > 3 || rows.iter().any(|r| r.chars().count() > 3) || used.count() == 0 {
            f.errors.push(format!("{at}: \"shape\" has 1 to 3 rows of up to 3 letters"));
            return None;
        }
        return Some(serde_json::json!({"id": id, "type": 0, "input": keys, "output": output, "shape": rows, "block": "crafting_table", "priority": 0}));
    }
    if let Some(items) = v["items"].as_array().filter(|a| !a.is_empty() && a.len() <= 9) {
        let input: Option<Vec<Value>> = items.iter().map(ingredient).collect();
        return Some(serde_json::json!({"id": id, "type": 1, "input": input?, "output": output, "block": "crafting_table", "priority": 0}));
    }
    f.errors.push(format!("{at}: needs \"shape\" and \"keys\", \"items\" (1 to 9) or \"smelt\""));
    None
}

impl Mods {
    /// Reads every mod of the folder. What cannot be read is left out and explained in `errors`.
    pub fn load(root: &Path) -> Mods {
        Mods::load_with_plugins(root, &root.join("none"))
    }

    /// The mods of `root`, and the ones that come with a plugin (`<plugins>/<Plugin>/mod/mod.json`).
    pub fn load_with_plugins(root: &Path, plugins: &Path) -> Mods {
        let mut m = Mods::default();
        let folders = |at: &Path| -> Vec<std::path::PathBuf> {
            let mut dirs: Vec<_> = std::fs::read_dir(at).into_iter().flatten().flatten().map(|e| e.path()).collect();
            dirs.sort();
            dirs
        };
        let own = folders(plugins).into_iter().map(|d| d.join("mod"));
        for dir in folders(root).into_iter().chain(own).filter(|p| p.join("mod.json").is_file()) {
            m.load_one(&dir);
        }
        // the client numbers data-driven blocks by the FNV-1 hash of their names
        m.blocks.sort_by_key(|b| fnv1_64(b.id.as_bytes()));
        for (i, b) in m.blocks.iter_mut().enumerate() {
            b.net_id = FIRST_BLOCK_ID + i as i32;
        }
        for (i, it) in m.items.iter_mut().enumerate() {
            it.net_id = FIRST_ITEM_ID + i as i16;
        }
        m.item_index = m.items.iter().enumerate().map(|(i, x)| (x.id.clone(), i)).collect();
        m.block_index = m.blocks.iter().enumerate().map(|(i, x)| (x.id.clone(), i)).collect();
        m.entity_index = m.entities.iter().enumerate().map(|(i, x)| (x.id.clone(), i)).collect();
        m
    }

    fn load_one(&mut self, dir: &Path) {
        // the one of a plugin has the plugin's name
        let named = if dir.ends_with("mod") { dir.parent().unwrap_or(dir) } else { dir };
        let folder = named.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let mut errors = Vec::new();
        let v: Value = match std::fs::read(dir.join("mod.json"))
            .map_err(|e| e.to_string())
            .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
        {
            Ok(v) => v,
            Err(e) => {
                self.errors.push(format!("{folder}: mod.json: {e}"));
                return;
            }
        };
        let ns = v["namespace"].as_str().map(str::to_string).unwrap_or_else(|| folder.to_ascii_lowercase());
        if !valid_name(&ns) || ns == "minecraft" {
            self.errors.push(format!("{folder}: \"namespace\" must use only a-z, 0-9 and _ (and cannot be minecraft)"));
            return;
        }
        let _ = Fields::new(&v, "mod.json".into(), &["name", "namespace", "items", "blocks", "entities", "recipes"], &mut errors);
        let (first_item, first_block, first_entity) = (self.items.len(), self.blocks.len(), self.entities.len());
        let mut taken: Vec<String> = self.items.iter().map(|i| i.id.clone()).chain(self.blocks.iter().map(|b| b.id.clone())).collect();
        for section in ["items", "blocks", "entities"] {
            let Some(list) = v.get(section) else { continue };
            let Some(list) = list.as_object() else {
                errors.push(format!("\"{section}\" must be an object {{\"name\": {{...}}}}"));
                continue;
            };
            for (id, def) in list {
                let at = format!("{section}.{id}");
                if !valid_name(id) {
                    errors.push(format!("{at}: names use only a-z, 0-9 and _"));
                    continue;
                }
                let full = full_id(&ns, id);
                if section == "entities" {
                    if self.entities.iter().any(|e| e.id == full) {
                        errors.push(format!("{at}: {full} exists already"));
                    } else {
                        self.entities.extend(entity_of(def, dir, &ns, id, at, &mut errors));
                    }
                    continue;
                }
                if taken.contains(&full) {
                    errors.push(format!("{at}: {full} exists already"));
                    continue;
                }
                taken.push(full);
                if section == "items" {
                    self.items.extend(item_of(def, &ns, id, at, &mut errors));
                } else {
                    self.blocks.extend(block_of(def, &ns, id, at, &mut errors));
                }
            }
        }
        match v.get("recipes") {
            None => {}
            Some(Value::Array(list)) => {
                for (n, r) in list.iter().enumerate() {
                    self.recipes.extend(recipe_of(r, &ns, n, format!("recipes[{n}]"), &mut errors));
                }
            }
            Some(_) => errors.push("\"recipes\" must be a list".into()),
        }
        let name = v["name"].as_str().unwrap_or(&folder).to_string();
        let files = pack::build(
            dir,
            &name,
            &ns,
            &self.items[first_item..],
            &self.blocks[first_block..],
            &self.entities[first_entity..],
            &mut errors,
        );
        self.packs.push(ModPack { name: name.clone(), files });
        self.names.push(name);
        self.errors.extend(errors.into_iter().map(|e| format!("{folder}: {e}")));
    }
}

fn fnv1_64(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| h.wrapping_mul(0x100_0000_01b3) ^ *b as u64)
}

pub(crate) fn fnv1a_32(data: &[u8]) -> u32 {
    data.iter().fold(0x811c_9dc5, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mod_with(json: &str) -> Mods {
        let dir = std::env::temp_dir().join(format!("occator-mod-{}-{}", std::process::id(), fnv1a_32(json.as_bytes())));
        std::fs::create_dir_all(dir.join("Test")).unwrap();
        std::fs::write(dir.join("Test/mod.json"), json).unwrap();
        let m = Mods::load(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        m
    }

    #[test]
    fn reads_items_blocks_and_mobs() {
        let m = mod_with(
            r#"{"namespace": "test", "items": {"ruby": {"name": "Rubi", "texture": "minecraft:diamond"},
                "pick": {"tool": {"type": "pickaxe", "level": "diamond"}, "durability": 100, "texture": "minecraft:iron_pickaxe"}},
                "blocks": {"ore": {"texture": "minecraft:stone", "tool": "pickaxe", "drops": [{"item": "ruby", "max": 3}]}},
                "entities": {"goblin": {"based_on": "zombie", "health": 30}},
                "recipes": [{"result": "pick", "shape": ["RRR", " S ", " S "], "keys": {"R": "ruby", "S": "minecraft:stick"}}]}"#,
        );
        // only the texture of the mob is missing
        assert_eq!(m.errors.len(), 1, "{:?}", m.errors);
        let pick = m.items.iter().find(|i| i.id == "test:pick").unwrap();
        assert_eq!(pick.stack, 1);
        assert!(pick.hand);
        assert_eq!(m.blocks[0].drops.as_ref().unwrap()[0].item, "test:ruby");
        assert_eq!(m.entities[0].based_on.as_deref(), Some("minecraft:zombie"));
        assert_eq!(m.recipes.len(), 1);
        assert!(m.packs[0].files.iter().any(|f| f.0 == "manifest.json"));
    }

    #[test]
    fn a_plugin_brings_a_small_turning_block() {
        let root = std::env::temp_dir().join(format!("occator-plugin-mod-{}", std::process::id()));
        std::fs::create_dir_all(root.join("plugins/Test/mod")).unwrap();
        let json = r#"{"namespace": "test", "entities": {"gem": {"model": "block", "texture": "minecraft:diamond_block", "spin": 4, "size": [0.5, 0.5]}}}"#;
        std::fs::write(root.join("plugins/Test/mod/mod.json"), json).unwrap();
        let m = Mods::load_with_plugins(&root.join("mods"), &root.join("plugins"));
        std::fs::remove_dir_all(&root).unwrap();
        assert!(m.errors.is_empty(), "{:?}", m.errors);
        assert_eq!(m.entities[0].id, "test:gem");
        let text: String = m.packs[0].files.iter().map(|f| String::from_utf8_lossy(&f.1).into_owned()).collect();
        assert!(text.contains("textures/blocks/diamond_block") && text.contains("query.life_time"), "{text}");
    }

    #[test]
    fn explains_mistakes() {
        let m = mod_with(
            r#"{"namespace": "test", "items": {"Ruby": {}, "gem": {"texture": "minecraft:diamond", "damge": 3, "stack": 900}},
                "recipes": [{"result": "gem", "shape": ["X"], "keys": {}}]}"#,
        );
        let all = m.errors.join("\n");
        assert!(all.contains("items.Ruby"), "{all}");
        assert!(all.contains("unknown field \"damge\""), "{all}");
        assert!(all.contains("\"stack\" must be"), "{all}");
        assert!(all.contains("not in \"keys\""), "{all}");
        assert_eq!(m.items.len(), 1);
    }

    #[test]
    fn hashes() {
        assert_eq!(fnv1_64(b"a"), 0xaf63_bd4c_8601_b7be);
        assert_eq!(fnv1a_32(b"a"), 0xe40c_292c);
    }
}
