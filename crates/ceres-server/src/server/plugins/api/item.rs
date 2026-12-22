//! Items as JSON, both ways:
//! `{"id", "count", "meta", "name", "lore", "damage", "unbreakable", "enchants": {"sharpness": 2},
//!   "glint", "color": 0xRRGGBB, "lock": "slot"|"inventory", "keep_on_death", "tag": anything}`.
//! `tag` is the plugin's own data: it stays with the item wherever it goes.

use super::*;
use crate::server::durability::{self, ENCHANT_NAMES, enchantments, item_damage, item_field, set_enchant, set_item_field};
use ceres_codec::nbt::Tag;

const OWN_TAG: &str = "OccatorTag";

pub(crate) fn enchant_id(name: &str) -> Option<i16> {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    ENCHANT_NAMES.iter().position(|e| *e == n).map(|i| i as i16)
}

impl Server {
    pub(crate) fn menu_item(&self, v: &Value) -> Option<ItemDesc> {
        let id = v["id"].as_str()?;
        let Some(info) = self.gd.find_item(id) else {
            eprintln!("[Plugins] unknown item {id:?} (a plugin asked for it)");
            return None;
        };
        let mut item = ItemDesc {
            id: info.id,
            count: v["count"].as_u64().unwrap_or(1).clamp(1, 255) as u16,
            meta: v["meta"].as_u64().unwrap_or(0) as u32,
            stack_id: 0,
            block_runtime_id: info.block_runtime_id,
            extra: ceres_world::data::extra_data(None),
        };
        let mut display = Vec::new();
        if let Some(name) = v["name"].as_str() {
            display.push(("Name".to_string(), Tag::String(name.chars().take(256).collect())));
        }
        let lore = v["lore"].as_array().into_iter().flatten().filter_map(|l| l.as_str()).take(32);
        let lore: Vec<Tag> = lore.map(|l| Tag::String(l.chars().take(256).collect())).collect();
        if !lore.is_empty() {
            display.push(("Lore".to_string(), Tag::List(8, lore)));
        }
        if !display.is_empty() {
            set_item_field(&mut item, "display", Some(Tag::Compound(display)));
        }
        if let Some(d) = v["damage"].as_u64().filter(|d| *d > 0) {
            durability::set_damage(&mut item, d.min(100_000) as u32);
        }
        for (name, level) in v["enchants"].as_object().into_iter().flatten() {
            if let (Some(id), Some(level)) = (enchant_id(name), level.as_i64().filter(|l| *l > 0)) {
                set_enchant(&mut item, id, level.min(i16::MAX as i64) as i16);
            }
        }
        if v["glint"].as_bool() == Some(true) && enchantments(&item).is_empty() {
            set_item_field(&mut item, "ench", Some(Tag::List(10, Vec::new())));
        }
        if v["unbreakable"].as_bool() == Some(true) {
            set_item_field(&mut item, "Unbreakable", Some(Tag::Byte(1)));
        }
        if let Some(c) = v["color"].as_u64() {
            let argb = 0xff00_0000u32 | (c as u32 & 0xff_ffff);
            set_item_field(&mut item, "customColor", Some(Tag::Int(argb as i32)));
        }
        let lock = match v["lock"].as_str() {
            Some("slot") => 1,
            Some("inventory") => 2,
            _ => 0,
        };
        if lock > 0 {
            set_item_field(&mut item, "minecraft:item_lock", Some(Tag::Byte(lock)));
        }
        if v["keep_on_death"].as_bool() == Some(true) {
            set_item_field(&mut item, "minecraft:keep_on_death", Some(Tag::Byte(1)));
        }
        if !v["tag"].is_null() {
            let text = v["tag"].to_string();
            if text.len() <= 16 * 1024 {
                set_item_field(&mut item, OWN_TAG, Some(Tag::String(text)));
            }
        }
        Some(item)
    }

    /// null for an empty slot.
    pub(crate) fn item_view(&self, it: &ItemDesc) -> Value {
        if it.is_empty() {
            return Value::Null;
        }
        let mut v = json!({
            "id": self.gd.items_by_id.get(&it.id).map(|i| i.name.as_str()).unwrap_or("minecraft:unknown"),
            "count": it.count,
        });
        let m = v.as_object_mut().unwrap();
        let mut put = |k: &str, v: Value| {
            m.insert(k.to_string(), v);
        };
        if it.meta != 0 {
            put("meta", json!(it.meta));
        }
        if it.extra.len() <= 3 {
            return v;
        }
        if let Some(d) = item_field(it, "display") {
            if let Some(n) = d.get("Name").and_then(|n| n.as_str()) {
                put("name", json!(n));
            }
            if let Some(Tag::List(_, l)) = d.get("Lore") {
                put("lore", json!(l.iter().filter_map(|t| t.as_str()).collect::<Vec<_>>()));
            }
        }
        let damage = item_damage(it);
        if damage > 0 {
            put("damage", json!(damage));
        }
        let ench: serde_json::Map<String, Value> = enchantments(it)
            .into_iter()
            .filter_map(|(id, lvl)| Some((ENCHANT_NAMES.get(id as usize)?.to_string(), json!(lvl))))
            .collect();
        if !ench.is_empty() {
            put("enchants", Value::Object(ench));
        } else if item_field(it, "ench").is_some() {
            put("glint", json!(true));
        }
        let on = |k: &str| item_field(it, k).and_then(|t| t.as_i64()).unwrap_or(0);
        if on("Unbreakable") != 0 {
            put("unbreakable", json!(true));
        }
        if item_field(it, "customColor").is_some() {
            put("color", json!(on("customColor") as u32 & 0xff_ffff));
        }
        match on("minecraft:item_lock") {
            1 => put("lock", json!("slot")),
            2 => put("lock", json!("inventory")),
            _ => {}
        }
        if on("minecraft:keep_on_death") != 0 {
            put("keep_on_death", json!(true));
        }
        if let Some(tag) = item_field(it, OWN_TAG).and_then(|t| t.as_str().and_then(|s| serde_json::from_str(s).ok())) {
            put("tag", tag);
        }
        v
    }

    /// An item, or empty for null.
    pub(super) fn item_or_empty(&self, v: &Value) -> Result<ItemDesc, String> {
        if v.is_null() {
            return Ok(ItemDesc::default());
        }
        self.menu_item(v).ok_or_else(|| format!("unknown item {}", v["id"]))
    }
}
