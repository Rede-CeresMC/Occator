//! 3D biome data: disk format -> network format.

use super::*;

pub(crate) fn write_single_biome(w: &mut W, id: i32) {
    w.u8(1); // 0 bits, runtime
    w.varint(id);
}

/// Biome sections `skip..skip + count` of the stored data (missing ones are plains).
pub(crate) fn encode_biomes_range(data: Option<&[u8]>, skip: usize, count: usize, w: &mut W) {
    let mut all = W::new();
    encode_all_biomes(data, &mut all);
    // split the encoded sections again: each is header, words, palette
    let mut r = R::new(&all.0);
    let mut written = 0;
    let mut index = 0;
    while !r.eof() && written < count {
        let start = r.p;
        let Ok(header) = r.u8() else { break };
        let bits = header >> 1;
        let ok = (|| -> Res<()> {
            r.take(words_len(bits)?)?;
            let size = if bits == 0 { 1 } else { r.varint()?.max(0) as usize };
            for _ in 0..size {
                r.varint()?;
            }
            Ok(())
        })();
        if ok.is_err() {
            break;
        }
        if index >= skip {
            w.bytes(&all.0[start..r.p]);
            written += 1;
        }
        index += 1;
    }
    for _ in written..count {
        write_single_biome(w, BIOME_PLAINS);
    }
}

fn encode_all_biomes(data: Option<&[u8]>, w: &mut W) {
    let mut written = 0;
    if let Some(d) = data {
        if d.len() > 512 {
            let mut r = R::new(&d[512..]);
            let mut prev: Option<Vec<u8>> = None;
            while written < SUBCHUNK_COUNT && !r.eof() {
                let Ok(header) = r.u8() else { break };
                let bits = header >> 1;
                let encoded = if bits == 127 {
                    match &prev {
                        Some(p) => p.clone(),
                        None => break,
                    }
                } else {
                    let mut p = W::new();
                    let ok = (|| -> Res<()> {
                        let words = r.take(words_len(bits)?)?;
                        let size = if bits == 0 { 1 } else { r.i32_le()?.max(0) as usize };
                        p.u8((bits << 1) | 1);
                        p.bytes(words);
                        if bits != 0 {
                            p.varint(size as i32);
                        }
                        for _ in 0..size {
                            p.varint(r.i32_le()?);
                        }
                        Ok(())
                    })();
                    if ok.is_err() {
                        break;
                    }
                    p.0
                };
                w.bytes(&encoded);
                prev = Some(encoded);
                written += 1;
            }
        }
    }
    for _ in written..SUBCHUNK_COUNT {
        write_single_biome(w, BIOME_PLAINS);
    }
}

/// The biome id at a block inside a column's raw Data3D value (plains when there is none).
pub(crate) fn biome_in(data: Option<&[u8]>, x: i32, y: i32, z: i32) -> i32 {
    let Some(d) = data.filter(|d| d.len() > 512) else { return BIOME_PLAINS };
    let want = ((y - MIN_Y) >> 4).max(0) as usize;
    let mut r = R::new(&d[512..]);
    let mut prev = BIOME_PLAINS;
    let mut index = 0usize;
    while !r.eof() && index <= want {
        let Ok(header) = r.u8() else { break };
        let bits = header >> 1;
        if bits == 127 {
            if index == want {
                return prev;
            }
            index += 1;
            continue;
        }
        let Ok(len) = words_len(bits) else { break };
        let Ok(words) = r.take(len) else { break };
        let size = if bits == 0 { 1 } else { r.i32_le().unwrap_or(0).max(0) as usize };
        let mut palette = Vec::with_capacity(size.min(4096));
        for _ in 0..size.min(4096) {
            palette.push(r.i32_le().unwrap_or(BIOME_PLAINS));
        }
        let value = if bits == 0 {
            palette.first().copied().unwrap_or(BIOME_PLAINS)
        } else {
            let i = (((x & 15) << 8) | ((z & 15) << 4) | (y & 15)) as usize;
            let per_word = 32 / bits as usize;
            let w = i / per_word;
            let shift = (i % per_word) * bits as usize;
            let word = words.get(w * 4..w * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).unwrap_or(0);
            let p = ((word >> shift) & ((1u32 << bits) - 1)) as usize;
            palette.get(p).copied().unwrap_or(BIOME_PLAINS)
        };
        if index == want {
            return value;
        }
        prev = value;
        index += 1;
    }
    prev
}

/// The biomes of section `want`, one for each block (plains when there is nothing saved).
pub(crate) fn decode_biomes(data: Option<&[u8]>, want: usize) -> Box<[i32; 4096]> {
    let mut out = Box::new([BIOME_PLAINS; 4096]);
    let Some(d) = data.filter(|d| d.len() > 512) else { return out };
    let mut r = R::new(&d[512..]);
    let mut last = None;
    for _ in 0..=want {
        let Ok(header) = r.u8() else { break };
        let bits = header >> 1;
        // the same as the one below
        if bits == 127 {
            continue;
        }
        let Some(words) = words_len(bits).ok().and_then(|n| r.take(n).ok()) else { break };
        let size = if bits == 0 { 1 } else { r.i32_le().unwrap_or(0).clamp(0, 4096) as usize };
        let palette: Vec<i32> = (0..size).map(|_| r.i32_le().unwrap_or(BIOME_PLAINS)).collect();
        if palette.is_empty() {
            break;
        }
        last = Some((words, bits, palette));
    }
    if let Some((words, bits, palette)) = last {
        for (o, i) in out.iter_mut().zip(unpack(words, bits, palette.len()).iter()) {
            *o = palette[*i as usize];
        }
    }
    out
}

/// Data3D as it is saved: the heights, then each section.
pub(crate) fn encode_biomes(mut heights: Vec<u8>, sections: &[Box<[i32; 4096]>]) -> Vec<u8> {
    let mut w = W::new();
    for s in sections {
        let mut palette: Vec<i32> = Vec::new();
        let mut idx = Box::new([0u16; 4096]);
        for (i, id) in idx.iter_mut().zip(s.iter()) {
            *i = palette.iter().position(|p| p == id).unwrap_or_else(|| {
                palette.push(*id);
                palette.len() - 1
            }) as u16;
        }
        let bits = bits_for(palette.len());
        w.u8(bits << 1);
        pack(&mut w, &idx, bits);
        if bits != 0 {
            w.i32_le(palette.len() as i32);
        }
        for id in palette {
            w.i32_le(id);
        }
    }
    heights.extend(w.0);
    heights
}
