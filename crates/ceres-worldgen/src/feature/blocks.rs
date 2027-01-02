//! What features need to know about Java blocks: flags per state (air, replaceable, liquid,
//! solid, full cube, solid faces) from `data/worldgen/java_blocks.json`, and block tags from the
//! packs (`tags/block`), cached per palette id.

use crate::block::{BlockState, Palette};
use crate::registry::{Registry, full_id};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

pub const AIR: u16 = 1;
pub const REPLACEABLE: u16 = 16;
pub const LIQUID: u16 = 32;
pub const SOLID: u16 = 64;
pub const FULL_CUBE: u16 = 128;
pub const SOLID_BLOCK: u16 = 256;

struct Table {
    /// full Java state key -> (state flags, side flags)
    info: HashMap<String, (u16, u8)>,
    defaults: HashMap<String, Vec<(String, String)>>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

/// The block table of the folder: `java_blocks.json`, or the packed one that comes with the server.
pub fn read_table(path: &Path) -> Option<serde_json::Value> {
    if let Ok(raw) = std::fs::read(path) {
        return serde_json::from_slice(&raw).ok();
    }
    let packed = std::fs::File::open(path.with_extension("json.gz")).ok()?;
    let mut raw = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(packed), &mut raw).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// What trees ask about, for a server without Mojang's tags.
fn known_tag(tag: &str) -> HashSet<String> {
    let Some(table) = TABLE.get() else { return HashSet::new() };
    let leaves = |n: &str| n.ends_with("_leaves");
    let logs = |n: &str| ["_log", "_wood", "_stem", "_hyphae"].iter().any(|e| n.ends_with(e)) && !n.ends_with("melon_stem") && !n.ends_with("pumpkin_stem") && !n.ends_with("mushroom_stem");
    let dirt = |n: &str| ["dirt", "grass_block", "podzol", "coarse_dirt", "mycelium", "rooted_dirt", "moss_block", "pale_moss_block", "mud", "muddy_mangrove_roots"].contains(&n);
    let plants = |n: &str| {
        ["short_grass", "fern", "dead_bush", "vine", "glow_lichen", "sunflower", "lilac", "rose_bush", "peony", "tall_grass", "large_fern", "hanging_roots", "pitcher_plant", "water", "seagrass", "tall_seagrass", "warped_roots", "nether_sprouts", "crimson_roots", "leaf_litter", "short_dry_grass", "tall_dry_grass", "bush", "firefly_bush", "pale_moss_carpet"].contains(&n)
    };
    let roots = |n: &str| ["mud", "muddy_mangrove_roots", "mangrove_roots", "moss_carpet", "vine", "mangrove_propagule", "snow"].contains(&n);
    let all = |f: &dyn Fn(&str) -> bool| table.defaults.keys().filter(|n| f(n.trim_start_matches("minecraft:"))).cloned().collect();
    match tag.trim_start_matches("minecraft:") {
        "leaves" => all(&leaves),
        "logs" => all(&logs),
        "dirt" => all(&dirt),
        "replaceable_by_trees" => all(&|n| leaves(n) || plants(n)),
        "mangrove_roots_can_grow_through" => all(&roots),
        "mangrove_logs_can_grow_through" => all(&|n| roots(n) || n == "mangrove_leaves" || n == "mangrove_log"),
        "nylium" => all(&|n| n.ends_with("_nylium")),
        _ => HashSet::new(),
    }
}

/// Reads the block table (once). Without it, blocks are guessed by name.
pub fn load(path: &Path) {
    TABLE.get_or_init(|| {
        let mut t = Table { info: HashMap::new(), defaults: HashMap::new() };
        let Some(v) = read_table(path) else { return t };
        if let Some(info) = v["info"].as_object() {
            for (k, f) in info {
                t.info.insert(k.clone(), (f[0].as_u64().unwrap_or(0) as u16, f[1].as_u64().unwrap_or(0) as u8));
            }
        }
        if let Some(d) = v["defaults"].as_object() {
            for (name, props) in d {
                let mut list: Vec<(String, String)> = props.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default();
                list.sort();
                t.defaults.insert(name.clone(), list);
            }
        }
        t
    });
}

/// The full key of a state ("minecraft:oak_log[axis=y]"), missing properties taking defaults.
pub fn state_key(s: &BlockState) -> String {
    let mut props = TABLE.get().and_then(|t| t.defaults.get(&s.name).cloned()).unwrap_or_default();
    for (k, v) in &s.properties {
        match props.iter_mut().find(|(pk, _)| pk == k) {
            Some(p) => p.1 = v.clone(),
            None => props.push((k.clone(), v.clone())),
        }
    }
    props.sort();
    if props.is_empty() {
        s.name.clone()
    } else {
        format!("{}[{}]", s.name, props.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(","))
    }
}

/// The state with every property filled in.
pub fn with_defaults(s: &BlockState) -> BlockState {
    BlockState::parse(&state_key(s))
}

fn guess(s: &BlockState) -> (u16, u8) {
    let n = s.name.as_str();
    if s.is_air() {
        (AIR | REPLACEABLE, 0)
    } else if s.is_fluid() {
        (LIQUID | REPLACEABLE, 0)
    } else if n.ends_with("grass") || n.ends_with("fern") || n.contains("flower") || n.ends_with("_sapling") || n == "minecraft:snow" {
        (REPLACEABLE, 0)
    } else {
        (SOLID | FULL_CUBE | SOLID_BLOCK, 0xff)
    }
}

/// Flags of any state (not cached: for templates and the like).
pub fn flags_of_state(s: &BlockState) -> (u16, u8) {
    TABLE.get().and_then(|t| t.info.get(&state_key(s)).copied()).unwrap_or_else(|| guess(s))
}

/// Flags and tags of the palette's states, cached by id.
#[derive(Default)]
pub struct Blocks {
    flags: Vec<Option<(u16, u8)>>,
    tags: HashMap<String, HashSet<String>>,
}

impl Blocks {
    pub fn flags(&mut self, palette: &Palette, id: u16) -> (u16, u8) {
        let i = id as usize;
        if let Some(Some(f)) = self.flags.get(i) {
            return *f;
        }
        let s = palette.get(id);
        let f = TABLE.get().and_then(|t| t.info.get(&state_key(&s)).copied()).unwrap_or_else(|| guess(&s));
        if self.flags.len() <= i {
            self.flags.resize(i + 1, None);
        }
        self.flags[i] = Some(f);
        f
    }

    /// The block names of a block tag ("minecraft:logs" or "#minecraft:logs").
    pub fn tag(&mut self, registry: &Registry, tag: &str) -> &HashSet<String> {
        let key = full_id(tag);
        if !self.tags.contains_key(&key) {
            let mut set: HashSet<String> = registry.tag("block", &key).into_iter().collect();
            if set.is_empty() {
                set = known_tag(&key);
            }
            self.tags.insert(key.clone(), set);
        }
        &self.tags[&key]
    }

    pub fn has_tag(&mut self, registry: &Registry, name: &str, tag: &str) -> bool {
        self.tag(registry, tag).contains(name)
    }
}
