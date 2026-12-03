//! Surface rules (material rules): the blocks the surface gets per biome, depth and height
//! (deepslate's MaterialSystem; `steep`, `hole`, `temperature` and `bandlands` as Pumpkin and
//! vanilla do them). Rules are compiled once per dimension and run on every column of a chunk.

use crate::block::{AIR, BlockState, Palette};
use crate::density::{Builder, Eval, Graph};
use crate::math::{int_floor, map};
use crate::random::{PositionalRandom, Random};
use crate::registry::Registry;
use serde_json::Value;

pub enum Rule {
    Block(u16),
    Sequence(Vec<Rule>),
    Condition(Cond, Box<Rule>),
    Bandlands,
    Nothing,
}

pub enum Cond {
    Biome(Vec<u16>),
    Noise { noise: u32, min: f64, max: f64 },
    VerticalGradient { random: PositionalRandom, true_at_and_below: i32, false_at_and_above: i32 },
    YAbove { y: i32, mult: i32, add_stone_depth: bool },
    Water { offset: i32, mult: i32, add_stone_depth: bool },
    Temperature,
    Steep,
    Not(Box<Cond>),
    Hole,
    AbovePreliminarySurface,
    StoneDepth { offset: i32, add_surface_depth: bool, secondary_range: i32, ceiling: bool },
    True,
    False,
}

/// What the rules see at one block.
pub struct Ctx<'a> {
    pub graph: &'a Graph,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub stone_above: i32,
    pub stone_below: i32,
    pub water_height: i32,
    pub surface_depth: i32,
    pub secondary: f64,
    pub min_surface: i32,
    pub biome: u16,
    pub steep: bool,
    /// temperatures of the biomes (by biome index)
    pub temps: &'a [f32],
    pub sea_level: i32,
}

pub struct Surface {
    pub rule: Rule,
    surface_noise: u32,
    secondary_noise: u32,
    bands_offset_noise: u32,
    bands: Vec<u16>,
    random: PositionalRandom,
}

/// Vertical anchors of surface rules.
fn anchor(v: &Value, min_y: i32, height: i32, sea: i32) -> i32 {
    if let Some(a) = v["absolute"].as_i64() {
        a as i32
    } else if let Some(a) = v["above_bottom"].as_i64() {
        min_y + a as i32
    } else if let Some(a) = v["below_top"].as_i64() {
        min_y + height - 1 - a as i32
    } else if let Some(a) = v["relative_to_sea_level"].as_i64() {
        sea + a as i32
    } else {
        0
    }
}

pub struct Compiler<'a, 'b> {
    pub registry: &'a Registry,
    pub builder: &'a Builder<'b>,
    pub graph: &'a mut Graph,
    pub palette: &'a Palette,
    pub biome_id: &'a mut dyn FnMut(&str) -> u16,
    pub min_y: i32,
    pub height: i32,
    pub sea_level: i32,
    pub depth: u32,
}

impl Compiler<'_, '_> {
    pub fn rule(&mut self, v: &Value) -> Rule {
        if self.depth > 64 {
            return Rule::Nothing;
        }
        if let Some(id) = v.as_str() {
            let Some(def) = self.registry.get("worldgen/material_rule", id).cloned() else { return Rule::Nothing };
            self.depth += 1;
            let r = self.rule(&def);
            self.depth -= 1;
            return r;
        }
        match v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
            "block" => Rule::Block(self.palette.id(&BlockState::from_json(&v["result_state"]))),
            "sequence" => Rule::Sequence(v["sequence"].as_array().map(|a| a.iter().map(|r| self.rule(r)).collect()).unwrap_or_default()),
            "condition" => {
                let c = self.cond(&v["if_true"]);
                Rule::Condition(c, Box::new(self.rule(&v["then_run"])))
            }
            "bandlands" => Rule::Bandlands,
            _ => Rule::Nothing,
        }
    }

    fn cond(&mut self, v: &Value) -> Cond {
        if self.depth > 64 {
            return Cond::False;
        }
        if let Some(id) = v.as_str() {
            let Some(def) = self.registry.get("worldgen/material_condition", id).cloned() else { return Cond::False };
            self.depth += 1;
            let c = self.cond(&def);
            self.depth -= 1;
            return c;
        }
        let int = |k: &str| v[k].as_i64().unwrap_or(0) as i32;
        match v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
            "biome" => {
                let list = self.registry.holder_set("worldgen/biome", &v["biome_is"]);
                Cond::Biome(list.iter().map(|b| (self.biome_id)(b)).collect())
            }
            "noise_threshold" => {
                let noise = self.graph.noise(self.builder, v["noise"].as_str().unwrap_or("minecraft:surface"));
                Cond::Noise { noise, min: v["min_threshold"].as_f64().unwrap_or(0.0), max: v["max_threshold"].as_f64().unwrap_or(0.0) }
            }
            "vertical_gradient" => {
                let name = crate::registry::full_id(v["random_name"].as_str().unwrap_or(""));
                let random = self.builder.random.from_hash_of(&name).fork_positional();
                Cond::VerticalGradient {
                    random,
                    true_at_and_below: anchor(&v["true_at_and_below"], self.min_y, self.height, self.sea_level),
                    false_at_and_above: anchor(&v["false_at_and_above"], self.min_y, self.height, self.sea_level),
                }
            }
            "y_above" => Cond::YAbove { y: anchor(&v["anchor"], self.min_y, self.height, self.sea_level), mult: int("surface_depth_multiplier"), add_stone_depth: v["add_stone_depth"].as_bool().unwrap_or(false) },
            "water" => Cond::Water { offset: int("offset"), mult: int("surface_depth_multiplier"), add_stone_depth: v["add_stone_depth"].as_bool().unwrap_or(false) },
            "temperature" => Cond::Temperature,
            "steep" => Cond::Steep,
            "not" => Cond::Not(Box::new(self.cond(&v["invert"]))),
            "hole" => Cond::Hole,
            "above_preliminary_surface" => Cond::AbovePreliminarySurface,
            "stone_depth" => Cond::StoneDepth {
                offset: int("offset"),
                add_surface_depth: v["add_surface_depth"].as_bool().unwrap_or(false),
                secondary_range: int("secondary_depth_range"),
                ceiling: v["surface_type"].as_str() == Some("ceiling"),
            },
            _ => Cond::False,
        }
    }
}

impl Cond {
    fn test(&self, c: &Ctx, e: &mut Eval) -> bool {
        match self {
            Cond::True => true,
            Cond::False => false,
            Cond::Biome(list) => list.contains(&c.biome),
            Cond::Noise { noise, min, max } => {
                let v = c.graph.noises[*noise as usize].get(c.x as f64, 0.0, c.z as f64);
                *min <= v && v <= *max
            }
            Cond::VerticalGradient { random, true_at_and_below, false_at_and_above } => {
                if c.y <= *true_at_and_below {
                    return true;
                }
                if c.y >= *false_at_and_above {
                    return false;
                }
                let p = map(c.y as f64, *true_at_and_below as f64, *false_at_and_above as f64, 1.0, 0.0);
                (random.at(c.x, c.y, c.z).next_float() as f64) < p
            }
            Cond::YAbove { y, mult, add_stone_depth } => {
                let stone = if *add_stone_depth { c.stone_above } else { 0 };
                c.y + stone >= y + c.surface_depth * mult
            }
            Cond::Water { offset, mult, add_stone_depth } => {
                if c.water_height == i32::MIN {
                    return true;
                }
                let stone = if *add_stone_depth { c.stone_above } else { 0 };
                c.y + stone >= c.water_height + offset + c.surface_depth * mult
            }
            Cond::Temperature => {
                let base = c.temps.get(c.biome as usize).copied().unwrap_or(0.8);
                let t = if c.y > c.sea_level + 17 { base - (c.y - (c.sea_level + 17)) as f32 * 0.05 / 40.0 } else { base };
                t < 0.15
            }
            Cond::Steep => c.steep,
            Cond::Not(inner) => !inner.test(c, e),
            Cond::Hole => c.surface_depth <= 0,
            Cond::AbovePreliminarySurface => c.y >= c.min_surface,
            Cond::StoneDepth { offset, add_surface_depth, secondary_range, ceiling } => {
                let depth = if *ceiling { c.stone_below } else { c.stone_above };
                let surface = if *add_surface_depth { c.surface_depth } else { 0 };
                let secondary = if *secondary_range == 0 { 0 } else { map(c.secondary, -1.0, 1.0, 0.0, *secondary_range as f64) as i32 };
                depth <= 1 + offset + surface + secondary
            }
        }
    }
}

impl Surface {
    pub fn new(rule: Rule, graph: &mut Graph, b: &Builder, palette: &Palette) -> Surface {
        let surface_noise = graph.noise(b, "minecraft:surface");
        let secondary_noise = graph.noise(b, "minecraft:surface_secondary");
        let bands_offset_noise = graph.noise(b, "minecraft:clay_bands_offset");
        let bands = terracotta_bands(&mut b.random.from_hash_of("minecraft:clay_bands"), palette);
        Surface { rule, surface_noise, secondary_noise, bands_offset_noise, bands, random: b.random.clone() }
    }

    /// Surface depth at a column (an integer, as vanilla).
    pub fn surface_depth(&self, g: &Graph, x: i32, z: i32) -> i32 {
        let n = g.noises[self.surface_noise as usize].get(x as f64, 0.0, z as f64);
        (n * 2.75 + 3.0 + self.random.at(x, 0, z).next_double() * 0.25) as i32
    }

    pub fn secondary(&self, g: &Graph, x: i32, z: i32) -> f64 {
        g.noises[self.secondary_noise as usize].get(x as f64, 0.0, z as f64)
    }

    fn band(&self, g: &Graph, x: i32, y: i32, z: i32) -> u16 {
        let offset = (g.noises[self.bands_offset_noise as usize].get(x as f64, 0.0, z as f64) * 4.0).round() as i32;
        self.bands[(y + offset).rem_euclid(self.bands.len() as i32) as usize]
    }

    /// The block the rules give here, if any.
    pub fn apply(&self, c: &Ctx, e: &mut Eval) -> Option<u16> {
        self.run(&self.rule, c, e)
    }

    fn run(&self, r: &Rule, c: &Ctx, e: &mut Eval) -> Option<u16> {
        match r {
            Rule::Block(b) => Some(*b),
            Rule::Sequence(list) => list.iter().find_map(|x| self.run(x, c, e)),
            Rule::Condition(cond, then) => {
                if cond.test(c, e) {
                    self.run(then, c, e)
                } else {
                    None
                }
            }
            Rule::Bandlands => Some(self.band(c.graph, c.x, c.y, c.z)),
            Rule::Nothing => None,
        }
    }

    pub fn min_surface_level(&self, g: &Graph, e: &mut Eval, surface_level: crate::density::Df, x: i32, z: i32, depth: i32) -> i32 {
        int_floor(g.compute(surface_level, e, x, 0, z)) + depth - 8
    }
}

fn terracotta_bands(r: &mut impl Random, palette: &Palette) -> Vec<u16> {
    let id = |n: &str| palette.id(&BlockState::new(n));
    let terracotta = id("minecraft:terracotta");
    let mut bands = vec![terracotta; 192];
    let mut i = 0usize;
    while i < bands.len() {
        i += r.next_int_bounded(5) as usize + 1;
        if i >= bands.len() {
            break;
        }
        bands[i] = id("minecraft:orange_terracotta");
        i += 1;
    }
    let add = |r: &mut dyn FnMut(i32) -> i32, min: i32, state: u16, bands: &mut Vec<u16>| {
        let count = 6 + r(10);
        for _ in 0..count {
            let width = min + r(3);
            let start = r(bands.len() as i32);
            for m in 0..width {
                let k = (start + m) as usize;
                if k >= bands.len() {
                    break;
                }
                bands[k] = state;
            }
        }
    };
    let mut next = |b: i32| r.next_int_bounded(b);
    add(&mut next, 1, id("minecraft:yellow_terracotta"), &mut bands);
    add(&mut next, 2, id("minecraft:brown_terracotta"), &mut bands);
    add(&mut next, 1, id("minecraft:red_terracotta"), &mut bands);
    let white = id("minecraft:white_terracotta");
    let light_gray = id("minecraft:light_gray_terracotta");
    let count = 9 + next(7);
    let mut index = 0usize;
    let mut k = 0;
    while k < count && index < bands.len() {
        bands[index] = white;
        if index > 1 && next(2) == 1 {
            bands[index - 1] = light_gray;
        }
        if index + 1 < bands.len() && next(2) == 1 {
            bands[index + 1] = light_gray;
        }
        index += next(16) as usize + 4;
        k += 1;
    }
    let _ = AIR;
    bands
}
