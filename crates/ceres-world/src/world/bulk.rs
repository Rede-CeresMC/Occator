//! Whole sections (16x16x16 blocks) read and written at once, for tools that change millions of blocks:
//! one pass over the palette instead of one search per block. The order is the one of the storage:
//! x << 8 | z << 4 | y.

use super::*;

/// The blocks, or the biomes, of a section.
pub type Cells = [i32; 4096];

/// Columns as the generator makes them, kept while their sections are read.
pub(crate) struct Fresh {
    seed: Option<i64>,
    java: Option<java_gen::JavaGen>,
    made: HashMap<(i32, i32), Column>,
    /// the oldest first
    order: VecDeque<(i32, i32)>,
    used: std::time::Instant,
}

/// Columns of a world as it was made that are kept at once.
const MOST_FRESH: usize = 128;

impl Fresh {
    fn new(seed: Option<i64>) -> Fresh {
        Fresh { seed, java: None, made: HashMap::new(), order: VecDeque::new(), used: std::time::Instant::now() }
    }
    fn keep(&mut self, key: (i32, i32), col: Column) {
        if self.made.insert(key, col).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > MOST_FRESH {
            self.order.pop_front().map(|k| self.made.remove(&k));
        }
    }
    /// The Java generator of this seed, with threads of its own.
    fn java(&mut self, generator: &Generator, gd: &GameData) -> Option<&mut java_gen::JavaGen> {
        let Generator::Java { dimension, seed } = generator else { return None };
        if self.java.is_none() {
            self.java = java_gen::JavaGen::new(dimension, self.seed.unwrap_or(*seed), gd).map_err(|e| eprintln!("[Worldgen] {e}")).ok();
        }
        self.java.as_mut()
    }
}

/// Place of a cell inside its section.
fn cell([x, y, z]: [i32; 3], i: usize) -> [i32; 3] {
    let i = i as i32;
    [x * 16 + (i >> 8), y * 16 + (i & 15), z * 16 + (i >> 4 & 15)]
}

fn sub_of(y: i32) -> Option<usize> {
    (MIN_SUBCHUNK..=MAX_SUBCHUNK).contains(&y).then(|| (y - MIN_SUBCHUNK) as usize)
}

fn copy_out(col: &Column, s: usize, layer: usize, air: i32, out: &mut Cells) -> bool {
    match col.subs[s].as_ref().and_then(|sub| sub.layers.get(layer)) {
        Some(l) => {
            l.read_all(out);
            true
        }
        None => {
            out.fill(air);
            false
        }
    }
}

impl World {
    /// The blocks of section `at` (its position divided by 16). False: that layer was never made, and is
    /// all air. None: outside the height of the world.
    pub fn read_section(&mut self, at: [i32; 3], layer: usize, out: &mut Cells, gd: &GameData) -> Option<bool> {
        let s = sub_of(at[1])?;
        Some(copy_out(self.column(at[0], at[2], gd), s, layer, gd.air_id, out))
    }

    /// Whether the section has water, or anything else, in the second layer, and whether something in it
    /// holds data (chests, signs...).
    pub fn section_extras(&mut self, at: [i32; 3], gd: &GameData) -> (bool, bool) {
        let Some(s) = sub_of(at[1]) else { return (false, false) };
        let col = self.column(at[0], at[2], gd);
        let second = col.subs[s].as_ref().and_then(|sub| sub.layers.get(1)).is_some_and(|l| !l.only(gd.air_id));
        (second, col.block_entities.keys().any(|p| p[1] >> 4 == at[1]))
    }

    /// Puts these blocks in the section and returns the ones that were not there already. Ids nobody
    /// knows are skipped. What a changed block held goes away.
    pub fn write_section(&mut self, at: [i32; 3], layer: usize, new: &Cells, gd: &GameData) -> Vec<([i32; 3], i32)> {
        let Some(s) = sub_of(at[1]) else { return Vec::new() };
        let col = self.column(at[0], at[2], gd);
        if col.subs[s].as_ref().is_none_or(|sub| sub.layers.len() <= layer) && new.iter().all(|id| *id == gd.air_id) {
            return Vec::new();
        }
        let sub = col.subs[s].get_or_insert_with(|| SubChunk { layers: Vec::new() });
        while sub.layers.len() <= layer {
            sub.layers.push(Storage::filled(gd.entry(gd.air_id)));
        }
        let changed: Vec<([i32; 3], i32)> = sub.layers[layer].replace(new, gd).into_iter().map(|(i, id)| (cell(at, i as usize), id)).collect();
        if changed.is_empty() {
            return changed;
        }
        col.dirty |= 1 << s;
        if layer == 0 && !col.block_entities.is_empty() {
            for (pos, _) in &changed {
                if col.block_entities.remove(pos).is_some() {
                    col.block_entities_dirty = true;
                }
            }
        }
        self.cache.remove(&(at[0], at[2]));
        // too many to remember one by one: whoever asks about changes near it hears yes
        self.changes_forgotten = self.now.max(1);
        changed
    }

    /// Joins fences, walls, panes and stairs of a section to what is around them. `side`: only the blocks
    /// that touch the next section over there. Returns the ones that changed.
    pub fn shape_section(&mut self, at: [i32; 3], side: Option<[i32; 3]>, gd: &GameData) -> Vec<([i32; 3], i32)> {
        let Some(s) = sub_of(at[1]) else { return Vec::new() };
        if !self.columns.contains_key(&(at[0], at[2])) {
            return Vec::new();
        }
        let col = self.column(at[0], at[2], gd);
        let shaped = col.subs[s].as_ref().and_then(|sub| sub.layers.first()).map(|l| l.having(|id| gd.has_shape(id))).unwrap_or_default();
        let mut changed = Vec::new();
        for (i, id) in shaped {
            let pos = cell(at, i);
            if side.is_some_and(|d| (0..3).any(|k| d[k] != 0 && pos[k] & 15 != if d[k] > 0 { 15 } else { 0 })) {
                continue;
            }
            let new = gd.shaped(id, &mut |d| self.neighbour([pos[0] + d[0], pos[1] + d[1], pos[2] + d[2]], gd));
            if new != id {
                changed.push((pos, new));
            }
        }
        if !changed.is_empty() {
            let col = self.column(at[0], at[2], gd);
            if let Some(sub) = &mut col.subs[s] {
                for (p, id) in &changed {
                    sub.layers[0].set_shape(block_index(p[0], p[1], p[2]), gd.entry(*id));
                }
            }
            col.dirty |= 1 << s;
            self.cache.remove(&(at[0], at[2]));
        }
        changed
    }

    pub fn read_biomes(&mut self, at: [i32; 3], out: &mut Cells, gd: &GameData) -> bool {
        let Some(s) = sub_of(at[1]) else { return false };
        let col = self.column(at[0], at[2], gd);
        *out = *decode_biomes(col.biomes.as_deref(), s);
        true
    }

    /// Returns whether anything changed; the chunk has to be sent again then.
    pub fn write_biomes(&mut self, at: [i32; 3], new: &Cells, gd: &GameData) -> bool {
        let Some(s) = sub_of(at[1]) else { return false };
        let col = self.column(at[0], at[2], gd);
        let mut all: Vec<Box<Cells>> = (0..SUBCHUNK_COUNT).map(|i| decode_biomes(col.biomes.as_deref(), i)).collect();
        let mut changed = false;
        for (old, id) in all[s].iter_mut().zip(new) {
            if old != id && gd.biomes.contains_key(id) {
                *old = *id;
                changed = true;
            }
        }
        if changed {
            let heights = col.biomes.as_deref().and_then(|b| b.get(..512)).map_or_else(|| vec![0; 512], <[u8]>::to_vec);
            col.biomes = Some(encode_biomes(heights, &all));
            col.biomes_dirty = true;
            self.cache.remove(&(at[0], at[2]));
        }
        changed
    }

    /// Forgets what `read_fresh` made; the next ones come from this seed (None: the one of the world).
    pub fn set_fresh(&mut self, seed: Option<i64>) {
        if self.fresh.as_ref().is_none_or(|f| f.seed != seed) {
            self.fresh = Some(Fresh::new(seed));
        }
    }

    /// Whether `read_fresh` has this chunk at hand. One of the Java generator is asked of its threads, and
    /// false is returned until it comes; without this, reading it would make it on this one.
    pub fn fresh_ready(&mut self, x: i32, z: i32, gd: &GameData) -> bool {
        let mut f = self.fresh.take().unwrap_or_else(|| Fresh::new(None));
        f.used = std::time::Instant::now();
        let mut ready = f.made.contains_key(&(x, z));
        if !ready {
            let done = f.java(&self.generator, gd).map(|j| {
                j.request(x, z);
                j.take_done().map(|p| ((p.x, p.z), j.converter.lock().unwrap().to_column(&p, gd)))
            });
            match done {
                Some(Some((key, col))) => {
                    f.keep(key, col);
                    ready = key == (x, z);
                }
                Some(None) => {}
                // the others are made in no time
                None => ready = true,
            }
        }
        self.fresh = Some(f);
        ready
    }

    /// Nobody reads it any more: its threads end.
    pub(crate) fn forget_fresh(&mut self) {
        if self.fresh.as_ref().is_some_and(|f| f.used.elapsed().as_secs() >= 30) {
            self.fresh = None;
        }
    }

    /// The blocks a section had when the world was made. Nothing in the world changes.
    pub fn read_fresh(&mut self, at: [i32; 3], layer: usize, out: &mut Cells, gd: &GameData) -> Option<bool> {
        let s = sub_of(at[1])?;
        Some(copy_out(self.fresh_column(at, gd), s, layer, gd.air_id, out))
    }

    /// The biomes it had.
    pub fn read_fresh_biomes(&mut self, at: [i32; 3], out: &mut Cells, gd: &GameData) -> bool {
        let Some(s) = sub_of(at[1]) else { return false };
        *out = *decode_biomes(self.fresh_column(at, gd).biomes.as_deref(), s);
        true
    }

    fn fresh_column(&mut self, at: [i32; 3], gd: &GameData) -> &Column {
        let key = (at[0], at[2]);
        let mut f = self.fresh.take().unwrap_or_else(|| Fresh::new(None));
        f.used = std::time::Instant::now();
        if !f.made.contains_key(&key) {
            let col = match (&self.generator, f.seed) {
                (Generator::Java { .. }, _) => f.java(&self.generator, gd).map(|j| j.generate_now(key.0, key.1, gd)),
                (Generator::Normal { .. }, Some(seed)) => Generator::Normal { seed }.generate(key.0, key.1, gd),
                _ => None,
            };
            let col = col.unwrap_or_else(|| self.missing_column(key.0, key.1, gd));
            f.keep(key, col);
        }
        self.fresh = Some(f);
        &self.fresh.as_ref().unwrap().made[&key]
    }

    /// What holds data in a box, both corners included.
    pub fn block_entities_in(&mut self, lo: [i32; 3], hi: [i32; 3], gd: &GameData) -> Vec<([i32; 3], Tag)> {
        let mut out = Vec::new();
        for x in lo[0] >> 4..=hi[0] >> 4 {
            for z in lo[2] >> 4..=hi[2] >> 4 {
                let here = self.column(x, z, gd).block_entities.iter();
                out.extend(here.filter(|(p, _)| (0..3).all(|i| (lo[i]..=hi[i]).contains(&p[i]))).map(|(p, t)| (*p, t.clone())));
            }
        }
        out.sort_by_key(|(p, _)| *p);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> GameData {
        GameData::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")).unwrap()
    }

    fn world(gd: &GameData, name: &str) -> World {
        let dir = std::env::temp_dir().join(format!("occator-bulk-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        World::create(&dir, name, &Generator::None, gd).unwrap()
    }

    #[test]
    fn a_section_comes_back_as_it_was_written() {
        let gd = data();
        let mut w = world(&gd, "section");
        let kinds: Vec<i32> = ["stone", "dirt", "oak_planks", "glass", "air"].iter().map(|n| gd.default_block(n).unwrap()).collect();
        let cells: Cells = std::array::from_fn(|i| kinds[i * 7 % 5]);
        let air = cells.iter().filter(|id| **id == gd.air_id).count();
        assert_eq!(w.write_section([10, 3, -4], 0, &cells, &gd).len(), 4096 - air);
        let mut back = [0; 4096];
        assert_eq!(w.read_section([10, 3, -4], 0, &mut back, &gd), Some(true));
        assert!(back == cells);
        // one by one it is the same
        assert!((0..4096).all(|i| w.get_block(cell([10, 3, -4], i), &gd) == cells[i]));
        assert!(w.write_section([10, 3, -4], 0, &cells, &gd).is_empty());
        // an id nobody knows leaves the block alone
        let mut odd = cells;
        odd[5] = 12345;
        assert!(w.write_section([10, 3, -4], 0, &odd, &gd).is_empty());
        assert_eq!(w.read_section([10, 20, -4], 0, &mut back, &gd), None);
        let _ = std::fs::remove_dir_all(&w.dir);
    }

    #[test]
    fn every_biome_has_its_number() {
        let gd = data();
        assert!(gd.biomes.len() > 80, "only {}", gd.biomes.len());
        for (id, name) in [(0, "ocean"), (1, "plains"), (21, "jungle"), (193, "pale_garden")] {
            assert_eq!(gd.biomes[&id].name.trim_start_matches("minecraft:"), name);
        }
        assert!(gd.biomes[&21].tags.iter().any(|t| t == "jungle"));
    }

    #[test]
    fn biomes_come_back_and_are_saved() {
        let gd = data();
        let mut w = world(&gd, "biomes");
        let cells: Cells = std::array::from_fn(|i| if i % 3 == 0 { 2 } else { 1 });
        assert!(w.write_biomes([40, 2, 7], &cells, &gd));
        w.save_now(&gd).unwrap();
        let dir = w.dir.clone();
        drop(w);
        let mut w = World::open(&dir).unwrap();
        let mut back = [0; 4096];
        let o = w.origin();
        assert!(w.read_biomes([40 + o[0] / 16, 2, 7 + o[1] / 16], &mut back, &gd));
        assert!(back == cells);
        assert_eq!(w.biome_at([40 * 16 + o[0], 32 + 3, 7 * 16 + o[1]], &gd), 2);
        assert!(w.read_biomes([40 + o[0] / 16, 3, 7 + o[1] / 16], &mut back, &gd));
        assert!(back.iter().all(|b| *b == BIOME_PLAINS));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
