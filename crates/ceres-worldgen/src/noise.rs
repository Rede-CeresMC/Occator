//! Noises: improved Perlin (with the "smeared" variant of the old blended terrain), simplex, the
//! octave stacks of NormalNoise (two Perlin stacks, the second at 1.0181268882175227 times the
//! frequency) and BlendedNoise.

use crate::interval::Interval;
use crate::math::{clamp, float_lerp, int_floor, lerp3, long_floor, smoothstep, square};
use crate::random::Random;
use serde_json::Value;

const GRADIENT: [[f64; 3]; 16] = [
    [1.0, 1.0, 0.0],
    [-1.0, 1.0, 0.0],
    [1.0, -1.0, 0.0],
    [-1.0, -1.0, 0.0],
    [1.0, 0.0, 1.0],
    [-1.0, 0.0, 1.0],
    [1.0, 0.0, -1.0],
    [-1.0, 0.0, -1.0],
    [0.0, 1.0, 1.0],
    [0.0, -1.0, 1.0],
    [0.0, 1.0, -1.0],
    [0.0, -1.0, -1.0],
    [1.0, 1.0, 0.0],
    [0.0, -1.0, 1.0],
    [-1.0, 1.0, 0.0],
    [0.0, -1.0, -1.0],
];

#[inline]
fn grad_dot(hash: i32, x: f64, y: f64, z: f64) -> f64 {
    let g = GRADIENT[(hash & 15) as usize];
    g[0] * x + g[1] * y + g[2] * z
}

#[inline]
pub fn wrap(x: f64) -> f64 {
    x - long_floor(x / 3.3554432e7 + 0.5) as f64 * 3.3554432e7
}

/// One improved-noise octave: shuffled permutation table and a random offset.
#[derive(Clone, Debug)]
pub struct ImprovedNoise {
    perm: [u8; 256],
    pub xo: f64,
    pub yo: f64,
    pub zo: f64,
}

impl ImprovedNoise {
    pub fn new(random: &mut impl Random) -> ImprovedNoise {
        ImprovedNoise::with_offset_scale(random, 256.0)
    }

    pub fn with_offset_scale(random: &mut impl Random, scale: f64) -> ImprovedNoise {
        let xo = random.next_double() * scale;
        let yo = random.next_double() * scale;
        let zo = random.next_double() * scale;
        let mut perm: [u8; 256] = std::array::from_fn(|i| i as u8);
        for i in 0..256 {
            let j = random.next_int_bounded(256 - i as i32) as usize;
            perm.swap(i, i + j);
        }
        ImprovedNoise { perm, xo, yo, zo }
    }

    #[inline]
    fn p(&self, x: i32) -> i32 {
        self.perm[(x & 0xFF) as usize] as i32
    }

    pub fn get3d(&self, x: f64, y: f64, z: f64) -> f64 {
        self.sample_smeared(x, y, z, 0.0)
    }

    /// `fudge_y`: the smeared variant of the old blended terrain (0 = plain Perlin).
    pub fn sample_smeared(&self, x: f64, y: f64, z: f64, fudge_y_scale: f64) -> f64 {
        let x1 = wrap(x) + self.xo;
        let y1 = wrap(y) + self.yo;
        let z1 = wrap(z) + self.zo;
        let (fx, fy, fz) = (int_floor(x1), int_floor(y1), int_floor(z1));
        let (rx, ry, rz) = (x1 - fx as f64, y1 - fy as f64, z1 - fz as f64);
        let fudged = if fudge_y_scale != 0.0 {
            let limit = if y >= 0.0 && y < ry { y } else { ry };
            ry - (limit / fudge_y_scale + 1e-7).floor() * fudge_y_scale
        } else {
            ry
        };
        self.sample_and_lerp(fx, fy, fz, rx, fudged, rz, ry)
    }

    #[allow(clippy::too_many_arguments)]
    fn sample_and_lerp(&self, x: i32, y: i32, z: i32, rx: f64, ry: f64, rz: f64, ory: f64) -> f64 {
        let x0 = self.p(x);
        let x1 = self.p(x + 1);
        let xy00 = self.p(x0 + y);
        let xy01 = self.p(x0 + y + 1);
        let xy10 = self.p(x1 + y);
        let xy11 = self.p(x1 + y + 1);
        let d000 = grad_dot(self.p(xy00 + z), rx, ry, rz);
        let d100 = grad_dot(self.p(xy10 + z), rx - 1.0, ry, rz);
        let d010 = grad_dot(self.p(xy01 + z), rx, ry - 1.0, rz);
        let d110 = grad_dot(self.p(xy11 + z), rx - 1.0, ry - 1.0, rz);
        let d001 = grad_dot(self.p(xy00 + z + 1), rx, ry, rz - 1.0);
        let d101 = grad_dot(self.p(xy10 + z + 1), rx - 1.0, ry, rz - 1.0);
        let d011 = grad_dot(self.p(xy01 + z + 1), rx, ry - 1.0, rz - 1.0);
        let d111 = grad_dot(self.p(xy11 + z + 1), rx - 1.0, ry - 1.0, rz - 1.0);
        lerp3(smoothstep(rx), smoothstep(ory), smoothstep(rz), d000, d100, d010, d110, d001, d101, d011, d111)
    }
}

/// Simplex noise (End islands).
#[derive(Clone, Debug)]
pub struct SimplexNoise {
    inner: ImprovedNoise,
}

impl SimplexNoise {
    pub fn new(random: &mut impl Random) -> SimplexNoise {
        SimplexNoise { inner: ImprovedNoise::new(random) }
    }

    fn corner(index: i32, x: f64, y: f64, z: f64, base: f64) -> f64 {
        let mut t = base - x * x - y * y - z * z;
        if t < 0.0 {
            0.0
        } else {
            t *= t;
            t * t * grad_dot(index, x, y, z)
        }
    }

    pub fn get2d(&self, x: f64, y: f64) -> f64 {
        let f2 = 0.5 * (3f64.sqrt() - 1.0);
        let g2 = (3.0 - 3f64.sqrt()) / 6.0;
        let xin = x + self.inner.xo;
        let yin = y + self.inner.yo;
        let s = (xin + yin) * f2;
        let i = int_floor(xin + s);
        let j = int_floor(yin + s);
        let t = (i + j) as f64 * g2;
        let x0 = xin - (i as f64 - t);
        let y0 = yin - (j as f64 - t);
        let (i1, j1) = if x0 > y0 { (1, 0) } else { (0, 1) };
        let x1 = x0 - i1 as f64 + g2;
        let y1 = y0 - j1 as f64 + g2;
        let x2 = x0 - 1.0 + 2.0 * g2;
        let y2 = y0 - 1.0 + 2.0 * g2;
        let (ii, jj) = (i & 0xFF, j & 0xFF);
        let p = |v: i32| self.inner.p(v);
        let gi0 = p(ii + p(jj)) % 12;
        let gi1 = p(ii + i1 + p(jj + j1)) % 12;
        let gi2 = p(ii + 1 + p(jj + 1)) % 12;
        70.0 * (SimplexNoise::corner(gi0, x0, y0, 0.0, 0.5) + SimplexNoise::corner(gi1, x1, y1, 0.0, 0.5) + SimplexNoise::corner(gi2, x2, y2, 0.0, 0.5))
    }
}

/// A noise octave of a stack.
#[derive(Clone, Debug)]
pub struct Layer {
    pub noise: ImprovedNoise,
    pub frequency: f64,
    pub amplitude: f64,
    /// smeared Y (BlendedNoise), 0 = plain
    pub fudge_y: f64,
}

#[derive(Clone, Debug, Default)]
pub struct NoiseStack {
    pub layers: Vec<Layer>,
    range: f64,
}

impl NoiseStack {
    pub fn new(layers: Vec<Layer>) -> NoiseStack {
        let range = layers.iter().map(|l| (2.0 + l.fudge_y.abs()) * l.amplitude.abs()).sum();
        NoiseStack { layers, range }
    }

    pub fn range(&self) -> Interval {
        Interval::symmetric(self.range)
    }

    pub fn get3d(&self, x: f64, y: f64, z: f64) -> f64 {
        let mut v = 0.0;
        for l in &self.layers {
            v += l.amplitude * l.noise.sample_smeared(x * l.frequency, y * l.frequency, z * l.frequency, l.fudge_y);
        }
        v
    }
}

/// Parameters of a `worldgen/noise` entry (26.x format: base amplitude and octave, octave count,
/// per-octave amplitude modifiers, normalisation).
#[derive(Clone, Debug)]
pub struct NoiseParams {
    pub base_amplitude: f64,
    pub base_octave: i32,
    pub octave_count: i32,
    /// 0 disabled, 1 enabled, 2 legacy
    pub normalize: u8,
    pub modifiers: Vec<f64>,
}

#[derive(Clone, Debug)]
struct Octave {
    index: i32,
    frequency: f64,
    amplitude: f64,
}

const INPUT_FACTOR: f64 = 1.0181268882175227;
const TARGET_DEVIATION: f64 = 0.3333333333333333;

impl NoiseParams {
    pub fn new(base_amplitude: f64, base_octave: i32, modifiers: &[f64]) -> NoiseParams {
        NoiseParams { base_amplitude, base_octave, octave_count: modifiers.len() as i32, normalize: 1, modifiers: modifiers.to_vec() }
    }

    pub fn from_json(v: &Value) -> NoiseParams {
        let normalize = match &v["normalize"] {
            Value::Bool(b) => *b as u8,
            Value::String(s) => match s.as_str() {
                "disabled" => 0,
                "legacy" => 2,
                _ => 1,
            },
            _ => 1,
        };
        NoiseParams {
            base_amplitude: v["base_amplitude"].as_f64().unwrap_or(1.0),
            base_octave: v["base_octave"].as_i64().unwrap_or(0) as i32,
            octave_count: v["octave_count"].as_i64().unwrap_or(1) as i32,
            normalize,
            modifiers: v["amplitude_modifiers"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default(),
        }
    }

    fn modifier(&self, i: usize) -> f64 {
        self.modifiers.get(i).copied().unwrap_or(1.0)
    }

    fn octaves(&self) -> Vec<Octave> {
        let mut frequency = 2f64.powi(self.base_octave);
        let mut amplitude = self.base_amplitude;
        let n = self.octave_count;
        if self.normalize != 0 {
            amplitude *= 0.5f64.powi(-(n - 1)) / (0.5f64.powi(-n) - 1.0);
        }
        let mut out = Vec::new();
        for i in 0..n.max(0) as usize {
            let m = self.modifier(i);
            if m != 0.0 {
                out.push(Octave { index: self.base_octave + i as i32, frequency, amplitude: amplitude * m });
            }
            frequency *= 2.0;
            amplitude *= 0.5;
        }
        out
    }

    /// (octaves, normalization factor, target amplitude)
    fn layout(&self) -> (Vec<Octave>, f64, f64) {
        let octaves = self.octaves();
        let mut target: f64 = octaves.iter().map(|o| o.amplitude.abs()).sum();
        let variance: f64 = octaves.iter().map(|o| square(0.2702247831245211 * o.amplitude.abs())).sum();
        let deviation = variance.sqrt();
        let mut factor = if deviation == 0.0 { 0.0 } else { target * TARGET_DEVIATION / (deviation * 2f64.sqrt()) };
        if self.normalize == 2 && factor != 0.0 {
            let (mut min, mut max) = (i32::MAX, i32::MIN);
            for i in 0..self.octave_count {
                if self.modifier(i as usize) != 0.0 {
                    min = min.min(i);
                    max = max.max(i);
                }
            }
            let parity_dev = 0.1 * (1.0 + 1.0 / (max - min + 1) as f64);
            let parity = self.base_amplitude * 0.5 * TARGET_DEVIATION / parity_dev;
            target *= parity / factor;
            factor = parity;
        }
        (octaves, factor, target)
    }
}

/// A NormalNoise: two Perlin stacks added, the second at 1.0181268882175227 times the frequency.
#[derive(Clone, Debug)]
pub struct NormalNoise {
    stack: NoiseStack,
    max: f64,
}

impl NormalNoise {
    /// What RandomState does: `params.create(random.fromHashOf(key))`.
    pub fn create(random: &mut impl Random, params: &NoiseParams) -> NormalNoise {
        let (octaves, factor, target) = params.layout();
        let first = random.fork_positional();
        let second = random.fork_positional();
        let mut layers = Vec::with_capacity(octaves.len() * 2);
        for o in &octaves {
            let name = format!("octave_{}", o.index);
            let a = ImprovedNoise::new(&mut first.from_hash_of(&name));
            let b = ImprovedNoise::new(&mut second.from_hash_of(&name));
            let amp = factor * o.amplitude;
            layers.push(Layer { noise: a, frequency: o.frequency, amplitude: amp, fudge_y: 0.0 });
            layers.push(Layer { noise: b, frequency: o.frequency * INPUT_FACTOR, amplitude: amp, fudge_y: 0.0 });
        }
        NormalNoise { stack: NoiseStack::new(layers), max: target * TARGET_DEVIATION * 6.0 }
    }

    /// Nether biome noises on the legacy random (createForLegacyNetherBiome).
    pub fn legacy_nether(random: &mut impl Random, params: &NoiseParams) -> NormalNoise {
        let (_, factor, target) = params.layout();
        let amps: Vec<f64> = if params.modifiers.is_empty() { vec![1.0; params.octave_count.max(0) as usize] } else { params.modifiers.clone() };
        let value_factor = factor * params.base_amplitude;
        let mut layers = Vec::new();
        for (k, l) in legacy_layers(random, params.base_octave, &amps).into_iter().chain(legacy_layers(random, params.base_octave, &amps).into_iter().map(|mut l| {
            l.frequency *= INPUT_FACTOR;
            l
        })).enumerate() {
            let _ = k;
            let mut l = l;
            l.amplitude *= value_factor;
            layers.push(l);
        }
        NormalNoise { stack: NoiseStack::new(layers), max: target * TARGET_DEVIATION * 6.0 }
    }

    #[inline]
    pub fn get(&self, x: f64, y: f64, z: f64) -> f64 {
        self.stack.get3d(x, y, z)
    }

    pub fn range(&self) -> Interval {
        Interval::symmetric(self.max)
    }
}

fn legacy_layers(random: &mut impl Random, first_octave: i32, amplitudes: &[f64]) -> Vec<Layer> {
    let octaves = amplitudes.len() as i32;
    let zero = -first_octave;
    let mut levels: Vec<Option<ImprovedNoise>> = vec![None; octaves as usize];
    let zero_noise = ImprovedNoise::new(random);
    if zero >= 0 && zero < octaves && amplitudes[zero as usize] != 0.0 {
        levels[zero as usize] = Some(zero_noise);
    }
    for i in (0..zero).rev() {
        if i < octaves && amplitudes[i as usize] != 0.0 {
            levels[i as usize] = Some(ImprovedNoise::new(random));
        } else {
            random.consume(262);
        }
    }
    let mut freq = 2f64.powi(-zero);
    let mut amp = 2f64.powi(octaves - 1) / (2f64.powi(octaves) - 1.0);
    let mut out = Vec::new();
    for n in levels {
        if let Some(noise) = n {
            out.push(Layer { noise, frequency: freq, amplitude: amp, fudge_y: 0.0 });
        }
        freq *= 2.0;
        amp /= 2.0;
    }
    out
}

/// The old blended terrain noise (OldBlendedNoise).
#[derive(Clone, Debug)]
pub struct BlendedNoise {
    min_limit: NoiseStack,
    max_limit: NoiseStack,
    main: NoiseStack,
    xz_multiplier: f64,
    y_multiplier: f64,
    xz_factor: f64,
    y_factor: f64,
}

impl BlendedNoise {
    fn stack(random: &mut impl Random, first_octave: i32, smear_y: f64, mut value_factor: f64) -> NoiseStack {
        let octaves = -first_octave + 1;
        let mut factor = 1.0;
        value_factor /= 2f64.powi(octaves) - 1.0;
        // octaves are made from the highest frequency down, as LegacyRandom PerlinNoise does
        let mut layers = Vec::new();
        for _ in (0..octaves).rev() {
            layers.push(Layer { noise: ImprovedNoise::new(random), frequency: factor, amplitude: value_factor, fudge_y: smear_y * factor });
            factor /= 2.0;
            value_factor *= 2.0;
        }
        NoiseStack::new(layers)
    }

    pub fn new(random: &mut impl Random, xz_scale: f64, y_scale: f64, xz_factor: f64, y_factor: f64, smear: f64) -> BlendedNoise {
        let xz_multiplier = 684.412 * xz_scale;
        let y_multiplier = 684.412 * y_scale;
        let limit_smear = y_multiplier * smear;
        let main_smear = limit_smear / y_factor;
        let min_limit = BlendedNoise::stack(random, -15, limit_smear, 0.99998474);
        let max_limit = BlendedNoise::stack(random, -15, limit_smear, 0.99998474);
        let main = BlendedNoise::stack(random, -7, main_smear, 12.75);
        BlendedNoise { min_limit, max_limit, main, xz_multiplier, y_multiplier, xz_factor, y_factor }
    }

    pub fn range(&self) -> Interval {
        Interval::lerp(Interval::of(0.0, 1.0), self.min_limit.range(), self.max_limit.range())
    }

    pub fn sample(&self, x: f64, y: f64, z: f64) -> f64 {
        let (xx, yy, zz) = (x * self.xz_multiplier, y * self.y_multiplier, z * self.xz_multiplier);
        let main = clamp(self.main.get3d(xx / self.xz_factor, yy / self.y_factor, zz / self.xz_factor) + 0.5, 0.0, 1.0);
        if main == 0.0 {
            self.min_limit.get3d(xx, yy, zz)
        } else if main == 1.0 {
            self.max_limit.get3d(xx, yy, zz)
        } else {
            float_lerp(main, self.min_limit.get3d(xx, yy, zz), self.max_limit.get3d(xx, yy, zz))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::Xoroshiro;

    #[test]
    fn normal_noise_spreads_like_vanilla() {
        let params = NoiseParams::new(1.0, -7, &[1.0, 1.0]);
        let mut r = Xoroshiro::new(1);
        let n = NormalNoise::create(&mut r, &params);
        let mut sum = 0.0;
        let mut sum2 = 0.0;
        let count = 20000;
        for i in 0..count {
            let v = n.get(i as f64 * 3.7, 0.0, i as f64 * -1.3);
            assert!(v.abs() <= n.range().max);
            sum += v;
            sum2 += v * v;
        }
        let mean = sum / count as f64;
        let sd = (sum2 / count as f64 - mean * mean).sqrt();
        // vanilla targets a deviation of about 1/3
        assert!(sd > 0.15 && sd < 0.6, "deviation {sd}");
    }
}
