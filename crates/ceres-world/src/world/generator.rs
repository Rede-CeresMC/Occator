//! World generators for chunks that are not on disk yet.
//!
//! - `Flat`: layers from the bottom up, in the format BDS writes to level.dat
//!   (`FlatWorldLayers`: `{"biome_id":1,"block_layers":[{"block_name":"minecraft:bedrock","count":1},...]}`),
//!   starting at y -64 (`version.post_1_18`) or 0 (`version.pre_1_18`, what Occator writes, so
//!   new flat worlds match the older ones).
//! - `Normal`: Perlin-noise terrain with a sea level of 62: plains, forests, birch forests, taiga,
//!   snowy plains, deserts, savannas, mountains, beaches and oceans; caves (with lava at the bottom),
//!   ores by depth (deepslate variants below 0), trees, grass, flowers, cactus and snow. The same seed
//!   always makes the same chunk.
//!
//! Generated chunks are written to disk the first time the world is saved, like vanilla.

use super::*;
use serde_json::Value;

pub const SEA_LEVEL: i32 = 62;

// ---------------------------------------------------------------- random numbers and noise

/// SplitMix64: small, fast, good enough for terrain.
#[derive(Clone)]
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15)
    }

    fn for_chunk(seed: i64, cx: i32, cz: i32, salt: u64) -> Rng {
        let h = (seed as u64)
            .wrapping_mul(0x2545_F491_4F6C_DD1D)
            .wrapping_add((cx as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
            .wrapping_add((cz as i64 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F))
            .wrapping_add(salt.wrapping_mul(0x1656_67B1_9E37_79F9));
        Rng::new(h)
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// 0..n
    fn below(&mut self, n: u32) -> i32 {
        if n == 0 { 0 } else { (self.next() % n as u64) as i32 }
    }

    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + self.below((hi - lo + 1).max(1) as u32)
    }

    fn chance(&mut self, percent: u32) -> bool {
        self.below(100) < percent as i32
    }
}

/// Classic (improved) Perlin noise, 2D and 3D, values about -1..1.
pub(crate) struct Perlin {
    perm: [u8; 512],
}

fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn lerp(t: f64, a: f64, b: f64) -> f64 {
    a + t * (b - a)
}

fn grad3(h: u8, x: f64, y: f64, z: f64) -> f64 {
    let h = h & 15;
    let u = if h < 8 { x } else { y };
    let v = if h < 4 { y } else if h == 12 || h == 14 { x } else { z };
    (if h & 1 == 0 { u } else { -u }) + (if h & 2 == 0 { v } else { -v })
}

impl Perlin {
    pub(crate) fn new(seed: u64) -> Perlin {
        let mut p: [u8; 256] = std::array::from_fn(|i| i as u8);
        let mut rng = Rng::new(seed);
        for i in (1..256).rev() {
            let j = (rng.next() % (i as u64 + 1)) as usize;
            p.swap(i, j);
        }
        let mut perm = [0u8; 512];
        for i in 0..512 {
            perm[i] = p[i & 255];
        }
        Perlin { perm }
    }

    pub(crate) fn noise3(&self, x: f64, y: f64, z: f64) -> f64 {
        let (xf, yf, zf) = (x.floor(), y.floor(), z.floor());
        let (xi, yi, zi) = ((xf as i64 & 255) as usize, (yf as i64 & 255) as usize, (zf as i64 & 255) as usize);
        let (x, y, z) = (x - xf, y - yf, z - zf);
        let (u, v, w) = (fade(x), fade(y), fade(z));
        let p = &self.perm;
        let a = p[xi] as usize + yi;
        let (aa, ab) = (p[a] as usize + zi, p[a + 1] as usize + zi);
        let b = p[xi + 1] as usize + yi;
        let (ba, bb) = (p[b] as usize + zi, p[b + 1] as usize + zi);
        lerp(
            w,
            lerp(
                v,
                lerp(u, grad3(p[aa], x, y, z), grad3(p[ba], x - 1.0, y, z)),
                lerp(u, grad3(p[ab], x, y - 1.0, z), grad3(p[bb], x - 1.0, y - 1.0, z)),
            ),
            lerp(
                v,
                lerp(u, grad3(p[aa + 1], x, y, z - 1.0), grad3(p[ba + 1], x - 1.0, y, z - 1.0)),
                lerp(u, grad3(p[ab + 1], x, y - 1.0, z - 1.0), grad3(p[bb + 1], x - 1.0, y - 1.0, z - 1.0)),
            ),
        )
    }

    pub(crate) fn noise2(&self, x: f64, z: f64) -> f64 {
        self.noise3(x, 0.5, z)
    }

    /// Several octaves added together (fractal Brownian motion), normalised to about -1..1.
    pub(crate) fn fbm2(&self, x: f64, z: f64, octaves: u32) -> f64 {
        let (mut sum, mut amp, mut freq, mut norm) = (0.0, 1.0, 1.0, 0.0);
        for _ in 0..octaves {
            sum += self.noise2(x * freq, z * freq) * amp;
            norm += amp;
            amp *= 0.5;
            freq *= 2.0;
        }
        sum / norm
    }
}

// ---------------------------------------------------------------- generator kinds

#[derive(Clone, Debug)]
pub enum Generator {
    /// ungenerated chunks stay empty (void worlds, worlds made by other software)
    None,
    /// flat world without a layer list: copies of the spawn chunk
    FlatTemplate,
    /// flat world from a layer list: (block name, count) bottom up, from `bottom`
    Flat { layers: Vec<(String, u32)>, biome: i32, bottom: i32 },
    /// Occator's noise terrain
    Normal { seed: i64 },
    /// Java Edition world generation from the packs in data/worldgen (ceres-worldgen): the
    /// dimension ("minecraft:overworld", "minecraft:the_nether"...) and the seed
    Java { dimension: String, seed: i64 },
}

/// The default flat layers (as vanilla's flat preset).
pub fn default_flat_layers() -> Vec<(String, u32)> {
    vec![("minecraft:bedrock".into(), 1), ("minecraft:dirt".into(), 2), ("minecraft:grass_block".into(), 1)]
}

/// Parses "bedrock,2*dirt,grass_block" (bottom up; `minecraft:` may be left out).
pub fn parse_layers(text: &str) -> Option<Vec<(String, u32)>> {
    let mut out = Vec::new();
    for part in text.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let (count, name) = match part.split_once('*') {
            Some((n, b)) => (n.trim().parse::<u32>().ok()?, b.trim()),
            None => (1, part),
        };
        if count == 0 || count > 384 || name.is_empty() {
            return None;
        }
        let full = if name.contains(':') { name.to_string() } else { format!("minecraft:{name}") };
        out.push((full.to_ascii_lowercase(), count));
    }
    (!out.is_empty()).then_some(out)
}

/// `FlatWorldLayers` JSON as BDS writes it.
pub fn flat_layers_json(layers: &[(String, u32)], biome: i32) -> String {
    let layers: Vec<Value> =
        layers.iter().map(|(n, c)| serde_json::json!({"block_name": n, "count": c})).collect();
    serde_json::json!({
        "biome_id": biome,
        "block_layers": layers,
        "encoding_version": 6,
        "structure_options": Value::Null,
        "world_version": "version.pre_1_18"
    })
    .to_string()
}

impl Generator {
    /// The generator of a world from its level.dat.
    pub fn from_level_dat(ld: &Tag) -> Generator {
        let name = ld.get("generatorName").and_then(|t| t.as_str()).unwrap_or("");
        if name.eq_ignore_ascii_case("void") || ld.get("Generator").and_then(|t| t.as_i64()) == Some(GENERATOR_VOID as i64) {
            return Generator::None;
        }
        if name.eq_ignore_ascii_case("occator_java") {
            let seed = ld.get("RandomSeed").and_then(|t| t.as_i64()).unwrap_or(0);
            let dimension = ld.get("OccatorDimension").and_then(|t| t.as_str()).unwrap_or("minecraft:overworld").to_string();
            return Generator::Java { dimension, seed };
        }
        if name.eq_ignore_ascii_case("occator_normal") {
            let seed = ld.get("RandomSeed").and_then(|t| t.as_i64()).unwrap_or(0);
            return Generator::Normal { seed };
        }
        let flat = ld.get("Generator").and_then(|t| t.as_i64()) == Some(2) || name.eq_ignore_ascii_case("flat");
        if !flat {
            return Generator::None;
        }
        let parsed = ld
            .get("FlatWorldLayers")
            .and_then(|t| t.as_str())
            .and_then(|s| serde_json::from_str::<Value>(s).ok())
            .and_then(|v| {
                let layers: Vec<(String, u32)> = v["block_layers"]
                    .as_array()?
                    .iter()
                    .filter_map(|l| Some((l["block_name"].as_str()?.to_string(), l["count"].as_u64()? as u32)))
                    .collect();
                let biome = v["biome_id"].as_i64().unwrap_or(1) as i32;
                let bottom = if v["world_version"].as_str().is_some_and(|s| s.contains("post_1_18")) { MIN_Y } else { 0 };
                (!layers.is_empty()).then_some(Generator::Flat { layers, biome, bottom })
            });
        parsed.unwrap_or(Generator::FlatTemplate)
    }

    /// Feet height a player should spawn at, for a new world of this kind (at x 0, z 0 or nearby).
    pub fn spawn_hint(&self, gd: &GameData) -> [i32; 3] {
        match self {
            Generator::Flat { layers, bottom, .. } => {
                let h: u32 = layers.iter().map(|(_, c)| c).sum();
                [0, bottom + h as i32, 0]
            }
            Generator::Normal { seed } => {
                let t = Terrain::new(*seed);
                // the first land found going round the origin
                for r in (0..2048).step_by(16) {
                    for (x, z) in [(r, 0), (-r, 0), (0, r), (0, -r), (r, r), (-r, -r)] {
                        let (h, biome) = t.column(x, z);
                        if h > SEA_LEVEL && !matches!(biome, Biome::Ocean | Biome::DeepOcean | Biome::Beach) {
                            return [x, h + 1, z];
                        }
                    }
                }
                let _ = gd;
                [0, SEA_LEVEL + 2, 0]
            }
            _ => [0, 64, 0],
        }
    }

    /// Makes chunk x/z, or None when this generator leaves it empty.
    pub(crate) fn generate(&self, cx: i32, cz: i32, gd: &GameData) -> Option<Column> {
        match self {
            Generator::Flat { layers, biome, bottom } => Some(flat_chunk(layers, *biome, *bottom, gd)),
            Generator::Normal { seed } => Some(normal_chunk(*seed, cx, cz, gd)),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- chunk building

/// Block ids looked up once per chunk.
struct Palette<'a> {
    gd: &'a GameData,
    cache: HashMap<&'static str, i32>,
}

impl<'a> Palette<'a> {
    fn new(gd: &'a GameData) -> Palette<'a> {
        Palette { gd, cache: HashMap::new() }
    }

    fn id(&mut self, name: &'static str) -> i32 {
        let gd = self.gd;
        *self.cache.entry(name).or_insert_with(|| gd.default_block(name).unwrap_or(gd.air_id))
    }
}

/// Data3D: a 512-byte height map, then each subchunk's biomes (one per x/z column, all heights).
fn biome_data(biomes: &[i32; 256], heights: &[i32; 256]) -> Vec<u8> {
    let mut w = W::with_capacity(4096);
    for h in heights {
        w.i16_le((h - MIN_Y + 1).clamp(0, 384) as i16);
    }
    let mut palette: Vec<i32> = Vec::new();
    for b in biomes {
        if !palette.contains(b) {
            palette.push(*b);
        }
    }
    let mut idx = Box::new([0u16; 4096]);
    for x in 0..16 {
        for z in 0..16 {
            let p = palette.iter().position(|b| *b == biomes[(x * 16 + z) as usize]).unwrap_or(0) as u16;
            for y in 0..16 {
                idx[column::block_index(x, y, z)] = p;
            }
        }
    }
    let mut one = W::new();
    let bits = palette::bits_for(palette.len());
    one.u8(bits << 1);
    palette::pack(&mut one, &idx, bits);
    if bits != 0 {
        one.i32_le(palette.len() as i32);
    }
    for b in &palette {
        one.i32_le(*b);
    }
    for _ in 0..SUBCHUNK_COUNT {
        w.bytes(&one.0);
    }
    w.0
}

fn flat_chunk(layers: &[(String, u32)], biome: i32, bottom: i32, gd: &GameData) -> Column {
    let mut c = Column::empty();
    let mut y = bottom;
    for (name, count) in layers {
        let id = gd.default_block(name).unwrap_or(gd.air_id);
        for _ in 0..*count {
            if y > MAX_Y {
                break;
            }
            if id != gd.air_id {
                for x in 0..16 {
                    for z in 0..16 {
                        c.set(x, y, z, id, gd);
                    }
                }
            }
            y += 1;
        }
    }
    c.biomes = Some(biome_data(&[biome; 256], &[y - 1; 256]));
    c
}

// ---------------------------------------------------------------- normal terrain

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Biome {
    Ocean,
    DeepOcean,
    Beach,
    Plains,
    Forest,
    BirchForest,
    Taiga,
    SnowyPlains,
    Desert,
    Savanna,
    Mountains,
}

impl Biome {
    /// Bedrock biome id.
    fn id(self) -> i32 {
        match self {
            Biome::Ocean => 0,
            Biome::Plains => 1,
            Biome::Desert => 2,
            Biome::Mountains => 3,
            Biome::Forest => 4,
            Biome::Taiga => 5,
            Biome::SnowyPlains => 12,
            Biome::Beach => 16,
            Biome::DeepOcean => 24,
            Biome::BirchForest => 27,
            Biome::Savanna => 35,
        }
    }

    fn cold(self) -> bool {
        matches!(self, Biome::SnowyPlains | Biome::Taiga)
    }
}

struct Terrain {
    continent: Perlin,
    hills: Perlin,
    detail: Perlin,
    ridge: Perlin,
    temperature: Perlin,
    humidity: Perlin,
}

impl Terrain {
    fn new(seed: i64) -> Terrain {
        let s = seed as u64;
        Terrain {
            continent: Perlin::new(s ^ 0x01),
            hills: Perlin::new(s ^ 0x02),
            detail: Perlin::new(s ^ 0x03),
            ridge: Perlin::new(s ^ 0x04),
            temperature: Perlin::new(s ^ 0x05),
            humidity: Perlin::new(s ^ 0x06),
        }
    }

    /// Surface height and biome of the column at x/z.
    fn column(&self, x: i32, z: i32) -> (i32, Biome) {
        let (fx, fz) = (x as f64, z as f64);
        let c = self.continent.fbm2(fx / 700.0, fz / 700.0, 4) * 1.6;
        let hills = self.hills.fbm2(fx / 180.0, fz / 180.0, 3);
        let detail = self.detail.fbm2(fx / 40.0, fz / 40.0, 2);
        // ridged noise lifts mountains far inland
        let ridge = 1.0 - self.ridge.fbm2(fx / 300.0, fz / 300.0, 4).abs() * 2.0;
        let inland = ((c - 0.25) / 0.5).clamp(0.0, 1.0);
        let mountain = (ridge.max(0.0).powi(3)) * inland * 75.0;
        let base = if c < 0.0 { SEA_LEVEL as f64 + c * 40.0 } else { SEA_LEVEL as f64 + 1.0 + c * 14.0 };
        let h = base + hills * (4.0 + inland * 10.0) + detail * 2.0 + mountain;
        let height = h.round() as i32;
        let t = self.temperature.fbm2(fx / 900.0, fz / 900.0, 3) - (height - 80).max(0) as f64 / 120.0;
        let wet = self.humidity.fbm2(fx / 800.0, fz / 800.0, 3);
        let biome = if height < SEA_LEVEL - 18 {
            Biome::DeepOcean
        } else if height < SEA_LEVEL {
            Biome::Ocean
        } else if height <= SEA_LEVEL + 1 && c < 0.12 {
            Biome::Beach
        } else if height > 105 {
            Biome::Mountains
        } else if t < -0.32 {
            if wet > 0.0 { Biome::Taiga } else { Biome::SnowyPlains }
        } else if t > 0.3 {
            if wet < 0.0 { Biome::Desert } else { Biome::Savanna }
        } else if wet > 0.22 {
            Biome::BirchForest
        } else if wet > 0.0 {
            Biome::Forest
        } else if t < -0.15 {
            Biome::Taiga
        } else {
            Biome::Plains
        };
        (height.clamp(MIN_Y + 8, MAX_Y - 40), biome)
    }
}

fn normal_chunk(seed: i64, cx: i32, cz: i32, gd: &GameData) -> Column {
    let terrain = Terrain::new(seed);
    let caves = Perlin::new(seed as u64 ^ 0x10);
    let caves2 = Perlin::new(seed as u64 ^ 0x11);
    let mut pal = Palette::new(gd);
    let mut c = Column::empty();
    let (bx, bz) = (cx * 16, cz * 16);
    let mut heights = [0i32; 256];
    let mut biomes = [Biome::Plains; 256];
    for x in 0..16 {
        for z in 0..16 {
            let (h, b) = terrain.column(bx + x, bz + z);
            heights[(x * 16 + z) as usize] = h;
            biomes[(x * 16 + z) as usize] = b;
        }
    }
    let mut rng = Rng::for_chunk(seed, cx, cz, 1);
    let (bedrock, stone, deepslate, dirt, grass, sand, sandstone, gravel, water, ice, snow_block, lava) = (
        pal.id("minecraft:bedrock"),
        pal.id("minecraft:stone"),
        pal.id("minecraft:deepslate"),
        pal.id("minecraft:dirt"),
        pal.id("minecraft:grass_block"),
        pal.id("minecraft:sand"),
        pal.id("minecraft:sandstone"),
        pal.id("minecraft:gravel"),
        pal.id("minecraft:water"),
        pal.id("minecraft:ice"),
        pal.id("minecraft:snow"),
        pal.id("minecraft:lava"),
    );

    // cave noise on a 4x4x4 grid, interpolated (cheap and smooth)
    let (cave_lo, cave_hi) = (MIN_Y + 4, 128);
    let ny = ((cave_hi - cave_lo) / 4 + 1) as usize;
    let mut grid = vec![[0f64; 2]; 5 * 5 * ny];
    for gx in 0..5 {
        for gz in 0..5 {
            for gy in 0..ny {
                let (wx, wy, wz) = ((bx + gx * 4) as f64, (cave_lo + gy as i32 * 4) as f64, (bz + gz * 4) as f64);
                grid[(gx as usize * 5 + gz as usize) * ny + gy] =
                    [caves.noise3(wx / 70.0, wy / 34.0, wz / 70.0), caves2.noise3(wx / 70.0, wy / 34.0, wz / 70.0)];
            }
        }
    }
    let cave_at = |x: i32, y: i32, z: i32| -> bool {
        if y < cave_lo || y >= cave_hi - 4 {
            return false;
        }
        let (gx, gz, gy) = ((x / 4) as usize, (z / 4) as usize, ((y - cave_lo) / 4) as usize);
        let (tx, tz, ty) = ((x % 4) as f64 / 4.0, (z % 4) as f64 / 4.0, ((y - cave_lo) % 4) as f64 / 4.0);
        let g = |a: usize, b: usize, c: usize, k: usize| grid[(a * 5 + b) * ny + c][k];
        let mut v = [0.0; 2];
        for (k, out) in v.iter_mut().enumerate() {
            let c00 = lerp(tx, g(gx, gz, gy, k), g(gx + 1, gz, gy, k));
            let c01 = lerp(tx, g(gx, gz + 1, gy, k), g(gx + 1, gz + 1, gy, k));
            let c10 = lerp(tx, g(gx, gz, gy + 1, k), g(gx + 1, gz, gy + 1, k));
            let c11 = lerp(tx, g(gx, gz + 1, gy + 1, k), g(gx + 1, gz + 1, gy + 1, k));
            *out = lerp(ty, lerp(tz, c00, c01), lerp(tz, c10, c11));
        }
        // "spaghetti" tunnels where both noises are near zero, wider caverns deep down
        let width = if y < 0 { 0.075 } else { 0.055 };
        v[0].abs() < width && v[1].abs() < width
    };

    for x in 0..16 {
        for z in 0..16 {
            let i = (x * 16 + z) as usize;
            let (h, biome) = (heights[i], biomes[i]);
            // bedrock floor, rough on top
            c.set(x, MIN_Y, z, bedrock, gd);
            for y in MIN_Y + 1..MIN_Y + 5 {
                if rng.below(5) >= y - MIN_Y {
                    c.set(x, y, z, bedrock, gd);
                }
            }
            let deep_line = rng.range(-3, 3);
            let (top, filler, depth) = match biome {
                Biome::Desert => (sand, sand, 4),
                Biome::Beach => (sand, sand, 3),
                Biome::Ocean | Biome::DeepOcean => (if h < SEA_LEVEL - 10 { gravel } else { sand }, sand, 3),
                Biome::Mountains if h > 125 => (snow_block, stone, 1),
                Biome::Mountains => (stone, stone, 1),
                _ => (grass, dirt, 3),
            };
            for y in MIN_Y + 1..=h {
                let existing = c.get(x, y, z, gd);
                if existing == bedrock {
                    continue;
                }
                let block = if y == h {
                    top
                } else if y > h - depth {
                    filler
                } else if biome == Biome::Desert && y > h - depth - 3 {
                    sandstone
                } else if y < deep_line {
                    deepslate
                } else {
                    stone
                };
                // caves stay under the surface (never open to the sea)
                let near_sea = h <= SEA_LEVEL + 2;
                if y < h - if near_sea { 8 } else { 3 } && cave_at(x, y, z) {
                    if y <= MIN_Y + 10 {
                        c.set(x, y, z, lava, gd);
                    }
                    continue;
                }
                c.set(x, y, z, block, gd);
            }
            // seas and frozen seas
            for y in h + 1..=SEA_LEVEL {
                let id = if y == SEA_LEVEL && biome.cold() { ice } else { water };
                c.set(x, y, z, id, gd);
            }
        }
    }

    ores(&mut c, &mut Rng::for_chunk(seed, cx, cz, 2), &mut pal, &heights, &biomes, gd);
    decorate(&mut c, &mut Rng::for_chunk(seed, cx, cz, 3), &mut pal, &heights, &biomes, gd);

    let ids: [i32; 256] = std::array::from_fn(|i| biomes[i].id());
    c.biomes = Some(biome_data(&ids, &heights));
    c
}

/// Ore veins by depth, replacing only stone and deepslate (deepslate gets the deepslate ore).
fn ores(c: &mut Column, rng: &mut Rng, pal: &mut Palette, heights: &[i32; 256], biomes: &[Biome; 256], gd: &GameData) {
    // (ore, deepslate ore, veins per chunk, vein size, lowest y, highest y)
    const ORES: [(&str, &str, u32, u32, i32, i32); 8] = [
        ("minecraft:coal_ore", "minecraft:deepslate_coal_ore", 18, 12, 0, 128),
        ("minecraft:iron_ore", "minecraft:deepslate_iron_ore", 14, 8, -24, 64),
        ("minecraft:copper_ore", "minecraft:deepslate_copper_ore", 8, 10, -16, 96),
        ("minecraft:gold_ore", "minecraft:deepslate_gold_ore", 4, 8, -64, 32),
        ("minecraft:redstone_ore", "minecraft:deepslate_redstone_ore", 6, 7, -64, 16),
        ("minecraft:lapis_ore", "minecraft:deepslate_lapis_ore", 3, 6, -32, 32),
        ("minecraft:diamond_ore", "minecraft:deepslate_diamond_ore", 3, 5, -64, 16),
        ("minecraft:emerald_ore", "minecraft:deepslate_emerald_ore", 0, 1, -16, 128),
    ];
    let (stone, deepslate) = (pal.id("minecraft:stone"), pal.id("minecraft:deepslate"));
    let mountains = biomes.iter().filter(|b| **b == Biome::Mountains).count() > 64;
    for (ore, deep_ore, mut veins, size, lo, hi) in ORES {
        if ore == "minecraft:emerald_ore" && mountains {
            veins = 4;
        }
        let (ore_id, deep_id) = (pal.id(ore), pal.id(deep_ore));
        for _ in 0..veins {
            let (mut x, mut z) = (rng.below(16), rng.below(16));
            let top = hi.min(heights[(x * 16 + z) as usize] - 1);
            if top <= lo {
                continue;
            }
            let mut y = rng.range(lo, top);
            for _ in 0..size {
                let here = c.get(x, y, z, gd);
                if here == stone {
                    c.set(x, y, z, ore_id, gd);
                } else if here == deepslate {
                    c.set(x, y, z, deep_id, gd);
                }
                match rng.below(6) {
                    0 => x = (x + 1).min(15),
                    1 => x = (x - 1).max(0),
                    2 => z = (z + 1).min(15),
                    3 => z = (z - 1).max(0),
                    4 => y = (y + 1).min(MAX_Y),
                    _ => y = (y - 1).max(MIN_Y + 1),
                }
            }
        }
    }
}

/// Trees, plants and snow. Trees stay inside the chunk (their leaves need 2 blocks of room).
fn decorate(c: &mut Column, rng: &mut Rng, pal: &mut Palette, heights: &[i32; 256], biomes: &[Biome; 256], gd: &GameData) {
    let (grass, sand, air) = (pal.id("minecraft:grass_block"), pal.id("minecraft:sand"), gd.air_id);
    let center = biomes[8 * 16 + 8];
    let trees = match center {
        Biome::Forest => 7,
        Biome::BirchForest => 7,
        Biome::Taiga => 6,
        Biome::Plains => i32::from(rng.chance(30)),
        Biome::Savanna => i32::from(rng.chance(50)),
        Biome::SnowyPlains => i32::from(rng.chance(15)),
        Biome::Mountains => i32::from(rng.chance(25)),
        _ => 0,
    };
    for _ in 0..trees {
        let (x, z) = (rng.range(2, 13), rng.range(2, 13));
        let i = (x * 16 + z) as usize;
        let y = heights[i];
        if c.get(x, y, z, gd) != grass || c.get(x, y + 1, z, gd) != air {
            continue;
        }
        let kind = match biomes[i] {
            Biome::Taiga | Biome::SnowyPlains | Biome::Mountains => "spruce",
            Biome::BirchForest => "birch",
            Biome::Forest if rng.chance(20) => "birch",
            Biome::Savanna => "acacia",
            _ => "oak",
        };
        tree(c, rng, pal, x, y + 1, z, kind, gd);
    }
    let (short_grass, dandelion, poppy, deadbush, cactus, snow_layer) = (
        pal.id("minecraft:short_grass"),
        pal.id("minecraft:dandelion"),
        pal.id("minecraft:poppy"),
        pal.id("minecraft:deadbush"),
        pal.id("minecraft:cactus"),
        pal.id("minecraft:snow_layer"),
    );
    for x in 0..16 {
        for z in 0..16 {
            let i = (x * 16 + z) as usize;
            let (y, biome) = (heights[i], biomes[i]);
            if y < SEA_LEVEL || c.get(x, y + 1, z, gd) != air {
                continue;
            }
            let ground = c.get(x, y, z, gd);
            if ground == grass {
                if biome.cold() {
                    c.set(x, y + 1, z, snow_layer, gd);
                    continue;
                }
                let grassy = match biome {
                    Biome::Plains | Biome::Savanna => 30,
                    Biome::Forest | Biome::BirchForest => 15,
                    _ => 6,
                };
                let roll = rng.below(100);
                if roll < grassy {
                    c.set(x, y + 1, z, short_grass, gd);
                } else if roll < grassy + 2 && matches!(biome, Biome::Plains | Biome::Forest | Biome::BirchForest) {
                    c.set(x, y + 1, z, if rng.chance(50) { dandelion } else { poppy }, gd);
                }
            } else if ground == sand && biome == Biome::Desert {
                let roll = rng.below(200);
                if roll < 2 && (1..15).contains(&x) && (1..15).contains(&z) {
                    // cactus needs free sides
                    let free = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().all(|(dx, dz)| c.get(x + dx, y + 1, z + dz, gd) == air);
                    if free {
                        for k in 1..=rng.range(1, 3) {
                            c.set(x, y + k, z, cactus, gd);
                        }
                    }
                } else if roll < 5 {
                    c.set(x, y + 1, z, deadbush, gd);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn tree(c: &mut Column, rng: &mut Rng, pal: &mut Palette, x: i32, y: i32, z: i32, kind: &str, gd: &GameData) {
    let (log, leaves) = match kind {
        "spruce" => (pal.id("minecraft:spruce_log"), pal.id("minecraft:spruce_leaves")),
        "birch" => (pal.id("minecraft:birch_log"), pal.id("minecraft:birch_leaves")),
        "acacia" => (pal.id("minecraft:acacia_log"), pal.id("minecraft:acacia_leaves")),
        _ => (pal.id("minecraft:oak_log"), pal.id("minecraft:oak_leaves")),
    };
    let air = gd.air_id;
    let put_leaf = |c: &mut Column, lx: i32, ly: i32, lz: i32| {
        if (0..16).contains(&lx) && (0..16).contains(&lz) && c.get(lx, ly, lz, gd) == air {
            c.set(lx, ly, lz, leaves, gd);
        }
    };
    if kind == "spruce" {
        let height = rng.range(6, 9);
        for k in 0..height {
            c.set(x, y + k, z, log, gd);
        }
        // cone: wider rings going down
        let top = y + height;
        put_leaf(c, x, top, z);
        put_leaf(c, x, top + 1, z);
        let mut radius: i32 = 0;
        for ly in (y + 2..top).rev() {
            radius = if (top - ly) % 2 == 1 { (radius + 1).min(2) } else { (radius - 1).max(1) };
            for dx in -radius..=radius {
                for dz in -radius..=radius {
                    if dx.abs() + dz.abs() <= radius + 1 && (dx, dz) != (0, 0) {
                        put_leaf(c, x + dx, ly, z + dz);
                    }
                }
            }
        }
        return;
    }
    let height = if kind == "birch" { rng.range(5, 7) } else { rng.range(4, 6) };
    for k in 0..height {
        c.set(x, y + k, z, log, gd);
    }
    let top = y + height - 1;
    for ly in top - 2..=top + 1 {
        let radius: i32 = if ly >= top { 1 } else { 2 };
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                // round the corners off, sometimes
                if dx.abs() == radius && dz.abs() == radius && (ly >= top || rng.chance(50)) {
                    continue;
                }
                put_leaf(c, x + dx, ly, z + dz);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_parse() {
        assert_eq!(
            parse_layers("bedrock, 2*dirt,minecraft:grass_block"),
            Some(vec![("minecraft:bedrock".into(), 1), ("minecraft:dirt".into(), 2), ("minecraft:grass_block".into(), 1)])
        );
        assert_eq!(parse_layers("0*dirt"), None);
        assert_eq!(parse_layers(""), None);
    }

    #[test]
    fn flat_layers_round_trip_through_level_dat() {
        let json = flat_layers_json(&default_flat_layers(), 1);
        let ld = Tag::Compound(vec![
            ("Generator".into(), Tag::Int(2)),
            ("FlatWorldLayers".into(), Tag::String(json)),
        ]);
        match Generator::from_level_dat(&ld) {
            Generator::Flat { layers, biome, bottom } => {
                assert_eq!(layers, default_flat_layers());
                assert_eq!((biome, bottom), (1, 0));
            }
            g => panic!("{g:?}"),
        }
    }

    #[test]
    fn noise_is_repeatable_and_bounded() {
        let a = Perlin::new(42);
        let b = Perlin::new(42);
        for i in 0..1000 {
            let (x, z) = (i as f64 * 0.37, i as f64 * -0.91);
            let v = a.fbm2(x, z, 4);
            assert_eq!(v, b.fbm2(x, z, 4));
            assert!((-1.5..=1.5).contains(&v));
        }
    }

    #[test]
    fn terrain_has_land_and_sea() {
        let t = Terrain::new(12345);
        let mut land = 0;
        let mut sea = 0;
        for i in -40..40 {
            for j in -40..40 {
                let (h, _) = t.column(i * 64, j * 64);
                if h > SEA_LEVEL { land += 1 } else { sea += 1 }
            }
        }
        assert!(land > 500 && sea > 300, "land {land}, sea {sea}");
    }
}

#[cfg(test)]
mod chunk_tests {
    use super::*;

    fn gd() -> GameData {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        GameData::load(&root).expect("load vanilla data")
    }

    #[test]
    fn normal_chunks_have_ground_water_and_ores() {
        let gd = gd();
        let g = Generator::Normal { seed: 2026 };
        let started = std::time::Instant::now();
        let (mut solid_top, mut water, mut ores, mut chunks) = (0, 0, 0, 0);
        let water_id = gd.default_block("minecraft:water").unwrap();
        for cx in -3..3 {
            for cz in -3..3 {
                let c = g.generate(cx, cz, &gd).unwrap();
                chunks += 1;
                assert_eq!(c.get(0, MIN_Y, 0, &gd), gd.default_block("minecraft:bedrock").unwrap());
                for x in 0..16 {
                    for z in 0..16 {
                        if (40..200).rev().any(|y| gd.is_solid(c.get(x, y, z, &gd))) {
                            solid_top += 1;
                        }
                        if c.get(x, SEA_LEVEL, z, &gd) == water_id {
                            water += 1;
                        }
                    }
                }
                for y in MIN_Y..64 {
                    for x in 0..16 {
                        for z in 0..16 {
                            if gd.block_name(c.get(x, y, z, &gd)).ends_with("_ore") {
                                ores += 1;
                            }
                        }
                    }
                }
                assert!(c.biomes.as_ref().is_some_and(|b| b.len() > 512));
            }
        }
        let per_chunk = started.elapsed().as_secs_f64() * 1000.0 / chunks as f64;
        println!("{chunks} chunks, {per_chunk:.1} ms each, {water} water columns, {ores} ores");
        assert!(solid_top > 0 && ores > chunks * 20);
        // the same seed makes the same chunk
        let (a, b) = (g.generate(5, -7, &gd).unwrap(), g.generate(5, -7, &gd).unwrap());
        for y in MIN_Y..120 {
            assert_eq!(a.get(3, y, 9, &gd), b.get(3, y, 9, &gd));
        }
        let spawn = g.spawn_hint(&gd);
        assert!(spawn[1] > SEA_LEVEL, "{spawn:?}");
    }

    #[test]
    fn flat_chunk_follows_the_layers() {
        let gd = gd();
        let g = Generator::Flat { layers: parse_layers("bedrock,3*stone,sand").unwrap(), biome: 2, bottom: 0 };
        let c = g.generate(0, 0, &gd).unwrap();
        assert_eq!(gd.block_name(c.get(5, 0, 5, &gd)), "minecraft:bedrock");
        assert_eq!(gd.block_name(c.get(5, 3, 5, &gd)), "minecraft:stone");
        assert_eq!(gd.block_name(c.get(5, 4, 5, &gd)), "minecraft:sand");
        assert_eq!(c.get(5, 5, 5, &gd), gd.air_id);
        assert_eq!(g.spawn_hint(&gd), [0, 5, 0]);
    }
}
