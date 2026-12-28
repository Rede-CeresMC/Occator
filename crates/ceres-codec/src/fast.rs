//! Maps whose keys are small numbers the server itself hands out (block ids, chunk positions, sessions).
//! The standard hash resists keys chosen to collide, at many times the cost of the lookup; these keys
//! are not anybody's to choose.

use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

pub type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;
pub type FastSet<K> = HashSet<K, BuildHasherDefault<FastHasher>>;

#[derive(Default, Clone, Copy)]
pub struct FastHasher(u64);

impl FastHasher {
    #[inline]
    fn mix(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(26) ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

impl Hasher for FastHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.mix(*b as u64);
        }
    }
    #[inline]
    fn write_u16(&mut self, v: u16) {
        self.mix(v as u64);
    }
    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.mix(v as u64);
    }
    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.mix(v);
    }
    #[inline]
    fn write_i16(&mut self, v: i16) {
        self.mix(v as u16 as u64);
    }
    #[inline]
    fn write_i32(&mut self, v: i32) {
        self.mix(v as u32 as u64);
    }
    #[inline]
    fn write_usize(&mut self, v: usize) {
        self.mix(v as u64);
    }
    #[inline]
    fn finish(&self) -> u64 {
        // the table looks at both ends of the number
        self.0 ^ (self.0 >> 32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::hash::{BuildHasher, Hash};

    /// Chunks around the origin, sessions one after the other: neighbours must not share buckets.
    #[test]
    fn neighbours_spread() {
        fn buckets<K: Hash>(keys: impl Iterator<Item = K>) -> (usize, usize) {
            let h = BuildHasherDefault::<FastHasher>::default();
            let mut used = HashSet::new();
            let mut n = 0;
            for k in keys {
                used.insert(h.hash_one(k) & 0xffff);
                n += 1;
            }
            (n, used.len())
        }
        for (n, used) in [buckets((-64..64).flat_map(|x| (-64..64).map(move |z| (x, z)))), buckets(0..16384u64), buckets((0..16384).map(|i| i * 1024))] {
            assert!(used * 10 > n * 8, "{used} buckets for {n} keys");
        }
    }
}
