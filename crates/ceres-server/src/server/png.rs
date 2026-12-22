//! PNG -> RGBA, as much as skins need: 8 bits per channel or a palette, not interlaced.

use std::io::Read;

pub(crate) fn decode(file: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let mut rest = file.strip_prefix(b"\x89PNG\r\n\x1a\n").ok_or("not a PNG")?;
    let (mut head, mut palette, mut alpha, mut packed) = (None, Vec::new(), Vec::new(), Vec::new());
    while rest.len() >= 12 {
        let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let kind = &rest[4..8];
        let data = rest.get(8..8usize.saturating_add(len)).ok_or("the PNG is cut")?;
        match kind {
            b"IHDR" if len >= 13 => head = Some(data),
            b"PLTE" => palette = data.to_vec(),
            b"tRNS" => alpha = data.to_vec(),
            b"IDAT" => packed.extend_from_slice(data),
            b"IEND" => break,
            _ => {}
        }
        rest = rest.get(12 + len..).unwrap_or_default();
    }
    let head = head.ok_or("the PNG has no header")?;
    let size = |i: usize| u32::from_be_bytes(head[i..i + 4].try_into().unwrap());
    let (w, h, bits, color) = (size(0), size(4), head[8], head[9]);
    if w == 0 || h == 0 || w > 1024 || h > 1024 {
        return Err(format!("{w}x{h} is not a size for a skin"));
    }
    if head[12] != 0 {
        return Err("interlaced PNGs are not supported".into());
    }
    let channels = match (color, bits) {
        (0, 8) | (3, 1 | 2 | 4 | 8) => 1,
        (2, 8) => 3,
        (4, 8) => 2,
        (6, 8) => 4,
        _ => return Err("save the PNG with 8 bits per channel".into()),
    };
    let row = (w as usize * channels * bits as usize).div_ceil(8);
    let mut raw = Vec::new();
    let wanted = (row + 1) * h as usize;
    flate2::read::ZlibDecoder::new(&packed[..]).take(wanted as u64).read_to_end(&mut raw).map_err(|e| e.to_string())?;
    if raw.len() < wanted {
        return Err("the PNG is cut".into());
    }
    let step = channels; // filters work on whole bytes; packed palettes count as one
    let mut before = vec![0u8; row];
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for line in raw.chunks_exact_mut(row + 1) {
        let (filter, line) = line.split_first_mut().unwrap();
        for i in 0..row {
            let a = if i >= step { line[i - step] } else { 0 } as i32;
            let c = if i >= step { before[i - step] } else { 0 } as i32;
            let b = before[i] as i32;
            let guess = match *filter {
                0 => 0,
                1 => a,
                2 => b,
                3 => (a + b) / 2,
                4 => {
                    let p = a + b - c;
                    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
                    if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
                }
                f => return Err(format!("unknown PNG filter {f}")),
            };
            line[i] = line[i].wrapping_add(guess as u8);
        }
        for x in 0..w as usize {
            match color {
                6 => out.extend_from_slice(&line[x * 4..x * 4 + 4]),
                2 => {
                    out.extend_from_slice(&line[x * 3..x * 3 + 3]);
                    out.push(255);
                }
                4 => out.extend_from_slice(&[line[x * 2], line[x * 2], line[x * 2], line[x * 2 + 1]]),
                0 => out.extend_from_slice(&[line[x], line[x], line[x], 255]),
                _ => {
                    let bit = x * bits as usize;
                    let n = (line[bit / 8] >> (8 - bits as usize - bit % 8)) as usize & ((1 << bits) - 1);
                    let rgb = palette.get(n * 3..n * 3 + 3).ok_or("the PNG palette is cut")?;
                    out.extend_from_slice(rgb);
                    out.push(alpha.get(n).copied().unwrap_or(255));
                }
            }
        }
        before.copy_from_slice(line);
    }
    Ok((w, h, out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn png(w: u32, h: u32, bits: u8, color: u8, extra: &[(&[u8; 4], &[u8])], raw: &[u8]) -> Vec<u8> {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(raw).unwrap();
        let data = z.finish().unwrap();
        let head = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[bits, color, 0, 0, 0]].concat();
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8; 4], d: &[u8]| {
            out.extend_from_slice(&(d.len() as u32).to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(d);
            out.extend_from_slice(&[0; 4]);
        };
        chunk(b"IHDR", &head);
        extra.iter().for_each(|(k, d)| chunk(k, d));
        chunk(b"IDAT", &data);
        chunk(b"IEND", &[]);
        out
    }

    #[test]
    fn reads_colours_filters_and_palettes() {
        // second line: filter "up" adds to the line above
        let rgba = png(2, 2, 8, 6, &[], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 2, 1, 1, 1, 1, 0, 0, 0, 0]);
        assert_eq!(decode(&rgba).unwrap(), (2, 2, vec![1, 2, 3, 4, 5, 6, 7, 8, 2, 3, 4, 5, 5, 6, 7, 8]));
        // filter "left" on RGB
        let rgb = png(2, 1, 8, 2, &[], &[1, 10, 20, 30, 1, 1, 1]);
        assert_eq!(decode(&rgb).unwrap().2, [10, 20, 30, 255, 11, 21, 31, 255]);
        let pal = png(3, 1, 2, 3, &[(b"PLTE", &[9, 9, 9, 1, 2, 3]), (b"tRNS", &[0])], &[0, 0b01_00_01_00]);
        assert_eq!(decode(&pal).unwrap().2, [1, 2, 3, 255, 9, 9, 9, 0, 1, 2, 3, 255]);
    }

    #[test]
    fn refuses_broken_files() {
        assert!(decode(b"GIF89a").is_err());
        let good = png(2, 2, 8, 6, &[], &[0; 18]);
        for n in 0..good.len() - 16 {
            assert!(decode(&good[..n]).is_err(), "{n}");
        }
        assert!(decode(&png(4000, 4000, 8, 6, &[], &[0; 18])).is_err());
        assert!(decode(&png(1, 1, 8, 3, &[], &[0, 5])).is_err());
    }
}
