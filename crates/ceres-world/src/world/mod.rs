//! Vanilla (LevelDB) worlds, several loaded at once, plus flat/void world creation, safe spawn,
//! block entities (0x31) and level.dat persistence.

use crate::data::GameData;
use ceres_codec::binary::{R, Res, W};
use ceres_codec::nbt::{self, Flavor, Tag};
use ceres_protocol as protocol;
use ceres_protocol::compat::BlockIds;
use rusty_leveldb::{CompressorList, DB, Options, WriteBatch};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;

mod chunk;
mod column;
pub mod generator;
pub mod java_gen;
mod leveldb;
mod manager;
mod palette;

pub use generator::Generator;
pub use manager::{WorldManager, valid_folder};

use chunk::*;
use column::*;
use leveldb::*;
use palette::*;

const MIN_SUBCHUNK: i32 = -4;
const MAX_SUBCHUNK: i32 = 19;
const SUBCHUNK_COUNT: usize = (MAX_SUBCHUNK - MIN_SUBCHUNK + 1) as usize;
pub const MIN_Y: i32 = MIN_SUBCHUNK * 16;
pub const MAX_Y: i32 = MAX_SUBCHUNK * 16 + 15;

const TAG_DATA_3D: u8 = 0x2b;
const TAG_VERSION: u8 = 0x2c;
const TAG_SUBCHUNK: u8 = 0x2f;
const TAG_BLOCK_ENTITIES: u8 = 0x31;
const TAG_ENTITIES: u8 = 0x32;
const TAG_FINALIZATION: u8 = 0x36;
const TAG_VERSION_OLD: u8 = 0x76;
/// ChunkVersion::v1_21_120, what PocketMine-MP and vanilla currently write
const CHUNK_VERSION: u8 = 42;
const LEVEL_DAT_VERSION: i32 = 10;

const BIOME_PLAINS: i32 = 1;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Weather {
    Clear,
    Rain,
    Thunder,
}

impl GameData {
    /// Palette entry for a network id (unknown ids become the fallback block).
    pub(crate) fn entry(&self, id: i32) -> PaletteEntry {
        match self.state_nbt.get(&id) {
            Some(disk) => PaletteEntry { id, disk: disk.clone(), shapeless: false },
            None => PaletteEntry { id: self.fallback_id, disk: self.state_nbt[&self.fallback_id].clone(), shapeless: false },
        }
    }
}

pub struct World {
    pub dir: PathBuf,
    pub folder: String,
    pub display_name: String,
    pub spawn: [i32; 3],
    pub time: i64,
    pub do_daylight_cycle: bool,
    pub weather: Weather,
    pub weather_ticks: u32,
    pub flat: bool,
    pub void_world: bool,
    level_dat_version: i32,
    level_dat: Tag,
    level_dat_dirty: bool,
    /// None once the world was unloaded (its place in the list stays, empty, to be used again)
    db: Option<DB>,
    /// false: changes stay in memory and `reset` throws them away (match maps)
    pub autosave: bool,
    columns: HashMap<(i32, i32), Column>,
    /// compressed LevelChunk batch per chunk and protocol
    cache: HashMap<(i32, i32), HashMap<(u32, bool), Rc<Vec<u8>>>>,
    /// for flat worlds: what an ungenerated chunk looks like
    flat_template: Option<Column>,
    /// what chunks that are not on disk yet look like
    pub generator: Generator,
    /// the Java generator's dimension and workers (made when first needed)
    java: Option<java_gen::JavaGen>,
    /// fluids in chunks just generated that must start flowing (springs); the server drains it
    pub fluid_ticks: Vec<[i32; 3]>,
    /// chunks players see in this world, instead of what the server says
    pub view_distance: Option<i32>,
    /// server tick, set by the server, for `changes`
    pub now: u64,
    /// last blocks changed
    changes: std::collections::VecDeque<(u64, [i32; 3])>,
    /// tick of the newest change that no longer fit in `changes`
    changes_forgotten: u64,
}

impl World {
    pub fn open(dir: &Path) -> Res<World> {
        let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let raw = std::fs::read(dir.join("level.dat")).map_err(|e| format!("level.dat: {e}"))?;
        if raw.len() < 8 {
            return Err("level.dat too short".into());
        }
        let level_dat_version = i32::from_le_bytes(raw[..4].try_into().unwrap());
        let (_, ld) = nbt::read_root(&mut R::new(&raw[8..]), Flavor::LittleEndian)?;
        let geti = |k: &str| ld.get(k).and_then(|t| t.as_i64());
        let spawn = [
            geti("SpawnX").unwrap_or(0) as i32,
            geti("SpawnY").unwrap_or(64) as i32,
            geti("SpawnZ").unwrap_or(0) as i32,
        ];
        let display_name = ld.get("LevelName").and_then(|t| t.as_str()).unwrap_or(&folder).to_string();
        let gen_name = ld.get("generatorName").and_then(|t| t.as_str()).unwrap_or("");
        let void_world = gen_name.eq_ignore_ascii_case("void");
        let flat = !void_world && (geti("Generator") == Some(2) || gen_name.eq_ignore_ascii_case("flat"));
        let do_daylight_cycle = geti("dodaylightcycle").map(|v| v != 0).unwrap_or(true);
        let generator = Generator::from_level_dat(&ld);
        let db = DB::open(dir.join("db"), bedrock_options()).map_err(|e| format!("leveldb {}: {e}", dir.display()))?;
        Ok(World {
            dir: dir.to_path_buf(),
            folder,
            display_name,
            spawn,
            time: geti("Time").unwrap_or(0),
            do_daylight_cycle,
            weather: Weather::Clear,
            weather_ticks: 0,
            flat,
            void_world,
            view_distance: None,
            level_dat_version,
            level_dat: ld,
            level_dat_dirty: false,
            db: Some(db),
            autosave: true,
            columns: HashMap::new(),
            cache: HashMap::new(),
            flat_template: None,
            generator,
            java: None,
            fluid_ticks: Vec::new(),
            now: 0,
            changes: Default::default(),
            changes_forgotten: 0,
        })
    }

    /// Creates a brand-new world on disk with `level.dat` (and, for void worlds, a small platform
    /// to stand on). `generator`: `None` = void, `Flat` = layers, `Normal` = noise terrain.
    pub fn create(dir: &Path, name: &str, generator: &Generator, gd: &GameData) -> Res<World> {
        std::fs::create_dir_all(dir.join("db")).map_err(|e| format!("mkdir {}: {e}", dir.display()))?;
        let void_world = matches!(generator, Generator::None);
        let spawn = match generator {
            Generator::None => [0, 65, 0],
            Generator::Java { dimension, seed } => java_gen::JavaGen::new(dimension, *seed, gd)?.find_spawn(gd),
            _ => generator.spawn_hint(gd),
        };
        let mut fields = vec![
            ("LevelName".into(), Tag::String(name.to_string())),
            ("SpawnX".into(), Tag::Int(spawn[0])),
            ("SpawnY".into(), Tag::Int(spawn[1])),
            ("SpawnZ".into(), Tag::Int(spawn[2])),
            ("Time".into(), Tag::Long(1000)),
            ("dodaylightcycle".into(), Tag::Byte(1)),
            ("StorageVersion".into(), Tag::Int(LEVEL_DAT_VERSION)),
        ];
        match generator {
            Generator::Java { dimension, seed } => {
                fields.push(("Generator".into(), Tag::Int(1)));
                fields.push(("generatorName".into(), Tag::String("occator_java".into())));
                fields.push(("OccatorDimension".into(), Tag::String(dimension.clone())));
                fields.push(("RandomSeed".into(), Tag::Long(*seed)));
            }
            Generator::Normal { seed } => {
                fields.push(("Generator".into(), Tag::Int(1)));
                fields.push(("generatorName".into(), Tag::String("occator_normal".into())));
                fields.push(("RandomSeed".into(), Tag::Long(*seed)));
            }
            Generator::Flat { layers, biome, .. } => {
                fields.push(("Generator".into(), Tag::Int(2)));
                fields.push(("generatorName".into(), Tag::String("flat".into())));
                fields.push(("FlatWorldLayers".into(), Tag::String(generator::flat_layers_json(layers, *biome))));
            }
            _ => {
                fields.push(("Generator".into(), Tag::Int(2)));
                fields.push(("generatorName".into(), Tag::String("void".into())));
            }
        }
        write_level_dat_file(&dir.join("level.dat"), LEVEL_DAT_VERSION, &Tag::Compound(fields))?;
        let mut w = World::open(dir)?;
        if void_world {
            // Single bedrock platform at (0, 64, 0) so players don't fall into the void immediately
            let stone = gd.default_block("minecraft:stone").unwrap_or(gd.fallback_id);
            for dx in -2..=2 {
                for dz in -2..=2 {
                    w.set_block([dx, 64, dz], stone, gd);
                }
            }
        }
        w.save(gd)?;
        Ok(w)
    }

    /// Reads every chunk saved in this world: each saved block, the block it is shown as (name and
    /// states) and how many there are; and the chunks that cannot be read.
    pub fn census(&mut self, gd: &GameData) -> Res<(std::collections::BTreeMap<(String, String), usize>, Vec<String>)> {
        use rusty_leveldb::LdbIterator;
        let mut blocks = std::collections::BTreeMap::new();
        let mut errors = Vec::new();
        let Some(db) = &mut self.db else { return Err("the world is closed".into()) };
        let mut it = db.new_iter().map_err(|e| e.to_string())?;
        while let Some((k, v)) = it.next() {
            // x, z, (dimension), tag, y
            if !matches!(k.len(), 10 | 14) || k[k.len() - 2] != TAG_SUBCHUNK {
                if matches!(k.len(), 9 | 13) && k[k.len() - 1] == 0x30 {
                    errors.push("chunk saved before 1.0: not read".into());
                }
                continue;
            }
            let sub = match column::SubChunk::read_disk(&v, gd) {
                Ok(Some(s)) => s,
                Ok(None) => continue,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            for l in &sub.layers {
                for (e, n) in l.census() {
                    let (_, t) = nbt::read_root(&mut R::new(&e.disk), Flavor::LittleEndian)?;
                    let mut saved = nbt::state_key(t.get("name").and_then(|n| n.as_str()).unwrap_or("?"), t.get("states"));
                    if let Some(v) = t.get("val").and_then(|v| v.as_i64()) {
                        saved += &format!("|val={v}");
                    }
                    let b = &gd.block_states[&e.id];
                    *blocks.entry((saved, nbt::state_key(&b.name, Some(&b.states)))).or_insert(0) += n;
                }
            }
        }
        Ok((blocks, errors))
    }

    pub fn mark_level_dat_dirty(&mut self) {
        self.level_dat_dirty = true;
    }

    pub fn save_level_dat(&mut self) -> Res<()> {
        if self.db.is_none() || !self.autosave {
            return Ok(());
        }
        self.level_dat.set("SpawnX", Tag::Int(self.spawn[0]));
        self.level_dat.set("SpawnY", Tag::Int(self.spawn[1]));
        self.level_dat.set("SpawnZ", Tag::Int(self.spawn[2]));
        self.level_dat.set("Time", Tag::Long(self.time));
        self.level_dat.set("dodaylightcycle", Tag::Byte(self.do_daylight_cycle as i8));
        write_level_dat_file(&self.dir.join("level.dat"), self.level_dat_version, &self.level_dat)?;
        self.level_dat_dirty = false;
        Ok(())
    }

    /// Finds a safe feet Y near `self.spawn` (standing on solid ground with 2 non-solid blocks for body/head).
    pub fn safe_spawn(&mut self, gd: &GameData) -> [i32; 3] {
        let [sx, mut sy, sz] = self.spawn;
        if !(MIN_Y + 1..=MAX_Y - 2).contains(&sy) {
            sy = 100;
        }
        let clear_at = |w: &mut World, y: i32| {
            !gd.is_solid(w.get_block([sx, y, sz], gd)) && !gd.is_solid(w.get_block([sx, y + 1, sz], gd))
        };
        if gd.is_solid(self.get_block([sx, sy - 1, sz], gd)) && clear_at(self, sy) {
            return [sx, sy, sz];
        }
        // Scan down from top of world for the highest solid block with headroom
        for y in (MIN_Y + 1..=MAX_Y - 2).rev() {
            if gd.is_solid(self.get_block([sx, y - 1, sz], gd)) && clear_at(self, y) {
                return [sx, y, sz];
            }
        }
        [sx, sy, sz]
    }

    /// Positions of the block entities in the loaded chunks that match `pred`.
    pub fn find_block_entities(&self, pred: impl Fn(&ceres_codec::nbt::Tag) -> bool) -> Vec<[i32; 3]> {
        self.columns.values().flat_map(|c| c.block_entities.iter()).filter(|(_, t)| pred(t)).map(|(p, _)| *p).collect()
    }

    /// The block entities of the loaded chunks.
    pub fn block_entities(&self) -> impl Iterator<Item = (&[i32; 3], &ceres_codec::nbt::Tag)> {
        self.columns.values().flat_map(|c| c.block_entities.iter())
    }

    /// Positions of the block entities with this id in the loaded chunks.
    pub fn block_entities_with_id(&self, id: &str) -> Vec<[i32; 3]> {
        self.columns
            .values()
            .flat_map(|c| c.block_entities.iter())
            .filter(|(_, t)| t.get("id").and_then(|v| v.as_str()) == Some(id))
            .map(|(p, _)| *p)
            .collect()
    }

    /// True if the column holding `pos` is in memory (it will not be loaded from disk).
    pub fn is_loaded(&self, pos: [i32; 3]) -> bool {
        self.columns.contains_key(&(pos[0] >> 4, pos[2] >> 4))
    }

    pub fn loaded_chunk_count(&self) -> usize {
        self.columns.len()
    }

    /// The column at chunk x/z, loading it (or making it from the flat template) if needed.
    fn column(&mut self, x: i32, z: i32, gd: &GameData) -> &mut Column {
        if !self.columns.contains_key(&(x, z)) {
            let col = match self.load_column(x, z, gd) {
                Ok(Some(c)) => c,
                Ok(None) => self.missing_column(x, z, gd),
                Err(e) => {
                    eprintln!("[World {}] chunk {x},{z} is corrupted: {e}", self.folder);
                    self.missing_column(x, z, gd)
                }
            };
            self.columns.insert((x, z), col);
        }
        self.columns.get_mut(&(x, z)).unwrap()
    }

    fn load_column(&mut self, x: i32, z: i32, gd: &GameData) -> Res<Option<Column>> {
        match self.db.as_mut() {
            Some(db) => Column::load(db, x, z, gd),
            None => Ok(None),
        }
    }

    pub fn is_open(&self) -> bool {
        self.db.is_some()
    }

    /// Forgets every change since the last save: the world is again what is on disk.
    pub fn reset(&mut self) {
        self.columns.clear();
        self.cache.clear();
        self.fluid_ticks.clear();
    }

    /// Closes the files (saving first when `autosave` is on). What is left is an empty void world
    /// with no name.
    pub fn close(&mut self, gd: &GameData) -> Res<()> {
        let saved = self.save(gd).and_then(|_| self.save_level_dat());
        self.reset();
        self.java = None;
        self.db = None;
        self.generator = Generator::None;
        self.flat_template = None;
        self.void_world = true;
        self.flat = false;
        self.do_daylight_cycle = false;
        self.weather = Weather::Clear;
        self.folder.clear();
        saved
    }

    fn missing_column(&mut self, x: i32, z: i32, gd: &GameData) -> Column {
        if let Some(j) = self.java_gen(gd) {
            // needed right now (a block read): made on this thread
            return j.generate_now(x, z, gd);
        }
        if let Some(mut c) = self.generator.generate(x, z, gd) {
            // flat chunks are cheap to make again: only changed ones are written
            if matches!(self.generator, Generator::Flat { .. }) {
                c.dirty = 0;
            }
            return c;
        }
        if self.flat && !self.void_world {
            if self.flat_template.is_none() {
                let (sx, sz) = (self.spawn[0] >> 4, self.spawn[2] >> 4);
                if let Ok(Some(mut c)) = self.load_column(sx, sz, gd) {
                    c.block_entities.clear();
                    c.entities_raw = None;
                    self.flat_template = Some(c);
                }
            }
            if let Some(t) = &self.flat_template {
                let mut c = t.clone();
                c.on_disk = false;
                c.dirty = 0;
                c.block_entities_dirty = false;
                return c;
            }
        }
        Column::empty()
    }

    fn java_gen(&mut self, gd: &GameData) -> Option<&mut java_gen::JavaGen> {
        let Generator::Java { dimension, seed } = &self.generator else { return None };
        if self.java.is_none() {
            match java_gen::JavaGen::new(dimension, *seed, gd) {
                Ok(j) => self.java = Some(j),
                Err(e) => {
                    eprintln!("[World {}] Java generator: {e}; new chunks stay empty", self.folder);
                    self.generator = Generator::None;
                    return None;
                }
            }
        }
        self.java.as_mut()
    }

    /// Whether chunk x/z can be sent now. A chunk the Java generator still has to make is asked
    /// for (made on its worker threads) and false is returned until it is done.
    pub fn chunk_ready(&mut self, x: i32, z: i32, gd: &GameData) -> bool {
        if self.columns.contains_key(&(x, z)) || !matches!(self.generator, Generator::Java { .. }) {
            return true;
        }
        if self.java.as_ref().is_some_and(|j| j.is_pending(x, z)) {
            return false;
        }
        if self.is_saved(x, z) {
            return true;
        }
        match self.java_gen(gd) {
            Some(j) => {
                j.request(x, z);
                false
            }
            None => true,
        }
    }

    /// Takes in the chunks the workers finished.
    pub fn poll_generated(&mut self, gd: &GameData) -> usize {
        let Some(j) = self.java.as_mut() else { return 0 };
        let done = j.take_done(gd);
        let n = done.len();
        for (key, col, ticks) in done {
            // a chunk made meanwhile on the main thread wins
            if let std::collections::hash_map::Entry::Vacant(v) = self.columns.entry(key) {
                v.insert(col);
                self.fluid_ticks.extend(ticks);
            }
        }
        n
    }

    /// The Bedrock dimension the client shows this world as: 0 overworld, 1 nether, 2 the end
    /// (worlds made by the Java generator from the nether or end dimension).
    pub fn bedrock_dimension(&self) -> u8 {
        match &self.generator {
            Generator::Java { dimension, .. } if dimension.ends_with("the_nether") => 1,
            Generator::Java { dimension, .. } if dimension.ends_with("the_end") => 2,
            _ => 0,
        }
    }

    /// Ready-to-send batch payload (compression prefix included) for one chunk, for a client on
    /// `protocol`. `bare`: without grass, flowers and the like, for chunks seen from afar.
    pub fn chunk_batch(&mut self, x: i32, z: i32, gd: &GameData, protocol: u32, bare: bool) -> Rc<Vec<u8>> {
        if let Some(b) = self.cache.get(&(x, z)).and_then(|c| c.get(&(protocol, bare))) {
            return b.clone();
        }
        self.shape_chunk(x, z, gd);
        let dim = self.bedrock_dimension();
        let (first, sections) = dimension_sections(dim);
        let ids = gd.client_blocks(protocol);
        let (count, payload) = self.column(x, z, gd).network_payload_range(gd, ids, first, sections, bare);
        let mut pk = protocol::level_chunk(x, z, dim as i32, count, &payload);
        if let Some(other) = protocol::compat::layout(protocol, &pk) {
            pk = other;
        }
        let batch = Rc::new(protocol::encode_batch(&[pk], true));
        self.cache.entry((x, z)).or_default().insert((protocol, bare), batch.clone());
        batch
    }

    /// Works out the look of the fences, walls, stairs... of a chunk saved before it was part of the
    /// block. Only in memory: the map on disk stays as it is until something in it changes.
    fn shape_chunk(&mut self, x: i32, z: i32, gd: &GameData) {
        let col = self.column(x, z, gd);
        let mut todo = Vec::new();
        for (s, sub) in col.subs.iter().enumerate() {
            for (i, id) in sub.iter().flat_map(|sub| sub.layers.first()).flat_map(|l| l.shapeless()) {
                let i = i as i32;
                todo.push((s, [x * 16 + (i >> 8), (s as i32 + MIN_SUBCHUNK) * 16 + (i & 15), z * 16 + (i >> 4 & 15)], id));
            }
        }
        // the look of a block never depends on that of its neighbours: the order does not matter
        for (s, pos, id) in todo {
            let new = gd.shaped(id, &mut |d| self.neighbour([pos[0] + d[0], pos[1] + d[1], pos[2] + d[2]], gd));
            if let Some(sub) = &mut self.column(x, z, gd).subs[s] {
                sub.layers[0].set_shape(block_index(pos[0], pos[1], pos[2]), gd.entry(new));
            }
        }
    }

    /// The block at `pos`; air where the Java generator would have to make the chunk first.
    fn neighbour(&mut self, pos: [i32; 3], gd: &GameData) -> i32 {
        let (x, z) = (pos[0] >> 4, pos[2] >> 4);
        if matches!(self.generator, Generator::Java { .. }) && !self.columns.contains_key(&(x, z)) && !self.is_saved(x, z) {
            return gd.air_id;
        }
        self.get_block(pos, gd)
    }

    fn is_saved(&mut self, x: i32, z: i32) -> bool {
        let Some(db) = self.db.as_mut() else { return false };
        [TAG_VERSION, TAG_VERSION_OLD].into_iter().any(|tag| db.get(&chunk_key(x, z, tag, None)).is_some())
    }

    /// The biome id at a block position (plains for chunks without biome data).
    pub fn biome_at(&mut self, pos: [i32; 3], gd: &GameData) -> i32 {
        let y = pos[1].clamp(MIN_Y, MAX_Y);
        let col = self.column(pos[0] >> 4, pos[2] >> 4, gd);
        chunk::biome_in(col.biomes.as_deref(), pos[0], y, pos[2])
    }

    /// The block on a storage layer other than the main one (1 = water in waterlogged blocks).
    pub fn get_block_layer(&mut self, pos: [i32; 3], layer: usize, gd: &GameData) -> Option<i32> {
        if !(MIN_Y..=MAX_Y).contains(&pos[1]) {
            return None;
        }
        self.column(pos[0] >> 4, pos[2] >> 4, gd).get_layer(pos[0], pos[1], pos[2], layer)
    }

    /// Sets a block on another storage layer (1 = water in waterlogged blocks).
    pub fn set_block_layer(&mut self, pos: [i32; 3], layer: usize, id: i32, gd: &GameData) -> bool {
        if !(MIN_Y..=MAX_Y).contains(&pos[1]) {
            return false;
        }
        let key = (pos[0] >> 4, pos[2] >> 4);
        let changed = self.column(key.0, key.1, gd).set_layer(pos[0], pos[1], pos[2], layer, id, gd);
        if changed {
            self.cache.remove(&key);
            self.note_change(pos);
        }
        changed
    }

    fn note_change(&mut self, pos: [i32; 3]) {
        if self.changes.len() >= 256 {
            if let Some((t, _)) = self.changes.pop_front() {
                self.changes_forgotten = t.max(1);
            }
        }
        self.changes.push_back((self.now, pos));
    }

    /// Whether a block at most `r` blocks from `pos` changed in the last `ticks` (when too many
    /// changed to remember them all, the answer is yes).
    pub fn changed_near(&self, pos: [i32; 3], r: i32, ticks: u64) -> bool {
        let since = self.now.saturating_sub(ticks);
        (self.changes_forgotten > 0 && self.changes_forgotten >= since)
            || self.changes.iter().rev().take_while(|(t, _)| *t >= since).any(|(_, p)| (0..3).all(|i| (p[i] - pos[i]).abs() <= r))
    }

    pub fn get_block(&mut self, pos: [i32; 3], gd: &GameData) -> i32 {
        if !(MIN_Y..=MAX_Y).contains(&pos[1]) {
            return gd.air_id;
        }
        self.column(pos[0] >> 4, pos[2] >> 4, gd).get(pos[0], pos[1], pos[2], gd)
    }

    /// Changes a block. Returns false when the position is outside the world height.
    pub fn set_block(&mut self, pos: [i32; 3], id: i32, gd: &GameData) -> bool {
        if !(MIN_Y..=MAX_Y).contains(&pos[1]) {
            return false;
        }
        let key = (pos[0] >> 4, pos[2] >> 4);
        let changed = self.column(key.0, key.1, gd).set(pos[0], pos[1], pos[2], id, gd);
        if changed {
            self.cache.remove(&key);
            self.note_change(pos);
        }
        changed
    }

    pub fn get_block_entity(&mut self, pos: [i32; 3], gd: &GameData) -> Option<Tag> {
        if !(MIN_Y..=MAX_Y).contains(&pos[1]) {
            return None;
        }
        self.column(pos[0] >> 4, pos[2] >> 4, gd).block_entities.get(&pos).cloned()
    }

    pub fn set_block_entity(&mut self, pos: [i32; 3], mut tag: Tag, gd: &GameData) {
        if !(MIN_Y..=MAX_Y).contains(&pos[1]) {
            return;
        }
        tag.set("x", Tag::Int(pos[0]));
        tag.set("y", Tag::Int(pos[1]));
        tag.set("z", Tag::Int(pos[2]));
        let key = (pos[0] >> 4, pos[2] >> 4);
        let col = self.column(key.0, key.1, gd);
        col.block_entities.insert(pos, tag);
        col.block_entities_dirty = true;
        self.cache.remove(&key);
    }

    /// Writes every changed chunk and dirty level.dat to disk. Returns how many chunks were written.
    /// Worlds with `autosave` off are left alone (see `save_now`).
    pub fn save(&mut self, gd: &GameData) -> Res<usize> {
        if self.autosave { self.save_now(gd) } else { Ok(0) }
    }

    /// Like `save`, even when `autosave` is off.
    pub fn save_now(&mut self, gd: &GameData) -> Res<usize> {
        let Some(db) = self.db.as_mut() else { return Ok(0) };
        let mut batch = WriteBatch::default();
        let mut n = 0;
        for ((x, z), col) in self.columns.iter_mut() {
            if col.is_dirty() {
                col.save(&mut batch, *x, *z, gd);
                n += 1;
            }
        }
        if n > 0 {
            db.write(batch, false).map_err(|e| format!("leveldb write: {e}"))?;
            db.flush().map_err(|e| format!("leveldb flush: {e}"))?;
        }
        if self.level_dat_dirty {
            let _ = self.save_level_dat();
        }
        Ok(n)
    }

    /// Hands to the disk what the database still holds in its own buffer, so its files can be copied.
    pub fn flush(&mut self) -> Res<()> {
        self.db.as_mut().map_or(Ok(()), |db| db.flush().map_err(|e| format!("leveldb flush: {e}")))
    }

    /// Forgets chunks nobody is near. Changed chunks stay until they have been saved.
    pub fn evict_except(&mut self, keep: impl Fn(i32, i32) -> bool) {
        self.cache.retain(|(x, z), _| keep(*x, *z));
        self.columns.retain(|(x, z), c| c.is_dirty() || keep(*x, *z));
    }
}

/// (first stored section, section count) a dimension's chunks are sent with. The nether and the
/// end start at y 0 and are sent taller than vanilla Bedrock's (see `dimension_heights`).
pub fn dimension_sections(dim: u8) -> (usize, usize) {
    let first = (-MIN_SUBCHUNK) as usize;
    match dim {
        1 => (first, 16),
        2 => (first, 24),
        _ => (0, SUBCHUNK_COUNT),
    }
}

/// A LevelChunk without a single block, to wipe a chunk the client still holds.
pub fn empty_chunk(x: i32, z: i32, dim: u8) -> Vec<u8> {
    let (first, sections) = dimension_sections(dim);
    let mut w = W::with_capacity(64);
    encode_biomes_range(None, first, sections, &mut w);
    w.u8(0); // border blocks
    protocol::level_chunk(x, z, dim as i32, 0, &w.0)
}

/// Height ranges given to the client (DimensionData): nether 0..256 (Incendium uses up to 192),
/// end 0..384 (Nullscape).
pub const DIMENSION_HEIGHTS: [(&str, i32, i32, i32); 2] = [("minecraft:nether", 0, 256, 2), ("minecraft:the_end", 0, 384, 3)];

fn write_level_dat_file(path: &Path, version: i32, tag: &Tag) -> Res<()> {
    let payload = nbt::to_le(tag);
    let mut out = Vec::with_capacity(8 + payload.len());
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&(payload.len() as i32).to_le_bytes());
    out.extend_from_slice(&payload);
    std::fs::write(path, out).map_err(|e| format!("{}: {e}", path.display()))
}
