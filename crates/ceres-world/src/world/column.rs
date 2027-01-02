//! A chunk column held in memory: 24 subchunks (y -4..19) of editable block layers, raw 3D biome
//! data, block entities (0x31: signs, chests, banners...) and preserved chunk entities (0x32).

use super::*;
use ceres_codec::nbt::Tag;

#[derive(Clone)]
pub(crate) struct SubChunk {
    pub(crate) layers: Vec<Storage>,
}

impl SubChunk {
    pub(crate) fn read_disk(d: &[u8], gd: &GameData) -> Res<Option<SubChunk>> {
        let mut r = R::new(d);
        let layers = match r.u8()? {
            8 => r.u8()?,
            9 => {
                let n = r.u8()?;
                r.u8()?; // y index
                n
            }
            1 => 1,
            // before 1.2.13: a numeric id per block and half a byte of meta
            0 | 2..=7 => return Ok(Some(SubChunk { layers: vec![Storage::read_numeric(&mut r, gd)?] })),
            v => return Err(format!("unknown subchunk version {v}")),
        };
        let mut out = Vec::with_capacity(layers as usize);
        for _ in 0..layers {
            out.push(Storage::read_disk(&mut r, gd)?);
        }
        Ok(Some(SubChunk { layers: out }))
    }

    fn is_empty(&self, air: i32) -> bool {
        self.layers.iter().all(|l| l.only(air))
    }
}

#[derive(Clone)]
pub(crate) struct Column {
    pub(crate) subs: Vec<Option<SubChunk>>,
    /// raw Data3D value (512 bytes heightmap + biome palettes)
    pub(crate) biomes: Option<Vec<u8>>,
    pub(crate) biomes_dirty: bool,
    /// block entities (0x31) indexed by world block position [x, y, z]
    pub(crate) block_entities: HashMap<[i32; 3], Tag>,
    pub(crate) block_entities_dirty: bool,
    /// raw entities blob (0x32), preserved when saving
    pub(crate) entities_raw: Option<Vec<u8>>,
    /// bit n = subchunk n changed since the last save
    pub(crate) dirty: u32,
    /// false for chunks that only exist in memory (flat template copies, empty chunks)
    pub(crate) on_disk: bool,
}

pub(crate) fn block_index(x: i32, y: i32, z: i32) -> usize {
    (((x & 15) << 8) | ((z & 15) << 4) | (y & 15)) as usize
}

fn decode_block_entities(raw: &[u8]) -> HashMap<[i32; 3], Tag> {
    let mut out = HashMap::new();
    let mut r = R::new(raw);
    while !r.eof() {
        let Ok((_, tag)) = nbt::read_root(&mut r, Flavor::LittleEndian) else { break };
        if let (Some(x), Some(y), Some(z)) = (
            tag.get("x").and_then(|t| t.as_i64()),
            tag.get("y").and_then(|t| t.as_i64()),
            tag.get("z").and_then(|t| t.as_i64()),
        ) {
            out.insert([x as i32, y as i32, z as i32], tag);
        }
    }
    out
}

impl Column {
    pub(crate) fn empty() -> Column {
        Column {
            subs: vec![None; SUBCHUNK_COUNT],
            biomes: None,
            biomes_dirty: false,
            block_entities: HashMap::new(),
            block_entities_dirty: false,
            entities_raw: None,
            dirty: 0,
            on_disk: false,
        }
    }

    /// Bytes it takes in memory, more or less.
    pub(crate) fn size(&self) -> usize {
        size_of::<Column>()
            + self.subs.capacity() * size_of::<Option<SubChunk>>()
            + self.subs.iter().flatten().flat_map(|s| &s.layers).map(|l| l.size() + size_of::<Storage>()).sum::<usize>()
            + self.biomes.as_ref().map_or(0, Vec::len)
            + self.entities_raw.as_ref().map_or(0, Vec::len)
            + self.block_entities.len() * 600
    }

    pub(crate) fn is_dirty(&self) -> bool {
        self.dirty != 0 || self.block_entities_dirty || self.biomes_dirty
    }

    /// A saved chunk of a world whose saved positions are `origin` chunks away.
    pub(crate) fn at(raw: RawColumn, origin: (i32, i32), gd: &GameData) -> Res<Column> {
        let mut c = Column::from_disk(raw, gd)?;
        if origin != (0, 0) {
            c.move_block_entities(origin.0 * 16, origin.1 * 16);
        }
        Ok(c)
    }

    fn from_disk(raw: RawColumn, gd: &GameData) -> Res<Column> {
        let mut c = Column::empty();
        c.on_disk = true;
        for (i, d) in &raw.subs {
            c.subs[*i] = SubChunk::read_disk(d, gd)?;
        }
        c.biomes = raw.biomes;
        c.block_entities = raw.block_entities.map(|b| decode_block_entities(&b)).unwrap_or_default();
        c.entities_raw = raw.entities;
        Ok(c)
    }

    /// Whether the section with this height holds, or held a moment ago, one of `which` blocks.
    pub(crate) fn may_have(&self, y: i32, which: &ceres_codec::FastSet<i32>) -> bool {
        Column::sub_index(y).and_then(|s| self.subs[s].as_ref()).and_then(|s| s.layers.first()).is_some_and(|l| l.palette.iter().any(|e| which.contains(&e.id)))
    }

    pub(crate) fn move_block_entities(&mut self, dx: i32, dz: i32) {
        let old = std::mem::take(&mut self.block_entities);
        self.block_entities = old
            .into_iter()
            .map(|(p, mut t)| {
                place::move_block_entity(&mut t, dx, dz);
                ([p[0] + dx, p[1], p[2] + dz], t)
            })
            .collect();
    }

    fn sub_index(y: i32) -> Option<usize> {
        let s = (y >> 4) - MIN_SUBCHUNK;
        (0..SUBCHUNK_COUNT as i32).contains(&s).then_some(s as usize)
    }

    pub(crate) fn get(&self, x: i32, y: i32, z: i32, gd: &GameData) -> i32 {
        match Column::sub_index(y).and_then(|s| self.subs[s].as_ref()) {
            Some(sub) if !sub.layers.is_empty() => sub.layers[0].get(block_index(x, y, z)),
            _ => gd.air_id,
        }
    }

    /// The block on another storage layer (1 = the water of waterlogged blocks), if any.
    pub(crate) fn get_layer(&self, x: i32, y: i32, z: i32, layer: usize) -> Option<i32> {
        let sub = Column::sub_index(y).and_then(|s| self.subs[s].as_ref())?;
        sub.layers.get(layer).map(|l| l.get(block_index(x, y, z)))
    }

    /// Sets a block on another storage layer (1 = water of waterlogged blocks).
    pub(crate) fn set_layer(&mut self, x: i32, y: i32, z: i32, layer: usize, id: i32, gd: &GameData) -> bool {
        let Some(s) = Column::sub_index(y) else { return false };
        let sub = self.subs[s].get_or_insert_with(|| SubChunk { layers: vec![Storage::filled(gd.entry(gd.air_id))] });
        while sub.layers.len() <= layer {
            sub.layers.push(Storage::filled(gd.entry(gd.air_id)));
        }
        sub.layers[layer].set(block_index(x, y, z), gd.entry(id));
        self.dirty |= 1 << s;
        true
    }

    /// Sets the block on layer 0. Returns false when y is outside the world.
    pub(crate) fn set(&mut self, x: i32, y: i32, z: i32, id: i32, gd: &GameData) -> bool {
        let Some(s) = Column::sub_index(y) else { return false };
        let sub = self.subs[s].get_or_insert_with(|| SubChunk { layers: vec![Storage::filled(gd.entry(gd.air_id))] });
        if sub.layers.is_empty() {
            sub.layers.push(Storage::filled(gd.entry(gd.air_id)));
        }
        sub.layers[0].set(block_index(x, y, z), gd.entry(id));
        if self.block_entities.remove(&[x, y, z]).is_some() {
            self.block_entities_dirty = true;
        }
        self.dirty |= 1 << s;
        true
    }

    /// (subchunk count, LevelChunk payload)
    /// Payload for a dimension whose lowest section is `first` (index into `subs`) and that has
    /// `sections` of them (the nether and the end start at y 0).
    pub(crate) fn network_payload_range(&self, gd: &GameData, ids: &BlockIds, first: usize, sections: usize, bare: bool) -> (u32, Vec<u8>) {
        let subs = &self.subs[first.min(self.subs.len())..(first + sections).min(self.subs.len())];
        let count = subs
            .iter()
            .rposition(|s| s.as_ref().is_some_and(|s| !s.is_empty(gd.air_id)))
            .map(|i| i + 1)
            .unwrap_or(0);
        let mut w = W::with_capacity(16 * 1024);
        for s in subs.iter().take(count) {
            w.u8(8);
            match s {
                Some(sub) => {
                    w.u8(sub.layers.len() as u8);
                    for l in &sub.layers {
                        match bare {
                            true => l.without(&gd.small_plants, gd.entry(gd.air_id)).write_network(&mut w, ids),
                            false => l.write_network(&mut w, ids),
                        }
                    }
                }
                None => w.u8(0),
            }
        }
        encode_biomes_range(self.biomes.as_deref(), first, sections, &mut w);
        w.u8(0); // border blocks
        for tag in self.block_entities.values() {
            nbt::write_root(&mut w, "", tag, Flavor::Network);
        }
        (count as u32, w.0)
    }

    /// Writes the changed subchunks, block entities, and preserved chunk data. The world has its
    /// `origin` (in chunks) taken off: on disk it stays where it always was.
    pub(crate) fn save(&mut self, batch: &mut rusty_leveldb::WriteBatch, x: i32, z: i32, origin: (i32, i32), gd: &GameData) {
        let (x, z) = (x - origin.0, z - origin.1);
        let new = !self.on_disk;
        if new {
            batch.put(&chunk_key(x, z, TAG_VERSION, None), &[CHUNK_VERSION]);
            batch.put(&chunk_key(x, z, TAG_FINALIZATION, None), &2i32.to_le_bytes());
            if let Some(ent) = &self.entities_raw {
                batch.put(&chunk_key(x, z, TAG_ENTITIES, None), ent);
            }
        }
        if let Some(b) = self.biomes.as_ref().filter(|_| new || self.biomes_dirty) {
            batch.put(&chunk_key(x, z, TAG_DATA_3D, None), b);
        }
        for (i, y) in (MIN_SUBCHUNK..=MAX_SUBCHUNK).enumerate() {
            if !new && self.dirty & (1 << i) == 0 {
                continue;
            }
            let key = chunk_key(x, z, TAG_SUBCHUNK, Some(y as i8));
            match &self.subs[i] {
                Some(sub) if !sub.is_empty(gd.air_id) => {
                    let mut w = W::with_capacity(8 * 1024);
                    w.u8(8); // subchunk version: paletted multi-layer
                    w.u8(sub.layers.len() as u8);
                    for l in &sub.layers {
                        l.write_disk(&mut w);
                    }
                    batch.put(&key, &w.0);
                }
                _ => {
                    if !new {
                        batch.delete(&key);
                    }
                }
            }
        }
        if new || self.block_entities_dirty {
            let key = chunk_key(x, z, TAG_BLOCK_ENTITIES, None);
            if self.block_entities.is_empty() {
                if !new {
                    batch.delete(&key);
                }
            } else {
                let mut w = W::with_capacity(1024);
                for tag in self.block_entities.values() {
                    let mut tag = tag.clone();
                    place::move_block_entity(&mut tag, -origin.0 * 16, -origin.1 * 16);
                    nbt::write_root(&mut w, "", &tag, Flavor::LittleEndian);
                }
                batch.put(&key, &w.0);
            }
        }
        self.dirty = 0;
        self.block_entities_dirty = false;
        self.biomes_dirty = false;
        self.on_disk = true;
    }
}
