//! Carvers: the old tunnel caves, their rooms and canyons (vanilla's CaveWorldCarver and
//! CanyonWorldCarver, 26.x configs), plus Occator's cave mouths: big openings in the ground,
//! from small pits to colossal craters, that funnel down into the caves.
//!
//! A chunk is carved by every carver started within 8 chunks of it (12 for the mouths), each
//! seeded from its start chunk, so the shapes match across chunk borders. Carved blocks are
//! marked in a mask first and filled afterwards (air, or the aquifer's fluid).

use crate::feature::place::{float, int};
use crate::math::{mth_cos, mth_sin};
use crate::random::{AnyRandom, LegacyRandom, Random};
use crate::registry::Registry;
use serde_json::Value;
use std::f32::consts::PI;

pub enum Kind {
    Cave,
    Canyon,
    /// a funnel from the surface into the caves
    Mouth,
    /// a meteor crater: bowl, raised rim, thrown rocks, scorched floor, a shaft in the middle
    Crater,
    /// a shaft down to a giant cavern with a biome of its own
    Sinkhole,
}

pub struct Carver {
    pub id: String,
    pub def: Value,
    pub kind: Kind,
    probability: f32,
    /// how far (in chunks) it can reach from its start chunk
    pub reach: i32,
}

impl Carver {
    pub fn load(registry: &Registry, id: &str) -> Option<Carver> {
        let def = registry.get("worldgen/carver", id).or_else(|| registry.get("worldgen/configured_carver", id))?.clone();
        // older packs wrap the settings in "config"
        let def = if def["config"].is_object() {
            let mut c = def["config"].clone();
            c["type"] = def["type"].clone();
            c
        } else {
            def
        };
        let kind = match def["type"].as_str().unwrap_or("") {
            "minecraft:cave" | "cave" | "minecraft:nether_cave" => Kind::Cave,
            "minecraft:canyon" | "canyon" => Kind::Canyon,
            "occator:cave_mouth" => Kind::Mouth,
            "occator:crater" => Kind::Crater,
            "occator:sinkhole" => Kind::Sinkhole,
            _ => return None,
        };
        let probability = def["probability"].as_f64().unwrap_or(0.0) as f32;
        // the largest value a provider of the settings can give
        let most = |k: &str| -> f32 {
            let v = &def[k];
            v.as_f64().or(v["max_exclusive"].as_f64()).or(v["max_inclusive"].as_f64()).or(v["max"].as_f64()).unwrap_or(0.0) as f32
        };
        let reach = match kind {
            Kind::Cave | Kind::Canyon => 8,
            Kind::Mouth => ((most("radius") * 2.0 + most("depth") * 2.4 + 24.0) / 16.0).ceil() as i32 + 1,
            Kind::Crater => ((most("radius") * 3.3 + 8.0) / 16.0).ceil() as i32 + 1,
            Kind::Sinkhole => ((most("cavern_radius") * 1.4 + most("depth") * 0.2 + 8.0) / 16.0).ceil() as i32 + 1,
        };
        Some(Carver { id: id.to_string(), def, kind, probability, reach })
    }
}

/// Which blocks of one chunk the carvers took out.
pub struct Mask {
    pub min_y: i32,
    pub max_y: i32,
    bits: Vec<u64>,
    /// carved blocks that become air whatever the aquifer says (mouths and caverns stay open)
    dry: Vec<u64>,
    pub any: bool,
    /// blocks set after carving (lakes): x, y, z, block
    pub fills: Vec<(usize, i32, usize, &'static str)>,
    /// blocks replaced after carving if solid there (scorched crater floors, cavern floors and
    /// lights): x, y, z, block
    pub replace: Vec<(usize, i32, usize, &'static str)>,
    /// blocks stacked on a column's top after carving (crater rims, thrown rocks), bottom first
    pub piles: Vec<(usize, usize, Vec<&'static str>)>,
    /// quarts (x, z in the chunk 0..4, block y) given another biome (caverns with their own life)
    pub biomes: Vec<(usize, i32, usize, u16)>,
}

impl Mask {
    pub fn new(min_y: i32, max_y: i32) -> Mask {
        let h = (max_y - min_y + 1).max(0) as usize;
        let words = (256 * h).div_ceil(64);
        Mask { min_y, max_y, bits: vec![0; words], dry: vec![0; words], any: false, fills: Vec::new(), replace: Vec::new(), piles: Vec::new(), biomes: Vec::new() }
    }

    fn index(&self, x: usize, y: i32, z: usize) -> usize {
        (y - self.min_y) as usize + (z + (x << 4)) * (self.max_y - self.min_y + 1) as usize
    }

    pub fn set(&mut self, x: usize, y: i32, z: usize) {
        if y < self.min_y || y > self.max_y || x > 15 || z > 15 {
            return;
        }
        let i = self.index(x, y, z);
        self.bits[i / 64] |= 1 << (i % 64);
        self.any = true;
    }

    /// Carved, and always air.
    pub fn set_dry(&mut self, x: usize, y: i32, z: usize) {
        if y < self.min_y || y > self.max_y || x > 15 || z > 15 {
            return;
        }
        let i = self.index(x, y, z);
        self.bits[i / 64] |= 1 << (i % 64);
        self.dry[i / 64] |= 1 << (i % 64);
        self.any = true;
    }

    pub fn get(&self, x: usize, y: i32, z: usize) -> bool {
        if y < self.min_y || y > self.max_y || x > 15 || z > 15 {
            return false;
        }
        let i = self.index(x, y, z);
        self.bits[i / 64] >> (i % 64) & 1 != 0
    }

    pub fn is_dry(&self, x: usize, y: i32, z: usize) -> bool {
        if y < self.min_y || y > self.max_y || x > 15 || z > 15 {
            return false;
        }
        let i = self.index(x, y, z);
        self.dry[i / 64] >> (i % 64) & 1 != 0
    }
}

/// What a carver needs to know about the world it runs in.
pub struct Ctx<'a> {
    pub seed: i64,
    pub min_y: i32,
    pub height: i32,
    pub sea_level: i32,
    /// the dimension's biomes (by index), for caverns that bring their own
    pub biome_names: &'a [String],
    /// the real top of each column of the chunk being carved (z * 16 + x), before carving
    pub tops: &'a [i32],
}

/// The large-feature seed vanilla carvers use (world seed + carver index, per start chunk).
pub fn start_random(seed: i64, cx: i32, cz: i32) -> AnyRandom {
    AnyRandom::Legacy(LegacyRandom::from_large_feature_seed(seed, cx, cz))
}

/// Runs one carver started in chunk (sx, sz) over the chunk (cx, cz). `surface` gives the rough
/// surface height of a column (the mouths need it).
#[allow(clippy::too_many_arguments)]
pub fn carve(c: &Carver, ctx: &Ctx, r: &mut AnyRandom, sx: i32, sz: i32, cx: i32, cz: i32, mask: &mut Mask, surface: &mut dyn FnMut(i32, i32) -> i32) {
    if r.next_float() > c.probability {
        return;
    }
    match c.kind {
        Kind::Cave => cave(&c.def, ctx, r, sx, sz, cx, cz, mask),
        Kind::Canyon => canyon(&c.def, ctx, r, sx, sz, cx, cz, mask),
        Kind::Mouth => mouth(&c.def, ctx, r, sx, sz, cx, cz, mask, surface),
        Kind::Crater => crater(&c.def, ctx, r, sx, sz, cx, cz, mask, surface),
        Kind::Sinkhole => sinkhole(&c.def, ctx, r, sx, sz, cx, cz, mask, surface),
    }
}

/// HeightProvider with vertical anchors, for the carvers' start height.
fn height(v: &Value, ctx: &Ctx, r: &mut AnyRandom) -> i32 {
    let anchor = |a: &Value| -> i32 {
        if let Some(y) = a["absolute"].as_i64() {
            y as i32
        } else if let Some(y) = a["above_bottom"].as_i64() {
            ctx.min_y + y as i32
        } else if let Some(y) = a["below_top"].as_i64() {
            ctx.min_y + ctx.height - 1 - y as i32
        } else {
            a.as_i64().unwrap_or(0) as i32
        }
    };
    let between = |r: &mut AnyRandom, a: i32, b: i32| if b <= a { a } else { a + r.next_int_bounded(b - a + 1) };
    if let Some(y) = v.as_i64() {
        return y as i32;
    }
    let (lo, hi) = (anchor(&v["min_inclusive"]), anchor(&v["max_inclusive"]));
    match v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
        "constant" => anchor(&v["value"]),
        "trapezoid" => {
            if lo > hi {
                return lo;
            }
            let plateau = v["plateau"].as_i64().unwrap_or(0) as i32;
            let k = hi - lo;
            if plateau >= k {
                between(r, lo, hi)
            } else {
                let l = (k - plateau) / 2;
                lo + between(r, 0, k - l) + between(r, 0, l)
            }
        }
        "very_biased_to_bottom" => {
            let inner = v["inner"].as_i64().unwrap_or(1) as i32;
            if hi - lo - inner < 0 {
                return lo;
            }
            let upper = between(r, lo + inner, hi);
            let biased = between(r, lo, upper - 1);
            between(r, lo, biased - 1 + inner)
        }
        "biased_to_bottom" => {
            let inner = v["inner"].as_i64().unwrap_or(1) as i32;
            let a = r.next_int_bounded((hi - lo - inner + 1).max(1));
            lo + r.next_int_bounded(a + inner)
        }
        // uniform
        _ => {
            if lo > hi {
                lo
            } else {
                between(r, lo, hi)
            }
        }
    }
}

/// A float provider, or `default` when the field is missing.
fn fl(v: &Value, r: &mut AnyRandom, default: f32) -> f32 {
    if v.is_null() { default } else { float(v, r) }
}

fn can_reach(cx: i32, cz: i32, x: f64, z: f64, step: i32, steps: i32, thickness: f32) -> bool {
    let (dx, dz) = (x - (cx * 16 + 8) as f64, z - (cz * 16 + 8) as f64);
    let left = (steps - step) as f64;
    let rr = (thickness + 2.0 + 16.0) as f64;
    dx * dx + dz * dz - left * left <= rr * rr
}

#[allow(clippy::too_many_arguments)]
fn ellipsoid(cx: i32, cz: i32, x: f64, y: f64, z: f64, h: f64, v: f64, mask: &mut Mask, skip: &dyn Fn(f64, f64, f64, i32) -> bool) {
    let (mx, mz) = ((cx * 16 + 8) as f64, (cz * 16 + 8) as f64);
    let reach = 16.0 + h * 2.0;
    if (x - mx).abs() > reach || (z - mz).abs() > reach {
        return;
    }
    let (bx, bz) = (cx * 16, cz * 16);
    let x0 = (((x - h).floor() as i32 - bx) - 1).max(0);
    let x1 = ((x + h).floor() as i32 - bx).clamp(0, 15);
    let y0 = ((y - v).floor() as i32 - 1).max(mask.min_y);
    let y1 = ((y + v).floor() as i32 + 1).min(mask.max_y);
    let z0 = (((z - h).floor() as i32 - bz) - 1).max(0);
    let z1 = ((z + h).floor() as i32 - bz).clamp(0, 15);
    for xi in x0..=x1 {
        let xd = ((bx + xi) as f64 + 0.5 - x) / h;
        for zi in z0..=z1 {
            let zd = ((bz + zi) as f64 + 0.5 - z) / h;
            if xd * xd + zd * zd >= 1.0 {
                continue;
            }
            for wy in (y0 + 1..=y1).rev() {
                let yd = (wy as f64 - 0.5 - y) / v;
                if !skip(xd, yd, zd, wy) {
                    mask.set(xi as usize, wy, zi as usize);
                }
            }
        }
    }
}

// ---------------------------------------------------------------- caves

#[allow(clippy::too_many_arguments)]
fn cave(def: &Value, ctx: &Ctx, r: &mut AnyRandom, sx: i32, sz: i32, cx: i32, cz: i32, mask: &mut Mask) {
    let max_distance = (4 * 2 - 1) << 4;
    let count = int(&def["count"], r);
    for _ in 0..count {
        let x = (sx << 4) + r.next_int_bounded(16);
        let y = height(&def["y"], ctx, r) as f64;
        let z = (sz << 4) + r.next_int_bounded(16);
        let hrm = fl(&def["horizontal_radius_multiplier"], r, 1.0) as f64;
        let vrm = fl(&def["vertical_radius_multiplier"], r, 1.0) as f64;
        let svrm = fl(&def["start_vertical_radius_multiplier"], r, 1.0) as f64;
        let floor = fl(&def["floor_level"], r, -0.7) as f64;
        let tunnels = if r.next_int_bounded(4) == 0 {
            let room_y = fl(&def["room_vertical_radius_multiplier"], r, 1.0) as f64;
            let thickness = 1.0 + r.next_float() * 6.0;
            let h = 1.5 + (mth_sin(PI / 2.0) * thickness) as f64;
            ellipsoid(cx, cz, x as f64 + 1.0, y, z as f64, h, h * room_y, mask, &|xd, yd, zd, _| yd <= floor || xd * xd + yd * yd + zd * zd >= 1.0);
            1 + r.next_int_bounded(4)
        } else {
            1
        };
        for _ in 0..tunnels {
            let yaw = r.next_float() * PI * 2.0;
            let pitch = (r.next_float() - 0.5) / 4.0;
            let mut thickness = fl(&def["thickness"], r, 1.0);
            if def["weird_thickness_bias"].as_bool().unwrap_or(false) && r.next_int_bounded(10) == 0 {
                thickness *= r.next_float() * r.next_float() * 3.0 + 1.0;
            }
            let distance = max_distance - r.next_int_bounded(max_distance / 4);
            let seed = r.next_long();
            tunnel(cx, cz, mask, seed, [x as f64, y, z as f64], hrm, vrm, thickness, yaw, pitch, 0, distance, svrm, floor);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn tunnel(cx: i32, cz: i32, mask: &mut Mask, seed: i64, start: [f64; 3], hrm: f64, vrm: f64, thickness: f32, mut yaw: f32, mut pitch: f32, step: i32, dist: i32, y_scale: f64, floor: f64) {
    let mut r = AnyRandom::Legacy(LegacyRandom::new(seed));
    let [mut x, mut y, mut z] = start;
    let split = r.next_int_bounded(dist / 2) + dist / 4;
    let steep = r.next_int_bounded(6) == 0;
    let (mut yaw_d, mut pitch_d) = (0.0f32, 0.0f32);
    for s in step..dist {
        let h = 1.5 + (mth_sin(PI * s as f32 / dist as f32) * thickness) as f64;
        let v = h * y_scale;
        let cp = mth_cos(pitch);
        x += (mth_cos(yaw) * cp) as f64;
        y += mth_sin(pitch) as f64;
        z += (mth_sin(yaw) * cp) as f64;
        pitch = pitch * if steep { 0.92 } else { 0.7 } + pitch_d * 0.1;
        yaw += yaw_d * 0.1;
        pitch_d = pitch_d * 0.9 + (r.next_float() - r.next_float()) * r.next_float() * 2.0;
        yaw_d = yaw_d * 0.75 + (r.next_float() - r.next_float()) * r.next_float() * 4.0;
        if s == split && thickness > 1.0 {
            let (a, ta) = (r.next_long(), r.next_float() * 0.5 + 0.5);
            tunnel(cx, cz, mask, a, [x, y, z], hrm, vrm, ta, yaw - PI / 2.0, pitch / 3.0, s, dist, 1.0, floor);
            let (b, tb) = (r.next_long(), r.next_float() * 0.5 + 0.5);
            tunnel(cx, cz, mask, b, [x, y, z], hrm, vrm, tb, yaw + PI / 2.0, pitch / 3.0, s, dist, 1.0, floor);
            return;
        }
        if r.next_int_bounded(4) != 0 {
            if !can_reach(cx, cz, x, z, s, dist, thickness) {
                return;
            }
            ellipsoid(cx, cz, x, y, z, h * hrm, v * vrm, mask, &|xd, yd, zd, _| yd <= floor || xd * xd + yd * yd + zd * zd >= 1.0);
        }
    }
}

// ---------------------------------------------------------------- canyons

#[allow(clippy::too_many_arguments)]
fn canyon(def: &Value, ctx: &Ctx, r: &mut AnyRandom, sx: i32, sz: i32, cx: i32, cz: i32, mask: &mut Mask) {
    let shape = &def["shape"];
    let max_distance = (4 * 2 - 1) * 16;
    let x = (sx << 4) + r.next_int_bounded(16);
    let y = height(&def["y"], ctx, r);
    let z = (sz << 4) + r.next_int_bounded(16);
    let yaw = r.next_float() * PI * 2.0;
    let pitch = fl(&def["vertical_rotation"], r, 0.0);
    let y_scale = fl(&shape["y_scale"], r, 3.0) as f64;
    let thickness = fl(&shape["thickness"], r, 2.0);
    let distance = (max_distance as f32 * fl(&shape["distance_factor"], r, 1.0)) as i32;
    let seed = r.next_long();

    let mut r = AnyRandom::Legacy(LegacyRandom::new(seed));
    // width per height: the walls are rough
    let smooth = shape["width_smoothness"].as_i64().unwrap_or(3).max(1) as i32;
    let mut widths = vec![0f32; ctx.height.max(1) as usize];
    let mut w = 1.0f32;
    for (i, item) in widths.iter_mut().enumerate() {
        if i == 0 || r.next_int_bounded(smooth) == 0 {
            w = 1.0 + r.next_float() * r.next_float();
        }
        *item = w * w;
    }
    let (default_f, center_f) = (shape["vertical_radius_default_factor"].as_f64().unwrap_or(1.0) as f32, shape["vertical_radius_center_factor"].as_f64().unwrap_or(0.0) as f32);
    let (mut x, mut y, mut z) = (x as f64, y as f64, z as f64);
    let (mut yaw, mut pitch) = (yaw, pitch);
    let (mut yaw_d, mut pitch_d) = (0.0f32, 0.0f32);
    let min_y = ctx.min_y;
    for s in 0..distance {
        let mut h = 1.5 + (mth_sin(s as f32 * PI / distance as f32) * thickness) as f64;
        let v = h * y_scale;
        h *= fl(&shape["horizontal_radius_factor"], &mut r, 1.0) as f64;
        let along = 1.0 - (0.5 - s as f32 / distance as f32).abs() * 2.0;
        let v = (default_f + center_f * along) as f64 * v * (r.next_float() * 0.25 + 0.75) as f64;
        let cp = mth_cos(pitch);
        x += (mth_cos(yaw) * cp) as f64;
        y += mth_sin(pitch) as f64;
        z += (mth_sin(yaw) * cp) as f64;
        pitch = pitch * 0.7 + pitch_d * 0.05;
        yaw += yaw_d * 0.05;
        pitch_d = pitch_d * 0.8 + (r.next_float() - r.next_float()) * r.next_float() * 2.0;
        yaw_d = yaw_d * 0.5 + (r.next_float() - r.next_float()) * r.next_float() * 4.0;
        if r.next_int_bounded(4) != 0 {
            if !can_reach(cx, cz, x, z, s, distance, thickness) {
                return;
            }
            ellipsoid(cx, cz, x, y, z, h, v, mask, &|xd, yd, zd, wy| {
                let i = (wy - min_y) as usize;
                i == 0 || (xd * xd + zd * zd) * widths[(i - 1).min(widths.len() - 1)] as f64 + yd * yd / 6.0 >= 1.0
            });
        }
    }
}

// ---------------------------------------------------------------- cave mouths

/// A number in [0, 1) for a column, from the world seed: decisions that must not depend on the
/// order chunks are made in.
fn hash01(seed: i64, x: i32, z: i32, salt: i32) -> f32 {
    let mut h = seed as u64 ^ (x as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (z as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F) ^ (salt as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    h = h.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Rough shapes: a big (~30 blocks) and a small (~8 blocks) 3D noise from the world seed, so
/// openings get ledges, bulges and crooked shafts instead of smooth rings.
struct Rough {
    big: std::sync::Arc<crate::noise::NormalNoise>,
    small: std::sync::Arc<crate::noise::NormalNoise>,
}

impl Rough {
    fn of(seed: i64) -> Rough {
        thread_local! {
            static CACHE: std::cell::RefCell<std::collections::HashMap<i64, (std::sync::Arc<crate::noise::NormalNoise>, std::sync::Arc<crate::noise::NormalNoise>)>> = std::cell::RefCell::new(std::collections::HashMap::new());
        }
        let (big, small) = CACHE.with(|c| {
            c.borrow_mut()
                .entry(seed)
                .or_insert_with(|| {
                    use crate::noise::{NoiseParams, NormalNoise};
                    let mut r = LegacyRandom::new(seed ^ 0x6F63_6361_746F_72);
                    let big = NormalNoise::create(&mut r, &NoiseParams::new(1.0, -5, &[1.0, 1.0, 0.5]));
                    let small = NormalNoise::create(&mut r, &NoiseParams::new(1.0, -3, &[1.0, 0.5]));
                    (std::sync::Arc::new(big), std::sync::Arc::new(small))
                })
                .clone()
        });
        Rough { big, small }
    }

    /// A radius factor around 1.
    fn factor(&self, x: f32, y: f32, z: f32, strength: f32) -> f32 {
        let (x, y, z) = (x as f64, y as f64, z as f64);
        (1.0 + strength * (0.75 * self.big.get(x, y * 1.4, z) + 0.3 * self.small.get(x, y, z)) as f32).max(0.25)
    }

    /// A sideways drift for a shaft at height y, up to `amount` blocks.
    fn drift(&self, y: f32, salt: f32, amount: f32) -> (f32, f32) {
        let y = y as f64 * 0.5;
        ((self.big.get(salt as f64, y, 0.0) as f32) * amount, (self.big.get(0.0, y, salt as f64 + 517.0) as f32) * amount)
    }
}

/// Wavy edges: a radius factor around 1 by angle (and height).
struct Waves(Vec<(f32, f32, f32)>);

impl Waves {
    fn new(r: &mut AnyRandom, wobble: f32) -> Waves {
        Waves((1..=4).map(|k| (k as f32 + 1.0, r.next_float() * wobble / k as f32, r.next_float() * PI * 2.0)).collect())
    }

    fn at(&self, angle: f32, y: f32) -> f32 {
        1.0 + self.0.iter().map(|(k, a, p)| a * (k * angle + p + y * 0.07).sin()).sum::<f32>()
    }
}

/// Whether the chunk (cx, cz) is within `extent` blocks of (x, z).
fn near(cx: i32, cz: i32, x: f32, z: f32, extent: f32) -> bool {
    let (bx, bz) = ((cx * 16) as f32, (cz * 16) as f32);
    let (nx, nz) = (x.clamp(bx, bx + 16.0), z.clamp(bz, bz + 16.0));
    (nx - x).powi(2) + (nz - z).powi(2) <= extent * extent
}

/// Air from `from` up to well above the ground in a widening cone, so hills next to an opening
/// never leave a lid over it.
#[allow(clippy::too_many_arguments)]
fn open_above(mask: &mut Mask, cx: i32, cz: i32, x0: f32, z0: f32, ground: i32, radius: f32, waves: &Waves, from: i32, rough: &Rough) {
    let (bx, bz) = ((cx * 16) as f32, (cz * 16) as f32);
    let top = (ground + 24 + radius as i32).min(mask.max_y);
    for xi in 0..16 {
        let wx = bx + xi as f32 + 0.5;
        for zi in 0..16 {
            let wz = bz + zi as f32 + 0.5;
            let (dx, dz) = (wx - x0, wz - z0);
            let d = (dx * dx + dz * dz).sqrt();
            let w = waves.at(dz.atan2(dx), ground as f32);
            for y in from.max(ground - 2)..=top {
                // opens up 1 block sideways per block up: slopes, not walls
                let rad = radius * w * rough.factor(wx, y as f32, wz, 0.3) + (y - ground).max(0) as f32 * (0.8 + 0.6 * rough.factor(wx, 0.0, wz, 0.5));
                if d < rad {
                    mask.set_dry(xi, y, zi);
                }
            }
        }
    }
}

/// A path of round blobs: (x, y, z, radius).
type Blobs = Vec<(f32, f32, f32, f32)>;

/// A winding way down: from `start` it turns, steepens and levels off as it goes, its radius
/// shrinking from `r0` to `r1`, until it is `drop` blocks lower (or its length runs out). Side
/// branches split off now and then. Every random number is drawn here, before any carving.
#[allow(clippy::too_many_arguments)]
fn winding(r: &mut AnyRandom, start: [f32; 3], r0: f32, r1: f32, drop: f32, wind: f32, branches: f32, out: &mut Blobs, depth: u32) {
    let [mut x, mut y, mut z] = start;
    let mut yaw = r.next_float() * PI * 2.0;
    let mut pitch = -1.25f32;
    let (mut yaw_d, mut pitch_d) = (0.0f32, 0.0f32);
    let length = drop * 2.2 + r0 * 2.0;
    let mut travelled = 0.0f32;
    let bottom = start[1] - drop;
    while travelled < length && y > bottom {
        let t = ((start[1] - y) / drop).clamp(0.0, 1.0).max(travelled / length);
        let rad = r1 + (r0 - r1) * (1.0 - t).powf(1.4);
        out.push((x, y, z, rad));
        let step = (rad * 0.33).max(1.0);
        yaw_d = yaw_d * 0.8 + (r.next_float() - 0.5) * 0.35 * wind;
        pitch_d = pitch_d * 0.7 + (r.next_float() - 0.5) * 0.3 * wind;
        yaw += yaw_d;
        pitch = (pitch + pitch_d).clamp(-1.5, -0.3);
        x += yaw.cos() * pitch.cos() * step;
        z += yaw.sin() * pitch.cos() * step;
        y += pitch.sin() * step;
        travelled += step;
        // a branch going off sideways now and then
        if depth < 2 && rad > 4.0 && r.next_float() < branches * step / length {
            let b = [x, y, z];
            winding(r, b, rad * 0.6, (rad * 0.3).max(2.0), drop * (1.0 - t) * 0.6 + 6.0, wind * 1.3, branches * 0.5, out, depth + 1);
        }
    }
    out.push((x, y, z, r1 * 1.8 + 2.0));
}

fn blobs_near(blobs: &Blobs, cx: i32, cz: i32, extra: f32) -> bool {
    let (bx, bz) = ((cx * 16) as f32, (cz * 16) as f32);
    blobs.iter().any(|&(x, _, z, rad)| {
        let reach = rad * 1.6 + extra;
        x + reach >= bx && x - reach <= bx + 16.0 && z + reach >= bz && z - reach <= bz + 16.0
    })
}

/// Carves the blobs, each made rough (ledges, bulges) by the noise.
fn carve_blobs(mask: &mut Mask, cx: i32, cz: i32, blobs: &Blobs, rough: &Rough, strength: f32) {
    let (bx, bz) = (cx * 16, cz * 16);
    for &(x, y, z, rad) in blobs {
        let reach = rad * (1.0 + strength * 1.1);
        if x + reach < bx as f32 || x - reach > (bx + 16) as f32 || z + reach < bz as f32 || z - reach > (bz + 16) as f32 {
            continue;
        }
        let x0 = ((x - reach).floor() as i32 - bx).max(0);
        let x1 = ((x + reach).ceil() as i32 - bx).min(15);
        let z0 = ((z - reach).floor() as i32 - bz).max(0);
        let z1 = ((z + reach).ceil() as i32 - bz).min(15);
        let (y0, y1) = ((y - reach).floor() as i32, (y + reach).ceil() as i32);
        for xi in x0..=x1 {
            let wx = (bx + xi) as f32 + 0.5;
            for zi in z0..=z1 {
                let wz = (bz + zi) as f32 + 0.5;
                for wy in y0..=y1 {
                    let (dx, dy, dz) = (wx - x, (wy as f32 + 0.5 - y) * 1.15, wz - z);
                    let d2 = dx * dx + dy * dy + dz * dz;
                    if d2 >= reach * reach {
                        continue;
                    }
                    let rr = rad * rough.factor(wx, wy as f32, wz, strength);
                    if d2 < rr * rr {
                        mask.set_dry(xi as usize, wy, zi as usize);
                    }
                }
            }
        }
    }
}

/// An opening from the surface down into the caves: wide at the top, it winds and twists its
/// way down (with side branches), narrowing to a throat and ending in a chamber, tearing through
/// whatever is in the way. Settings: radius, depth (providers), throat (throat radius / radius),
/// wind (how much it turns, default 1), branches (how many side branches, default 1), wobble.
#[allow(clippy::too_many_arguments)]
fn mouth(def: &Value, ctx: &Ctx, r: &mut AnyRandom, sx: i32, sz: i32, cx: i32, cz: i32, mask: &mut Mask, surface: &mut dyn FnMut(i32, i32) -> i32) {
    // every random number first, the same for every chunk the mouth touches
    let x0 = (sx * 16 + r.next_int_bounded(16)) as f32 + 0.5;
    let z0 = (sz * 16 + r.next_int_bounded(16)) as f32 + 0.5;
    let radius = fl(&def["radius"], r, 10.0).max(3.0);
    let depth = fl(&def["depth"], r, 40.0).max(8.0);
    let throat = fl(&def["throat"], r, 0.3).clamp(0.08, 1.0);
    let wind = def["wind"].as_f64().unwrap_or(1.0) as f32;
    let branches = def["branches"].as_f64().unwrap_or(1.0) as f32;
    let wobble = def["wobble"].as_f64().unwrap_or(0.3) as f32;
    let waves = Waves::new(r, wobble);
    let seed = r.next_long();
    // quick test before drawing the path: it stays within about its depth of the start
    if !near(cx, cz, x0, z0, radius * 2.0 + depth * 2.4 + 24.0) {
        return;
    }
    // no mouths under the sea
    let ground = surface(x0 as i32, z0 as i32);
    if ground <= ctx.sea_level + 2 {
        return;
    }
    let mut pr = AnyRandom::Legacy(LegacyRandom::new(seed));
    let mut blobs = Blobs::new();
    let drop = depth.min((ground - ctx.min_y - 14) as f32);
    winding(&mut pr, [x0, ground as f32 + radius * 0.2, z0], radius, (radius * throat).max(2.0), drop, wind, branches, &mut blobs, 0);
    if std::env::var_os("MOUTH_DEBUG").is_some() && (sx, sz) == (cx, cz) {
        eprintln!("mouth at {},{} ground {ground}: radius {radius:.0}, depth {depth:.0}, {} blobs", x0 as i32, z0 as i32, blobs.len());
    }
    let rough = Rough::of(ctx.seed);
    if blobs_near(&blobs, cx, cz, 4.0) {
        carve_blobs(mask, cx, cz, &blobs, &rough, 0.35);
    }
    if near(cx, cz, x0, z0, radius * 2.5 + 40.0) {
        open_above(mask, cx, cz, x0, z0, ground, radius * 0.9, &waves, ground, &rough);
    }
}

const SCORCH: [(&str, u32); 8] = [
    ("minecraft:blackstone", 30),
    ("minecraft:basalt", 18),
    ("minecraft:tuff", 18),
    ("minecraft:gravel", 12),
    ("minecraft:magma_block", 8),
    ("minecraft:coal_block", 4),
    ("minecraft:obsidian", 4),
    ("minecraft:crying_obsidian", 1),
];
const ROCKS: [(&str, u32); 8] = [
    ("minecraft:cobblestone", 30),
    ("minecraft:stone", 20),
    ("minecraft:andesite", 12),
    ("minecraft:tuff", 12),
    ("minecraft:gravel", 10),
    ("minecraft:blackstone", 8),
    ("minecraft:coarse_dirt", 6),
    ("minecraft:mossy_cobblestone", 4),
];

fn pick(list: &[(&'static str, u32)], t: f32) -> &'static str {
    let total: u32 = list.iter().map(|x| x.1).sum();
    let mut k = (t * total as f32) as u32;
    for (n, w) in list {
        if k < *w {
            return n;
        }
        k -= w;
    }
    list[0].0
}

/// A meteor crater (with no meteor): a wide bowl, a raised rim, rocks thrown all around, a
/// scorched floor and a shaft in the middle down into the caves. Settings: radius, depth (of the
/// bowl, as a fraction of the radius), shaft (shaft depth in blocks), wobble.
#[allow(clippy::too_many_arguments)]
fn crater(def: &Value, ctx: &Ctx, r: &mut AnyRandom, sx: i32, sz: i32, cx: i32, cz: i32, mask: &mut Mask, surface: &mut dyn FnMut(i32, i32) -> i32) {
    let x0 = (sx * 16 + r.next_int_bounded(16)) as f32 + 0.5;
    let z0 = (sz * 16 + r.next_int_bounded(16)) as f32 + 0.5;
    let radius = fl(&def["radius"], r, 20.0).max(6.0);
    let depth = radius * fl(&def["depth"], r, 0.35);
    let shaft = fl(&def["shaft"], r, 40.0);
    let wobble = def["wobble"].as_f64().unwrap_or(0.15) as f32;
    let waves = Waves::new(r, wobble);
    let salt = r.next_int_bounded(1 << 20);
    if !near(cx, cz, x0, z0, radius * 3.2 * (1.0 + wobble)) {
        return;
    }
    let ground = surface(x0 as i32, z0 as i32);
    if ground <= ctx.sea_level + 1 {
        return;
    }
    if std::env::var_os("MOUTH_DEBUG").is_some() && (sx, sz) == (cx, cz) {
        eprintln!("crater at {},{} ground {ground}: radius {radius:.0}, depth {depth:.0}", x0 as i32, z0 as i32);
    }
    let rim_height = (depth * 0.28).max(2.0);
    let (bx, bz) = (cx * 16, cz * 16);
    let throat = radius * 0.16 + 1.5;
    let rough = Rough::of(ctx.seed);
    for xi in 0..16usize {
        let wx = (bx + xi as i32) as f32 + 0.5;
        for zi in 0..16usize {
            let wz = (bz + zi as i32) as f32 + 0.5;
            let (dx, dz) = (wx - x0, wz - z0);
            let d = (dx * dx + dz * dz).sqrt();
            let rr = d / (radius * waves.at(dz.atan2(dx), 0.0) * rough.factor(wx, 0.0, wz, 0.22));
            let (gx, gz) = (bx + xi as i32, bz + zi as i32);
            let h = |salt2: i32| hash01(ctx.seed, gx, gz, salt.wrapping_add(salt2));
            if rr < 1.0 {
                // the bowl, pressed into the real ground of each column (so its edge always
                // meets the surface, slopes and hills included), everything above it open
                let local = ctx.tops[zi * 16 + xi];
                // a bumpy floor: humps and hollows, deeper towards the middle
                let bumps = (rough.factor(wx, 50.0, wz, 1.0) - 1.0) * depth * 0.18;
                let floor = local as f32 - depth * (1.0 - rr * rr) + bumps + (h(1) - 0.5) * 1.2;
                let floor = floor as i32;
                for y in floor + 1..=(local + 4).min(mask.max_y) {
                    mask.set_dry(xi, y, zi);
                }
                if h(2) < 0.15 + 0.6 * (1.0 - rr) {
                    let t = h(3);
                    let s = if rr > 0.45 { pick(&SCORCH[..4], t) } else { pick(&SCORCH, t) };
                    mask.replace.push((xi, floor, zi, s));
                }
                // fallen rocks on the floor
                if h(4) < 0.025 {
                    let n = 1 + (h(5) * 3.0) as usize;
                    mask.piles.push((xi, zi, (0..n).map(|i| pick(&ROCKS, h(6 + i as i32))).collect()));
                }
            } else if rr < 1.35 {
                // the rim
                let bump = (PI * (rr - 1.0) / 0.35).sin().max(0.0);
                let n = (rim_height * bump * (0.8 + h(7) * 0.4)) as usize;
                if n > 0 {
                    let mut pile: Vec<&'static str> = (0..n).map(|i| if i + 2 >= n { "minecraft:dirt" } else { pick(&ROCKS, h(8 + i as i32)) }).collect();
                    *pile.last_mut().unwrap() = if h(30) < 0.25 { pick(&ROCKS, h(31)) } else { "minecraft:grass_block" };
                    mask.piles.push((xi, zi, pile));
                }
            } else if rr < 3.2 {
                // rocks thrown out: fewer the farther
                let chance = 0.14 * (3.2 - rr) / 1.85;
                if h(40) < chance {
                    let n = if rr < 1.8 && h(41) < 0.4 { 2 + (h(42) * 2.0) as usize } else { 1 };
                    mask.piles.push((xi, zi, (0..n).map(|i| pick(&ROCKS, h(43 + i as i32))).collect()));
                }
            }
            // the shaft from the middle into the caves
            // the shaft: crooked, wider and narrower as it goes, flaring into the bowl
            let bottom = ((ground as f32 - depth - shaft) as i32).max(ctx.min_y + 10);
            let shaft_top = ctx.tops[zi * 16 + xi] - (depth * 0.4) as i32;
            if d < throat * 3.5 + 8.0 {
                for y in bottom..=shaft_top {
                    let (mx, mz) = rough.drift(y as f32, x0 + 3.0, throat * 1.4);
                    let (ex, ez) = (wx - x0 - mx, wz - z0 - mz);
                    let up = ((y - bottom) as f32 / (shaft_top - bottom).max(1) as f32).powi(3);
                    let rad = throat * (1.0 + up * 1.8) * rough.factor(wx, y as f32, wz, 0.45);
                    if ex * ex + ez * ez < rad * rad {
                        mask.set_dry(xi, y, zi);
                    }
                }
            }
        }
    }
}

/// A shaft from the surface down to a giant cavern with its own biome (lush caves, the packs'
/// cave biomes): a flat floor with a lake, light coming from the shaft and from glowing blocks
/// in the ceiling. Settings: radius (of the shaft), depth (ground to cavern ceiling),
/// cavern_radius, cavern_height, biomes (ids; the first one the dimension has is used, picked at
/// random), floor (block), wobble.
#[allow(clippy::too_many_arguments)]
fn sinkhole(def: &Value, ctx: &Ctx, r: &mut AnyRandom, sx: i32, sz: i32, cx: i32, cz: i32, mask: &mut Mask, surface: &mut dyn FnMut(i32, i32) -> i32) {
    let x0 = (sx * 16 + r.next_int_bounded(16)) as f32 + 0.5;
    let z0 = (sz * 16 + r.next_int_bounded(16)) as f32 + 0.5;
    let opening = fl(&def["radius"], r, 12.0).max(4.0);
    let depth = fl(&def["depth"], r, 30.0).max(8.0);
    let cr = fl(&def["cavern_radius"], r, 50.0).max(12.0);
    let chh = fl(&def["cavern_height"], r, 36.0).max(10.0) / 2.0;
    let wobble = def["wobble"].as_f64().unwrap_or(0.25) as f32;
    let waves = Waves::new(r, wobble);
    let lake_angle = r.next_float() * PI * 2.0;
    let choice: Vec<u16> = def["biomes"].as_array().into_iter().flatten().filter_map(|b| b.as_str()).filter_map(|b| ctx.biome_names.iter().position(|n| n == b)).map(|i| i as u16).collect();
    let biome = (!choice.is_empty()).then(|| choice[r.next_int_bounded(choice.len() as i32) as usize]);
    let salt = r.next_int_bounded(1 << 20);
    if !near(cx, cz, x0, z0, cr * (1.0 + wobble) * 1.3 + 8.0) {
        return;
    }
    let ground = surface(x0 as i32, z0 as i32);
    if ground <= ctx.sea_level + 2 {
        return;
    }
    let ceiling = ground - depth as i32;
    let center = (ceiling as f32 - chh).max((ctx.min_y + 12) as f32 + chh);
    let floor_y = (center - chh * 0.55) as i32;
    if std::env::var_os("MOUTH_DEBUG").is_some() && (sx, sz) == (cx, cz) {
        eprintln!("sinkhole at {},{} ground {ground}: opening {opening:.0}, cavern {cr:.0}x{:.0} at {center:.0}, biome {:?}", x0 as i32, z0 as i32, chh * 2.0, biome.map(|b| &ctx.biome_names[b as usize]));
    }
    let floor_block: &'static str = match def["floor"].as_str() {
        Some("minecraft:grass_block") => "minecraft:grass_block",
        Some("minecraft:mud") => "minecraft:mud",
        Some("minecraft:rooted_dirt") => "minecraft:rooted_dirt",
        _ => "minecraft:moss_block",
    };
    let rough = Rough::of(ctx.seed);
    // the way down: winding from the surface to the cavern's roof
    let mut pr = AnyRandom::Legacy(LegacyRandom::new(ctx.seed ^ ((x0 as i64) << 20) ^ z0 as i64));
    let mut blobs = Blobs::new();
    let roof = center + chh * 0.6;
    winding(&mut pr, [x0, ground as f32 + opening * 0.2, z0], opening, opening * 0.7, ground as f32 - roof, 0.7, 0.4, &mut blobs, 0);
    if blobs_near(&blobs, cx, cz, 4.0) {
        carve_blobs(mask, cx, cz, &blobs, &rough, 0.35);
    }
    let (lx, lz) = (x0 + mth_cos(lake_angle) * cr * 0.4, z0 + mth_sin(lake_angle) * cr * 0.4);
    let lake_r = cr * 0.28;
    let (bx, bz) = (cx * 16, cz * 16);
    for xi in 0..16usize {
        let wx = (bx + xi as i32) as f32 + 0.5;
        for zi in 0..16usize {
            let wz = (bz + zi as i32) as f32 + 0.5;
            let (dx, dz) = (wx - x0, wz - z0);
            let d = (dx * dx + dz * dz).sqrt();
            let angle = dz.atan2(dx);
            let (gx, gz) = (bx + xi as i32, bz + zi as i32);
            // the cavern: a dome over a flat floor
            let hd = d / (cr * waves.at(angle, 0.0) * rough.factor(wx, 0.0, wz, 0.25));
            if hd < 1.0 {
                // a lumpy dome
                let up = chh * (1.0 - hd * hd).sqrt() * rough.factor(wx, 80.0, wz, 0.35);
                let ceil = (center + up) as i32;
                for y in floor_y..=ceil {
                    mask.set_dry(xi, y, zi);
                }
                // a lake on the floor
                let ld = ((wx - lx).powi(2) + (wz - lz).powi(2)).sqrt() / lake_r;
                if ld < 1.0 {
                    let deep = (1.0 + (1.0 - ld) * 4.0) as i32;
                    for y in floor_y - deep..floor_y {
                        mask.set_dry(xi, y, zi);
                        mask.fills.push((xi, y, zi, "minecraft:water"));
                    }
                } else {
                    mask.replace.push((xi, floor_y - 1, zi, floor_block));
                }
                // glowing blocks hanging from the ceiling
                if hash01(ctx.seed, gx, gz, salt) < 0.012 && hd < 0.9 {
                    mask.replace.push((xi, ceil + 1, zi, if hash01(ctx.seed, gx, gz, salt + 1) < 0.5 { "minecraft:shroomlight" } else { "minecraft:glowstone" }));
                }
                if let Some(b) = biome {
                    if xi % 4 == 0 && zi % 4 == 0 {
                        for y in (floor_y - 8..=ceil + 4).step_by(4) {
                            mask.biomes.push((xi / 4, y, zi / 4, b));
                        }
                    }
                }
            }
        }
    }
    open_above(mask, cx, cz, x0, z0, ground, opening * 1.3, &waves, ground - 4, &rough);
}
