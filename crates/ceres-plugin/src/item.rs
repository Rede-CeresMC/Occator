//! Items: what they are, how they look and the plugin's own data on them.

use crate::{Value, json};
use std::collections::BTreeMap;

/// Whether the player may move the item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemLock {
    /// stays in its slot
    Slot,
    /// may change slots but not leave the inventory
    Inventory,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: String,
    pub count: u32,
    pub meta: u32,
    pub name: Option<String>,
    pub lore: Vec<String>,
    /// durability used up
    pub damage: u32,
    pub unbreakable: bool,
    /// name of the enchantment ("sharpness") and its level
    pub enchants: BTreeMap<String, u32>,
    /// shines without having an enchantment
    pub glint: bool,
    /// dye of leather armor, 0xRRGGBB
    pub color: Option<u32>,
    pub lock: Option<ItemLock>,
    pub keep_on_death: bool,
    /// the plugin's own data: it stays with the item wherever it goes (null = none)
    pub tag: Value,
    /// the rest of what the item has (what is in a shulker box, the pages of a book...): it goes
    /// back with the item as it came
    pub nbt: Option<String>,
}

impl Item {
    /// `id` like "minecraft:diamond" (or just "diamond").
    pub fn new(id: &str) -> Self {
        Item {
            id: id.into(),
            count: 1,
            meta: 0,
            name: None,
            lore: Vec::new(),
            damage: 0,
            unbreakable: false,
            enchants: BTreeMap::new(),
            glint: false,
            color: None,
            lock: None,
            keep_on_death: false,
            tag: Value::Null,
            nbt: None,
        }
    }

    pub fn count(mut self, count: u32) -> Self {
        self.count = count.clamp(1, 64);
        self
    }

    pub fn meta(mut self, meta: u32) -> Self {
        self.meta = meta;
        self
    }

    /// Custom name (§ colours work).
    pub fn name(mut self, name: &str) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Lines under the name.
    pub fn lore(mut self, lines: &[&str]) -> Self {
        self.lore = lines.iter().map(|s| s.to_string()).collect();
        self
    }

    pub fn enchant(mut self, name: &str, level: u32) -> Self {
        self.enchants.insert(name.into(), level);
        self
    }

    pub fn unbreakable(mut self) -> Self {
        self.unbreakable = true;
        self
    }

    pub fn glint(mut self) -> Self {
        self.glint = true;
        self
    }

    pub fn color(mut self, rgb: u32) -> Self {
        self.color = Some(rgb);
        self
    }

    pub fn lock(mut self, lock: ItemLock) -> Self {
        self.lock = Some(lock);
        self
    }

    pub fn keep_on_death(mut self) -> Self {
        self.keep_on_death = true;
        self
    }

    pub fn tag(mut self, tag: Value) -> Self {
        self.tag = tag;
        self
    }

    pub(crate) fn json(&self) -> Value {
        let lock = self.lock.map(|l| if l == ItemLock::Slot { "slot" } else { "inventory" });
        json!({
            "id": self.id, "count": self.count, "meta": self.meta, "name": self.name, "lore": self.lore,
            "damage": self.damage, "unbreakable": self.unbreakable, "enchants": self.enchants, "glint": self.glint,
            "color": self.color, "lock": lock, "keep_on_death": self.keep_on_death, "tag": self.tag,
            "nbt": self.nbt,
        })
    }

    /// Everything about the item, to keep in a file or a database.
    pub fn to_value(&self) -> Value {
        self.json()
    }

    /// The item kept with [`Item::to_value`], or written by hand: `{"id": "bow", "enchants":
    /// {"power": 1}}`. None when there is no id.
    pub fn from_value(v: &Value) -> Option<Item> {
        Item::read(v)
    }

    pub(crate) fn to_json(&self, slot: u32) -> Value {
        let mut v = self.json();
        v["slot"] = json!(slot);
        v
    }

    /// None for an empty slot.
    pub(crate) fn read(v: &Value) -> Option<Item> {
        let mut it = Item::new(v["id"].as_str()?);
        it.count = v["count"].as_u64().unwrap_or(1) as u32;
        it.meta = v["meta"].as_u64().unwrap_or(0) as u32;
        it.name = v["name"].as_str().map(String::from);
        it.lore = v["lore"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(String::from)).collect();
        it.damage = v["damage"].as_u64().unwrap_or(0) as u32;
        it.unbreakable = v["unbreakable"] == true;
        it.enchants =
            v["enchants"].as_object().into_iter().flatten().map(|(k, l)| (k.clone(), l.as_u64().unwrap_or(0) as u32)).collect();
        it.glint = v["glint"] == true;
        it.color = v["color"].as_u64().map(|c| c as u32);
        it.lock = match v["lock"].as_str() {
            Some("slot") => Some(ItemLock::Slot),
            Some("inventory") => Some(ItemLock::Inventory),
            _ => None,
        };
        it.keep_on_death = v["keep_on_death"] == true;
        it.tag = v["tag"].clone();
        it.nbt = v["nbt"].as_str().map(String::from);
        Some(it)
    }
}
