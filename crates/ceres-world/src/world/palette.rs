//! Paletted block storage (one layer of a subchunk): a palette plus 4096 indices.
//! Index of a block = (x << 8) | (z << 4) | y. The same packing is used on disk and on the wire.

use super::*;

/// A palette entry keeps the network id and the exact NBT it was stored with, so blocks the
/// server does not know survive a load/save round trip untouched.
#[derive(Clone)]
pub(crate) struct PaletteEntry {
    pub(crate) id: i32,
    pub(crate) disk: std::sync::Arc<[u8]>,
    /// saved before its look was a state: worked out when the chunk is first sent
    pub(crate) shapeless: bool,
}

#[derive(Clone)]
pub(crate) struct Storage {
    pub(crate) palette: Vec<PaletteEntry>,
    idx: Packed,
}

/// 4096 numbers with only the bits they need: 0, 1, 2, 4, 8 or 16 each. Most sections have a handful
/// of different blocks, and a world is mostly this.
#[derive(Clone)]
struct Packed {
    bits: u8,
    words: Box<[u64]>,
}

impl Packed {
    fn zeros(bits: u8) -> Packed {
        Packed { bits, words: vec![0; 64 * bits as usize].into_boxed_slice() }
    }

    fn bits_for(len: usize) -> u8 {
        match len {
            0..=1 => 0,
            2 => 1,
            3..=4 => 2,
            5..=16 => 4,
            17..=256 => 8,
            _ => 16,
        }
    }

    fn from(all: &[u16; 4096], len: usize) -> Packed {
        let mut p = Packed::zeros(Packed::bits_for(len));
        if p.bits > 0 {
            let each = 64 / p.bits as usize;
            for (word, values) in p.words.iter_mut().zip(all.chunks(each)) {
                *word = values.iter().rev().fold(0, |w, v| w << p.bits | *v as u64);
            }
        }
        p
    }

    fn unpack(&self) -> Box<[u16; 4096]> {
        let mut all = Box::new([0u16; 4096]);
        if self.bits > 0 {
            let (each, mask) = (64 / self.bits as usize, (1u64 << self.bits) - 1);
            for (values, word) in all.chunks_mut(each).zip(&self.words) {
                let mut w = *word;
                for v in values {
                    *v = (w & mask) as u16;
                    w >>= self.bits;
                }
            }
        }
        all
    }

    fn get(&self, i: usize) -> usize {
        if self.bits == 0 {
            return 0;
        }
        let each = 64 / self.bits as usize;
        (self.words[i / each] >> (i % each * self.bits as usize) & ((1u64 << self.bits) - 1)) as usize
    }

    /// `len`: how many different numbers there are now.
    fn set(&mut self, i: usize, v: usize, len: usize) {
        let bits = Packed::bits_for(len);
        if bits > self.bits {
            *self = Packed::from(&self.unpack(), len);
        }
        if self.bits == 0 {
            return;
        }
        let each = 64 / self.bits as usize;
        let shift = i % each * self.bits as usize;
        let word = &mut self.words[i / each];
        *word = *word & !(((1u64 << self.bits) - 1) << shift) | (v as u64) << shift;
    }
}

const BIT_SIZES: [u8; 8] = [1, 2, 3, 4, 5, 6, 8, 16];

pub(crate) fn words_len(bits: u8) -> Res<usize> {
    match bits {
        0 => Ok(0),
        1 | 2 | 3 | 4 | 5 | 6 | 8 | 16 => Ok(4096usize.div_ceil(32 / bits as usize) * 4),
        _ => Err(format!("invalid bits per block {bits}")),
    }
}

pub(crate) fn bits_for(len: usize) -> u8 {
    if len <= 1 {
        return 0;
    }
    BIT_SIZES.into_iter().find(|b| (1usize << b) >= len).unwrap_or(16)
}

pub(crate) fn unpack(words: &[u8], bits: u8, palette_len: usize) -> Box<[u16; 4096]> {
    let mut idx = Box::new([0u16; 4096]);
    if bits == 0 {
        return idx;
    }
    let per_word = 32 / bits as usize;
    let mask = (1u32 << bits) - 1;
    for (i, slot) in idx.iter_mut().enumerate() {
        let w = (i / per_word) * 4;
        let word = u32::from_le_bytes([words[w], words[w + 1], words[w + 2], words[w + 3]]);
        let v = (word >> ((i % per_word) * bits as usize)) & mask;
        *slot = if (v as usize) < palette_len { v as u16 } else { 0 };
    }
    idx
}

pub(crate) fn pack(w: &mut W, idx: &[u16; 4096], bits: u8) {
    if bits == 0 {
        return;
    }
    let per_word = 32 / bits as usize;
    for chunk in idx.chunks(per_word) {
        let mut word = 0u32;
        for (j, v) in chunk.iter().enumerate() {
            word |= (*v as u32) << (j * bits as usize);
        }
        w.u32_le(word);
    }
}

impl Storage {
    pub(crate) fn filled(entry: PaletteEntry) -> Storage {
        Storage { palette: vec![entry], idx: Packed::zeros(0) }
    }

    /// One layer in disk format (header, words, palette of little-endian NBT states).
    pub(crate) fn read_disk(r: &mut R, gd: &GameData) -> Res<Storage> {
        let bits = r.u8()? >> 1;
        let words = r.take(words_len(bits)?)?;
        let size = if bits == 0 {
            if r.b.get(r.p) != Some(&10) {
                r.i32_le()?; // PM4 plugin bug: length-prefixed 0 bpb palette
            }
            1
        } else {
            r.i32_le()?.clamp(0, 4096) as usize
        };
        let mut palette = Vec::with_capacity(size);
        for _ in 0..size {
            let start = r.p;
            let (_, state) = nbt::read_root(r, Flavor::LittleEndian)?;
            let id = gd.lookup_block(&state);
            palette.push(PaletteEntry { id, disk: std::sync::Arc::from(&r.b[start..r.p]), shapeless: gd.lacks_shape(&state, id) });
        }
        if palette.is_empty() {
            palette.push(gd.entry(gd.air_id));
        }
        let idx = Packed::from(&unpack(words, bits, palette.len()), palette.len());
        Ok(Storage { palette, idx })
    }

    /// Blocks as numeric ids and metas (same order).
    pub(crate) fn read_numeric(r: &mut R, gd: &GameData) -> Res<Storage> {
        let ids = r.take(4096)?;
        let metas = r.take(2048)?;
        let mut s = Storage::filled(gd.entry(gd.air_id));
        let mut known = std::collections::HashMap::new();
        for (i, id) in ids.iter().enumerate() {
            let meta = metas[i / 2] >> (i % 2 * 4) & 15;
            let block = *known.entry((*id, meta)).or_insert_with(|| gd.legacy_block(*id, meta));
            if block != gd.air_id {
                s.set(i, PaletteEntry { shapeless: gd.has_shape(block), ..gd.entry(block) });
            }
        }
        Ok(s)
    }

    /// Bytes it takes in memory.
    pub(crate) fn size(&self) -> usize {
        self.idx.words.len() * 8 + self.palette.capacity() * size_of::<PaletteEntry>()
    }

    /// (block, saved state, how many) of each block in use.
    pub(crate) fn census(&self) -> Vec<(&PaletteEntry, usize)> {
        let mut n = vec![0; self.palette.len()];
        for v in self.idx.unpack().iter() {
            n[*v as usize] += 1;
        }
        self.palette.iter().zip(n).filter(|(_, n)| *n > 0).collect()
    }

    pub(crate) fn get(&self, i: usize) -> i32 {
        self.palette[self.idx.get(i)].id
    }

    /// Every block, in order.
    pub(crate) fn read_all(&self, out: &mut [i32; 4096]) {
        for (o, i) in out.iter_mut().zip(self.idx.unpack().iter()) {
            *o = self.palette[*i as usize].id;
        }
    }

    /// Takes these blocks in place of its own, and tells which were different. The ones that stay keep
    /// what they were saved with; ids that are of no block are skipped.
    pub(crate) fn replace(&mut self, new: &[i32; 4096], gd: &GameData) -> Vec<(u16, i32)> {
        let old = self.idx.unpack();
        let (mut palette, mut idx) = (Vec::new(), Box::new([0u16; 4096]));
        let mut kept = vec![u16::MAX; self.palette.len()];
        let mut came = ceres_codec::FastMap::<i32, u16>::default();
        let mut changed = Vec::new();
        for (i, id) in new.iter().enumerate() {
            let before = old[i] as usize;
            let same = self.palette[before].id == *id || !(came.contains_key(id) || gd.state_nbt.contains_key(id));
            idx[i] = if same {
                if kept[before] == u16::MAX {
                    kept[before] = palette.len() as u16;
                    palette.push(self.palette[before].clone());
                }
                kept[before]
            } else {
                changed.push((i as u16, *id));
                *came.entry(*id).or_insert_with(|| {
                    palette.push(gd.entry(*id));
                    palette.len() as u16 - 1
                })
            };
        }
        if !changed.is_empty() {
            self.idx = Packed::from(&idx, palette.len());
            self.palette = palette;
        }
        changed
    }

    /// The blocks a test says yes to: (index, block). It is asked once for each kind.
    pub(crate) fn having(&self, test: impl Fn(i32) -> bool) -> Vec<(usize, i32)> {
        let wanted: Vec<bool> = self.palette.iter().map(|e| test(e.id)).collect();
        if !wanted.contains(&true) {
            return Vec::new();
        }
        self.idx.unpack().iter().enumerate().filter(|(_, p)| wanted[**p as usize]).map(|(i, p)| (i, self.palette[*p as usize].id)).collect()
    }

    pub(crate) fn set(&mut self, i: usize, entry: PaletteEntry) {
        let p = match self.palette.iter().position(|e| e.id == entry.id) {
            Some(p) => p,
            None => {
                self.palette.push(entry);
                self.palette.len() - 1
            }
        };
        self.idx.set(i, p, self.palette.len());
    }

    /// The blocks still without their look: (index, block).
    pub(crate) fn shapeless(&self) -> Vec<(usize, i32)> {
        if !self.palette.iter().any(|e| e.shapeless) {
            return Vec::new();
        }
        let idx = self.idx.unpack();
        let blocks = idx.iter().enumerate().map(|(i, p)| (i, &self.palette[*p as usize]));
        blocks.filter(|(_, e)| e.shapeless).map(|(i, e)| (i, e.id)).collect()
    }

    /// Gives a block its look. `set` would take the entry without it back when the id is the same.
    pub(crate) fn set_shape(&mut self, i: usize, entry: PaletteEntry) {
        let p = self.palette.iter().position(|e| e.id == entry.id && !e.shapeless).unwrap_or_else(|| {
            self.palette.push(entry);
            self.palette.len() - 1
        });
        self.idx.set(i, p, self.palette.len());
    }

    pub(crate) fn only(&self, id: i32) -> bool {
        if self.palette.iter().all(|e| e.id == id) {
            return true;
        }
        self.palette.iter().any(|e| e.id == id) && self.used().iter().all(|u| self.palette[*u].id == id)
    }

    /// Palette indices actually referenced, in palette order.
    fn used(&self) -> Vec<usize> {
        let mut seen = vec![false; self.palette.len()];
        for v in self.idx.unpack().iter() {
            seen[*v as usize] = true;
        }
        (0..self.palette.len()).filter(|i| seen[*i]).collect()
    }

    /// Drops unused palette entries; returns (palette, indices) ready to write.
    fn compacted(&self) -> (Vec<&PaletteEntry>, Box<[u16; 4096]>) {
        let used = self.used();
        let mut remap = vec![0u16; self.palette.len()];
        for (new, old) in used.iter().enumerate() {
            remap[*old] = new as u16;
        }
        let mut idx = Box::new([0u16; 4096]);
        for (i, v) in self.idx.unpack().iter().enumerate() {
            idx[i] = remap[*v as usize];
        }
        (used.iter().map(|i| &self.palette[*i]).collect(), idx)
    }

    /// The same blocks with `gone` changed to `air`.
    pub(crate) fn without(&self, gone: &ceres_codec::FastSet<i32>, air: PaletteEntry) -> std::borrow::Cow<'_, Storage> {
        if !self.palette.iter().any(|e| gone.contains(&e.id)) {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut s = self.clone();
        let at = s.palette.iter().position(|e| e.id == air.id).unwrap_or_else(|| {
            s.palette.push(air);
            s.palette.len() - 1
        });
        let mut idx = s.idx.unpack();
        for v in idx.iter_mut() {
            if gone.contains(&s.palette[*v as usize].id) {
                *v = at as u16;
            }
        }
        s.idx = Packed::from(&idx, s.palette.len());
        std::borrow::Cow::Owned(s)
    }

    pub(crate) fn write_network(&self, w: &mut W, ids: &BlockIds) {
        let (palette, idx) = self.compacted();
        let bits = bits_for(palette.len());
        w.u8((bits << 1) | 1);
        pack(w, &idx, bits);
        if bits != 0 {
            w.varint(palette.len() as i32);
        }
        for e in palette {
            w.varint(ids.get(e.id));
        }
    }

    pub(crate) fn write_disk(&self, w: &mut W) {
        let (palette, idx) = self.compacted();
        let bits = bits_for(palette.len());
        w.u8(bits << 1);
        pack(w, &idx, bits);
        if bits != 0 {
            w.i32_le(palette.len() as i32);
        }
        for e in palette {
            w.bytes(&e.disk);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_numbers_come_back() {
        // more and more different numbers, each written over what was there
        let mut p = Packed::zeros(0);
        let mut plain = [0u16; 4096];
        for step in 0..60_000usize {
            let len = 1 + step / 100;
            let (i, v) = (step.wrapping_mul(2_654_435_761) >> 7 & 4095, step % len);
            p.set(i, v, len);
            plain[i] = v as u16;
            if step % 997 == 0 {
                assert_eq!(*p.unpack(), plain, "step {step}");
            }
        }
        assert!((0..4096).all(|i| p.get(i) == plain[i] as usize));
        assert_eq!(p.bits, 16);
        for len in [1, 2, 4, 16, 256, 4096] {
            let all: [u16; 4096] = std::array::from_fn(|i| (i % len) as u16);
            assert_eq!(*Packed::from(&all, len).unpack(), all);
        }
    }
}
