//! Blocks of older worlds: Bedrock renames blocks and their states from version to version, and a
//! map keeps the names of the version it was last saved with. The tables of
//! pmmp/BedrockBlockUpgradeSchema (CC0, `data/block_upgrade`) say what each version changed.

use ceres_codec::binary::R;
use ceres_codec::nbt::{self, Flavor, Tag};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

type States = Vec<(String, Tag)>;

pub(crate) struct Upgrader {
    /// (version the changes lead to, changes), oldest first
    schemas: Vec<(i32, Vec<Value>)>,
    /// numeric id -> name, for worlds from before the block palettes
    legacy_ids: HashMap<u8, String>,
    /// (name, meta) -> state of 1.12
    legacy_states: HashMap<(String, u32), Tag>,
}

fn matches(v: &Value, t: &Tag) -> bool {
    match (v.get("string"), t) {
        (Some(s), Tag::String(t)) => s.as_str() == Some(t),
        (None, Tag::Byte(_)) => v.get("byte").and_then(Value::as_i64) == t.as_i64() && v.get("byte").is_some(),
        (None, Tag::Int(_)) => v.get("int").and_then(Value::as_i64) == t.as_i64() && v.get("int").is_some(),
        _ => false,
    }
}

fn tag(v: &Value) -> Tag {
    if let Some(s) = v.get("string").and_then(Value::as_str) {
        Tag::String(s.into())
    } else if let Some(b) = v.get("byte").and_then(Value::as_i64) {
        Tag::Byte(b as i8)
    } else {
        Tag::Int(v.get("int").and_then(Value::as_i64).unwrap_or(0) as i32)
    }
}

fn find<'a>(states: &'a States, k: &str) -> Option<&'a Tag> {
    states.iter().find(|(n, _)| n == k).map(|(_, t)| t)
}

/// A state that became part of the name: the new name.
fn flattened(rule: &Value, states: &States) -> Option<String> {
    let value = find(states, rule["flattenedProperty"].as_str()?)?;
    let text = match (rule["flattenedPropertyType"].as_str().unwrap_or("string"), value) {
        ("string", Tag::String(s)) => s.clone(),
        ("byte", Tag::Byte(b)) => b.to_string(),
        ("int", Tag::Int(i)) => i.to_string(),
        _ => return None,
    };
    let text = rule["flattenedValueRemaps"][&text].as_str().map(String::from).unwrap_or(text);
    Some(format!("{}{text}{}", rule["prefix"].as_str()?, rule["suffix"].as_str()?))
}

/// The changes of one version.
fn apply(s: &Value, name: String, mut states: States) -> (String, States) {
    for remap in s["remappedStates"][&name].as_array().into_iter().flatten() {
        let mut wanted = remap["oldState"].as_object().into_iter().flatten();
        if !wanted.all(|(k, v)| find(&states, k).is_some_and(|t| matches(v, t))) {
            continue;
        }
        let new_name = match remap["newName"].as_str() {
            Some(n) => n.to_string(),
            None => flattened(&remap["newFlattenedName"], &states).unwrap_or(name),
        };
        let mut new: States = remap["newState"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), tag(v))).collect();
        for k in remap["copiedState"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if let Some(t) = find(&states, k) {
                new.push((k.to_string(), t.clone()));
            }
        }
        return (new_name, new);
    }
    let mut new_name = s["renamedIds"][&name].as_str().map(String::from);
    let flat = &s["flattenedProperties"][&name];
    if new_name.is_none() && flat.is_object() {
        new_name = flattened(flat, &states);
        if new_name.is_some() {
            states.retain(|(k, _)| Some(k.as_str()) != flat["flattenedProperty"].as_str());
        }
    }
    for (k, v) in s["addedProperties"][&name].as_object().into_iter().flatten() {
        if find(&states, k).is_none() {
            states.push((k.clone(), tag(v)));
        }
    }
    for k in s["removedProperties"][&name].as_array().into_iter().flatten().filter_map(Value::as_str) {
        states.retain(|(n, _)| n != k);
    }
    let values = &s["remappedPropertyValues"][&name];
    let renamed = &s["renamedProperties"][&name];
    if values.is_object() || renamed.is_object() {
        for (k, t) in states.iter_mut() {
            // values and new names both go by the old name; the lists of values are shared
            if let Some(list) = values[k.as_str()].as_str().map(|i| &s["remappedPropertyValuesIndex"][i]) {
                if let Some(pair) = list.as_array().into_iter().flatten().find(|p| matches(&p["old"], t)) {
                    *t = tag(&pair["new"]);
                }
            }
            if let Some(n) = renamed[k.as_str()].as_str() {
                *k = n.to_string();
            }
        }
    }
    (new_name.unwrap_or(name), states)
}

impl Upgrader {
    /// Reads `dir`; without it only the blocks of the current version are known.
    pub(crate) fn load(dir: &Path) -> Result<Upgrader, String> {
        let mut up = Upgrader { schemas: Vec::new(), legacy_ids: HashMap::new(), legacy_states: HashMap::new() };
        let Ok(files) = std::fs::read_dir(dir) else { return Ok(up) };
        let mut files: Vec<_> = files.flatten().map(|f| f.path()).collect();
        files.sort();
        for f in files {
            let name = f.file_name().unwrap_or_default().to_string_lossy().to_string();
            let read = || std::fs::read(&f).map_err(|e| format!("{name}: {e}"));
            if name == "legacy_1.12.0.bin" {
                let raw = read()?;
                let mut r = R::new(&raw);
                for _ in 0..r.uvarint()? {
                    let id = r.string()?;
                    for _ in 0..r.uvarint()? {
                        let meta = r.uvarint()?;
                        up.legacy_states.insert((id.clone(), meta), nbt::read_root(&mut r, Flavor::LittleEndian)?.1);
                    }
                }
            } else if name.ends_with(".json") {
                let v: Value = serde_json::from_slice(&read()?).map_err(|e| format!("{name}: {e}"))?;
                if name == "block_legacy_id_map.json" {
                    let ids = v.as_object().into_iter().flatten();
                    up.legacy_ids = ids.filter_map(|(n, id)| Some((u8::try_from(id.as_i64()?).ok()?, n.clone()))).collect();
                    continue;
                }
                let n = |k: &str| v[k].as_i64().unwrap_or(0) as i32;
                let version = n("maxVersionMajor") << 24 | n("maxVersionMinor") << 16 | n("maxVersionPatch") << 8 | n("maxVersionRevision");
                match up.schemas.iter_mut().find(|(ver, _)| *ver == version) {
                    Some((_, list)) => list.push(v),
                    None => up.schemas.push((version, vec![v])),
                }
            }
        }
        up.schemas.sort_by_key(|(v, _)| *v);
        Ok(up)
    }

    /// The state of a numeric id and meta.
    pub(crate) fn legacy(&self, id: u8, meta: u8) -> Option<Tag> {
        self.legacy_named(self.legacy_ids.get(&id)?, meta as u32)
    }

    fn legacy_named(&self, name: &str, meta: u32) -> Option<Tag> {
        let get = |m| self.legacy_states.get(&(name.to_string(), m)).cloned();
        get(meta).or_else(|| get(0))
    }

    /// Name and states as they are in the newest version.
    pub(crate) fn upgrade(&self, state: &Tag) -> Option<(String, States)> {
        let mut name = state.get("name")?.as_str()?.to_string();
        if !name.contains(':') {
            name = format!("minecraft:{name}");
        }
        // 1.2.13 to 1.12: a name and a number
        let old = state.get("val").and_then(Tag::as_i64).and_then(|m| self.legacy_named(&name, m as u32));
        let state = old.as_ref().unwrap_or(state);
        if let Some(n) = old.as_ref().and_then(|s| s.get("name")).and_then(Tag::as_str) {
            name = n.to_string();
        }
        let version = state.get("version").and_then(Tag::as_i64).unwrap_or(0) as i32;
        let mut states: States = state.get("states").and_then(Tag::as_compound).map(<[_]>::to_vec).unwrap_or_default();
        for (result, list) in &self.schemas {
            // several changes without a new version number: which of them were made is not known, so all
            // are tried again
            if version > *result || (list.len() == 1 && version == *result) {
                continue;
            }
            for s in list {
                (name, states) = apply(s, name, states);
            }
        }
        Some((name, states))
    }
}
