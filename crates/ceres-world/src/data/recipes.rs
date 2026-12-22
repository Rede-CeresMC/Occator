//! Crafting recipes from recipes.json and item_tags.json: the CraftingData packet the client needs
//! to show recipes, plus the server-side table used to check crafts.
//! Layout follows Altay's CraftingDataCache (null UUIDs, priority 50, always unlocked).

use super::*;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ceres_protocol::ItemDesc;
use std::collections::HashSet;

pub(crate) const CRAFTING_DATA: u32 = 0x34;

/// Takes every recipe away from a client: the recipe book is empty and the grid makes nothing.
pub fn no_recipes() -> Vec<u8> {
    packet(CRAFTING_DATA, |w| {
        for _ in 0..11 {
            w.uvarint(0); // one list of each kind
        }
        w.bool(true); // forget the ones they had
    })
}
const WILDCARD_META: i32 = 0x7fff;
const UNLOCK_ALWAYS: i32 = 1;

#[derive(Clone, Debug)]
pub enum Ingredient {
    /// item name; aux = None matches any meta
    Name { name: String, aux: Option<i32> },
    Tag(String),
}

#[derive(Clone, Debug)]
pub struct Recipe {
    /// ingredients with their count, empty grid cells left out
    pub inputs: Vec<(Ingredient, u16)>,
    pub output: ItemDesc,
    /// "crafting_table", "stonecutter", "furnace"...
    pub block: String,
    /// needs the 3x3 grid of a crafting table
    pub big: bool,
    /// a "multi" recipe (book copying, map copying...): the server works out the result from
    /// the grid; this is its UUID
    pub multi: Option<String>,
    /// smithing table recipe: inputs are [template, base, addition]; a trim recipe has no fixed
    /// output (the server copies the base with its new trim)
    pub smithing: Option<Smithing>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Smithing {
    /// netherite upgrade: the base becomes the output item, keeping damage, name and enchantments
    Transform,
    /// armor trim: pattern from the template, material from the addition
    Trim,
}

/// A UUID as the protocol writes it: each 8-byte half little-endian.
fn uuid_bytes(s: &str) -> Option<[u8; 16]> {
    let hex: String = s.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    let mut b = [0u8; 16];
    for i in 0..16 {
        b[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    b[..8].reverse();
    b[8..].reverse();
    Some(b)
}

fn ingredient_of(v: &serde_json::Value) -> Option<(Ingredient, u16)> {
    let count = v["count"].as_u64().unwrap_or(1).clamp(1, 64) as u16;
    match v["type"].as_str()? {
        "name" => {
            let aux = v["auxValue"].as_i64().unwrap_or(-1) as i32;
            let aux = if aux < 0 || aux == WILDCARD_META { None } else { Some(aux) };
            Some((Ingredient::Name { name: v["itemId"].as_str()?.to_string(), aux }, count))
        }
        "item_tag" => Some((Ingredient::Tag(v["itemTag"].as_str()?.to_string()), count)),
        _ => None,
    }
}

/// RecipeIngredient as recipes carry it since protocol 2225: a "valid" flag, the descriptor type as a
/// string, the descriptor, and the count as a varint. (Item stack requests still use the older form.)
fn write_ingredient(w: &mut W, ing: Option<&(Ingredient, u16)>) {
    match ing {
        Some((Ingredient::Name { name, aux }, count)) => {
            w.uvarint(1);
            w.string("name");
            w.string(name);
            w.varint(aux.unwrap_or(WILDCARD_META));
            w.varint(*count as i32);
        }
        Some((Ingredient::Tag(tag), count)) => {
            w.uvarint(1);
            w.string("item_tag");
            w.string(tag);
            w.varint(WILDCARD_META);
            w.varint(*count as i32);
        }
        None => {
            w.uvarint(0);
            w.varint(WILDCARD_META);
            w.varint(0);
        }
    }
}

/// ItemStack without stack id (CommonTypes::putItemStackWithoutStackId).
fn write_stack(w: &mut W, it: &ItemDesc) {
    w.varint(it.id as i32);
    w.u16_le(it.count);
    w.uvarint(it.meta);
    w.varint(it.block_runtime_id);
    w.uvarint(it.extra.len() as u32);
    w.bytes(&it.extra);
}

fn output_of(v: &serde_json::Value, items: &HashMap<String, ItemInfo>) -> Option<ItemDesc> {
    let info = items.get(v["id"].as_str()?)?;
    let nbt = v["nbt_b64"].as_str().and_then(|b| STANDARD.decode(b).ok());
    Some(ItemDesc {
        id: info.id,
        count: v["count"].as_u64().unwrap_or(1).clamp(1, 64) as u16,
        meta: v["damage"].as_u64().unwrap_or(0) as u32,
        stack_id: 0,
        block_runtime_id: info.block_runtime_id,
        extra: extra_data(nbt.as_deref()),
    })
}

fn write_unlocking(w: &mut W) {
    w.bool(true);
    w.varint(UNLOCK_ALWAYS);
    w.bool(false); // no unlocking ingredients
}

pub(crate) struct CraftingTables {
    pub(crate) packet: Vec<u8>,
    pub(crate) recipes: HashMap<i32, Recipe>,
    pub(crate) item_tags: HashMap<String, HashSet<String>>,
    pub(crate) smelting: Smelting,
    pub(crate) brewing: Brewing,
}

/// Brewing stand recipes.
#[derive(Default)]
pub struct Brewing {
    /// (potion item, potion meta, reagent) -> (output item, output meta)
    pub potion_mixes: HashMap<(String, i32, String), (String, i32)>,
    /// (potion item, reagent) -> output item, keeping the potion type (gunpowder, dragon's breath)
    pub container_mixes: HashMap<(String, String), String>,
}

impl Brewing {
    /// What brewing `potion` (item name, meta) with `reagent` makes.
    pub fn result(&self, potion: &str, meta: i32, reagent: &str) -> Option<(String, i32)> {
        if let Some(out) = self.potion_mixes.get(&(potion.to_string(), meta, reagent.to_string())) {
            return Some(out.clone());
        }
        self.container_mixes.get(&(potion.to_string(), reagent.to_string())).map(|o| (o.clone(), meta))
    }

    pub fn is_reagent(&self, reagent: &str) -> bool {
        self.potion_mixes.keys().any(|(_, _, r)| r == reagent) || self.container_mixes.keys().any(|(_, r)| r == reagent)
    }
}

/// (furnace kind, input item) -> [(input aux or any, output)]
pub type Smelting = HashMap<(String, String), Vec<(Option<i32>, ItemDesc)>>;

pub(crate) fn load_recipes(dir: &Path, items: &HashMap<String, ItemInfo>, mods: &Mods) -> Res<CraftingTables> {
    let tags_json: serde_json::Value = serde_json::from_slice(
        &std::fs::read(dir.join("item_tags.json")).map_err(|e| format!("item_tags.json: {e}"))?,
    )
    .map_err(|e| e.to_string())?;
    let mut item_tags: HashMap<String, HashSet<String>> = HashMap::new();
    if let Some(obj) = tags_json.as_object() {
        for (tag, list) in obj {
            let set = list.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect());
            item_tags.insert(tag.clone(), set.unwrap_or_default());
        }
    }

    for it in &mods.items {
        for tag in it.all_tags() {
            item_tags.entry(tag).or_default().insert(it.id.clone());
        }
    }

    let data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("recipes.json")).map_err(|e| format!("recipes.json: {e}"))?)
            .map_err(|e| e.to_string())?;

    let mut shaped = W::with_capacity(512 * 1024);
    let mut shaped_n = 0u32;
    let mut shapeless = W::with_capacity(512 * 1024);
    let mut shapeless_n = 0u32;
    let mut recipes = HashMap::new();
    let mut net_id = 0i32;
    let mut smelting: Smelting = HashMap::new();
    let mut multi = W::with_capacity(1024);
    let mut multi_n = 0u32;
    let mut multi_uuids: Vec<String> = Vec::new();
    let mut smithing: Vec<&serde_json::Value> = Vec::new();

    let vanilla = data["recipes"].as_array().ok_or("recipes.json: no recipes")?;
    for r in vanilla.iter().chain(&mods.recipes) {
        let ty = r["type"].as_i64().unwrap_or(-1);
        let block = r["block"].as_str().unwrap_or("");
        let name = r["id"].as_str().unwrap_or("");
        let priority = r["priority"].as_i64().unwrap_or(0) as i32;
        if ty == 2 {
            if let Some(u) = r["uuid"].as_str() {
                multi_uuids.push(u.to_string());
            }
            continue;
        }
        if ty == 6 || ty == 7 {
            smithing.push(r);
            continue;
        }
        if block == "deprecated" || !(ty == 0 || ty == 1 || ty == 3) {
            continue; // deprecated recipes and unknown types
        }
        let outputs: Vec<ItemDesc> =
            r["output"].as_array().map(|a| a.iter().filter_map(|o| output_of(o, items)).collect()).unwrap_or_default();
        let Some(first) = outputs.first().cloned() else { continue };

        if ty == 0 {
            // shaped: the shape rows use one character per cell, ' ' is empty
            let Some(shape) = r["shape"].as_array() else { continue };
            let rows: Vec<Vec<char>> = shape.iter().filter_map(|s| s.as_str()).map(|s| s.chars().collect()).collect();
            let height = rows.len();
            let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
            if height == 0 || width == 0 {
                continue;
            }
            let keys: HashMap<String, (Ingredient, u16)> = r["input"]
                .as_object()
                .map(|o| o.iter().filter_map(|(k, v)| Some((k.clone(), ingredient_of(v)?))).collect())
                .unwrap_or_default();
            let mut cells: Vec<Option<(Ingredient, u16)>> = Vec::with_capacity(width * height);
            let mut ok = true;
            for row in &rows {
                for col in 0..width {
                    match row.get(col) {
                        None | Some(' ') => cells.push(None),
                        Some(c) => match keys.get(&c.to_string()) {
                            Some(i) => cells.push(Some(i.clone())),
                            None => ok = false,
                        },
                    }
                }
            }
            if !ok {
                continue;
            }
            net_id += 1;
            shaped.string(name);
            shaped.varint(width as i32);
            shaped.varint(height as i32);
            shaped.uvarint((width * height) as u32);
            for cell in &cells {
                write_ingredient(&mut shaped, cell.as_ref());
            }
            shaped.uvarint(outputs.len() as u32);
            for o in &outputs {
                write_stack(&mut shaped, o);
            }
            shaped.bytes(&[0u8; 16]);
            shaped.string(block);
            shaped.varint(priority);
            shaped.bool(true); // symmetric
            write_unlocking(&mut shaped);
            shaped.varint(net_id);
            shaped_n += 1;
            recipes.insert(
                net_id,
                Recipe {
                    inputs: cells.into_iter().flatten().collect(),
                    output: first,
                    block: block.to_string(),
                    big: width > 2 || height > 2,
                    multi: None,
                    smithing: None,
                },
            );
        } else {
            let inputs: Vec<(Ingredient, u16)> =
                r["input"].as_array().map(|a| a.iter().filter_map(ingredient_of).collect()).unwrap_or_default();
            if inputs.is_empty() {
                continue;
            }
            if matches!(block, "furnace" | "blast_furnace" | "smoker" | "campfire" | "soul_campfire") {
                if let [(Ingredient::Name { name: input, aux }, _)] = inputs.as_slice() {
                    smelting.entry((block.to_string(), input.clone())).or_default().push((*aux, first.clone()));
                }
            }
            net_id += 1;
            shapeless.string(name);
            shapeless.uvarint(inputs.len() as u32);
            for i in &inputs {
                write_ingredient(&mut shapeless, Some(i));
            }
            shapeless.uvarint(outputs.len() as u32);
            for o in &outputs {
                write_stack(&mut shapeless, o);
            }
            shapeless.bytes(&[0u8; 16]);
            shapeless.string(block);
            shapeless.varint(priority);
            write_unlocking(&mut shapeless);
            shapeless.varint(net_id);
            shapeless_n += 1;
            let big = inputs.iter().map(|(_, c)| *c as usize).sum::<usize>() > 4;
            recipes.insert(net_id, Recipe { inputs, output: first, block: block.to_string(), big, multi: None, smithing: None });
        }
    }
    // multi recipes get network ids after the others
    for u in multi_uuids {
        let Some(b) = uuid_bytes(&u) else { continue };
        net_id += 1;
        multi.bytes(&b);
        multi.uvarint(net_id as u32);
        multi_n += 1;
        recipes.insert(net_id, Recipe { inputs: Vec::new(), output: ItemDesc::default(), block: "crafting_table".into(), big: false, multi: Some(u), smithing: None });
    }

    // smithing table: transform (netherite) and trim recipes, after the multi recipes
    let mut transform = W::with_capacity(4096);
    let mut transform_n = 0u32;
    let mut trim = W::with_capacity(512);
    let mut trim_n = 0u32;
    for r in smithing {
        let ing = |k: &str| ingredient_of(&r[k]);
        let (Some(template), Some(base), Some(addition)) = (ing("template"), ing("base"), ing("addition")) else { continue };
        let name = r["id"].as_str().unwrap_or("");
        let block = r["block"].as_str().unwrap_or("smithing_table");
        let kind = if r["type"].as_i64() == Some(6) { Smithing::Transform } else { Smithing::Trim };
        let output = if kind == Smithing::Transform {
            match output_of(&r["result"], items) {
                Some(o) => o,
                None => continue,
            }
        } else {
            ItemDesc::default()
        };
        net_id += 1;
        let w = if kind == Smithing::Transform { &mut transform } else { &mut trim };
        w.string(name);
        write_ingredient(w, Some(&template));
        write_ingredient(w, Some(&base));
        write_ingredient(w, Some(&addition));
        if kind == Smithing::Transform {
            write_stack(w, &output);
            transform_n += 1;
        } else {
            trim_n += 1;
        }
        w.string(block);
        w.varint(net_id);
        recipes.insert(
            net_id,
            Recipe {
                inputs: vec![template, base, addition],
                output,
                block: "smithing_table".into(),
                big: false,
                multi: None,
                smithing: Some(kind),
            },
        );
    }

    let id_of = |name: &str| items.get(name).map(|i| i.id as i32);
    let packet = packet(CRAFTING_DATA, |w| {
        w.uvarint(shaped_n);
        w.bytes(&shaped.0);
        w.uvarint(shapeless_n);
        w.bytes(&shapeless.0);
        w.uvarint(multi_n);
        w.bytes(&multi.0);
        for _ in 0..3 {
            w.uvarint(0); // user data shapeless, chemistry x2
        }
        w.uvarint(transform_n);
        w.bytes(&transform.0);
        w.uvarint(trim_n);
        w.bytes(&trim.0);
        let potions: Vec<[i32; 6]> = data["potionMixes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        Some([
                            id_of(m["inputId"].as_str()?)?,
                            m["inputMeta"].as_i64()? as i32,
                            id_of(m["reagentId"].as_str()?)?,
                            m["reagentMeta"].as_i64()? as i32,
                            id_of(m["outputId"].as_str()?)?,
                            m["outputMeta"].as_i64()? as i32,
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default();
        w.uvarint(potions.len() as u32);
        for p in &potions {
            for v in p {
                w.varint(*v);
            }
        }
        let containers: Vec<[i32; 3]> = data["containerMixes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|m| {
                        Some([
                            id_of(m["inputId"].as_str()?)?,
                            id_of(m["reagentId"].as_str()?)?,
                            id_of(m["outputId"].as_str()?)?,
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default();
        w.uvarint(containers.len() as u32);
        for c in &containers {
            for v in c {
                w.varint(*v);
            }
        }
        w.uvarint(0); // material reducer recipes
        w.bool(true); // clean recipes
    });
    let mut brewing = Brewing::default();
    for m in data["potionMixes"].as_array().into_iter().flatten() {
        let (Some(i), Some(im), Some(r), Some(o), Some(om)) = (
            m["inputId"].as_str(),
            m["inputMeta"].as_i64(),
            m["reagentId"].as_str(),
            m["outputId"].as_str(),
            m["outputMeta"].as_i64(),
        ) else {
            continue;
        };
        brewing.potion_mixes.insert((i.into(), im as i32, r.into()), (o.into(), om as i32));
    }
    for m in data["containerMixes"].as_array().into_iter().flatten() {
        if let (Some(i), Some(r), Some(o)) = (m["inputId"].as_str(), m["reagentId"].as_str(), m["outputId"].as_str()) {
            brewing.container_mixes.insert((i.into(), r.into()), o.into());
        }
    }
    Ok(CraftingTables { packet, recipes, item_tags, smelting, brewing })
}

impl GameData {
    /// True if `item` (by name and meta) satisfies the ingredient.
    pub fn ingredient_matches(&self, ing: &Ingredient, item: &ItemDesc) -> bool {
        let Some(info) = self.items_by_id.get(&item.id) else { return false };
        match ing {
            Ingredient::Name { name, aux } => {
                *name == info.name && aux.is_none_or(|a| a as u32 == item.meta)
            }
            Ingredient::Tag(tag) => self.item_tags.get(tag).is_some_and(|set| set.contains(&info.name)),
        }
    }
}
