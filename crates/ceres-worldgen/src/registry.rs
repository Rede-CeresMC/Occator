//! Datapack contents: every JSON file under `data/<namespace>/<registry>/...`, from the vanilla
//! data first and then each pack in order (a later pack replaces an entry with the same id), plus
//! tags (merged unless a pack says `"replace": true`). Packs may be folders or `.zip` files.

use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Registries read from the packs, longest first so nested ones win.
const REGISTRIES: [&str; 23] = [
    "worldgen/block_state_provider",
    "tags/worldgen/biome",
    "tags/worldgen/structure",
    "tags/block",
    "worldgen/multi_noise_biome_source_parameter_list",
    "worldgen/flat_level_generator_preset",
    "worldgen/configured_carver",
    "worldgen/configured_feature",
    "worldgen/placed_feature",
    "worldgen/density_function",
    "worldgen/material_condition",
    "worldgen/noise_settings",
    "worldgen/processor_list",
    "worldgen/structure_set",
    "worldgen/template_pool",
    "worldgen/material_rule",
    "worldgen/world_preset",
    "worldgen/structure",
    "worldgen/carver",
    "worldgen/feature",
    "worldgen/noise",
    "worldgen/biome",
    "dimension_type",
];

#[derive(Default)]
pub struct Registry {
    /// registry -> id -> value
    entries: HashMap<String, HashMap<String, Value>>,
    /// dimension definitions (`data/<ns>/dimension/<name>.json`)
    pub dimensions: HashMap<String, Value>,
    /// where the packs were read from, in order
    pub sources: Vec<String>,
    /// the pack paths, in order (for files that are not JSON: structure templates)
    pub paths: Vec<PathBuf>,
}

fn registry_of(rel: &str) -> Option<(&'static str, String)> {
    // rel: "<namespace>/<registry...>/<path>.json"
    let (ns, rest) = rel.split_once('/')?;
    let rest = rest.strip_suffix(".json")?;
    if let Some(name) = rest.strip_prefix("dimension/") {
        return Some(("dimension", format!("{ns}:{name}")));
    }
    for reg in REGISTRIES {
        if let Some(path) = rest.strip_prefix(reg).and_then(|p| p.strip_prefix('/')) {
            return Some((reg, format!("{ns}:{path}")));
        }
    }
    None
}

/// "minecraft:stone", "stone" -> "minecraft:stone"
pub fn full_id(id: &str) -> String {
    let id = id.trim_start_matches('#');
    if id.contains(':') { id.to_string() } else { format!("minecraft:{id}") }
}

impl Registry {
    /// Reads the sources in order. Each is a folder that holds `data/` (or is `data/` itself) or a
    /// `.zip` datapack.
    pub fn load(sources: &[PathBuf]) -> Registry {
        let mut r = Registry::default();
        for src in sources {
            let before = r.count();
            if src.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                r.load_zip(src);
            } else {
                let data = if src.join("data").is_dir() { src.join("data") } else { src.clone() };
                r.load_dir(&data, &data);
            }
            r.sources.push(format!("{} ({} files)", src.display(), r.count() - before));
            r.paths.push(src.clone());
        }
        r
    }

    /// The bytes of `data/<namespace>/<path>` from the last pack that has it ("structure/fossil/
    /// spine_1.nbt" under "minecraft").
    pub fn read_file(&self, namespace: &str, path: &str) -> Option<Vec<u8>> {
        let rel = format!("data/{namespace}/{path}");
        for src in self.paths.iter().rev() {
            if src.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
                let Ok(file) = std::fs::File::open(src) else { continue };
                let Ok(mut zip) = zip::ZipArchive::new(file) else { continue };
                if let Ok(mut f) = zip.by_name(&rel) {
                    let mut out = Vec::new();
                    if f.read_to_end(&mut out).is_ok() {
                        return Some(out);
                    }
                }
            } else {
                let base = if src.join("data").is_dir() { src.clone() } else { src.parent().map(Path::to_path_buf).unwrap_or_default() };
                if let Ok(b) = std::fs::read(base.join(&rel)) {
                    return Some(b);
                }
            }
        }
        None
    }

    fn count(&self) -> usize {
        self.entries.values().map(|m| m.len()).sum::<usize>() + self.dimensions.len()
    }

    fn load_dir(&mut self, root: &Path, dir: &Path) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                self.load_dir(root, &p);
            } else if p.extension().is_some_and(|x| x == "json") {
                let rel = p.strip_prefix(root).map(|r| r.to_string_lossy().replace('\\', "/")).unwrap_or_default();
                if let Ok(text) = std::fs::read_to_string(&p) {
                    self.add(&rel, &text);
                }
            }
        }
    }

    fn load_zip(&mut self, path: &Path) {
        let Ok(file) = std::fs::File::open(path) else { return };
        let Ok(mut zip) = zip::ZipArchive::new(file) else { return };
        for i in 0..zip.len() {
            let Ok(mut f) = zip.by_index(i) else { continue };
            let name = f.name().to_string();
            let Some(rel) = name.strip_prefix("data/") else { continue };
            if !rel.ends_with(".json") {
                continue;
            }
            let mut text = String::new();
            if f.read_to_string(&mut text).is_ok() {
                self.add(rel, &text);
            }
        }
    }

    fn add(&mut self, rel: &str, text: &str) {
        let Some((reg, id)) = registry_of(rel) else { return };
        let Ok(v) = serde_json::from_str::<Value>(text) else { return };
        if reg == "dimension" {
            self.dimensions.insert(id, v);
            return;
        }
        let map = self.entries.entry(reg.to_string()).or_default();
        if reg.starts_with("tags/") {
            let replace = v["replace"].as_bool().unwrap_or(false);
            let mut values: Vec<Value> = if replace { Vec::new() } else { map.get(&id).and_then(|o| o["values"].as_array().cloned()).unwrap_or_default() };
            values.extend(v["values"].as_array().cloned().unwrap_or_default());
            map.insert(id, serde_json::json!({ "values": values }));
            return;
        }
        map.insert(id, v);
    }

    pub fn get(&self, registry: &str, id: &str) -> Option<&Value> {
        self.entries.get(registry)?.get(&full_id(id))
    }

    pub fn ids(&self, registry: &str) -> Vec<String> {
        self.entries.get(registry).map(|m| m.keys().cloned().collect()).unwrap_or_default()
    }

    /// The ids in a tag (nested tags resolved, optional entries kept).
    pub fn tag(&self, registry: &str, id: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.tag_into(registry, &full_id(id), &mut out, 0);
        out
    }

    fn tag_into(&self, registry: &str, id: &str, out: &mut Vec<String>, depth: u32) {
        if depth > 16 {
            return;
        }
        let Some(t) = self.entries.get(&format!("tags/{registry}")).and_then(|m| m.get(id)) else { return };
        for v in t["values"].as_array().into_iter().flatten() {
            let s = v.as_str().or_else(|| v["id"].as_str()).unwrap_or("");
            if let Some(inner) = s.strip_prefix('#') {
                self.tag_into(registry, &full_id(inner), out, depth + 1);
            } else if !s.is_empty() {
                let f = full_id(s);
                if !out.contains(&f) {
                    out.push(f);
                }
            }
        }
    }

    /// A list of ids written as an id, a `#tag` or a list of ids.
    pub fn holder_set(&self, registry: &str, v: &Value) -> Vec<String> {
        match v {
            Value::String(s) if s.starts_with('#') => self.tag(registry, &s[1..]),
            Value::String(s) => vec![full_id(s)],
            Value::Array(a) => a.iter().filter_map(|x| x.as_str()).map(full_id).collect(),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_map_to_registries() {
        assert_eq!(registry_of("minecraft/worldgen/density_function/overworld/continents.json"), Some(("worldgen/density_function", "minecraft:overworld/continents".into())));
        assert_eq!(registry_of("terralith/worldgen/noise/foo.json"), Some(("worldgen/noise", "terralith:foo".into())));
        assert_eq!(registry_of("minecraft/tags/worldgen/biome/is_ocean.json"), Some(("tags/worldgen/biome", "minecraft:is_ocean".into())));
        assert_eq!(registry_of("minecraft/dimension/overworld.json"), Some(("dimension", "minecraft:overworld".into())));
        assert_eq!(registry_of("minecraft/loot_table/x.json"), None);
    }
}
