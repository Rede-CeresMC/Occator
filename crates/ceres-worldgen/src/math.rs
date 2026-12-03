//! Small math helpers of the Java worldgen (Mth): lerps, clamped maps, seeds and hashes.

#[inline]
pub fn square(x: f64) -> f64 {
    x * x
}

#[inline]
pub fn clamp(x: f64, min: f64, max: f64) -> f64 {
    if x < min {
        min
    } else if x > max {
        max
    } else {
        x
    }
}

#[inline]
pub fn lerp(a: f64, b: f64, c: f64) -> f64 {
    b + a * (c - b)
}

/// lerp done in 32-bit floats, as Java does for splines
#[inline]
pub fn float_lerp(a: f64, b: f64, c: f64) -> f64 {
    let (a, b, c) = (a as f32, b as f32, c as f32);
    (b + a * (c - b)) as f64
}

#[inline]
pub fn lerp2(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) -> f64 {
    lerp(b, lerp(a, c, d), lerp(a, e, f))
}

#[inline]
#[allow(clippy::too_many_arguments)]
pub fn lerp3(a: f64, b: f64, c: f64, d: f64, e: f64, f: f64, g: f64, h: f64, i: f64, j: f64, k: f64) -> f64 {
    lerp(c, lerp2(a, b, d, e, f, g), lerp2(a, b, h, i, j, k))
}

#[inline]
pub fn clamped_lerp(a: f64, b: f64, c: f64) -> f64 {
    if a < 0.0 {
        b
    } else if a > 1.0 {
        c
    } else {
        lerp(a, b, c)
    }
}

#[inline]
pub fn inverse_lerp(a: f64, b: f64, c: f64) -> f64 {
    (a - b) / (c - b)
}

#[inline]
pub fn smoothstep(x: f64) -> f64 {
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

#[inline]
pub fn map(a: f64, b: f64, c: f64, d: f64, e: f64) -> f64 {
    lerp(inverse_lerp(a, b, c), d, e)
}

#[inline]
pub fn clamped_map(a: f64, b: f64, c: f64, d: f64, e: f64) -> f64 {
    clamped_lerp(inverse_lerp(a, b, c), d, e)
}

#[inline]
pub fn int_floor(a: f64) -> i32 {
    a.floor().clamp(i32::MIN as f64, i32::MAX as f64) as i32
}

#[inline]
pub fn long_floor(a: f64) -> i64 {
    a.floor() as i64
}

pub fn quantize(value: f64, resolution: i32) -> i32 {
    int_floor(value / resolution as f64) * resolution
}

/// First index in `lo..hi` for which `pred` is true (hi if none).
pub fn binary_search(mut lo: i32, hi: i32, pred: impl Fn(i32) -> bool) -> i32 {
    let mut n = hi - lo;
    while n > 0 {
        let half = n / 2;
        let mid = lo + half;
        if pred(mid) {
            n = half;
        } else {
            lo = mid + 1;
            n -= half + 1;
        }
    }
    lo
}

/// Mth.getSeed: a position hash.
pub fn get_seed(x: i32, y: i32, z: i32) -> i64 {
    let mut l = (x.wrapping_mul(3129871) as i64) ^ (z as i64).wrapping_mul(116129781) ^ (y as i64);
    l = l.wrapping_mul(l).wrapping_mul(42317861).wrapping_add(l.wrapping_mul(11));
    l >> 16
}

/// Java's String.hashCode.
pub fn java_hash(s: &str) -> i32 {
    let mut h: i32 = 0;
    for c in s.encode_utf16() {
        h = h.wrapping_mul(31).wrapping_add(c as i32);
    }
    h
}

/// MD5 digest (used to fork positional randoms by name, as Java does).
pub fn md5(input: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4,
        11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let k: [u32; 64] = std::array::from_fn(|i| ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32);
    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301u32, 0xefcdab89u32, 0x98badcfeu32, 0x10325476u32);
    let mut msg = input.to_vec();
    let bit_len = (input.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());
    for chunk in msg.chunks(64) {
        let m: [u32; 16] = std::array::from_fn(|i| u32::from_le_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]));
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let f2 = f.wrapping_add(a).wrapping_add(k[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f2.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..].copy_from_slice(&d0.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_known_values() {
        let hex = |b: [u8; 16]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        assert_eq!(hex(md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(md5(b"minecraft:terrain")), hex(md5("minecraft:terrain".as_bytes())));
        assert_eq!(hex(md5(b"The quick brown fox jumps over the lazy dog")), "9e107d9d372bb6826bd81d3542a419d6");
    }

    #[test]
    fn java_string_hash() {
        assert_eq!(java_hash("hello"), 99162322);
        assert_eq!(java_hash(""), 0);
    }

    #[test]
    fn binary_search_finds_first() {
        let v = [1.0, 2.0, 3.0];
        assert_eq!(binary_search(0, 3, |i| 2.5 < v[i as usize]), 2);
        assert_eq!(binary_search(0, 3, |i| 5.0 < v[i as usize]), 3);
    }
}

/// Minecraft's Mth.sin: a 65536-entry table (carvers depend on its exact values).
pub fn mth_sin(f: f32) -> f32 {
    sin_table()[((f * 10430.378) as i32 & 65535) as usize]
}

/// Minecraft's Mth.cos.
pub fn mth_cos(f: f32) -> f32 {
    sin_table()[((f * 10430.378 + 16384.0) as i32 & 65535) as usize]
}

fn sin_table() -> &'static [f32] {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(|| (0..65536).map(|i| (i as f64 * std::f64::consts::PI * 2.0 / 65536.0).sin() as f32).collect())
}
