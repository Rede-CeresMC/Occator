//! Java block states as the generator writes them ("minecraft:grass_block[snowy=false]"),
//! interned in a palette so chunks hold small ids.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::RwLock;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BlockState {
    pub name: String,
    /// sorted by key
    pub properties: Vec<(String, String)>,
}

impl BlockState {
    pub fn new(name: &str) -> BlockState {
        BlockState { name: full(name), properties: Vec::new() }
    }

    /// "minecraft:stone", "stone", "minecraft:basalt[axis=y]", {"id": ..., "properties": {...}} or
    /// {"Name": ..., "Properties": {...}}
    pub fn from_json(v: &Value) -> BlockState {
        match v {
            Value::String(s) => BlockState::parse(s),
            Value::Object(o) => {
                // 26.x: {"id", "properties"}; older packs: {"Name", "Properties"}
                let name = o.get("id").or_else(|| o.get("Name")).and_then(|n| n.as_str()).unwrap_or("minecraft:stone");
                let mut properties: Vec<(String, String)> = o
                    .get("properties")
                    .or_else(|| o.get("Properties"))
                    .and_then(|p| p.as_object())
                    .map(|p| p.iter().map(|(k, v)| (k.clone(), v.as_str().map(String::from).unwrap_or_else(|| v.to_string()))).collect())
                    .unwrap_or_default();
                properties.sort();
                BlockState { name: full(name), properties }
            }
            _ => BlockState::new("minecraft:stone"),
        }
    }

    pub fn parse(s: &str) -> BlockState {
        let (name, rest) = match s.find('[') {
            Some(i) => (&s[..i], s[i + 1..].trim_end_matches(']')),
            None => (s, ""),
        };
        let mut properties: Vec<(String, String)> = rest
            .split(',')
            .filter_map(|kv| kv.split_once('='))
            .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
            .collect();
        properties.sort();
        BlockState { name: full(name.trim()), properties }
    }

    pub fn is_air(&self) -> bool {
        matches!(self.name.as_str(), "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
    }

    pub fn is_fluid(&self) -> bool {
        matches!(self.name.as_str(), "minecraft:water" | "minecraft:lava")
    }

    pub fn prop(&self, key: &str) -> Option<&str> {
        self.properties.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

fn full(name: &str) -> String {
    if name.contains(':') { name.to_string() } else { format!("minecraft:{name}") }
}

/// Block states by id. Ids 0, 1, 2 and 3 are air, stone, water and lava.
pub struct Palette {
    states: RwLock<(Vec<BlockState>, HashMap<BlockState, u16>)>,
}

pub const AIR: u16 = 0;
pub const STONE: u16 = 1;
pub const WATER: u16 = 2;
pub const LAVA: u16 = 3;

impl Default for Palette {
    fn default() -> Self {
        let p = Palette { states: RwLock::new((Vec::new(), HashMap::new())) };
        for n in ["minecraft:air", "minecraft:stone", "minecraft:water", "minecraft:lava"] {
            p.id(&BlockState::new(n));
        }
        p
    }
}

impl Palette {
    pub fn id(&self, state: &BlockState) -> u16 {
        if let Some(id) = self.states.read().unwrap().1.get(state) {
            return *id;
        }
        let mut w = self.states.write().unwrap();
        if let Some(id) = w.1.get(state) {
            return *id;
        }
        let id = w.0.len() as u16;
        w.0.push(state.clone());
        w.1.insert(state.clone(), id);
        id
    }

    pub fn get(&self, id: u16) -> BlockState {
        self.states.read().unwrap().0.get(id as usize).cloned().unwrap_or_else(|| BlockState::new("minecraft:air"))
    }

    pub fn len(&self) -> usize {
        self.states.read().unwrap().0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn is_fluid(id: u16) -> bool {
        id == WATER || id == LAVA
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn both_object_formats() {
        let a = BlockState::from_json(&json!({"id": "minecraft:lava", "properties": {"level": "0"}}));
        let b = BlockState::from_json(&json!({"Name": "minecraft:lava", "Properties": {"level": "0"}}));
        assert_eq!(a, b);
        assert_eq!(a.prop("level"), Some("0"));
        assert_eq!(BlockState::from_json(&json!("netherrack")).name, "minecraft:netherrack");
    }
}
