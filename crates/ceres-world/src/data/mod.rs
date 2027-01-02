//! Vanilla data from bedrock-data, loaded once. Static packets are encoded at boot and reused for
//! every player.

use crate::mods::{ModItem, Mods};
use ceres_codec::{FastMap, FastSet};
use ceres_codec::binary::{R, Res, W};
use ceres_codec::nbt::{self, Flavor, Tag};
use ceres_protocol::{id, packet};
use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

mod biomes;
mod blocks;
mod creative;
pub mod recipes;
mod mining;
pub use mining::{BreakInfo, Tool, ToolInfo};
mod shape;
pub use shape::is_power_source;
mod upgrade;
mod versions;
mod voxel_shapes;

use biomes::*;
pub use biomes::BiomeInfo;
pub use blocks::BlockStateInfo;
use creative::*;
pub use creative::{CreativeEntry, extra_data};
pub use recipes::{Ingredient, Recipe, Smithing, no_recipes};
use recipes::*;
use voxel_shapes::*;

#[derive(Clone, Debug)]
pub struct ItemInfo {
    pub name: String,
    pub id: i16,
    pub max_stack: u8,
    pub block_runtime_id: i32,
}

pub struct GameData {
    /// state key (see nbt::state_key) -> hashed network runtime id
    pub block_ids: HashMap<String, i32>,
    /// network id -> BlockStateInfo (name + states compound)
    pub block_states: FastMap<i32, BlockStateInfo>,
    /// "minecraft:stone" -> first/default block runtime id
    pub default_blocks: HashMap<String, i32>,
    /// network id -> little-endian NBT {name, states, version} as stored in worlds
    pub state_nbt: FastMap<i32, std::sync::Arc<[u8]>>,
    pub air_id: i32,
    /// grass, flowers and the like: left out of chunks seen from afar when a player asks
    pub small_plants: FastSet<i32>,
    /// what stands for a block nobody knows: never the "update!" block, which shows as an error
    pub fallback_id: i32,
    upgrader: upgrade::Upgrader,
    /// protocol -> the ids of the blocks it knows by another id
    client_blocks: HashMap<u32, std::sync::Arc<ceres_protocol::compat::BlockIds>>,
    /// saved state -> block, for the ones already seen
    known_states: std::sync::RwLock<HashMap<Vec<u8>, i32>>,
    unknown_blocks: std::sync::Mutex<Vec<String>>,
    pub items_by_name: HashMap<String, ItemInfo>,
    pub items_by_id: FastMap<i16, ItemInfo>,
    /// 0-based creative item net id -> item details
    pub creative_items: Vec<CreativeEntry>,
    /// block runtime id -> matching creative item (for BlockPickRequest and survival drops)
    pub block_to_item: FastMap<i32, CreativeEntry>,
    pub block_definitions: Vec<u8>,
    pub block_definition_count: u32,
    pub item_registry: Vec<u8>,
    pub actor_identifiers: Vec<u8>,
    pub biome_definitions: Vec<u8>,
    /// biome id -> name, tags, temperature
    pub biomes: HashMap<i32, BiomeInfo>,
    pub voxel_shapes: Vec<u8>,
    pub jigsaw_structures: Vec<u8>,
    pub creative_content: Vec<u8>,
    /// CraftingData packet (every recipe the client may show)
    pub crafting_data: Vec<u8>,
    /// recipe network id -> recipe, to check crafts
    pub recipes: HashMap<i32, Recipe>,
    pub item_tags: HashMap<String, std::collections::HashSet<String>>,
    /// smelting recipes: (furnace kind, input) -> outputs
    pub smelting: recipes::Smelting,
    /// brewing stand recipes
    pub brewing: recipes::Brewing,
    /// block name -> hardness, right tool and needed tier
    pub break_info: HashMap<String, BreakInfo>,
    pub creative_item_count: usize,
}

fn load_gz_nbt(path: &Path) -> Res<Tag> {
    let raw = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut data = Vec::new();
    if raw.starts_with(&[0x1f, 0x8b]) {
        flate2::read::GzDecoder::new(&raw[..]).read_to_end(&mut data).map_err(|e| e.to_string())?;
    } else if raw.first() == Some(&0x78) {
        flate2::read::ZlibDecoder::new(&raw[..]).read_to_end(&mut data).map_err(|e| e.to_string())?;
    } else {
        data = raw;
    }
    Ok(nbt::read_root(&mut R::new(&data), Flavor::BigEndian)?.1)
}

/// Appends the blocks newer than the main palette (what older clients see: `versions`).
fn add_new_blocks(palette: &mut Tag, path: &Path) -> Res<()> {
    let Tag::Compound(mut new) = load_gz_nbt(path)? else { return Ok(()) };
    let Tag::Compound(fields) = palette else { return Ok(()) };
    let Some((_, Tag::List(_, list))) = fields.iter_mut().find(|(k, _)| k == "blocks") else { return Ok(()) };
    if let Some((_, Tag::List(_, blocks))) = new.iter_mut().find(|(k, _)| k == "blocks") {
        for mut b in blocks.drain(..) {
            let id = versions::state_hash(b.get("name").and_then(|n| n.as_str()).unwrap_or(""), b.get("states").unwrap_or(&Tag::empty_compound()));
            b.set("network_id", Tag::Int(id));
            list.push(b);
        }
    }
    Ok(())
}

/// Appends the states of the mod blocks to the vanilla palette.
fn add_mod_blocks(palette: &mut Tag, mods: &Mods) {
    let Tag::Compound(fields) = palette else { return };
    let Some((_, Tag::List(_, list))) = fields.iter_mut().find(|(k, _)| k == "blocks") else { return };
    let version = list.first().and_then(|b| b.get("version").cloned()).unwrap_or(Tag::Int(0));
    for b in &mods.blocks {
        for states in b.states() {
            list.push(Tag::Compound(vec![
                ("name".into(), Tag::String(b.id.clone())),
                ("network_id".into(), Tag::Int(b.state_id(&states))),
                ("states".into(), states),
                ("version".into(), version.clone()),
            ]));
        }
    }
}

/// In a world of 1.20.10 the client does not have the items that came later and drops them from the
/// inventory without a word, unless they come described, like the ones of a mod. The game already
/// describes most of the ones a fight uses (wind charge, spears); the mace it does not.
fn newer_items() -> Vec<ModItem> {
    vec![ModItem {
        id: "minecraft:mace".into(),
        name: "item.mace.name".into(),
        texture: "minecraft:mace".into(),
        stack: 1,
        damage: Some(5.0),
        durability: Some(500),
        hand: true,
        category: "equipment".into(),
        ..Default::default()
    }]
}

fn infer_max_stack(name: &str, comp: Option<&Tag>) -> u8 {
    if let Some(c) = comp {
        if let Some(m) = c
            .get("components")
            .and_then(|t| t.get("item_properties"))
            .and_then(|t| t.get("max_stack_size"))
            .and_then(|t| t.as_i64())
        {
            return (m as u8).clamp(1, 64);
        }
    }
    let short = name.strip_prefix("minecraft:").unwrap_or(name);
    if short.ends_with("_sword")
        || short.ends_with("_pickaxe")
        || short.ends_with("_axe")
        || short.ends_with("_shovel")
        || short.ends_with("_hoe")
        || short.ends_with("_helmet")
        || short.ends_with("_chestplate")
        || short.ends_with("_leggings")
        || short.ends_with("_boots")
        || short.ends_with("_boat")
        || short.ends_with("_raft")
        || short.ends_with("_minecart")
        || short.ends_with("_horse_armor")
        || short.ends_with("_shulker_box")
        || short.ends_with("_bed")
        || short.ends_with("_spear")
        || short.starts_with("music_disc_")
        || matches!(
            short,
            "bow"
                | "crossbow"
                | "trident"
                | "mace"
                | "shield"
                | "shears"
                | "flint_and_steel"
                | "fishing_rod"
                | "carrot_on_a_stick"
                | "warped_fungus_on_a_stick"
                | "elytra"
                | "totem_of_undying"
                | "spyglass"
                | "brush"
                | "goat_horn"
                | "potion"
                | "splash_potion"
                | "lingering_potion"
                | "water_bucket"
                | "lava_bucket"
                | "milk_bucket"
                | "powder_snow_bucket"
                | "axolotl_bucket"
                | "cod_bucket"
                | "salmon_bucket"
                | "pufferfish_bucket"
                | "tropical_fish_bucket"
                | "tadpole_bucket"
                | "saddle"
                | "writable_book"
                | "enchanted_book"
                | "mushroom_stew"
                | "rabbit_stew"
                | "beetroot_soup"
                | "suspicious_stew"
                | "bed"
                | "shulker_box"
                | "undyed_shulker_box"
                | "minecart"
                | "cake"
        )
    {
        1
    } else if short.ends_with("_sign")
        || short.ends_with("_hanging_sign")
        || short.ends_with("_banner")
        || matches!(
            short,
            "ender_pearl"
                | "snowball"
                | "egg"
                | "blue_egg"
                | "brown_egg"
                | "bucket"
                | "honey_bottle"
                | "armor_stand"
                | "written_book"
        )
    {
        16
    } else {
        64
    }
}

impl GameData {
    pub fn load(dir: &Path) -> Res<GameData> {
        GameData::load_with(dir, &Mods::default(), false)
    }

    /// The vanilla data plus the items, blocks, mobs and recipes of the mods.
    /// `old_world`: the client is told that the world is of 1.20.10 (see `newer_items`).
    pub fn load_with(dir: &Path, mods: &Mods, old_world: bool) -> Res<GameData> {
        // ---- block palette
        let mut palette = load_gz_nbt(&dir.join("block_palette.nbt"))?;
        add_new_blocks(&mut palette, &dir.join("block_palette_1.26.70.nbt"))?;
        add_mod_blocks(&mut palette, mods);
        let mut block_ids = HashMap::new();
        let mut block_states = FastMap::default();
        let mut default_blocks = HashMap::new();
        let mut state_nbt = FastMap::default();
        for b in palette.get("blocks").and_then(|t| t.as_list()).ok_or("block_palette: no blocks")? {
            let name = b.get("name").and_then(|t| t.as_str()).ok_or("block without name")?;
            let nid = b.get("network_id").and_then(|t| t.as_i64()).ok_or("block without network_id")? as i32;
            let st = b.get("states").cloned().unwrap_or_else(Tag::empty_compound);
            block_ids.insert(nbt::state_key(name, Some(&st)), nid);
            default_blocks.entry(name.to_string()).or_insert(nid);
            block_states.insert(nid, BlockStateInfo { name: name.to_string(), states: st.clone() });
            let disk = Tag::Compound(vec![
                ("name".into(), Tag::String(name.to_string())),
                ("states".into(), st),
                ("version".into(), b.get("version").cloned().unwrap_or(Tag::Int(0))),
            ]);
            let mut w = W::new();
            nbt::write_root(&mut w, "", &disk, Flavor::LittleEndian);
            state_nbt.insert(nid, std::sync::Arc::from(w.0));
        }
        const PLANTS: [&str; 27] = [
            "short_grass", "tall_grass", "fern", "large_fern", "short_dry_grass", "tall_dry_grass", "deadbush", "bush", "firefly_bush", "leaf_litter",
            "wildflowers", "pink_petals", "dandelion", "poppy", "blue_orchid", "allium", "azure_bluet", "oxeye_daisy", "cornflower",
            "lily_of_the_valley", "brown_mushroom", "red_mushroom", "sweet_berry_bush", "lilac", "rose_bush", "peony", "sunflower",
        ];
        let small = |name: &str| name.strip_prefix("minecraft:").is_some_and(|n| PLANTS.contains(&n) || n.ends_with("_tulip"));
        let small_plants = block_states.iter().filter(|(_, b)| small(&b.name)).map(|(id, _)| *id).collect();
        let air_id = *block_ids.get("minecraft:air").ok_or("no air in palette")?;
        let fallback_id = default_blocks.get("minecraft:stone").copied().unwrap_or(air_id);

        // ---- data-driven block definitions (sent inside StartGame)
        let defs = load_gz_nbt(&dir.join("block_definitions.nbt"))?;
        let mut bd = W::new();
        let mut block_definition_count = 0;
        for b in defs.get("blocks").and_then(|t| t.as_list()).unwrap_or(&[]) {
            let name = b.get("name").and_then(|t| t.as_str()).ok_or("definition without name")?;
            let props = b.get("properties").cloned().unwrap_or_else(Tag::empty_compound);
            bd.string(name);
            bd.bytes(&nbt::to_network(&props));
            block_definition_count += 1;
        }
        for b in &mods.blocks {
            bd.string(&b.id);
            bd.bytes(&nbt::to_network(&b.definition()));
            block_definition_count += 1;
        }

        // ---- items
        let items: serde_json::Value = serde_json::from_slice(
            &std::fs::read(dir.join("item_palette.json")).map_err(|e| format!("item_palette.json: {e}"))?,
        )
        .map_err(|e| e.to_string())?;
        let mut components = load_gz_nbt(&dir.join("item_components.nbt")).unwrap_or_else(|_| Tag::empty_compound());
        let empty = nbt::to_network(&Tag::empty_compound());
        let mut list = items["items"].as_array().ok_or("item_palette.json: no items")?.clone();
        for it in &mods.items {
            list.push(serde_json::json!({"name": it.id, "id": it.net_id, "component_based": true, "version": 1}));
            components.set(&it.id, it.components());
        }
        for b in &mods.blocks {
            list.push(serde_json::json!({"name": b.id, "id": b.item_id(), "component_based": false, "version": 2}));
        }
        for mut it in newer_items().into_iter().filter(|_| old_world) {
            if let Some(known) = list.iter_mut().find(|x| x["name"] == it.id) {
                it.net_id = known["id"].as_i64().unwrap_or(0) as i16;
                (known["component_based"], known["version"]) = (true.into(), 1.into());
                components.set(&it.id, it.components());
            }
        }
        let mut items_by_name = HashMap::with_capacity(list.len());
        let mut items_by_id = FastMap::default();
        let item_registry = packet(id::ITEM_REGISTRY, |w| {
            w.uvarint(list.len() as u32);
            for it in &list {
                let name = it["name"].as_str().unwrap_or("");
                let iid = it["id"].as_i64().unwrap_or(0) as i16;
                w.string(name);
                w.i16_le(iid);
                w.bool(it["component_based"].as_bool().unwrap_or(false));
                w.varint(it["version"].as_i64().unwrap_or(0) as i32);
                let comp = components.get(name);
                match comp {
                    Some(c) => w.bytes(&nbt::to_network(c)),
                    None => w.bytes(&empty),
                }
                let max_stack = infer_max_stack(name, comp);
                let block_runtime_id = default_blocks.get(name).copied().unwrap_or(0);
                let info = ItemInfo { name: name.to_string(), id: iid, max_stack, block_runtime_id };
                items_by_name.insert(name.to_string(), info.clone());
                items_by_id.insert(iid, info);
            }
        });

        // ---- creative inventory
        let item_ids: HashMap<String, i32> =
            list.iter().filter_map(|it| Some((it["name"].as_str()?.to_string(), it["id"].as_i64()? as i32))).collect();
        // (category, name, block): the mods go to the end of their creative tab
        let mod_creative: Vec<(i32, &str, i32)> = mods
            .blocks
            .iter()
            .map(|b| (crate::mods::category_number(&b.category), b.id.as_str(), default_blocks.get(&b.id).copied().unwrap_or(0)))
            .chain(mods.items.iter().map(|i| (crate::mods::category_number(&i.category), i.id.as_str(), 0)))
            .collect();
        let (creative_content, creative_items) = encode_creative(&dir.join("creative_items.json"), &item_ids, &mod_creative)?;
        let creative_item_count = creative_items.len();

        let mut block_to_item: FastMap<i32, CreativeEntry> = FastMap::default();
        for ce in &creative_items {
            if ce.block_runtime_id != 0 {
                block_to_item.entry(ce.block_runtime_id).or_insert_with(|| ce.clone());
                // Also refine items_by_name block_runtime_id with the canonical creative state!
                if let Some(info) = items_by_name.get_mut(&ce.name) {
                    if info.block_runtime_id == 0 || ce.meta == 0 {
                        info.block_runtime_id = ce.block_runtime_id;
                        if let Some(by_id) = items_by_id.get_mut(&info.id) {
                            by_id.block_runtime_id = ce.block_runtime_id;
                        }
                    }
                }
            }
        }
        // Map oriented block states (e.g. rotated stairs, slabs) back to their base block's item!
        for (&bid, binfo) in &block_states {
            if bid == air_id || block_to_item.contains_key(&bid) {
                continue;
            }
            let base_name = if binfo.name.ends_with("_wall_sign") {
                binfo.name.replace("_wall_sign", "_sign")
            } else if binfo.name.ends_with("_standing_sign") {
                binfo.name.replace("_standing_sign", "_sign")
            } else if binfo.name.contains("_double_slab") {
                binfo.name.replace("_double_slab", "_slab")
            } else {
                binfo.name.clone()
            };
            if let Some(&def_bid) = default_blocks.get(&base_name) {
                if let Some(ce) = block_to_item.get(&def_bid).cloned() {
                    block_to_item.insert(bid, ce);
                    continue;
                }
            }
            if let Some(info) = items_by_name.get(&base_name) {
                block_to_item.insert(
                    bid,
                    CreativeEntry {
                        name: info.name.clone(),
                        id: info.id,
                        meta: 0,
                        block_runtime_id: info.block_runtime_id,
                        extra: extra_data(None),
                    },
                );
            }
        }

        // ---- crafting
        let crafting = load_recipes(dir, &items_by_name, mods)?;

        // ---- actor identifiers
        let mut actors = load_gz_nbt(&dir.join("entity_identifiers.nbt"))?;
        if let Tag::Compound(fields) = &mut actors {
            if let Some((_, Tag::List(_, list))) = fields.iter_mut().find(|(k, _)| k == "idlist") {
                let first = list.iter().filter_map(|e| e.get("rid")?.as_i64()).max().unwrap_or(0) as i32 + 1;
                list.extend(mods.entities.iter().enumerate().map(|(i, e)| e.identifier(first + i as i32)));
            }
        }
        let actor_identifiers = packet(id::AVAILABLE_ACTOR_IDENTIFIERS, |w| w.bytes(&nbt::to_network(&actors)));

        // ---- biomes
        let biome_root = load_gz_nbt(&dir.join("biome_definitions.nbt"))?;
        let biome_definitions = encode_biomes(&biome_root)?;
        let biomes = biome_infos(&biome_root, &biome_numbers(dir));

        // ---- voxel shapes
        let voxel_shapes = encode_voxel_shapes(&dir.join("voxel_shapes.json"))?;

        // ---- jigsaw structures (empty)
        let empty_list = || Tag::List(10, Vec::new());
        let jigsaw = Tag::Compound(vec![
            ("processors".into(), empty_list()),
            ("template_pools".into(), empty_list()),
            ("jigsaws".into(), empty_list()),
            ("structure_sets".into(), empty_list()),
        ]);
        let jigsaw_structures = packet(id::JIGSAW_STRUCTURE_DATA, |w| w.bytes(&nbt::to_network(&jigsaw)));

        Ok(GameData {
            crafting_data: crafting.packet,
            recipes: crafting.recipes,
            item_tags: crafting.item_tags,
            smelting: crafting.smelting,
            brewing: crafting.brewing,
            break_info: mining::load_break_info(dir, mods)?,
            block_ids,
            client_blocks: versions::load(&dir.join("block_versions.json"), &block_states)?,
            block_states,
            default_blocks,
            state_nbt,
            air_id,
            fallback_id,
            upgrader: upgrade::Upgrader::load(&dir.join("block_upgrade"))?,
            known_states: Default::default(),
            unknown_blocks: Default::default(),
            items_by_name,
            items_by_id,
            creative_items,
            block_to_item,
            block_definitions: bd.0,
            block_definition_count,
            item_registry,
            actor_identifiers,
            biome_definitions,
            biomes,
            voxel_shapes,
            jigsaw_structures,
            creative_content,
            creative_item_count,
            small_plants,
        })
    }

    /// The block a saved state is today: the exact one, whatever version saved it, or the closest.
    pub fn lookup_block(&self, state: &Tag) -> i32 {
        let key = nbt::to_le(state);
        if let Some(id) = self.known_states.read().unwrap().get(&key) {
            return *id;
        }
        let id = self.resolve_block(state);
        self.known_states.write().unwrap().insert(key, id);
        id
    }

    fn resolve_block(&self, state: &Tag) -> i32 {
        let (name, states) = self.upgrader.upgrade(state).unwrap_or_default();
        let mut states = Tag::Compound(states);
        if let Some(id) = self.block_ids.get(&nbt::state_key(&name, Some(&states))) {
            return *id;
        }
        let same = self.states_of(&name);
        // saved by a newer version, with a state only it has
        if let (Some(known), Tag::Compound(s)) = (same.first().map(|id| &self.block_states[id].states), &mut states) {
            s.retain(|(k, _)| known.get(k).is_some());
        }
        if let Some(id) = self.block_ids.get(&nbt::state_key(&name, Some(&states))) {
            return *id;
        }
        // the same block with the most states in common
        let common = |id: &i32| versions::common(&self.block_states[id].states, &states);
        let best = same.iter().copied().max_by_key(|id| (common(id), Some(id) == self.default_blocks.get(&name).as_ref().map(|i| *i)));
        let (id, now) = match best {
            Some(id) => (id, "the closest state is used"),
            None => (self.fallback_id, "stone is used"),
        };
        self.unknown_blocks.lock().unwrap().push(format!("{} -> {now}", nbt::state_key(&name, Some(&states))));
        id
    }

    /// The ids a client on `protocol` knows some blocks by.
    pub fn client_blocks(&self, protocol: u32) -> &std::sync::Arc<ceres_protocol::compat::BlockIds> {
        &self.client_blocks[&protocol]
    }

    /// Whether a saved block still needs the states its neighbours give it: they are missing (saved
    /// before they existed) or all say it stands alone, as other servers write them.
    pub(crate) fn lacks_shape(&self, saved: &Tag, id: i32) -> bool {
        if !self.has_shape(id) {
            return false;
        }
        let now = self.block_states[&id].states.as_compound().unwrap_or(&[]);
        let missing = now.iter().any(|(k, _)| saved.get("states").and_then(|s| s.get(k)).is_none());
        missing || now.iter().filter(|(k, _)| shape::from_neighbours(k)).all(|(_, v)| v.as_str() == Some("none") || v.as_i64() == Some(0))
    }

    fn states_of(&self, name: &str) -> Vec<i32> {
        self.block_states.iter().filter(|(_, b)| b.name == name).map(|(id, _)| *id).collect()
    }

    /// Saved blocks no table knows, since the last call (each once).
    pub fn take_unknown_blocks(&self) -> Vec<String> {
        std::mem::take(&mut self.unknown_blocks.lock().unwrap())
    }

    /// The block of a numeric id and meta (worlds from before 1.2.13).
    pub(crate) fn legacy_block(&self, id: u8, meta: u8) -> i32 {
        if id == 0 {
            return self.air_id;
        }
        self.upgrader.legacy(id, meta).map_or(self.fallback_id, |s| self.lookup_block(&s))
    }

    pub fn max_stack(&self, item_id: i16) -> u8 {
        self.items_by_id.get(&item_id).map(|i| i.max_stack).unwrap_or(64)
    }

    /// Resolves an item name ("diamond_sword" or "minecraft:diamond_sword") to ItemInfo.
    pub fn find_item(&self, query: &str) -> Option<&ItemInfo> {
        let q = query.to_ascii_lowercase();
        let full = if q.contains(':') { q } else { format!("minecraft:{q}") };
        self.items_by_name.get(&full)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (described, version, size of the description) of an item in the registry.
    fn entry(gd: &GameData, name: &str) -> (bool, i32, usize) {
        let b = &gd.item_registry;
        let mut key = vec![name.len() as u8];
        key.extend(name.as_bytes());
        let at = b.windows(key.len()).position(|w| w == key).expect("in the registry") + key.len();
        let mut r = R::new(&b[at..]);
        r.take(2).unwrap();
        let (described, version, left) = (r.bool().unwrap(), r.varint().unwrap(), r.remaining());
        nbt::read_root(&mut r, Flavor::Network).unwrap();
        (described, version, left - r.remaining())
    }

    #[test]
    fn the_mace_comes_described_in_old_worlds() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let now = GameData::load(&dir).unwrap();
        let old = GameData::load_with(&dir, &Mods::default(), true).unwrap();
        assert_eq!(entry(&now, "minecraft:mace"), (false, 2, 3));
        let (described, version, size) = entry(&old, "minecraft:mace");
        assert!(described && version == 1 && size > 200);
        assert_eq!(entry(&now, "minecraft:wind_charge"), entry(&old, "minecraft:wind_charge"));
        assert_eq!((old.max_stack(322), old.find_item("mace").map(|i| i.id)), (1, now.find_item("mace").map(|i| i.id)));
    }
}
