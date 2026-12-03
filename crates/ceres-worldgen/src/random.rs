//! Java's world generation randoms: the legacy LCG (java.util.Random) and Xoroshiro128++, each
//! with its positional variant (a random per block position or per name).

use crate::math::{get_seed, java_hash, md5};

pub trait Random {
    fn next_int(&mut self) -> i32;
    /// 0..bound
    fn next_int_bounded(&mut self, bound: i32) -> i32;
    fn next_long(&mut self) -> i64;
    fn next_float(&mut self) -> f32;
    fn next_double(&mut self) -> f64;
    fn consume(&mut self, count: usize);
    fn fork_positional(&mut self) -> PositionalRandom;
}

/// A random that can be split by position or name.
#[derive(Clone, Debug)]
pub enum PositionalRandom {
    Legacy(i64),
    Xoroshiro(i64, i64),
}

impl PositionalRandom {
    pub fn at(&self, x: i32, y: i32, z: i32) -> AnyRandom {
        let s = get_seed(x, y, z);
        match *self {
            PositionalRandom::Legacy(seed) => AnyRandom::Legacy(LegacyRandom::new(s ^ seed)),
            PositionalRandom::Xoroshiro(lo, hi) => AnyRandom::Xoroshiro(Xoroshiro::from_parts(s ^ lo, hi)),
        }
    }

    pub fn from_hash_of(&self, name: &str) -> AnyRandom {
        match *self {
            PositionalRandom::Legacy(seed) => AnyRandom::Legacy(LegacyRandom::new(java_hash(name) as i64 ^ seed)),
            PositionalRandom::Xoroshiro(lo, hi) => {
                let h = md5(name.as_bytes());
                let a = i64::from_be_bytes(h[..8].try_into().unwrap());
                let b = i64::from_be_bytes(h[8..].try_into().unwrap());
                AnyRandom::Xoroshiro(Xoroshiro::from_parts(a ^ lo, b ^ hi))
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum AnyRandom {
    Legacy(LegacyRandom),
    Xoroshiro(Xoroshiro),
}

macro_rules! forward {
    ($self:ident, $r:ident => $e:expr) => {
        match $self {
            AnyRandom::Legacy($r) => $e,
            AnyRandom::Xoroshiro($r) => $e,
        }
    };
}

impl Random for AnyRandom {
    fn next_int(&mut self) -> i32 {
        forward!(self, r => r.next_int())
    }
    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        forward!(self, r => r.next_int_bounded(bound))
    }
    fn next_long(&mut self) -> i64 {
        forward!(self, r => r.next_long())
    }
    fn next_float(&mut self) -> f32 {
        forward!(self, r => r.next_float())
    }
    fn next_double(&mut self) -> f64 {
        forward!(self, r => r.next_double())
    }
    fn consume(&mut self, count: usize) {
        forward!(self, r => r.consume(count))
    }
    fn fork_positional(&mut self) -> PositionalRandom {
        forward!(self, r => r.fork_positional())
    }
}

// ---------------------------------------------------------------- legacy (java.util.Random)

const LCG_MULT: i64 = 0x5DEECE66D;
const LCG_MASK: i64 = (1 << 48) - 1;

#[derive(Clone, Debug)]
pub struct LegacyRandom {
    seed: i64,
}

impl LegacyRandom {
    pub fn new(seed: i64) -> LegacyRandom {
        LegacyRandom { seed: (seed ^ LCG_MULT) & LCG_MASK }
    }

    pub fn set_seed(&mut self, seed: i64) {
        self.seed = (seed ^ LCG_MULT) & LCG_MASK;
    }

    /// The random structures use for a chunk (WorldgenRandom.setLargeFeatureSeed).
    pub fn from_large_feature_seed(world_seed: i64, x: i32, z: i32) -> LegacyRandom {
        let mut r = LegacyRandom::new(world_seed);
        let a = r.next_long();
        let b = r.next_long();
        let seed = (x as i64).wrapping_mul(a) ^ (z as i64).wrapping_mul(b) ^ world_seed;
        LegacyRandom::new(seed)
    }

    pub fn from_large_feature_with_salt(world_seed: i64, x: i32, z: i32, salt: i32) -> LegacyRandom {
        let seed = (x as i64)
            .wrapping_mul(341873128712)
            .wrapping_add((z as i64).wrapping_mul(132897987541))
            .wrapping_add(world_seed)
            .wrapping_add(salt as i64);
        LegacyRandom::new(seed)
    }

    fn next(&mut self, bits: u32) -> i32 {
        self.seed = self.seed.wrapping_mul(LCG_MULT).wrapping_add(0xB) & LCG_MASK;
        (self.seed >> (48 - bits)) as i32
    }
}

impl Random for LegacyRandom {
    fn next_int(&mut self) -> i32 {
        self.next(32)
    }

    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        if bound & (bound - 1) == 0 {
            return ((bound as i64 * self.next(31) as i64) >> 31) as i32;
        }
        loop {
            let bits = self.next(31);
            let val = bits % bound;
            if bits.wrapping_sub(val).wrapping_add(bound - 1) >= 0 {
                return val;
            }
        }
    }

    fn next_long(&mut self) -> i64 {
        let hi = self.next(32) as i64;
        let lo = self.next(32) as i64;
        (hi << 32).wrapping_add(lo)
    }

    fn next_float(&mut self) -> f32 {
        self.next(24) as f32 / (1 << 24) as f32
    }

    fn next_double(&mut self) -> f64 {
        let a = self.next(26) as i64;
        let b = self.next(27) as i64;
        ((a << 27) + b) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    fn consume(&mut self, count: usize) {
        for _ in 0..count {
            self.next(32);
        }
    }

    fn fork_positional(&mut self) -> PositionalRandom {
        PositionalRandom::Legacy(self.next_long())
    }
}

// ---------------------------------------------------------------- Xoroshiro128++

#[derive(Clone, Debug)]
pub struct Xoroshiro {
    lo: i64,
    hi: i64,
}

const SILVER_RATIO_64: i64 = 7640891576956012809;
const GOLDEN_RATIO_64: i64 = -7046029254386353131;

fn mix_stafford_13(mut v: i64) -> i64 {
    v = (v ^ ((v as u64) >> 30) as i64).wrapping_mul(-4658895280553007687);
    v = (v ^ ((v as u64) >> 27) as i64).wrapping_mul(-7723592293110705685);
    v ^ ((v as u64) >> 31) as i64
}

impl Xoroshiro {
    pub fn new(seed: i64) -> Xoroshiro {
        let lo = seed ^ SILVER_RATIO_64;
        let hi = lo.wrapping_add(GOLDEN_RATIO_64);
        Xoroshiro::from_parts(mix_stafford_13(lo), mix_stafford_13(hi))
    }

    pub fn from_parts(lo: i64, hi: i64) -> Xoroshiro {
        if lo == 0 && hi == 0 {
            return Xoroshiro { lo: GOLDEN_RATIO_64, hi: SILVER_RATIO_64 };
        }
        Xoroshiro { lo, hi }
    }

    fn next_raw(&mut self) -> i64 {
        let (lo, mut hi) = (self.lo, self.hi);
        let out = lo.wrapping_add(hi).rotate_left(17).wrapping_add(lo);
        hi ^= lo;
        self.lo = lo.rotate_left(49) ^ hi ^ (hi << 21);
        self.hi = hi.rotate_left(28);
        out
    }

    fn next_bits(&mut self, bits: u32) -> u64 {
        (self.next_raw() as u64) >> (64 - bits)
    }
}

impl Random for Xoroshiro {
    fn next_int(&mut self) -> i32 {
        self.next_raw() as i32
    }

    fn next_int_bounded(&mut self, bound: i32) -> i32 {
        if bound <= 0 {
            return 0;
        }
        let bound = bound as u64;
        let mut value = (self.next_raw() as u64) & 0xFFFF_FFFF;
        let mut product = value * bound;
        let mut low = product & 0xFFFF_FFFF;
        if low < bound {
            let threshold = ((!bound).wrapping_add(1) & 0xFFFF_FFFF) % bound;
            while low < threshold {
                value = (self.next_raw() as u64) & 0xFFFF_FFFF;
                product = value * bound;
                low = product & 0xFFFF_FFFF;
            }
        }
        (product >> 32) as i32
    }

    fn next_long(&mut self) -> i64 {
        self.next_raw()
    }

    fn next_float(&mut self) -> f32 {
        self.next_bits(24) as f32 * 5.9604645e-8
    }

    fn next_double(&mut self) -> f64 {
        self.next_bits(53) as f64 * 1.1102230246251565e-16
    }

    fn consume(&mut self, count: usize) {
        for _ in 0..count {
            self.next_raw();
        }
    }

    fn fork_positional(&mut self) -> PositionalRandom {
        let a = self.next_raw();
        let b = self.next_raw();
        PositionalRandom::Xoroshiro(a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_matches_java_util_random() {
        // new java.util.Random(42).nextInt() == -1170105035, nextInt(10) afterwards == 3 (0 then 3 below)
        let mut r = LegacyRandom::new(42);
        assert_eq!(r.next_int(), -1170105035);
        let mut r = LegacyRandom::new(42);
        assert_eq!(r.next_int_bounded(10), 0);
        assert_eq!(r.next_int_bounded(10), 3);
        let mut r = LegacyRandom::new(0);
        assert_eq!(r.next_long(), -4962768465676381896);
    }

    #[test]
    fn xoroshiro_is_deterministic() {
        let mut a = Xoroshiro::new(12345);
        let mut b = Xoroshiro::new(12345);
        for _ in 0..100 {
            assert_eq!(a.next_long(), b.next_long());
        }
        let mut c = Xoroshiro::new(1);
        for _ in 0..1000 {
            let v = c.next_int_bounded(7);
            assert!((0..7).contains(&v));
            let d = c.next_double();
            assert!((0.0..1.0).contains(&d));
        }
    }
}
