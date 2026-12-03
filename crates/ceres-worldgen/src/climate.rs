//! Biome sources: multi-noise (the closest climate point, found with the R-tree of vanilla's
//! Climate.RTree), fixed, checkerboard and the End's.

use crate::density::{Df, Eval, Graph};
use crate::registry::{Registry, full_id};
use serde_json::Value;

const SPACE: usize = 7;

#[derive(Clone, Copy, Debug)]
pub struct Param {
    pub min: f64,
    pub max: f64,
}

impl Param {
    fn from_json(v: &Value) -> Param {
        match v {
            Value::Number(n) => {
                let x = n.as_f64().unwrap_or(0.0);
                Param { min: x, max: x }
            }
            Value::Array(a) => Param { min: a.first().and_then(|x| x.as_f64()).unwrap_or(0.0), max: a.get(1).and_then(|x| x.as_f64()).unwrap_or(0.0) },
            _ => Param { min: 0.0, max: 0.0 },
        }
    }

    #[inline]
    fn distance(&self, v: f64) -> f64 {
        let over = v - self.max;
        let under = self.min - v;
        if over > 0.0 { over } else { under.max(0.0) }
    }

    fn union(&self, o: &Param) -> Param {
        Param { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
}

#[derive(Clone, Debug)]
pub enum RNode {
    Leaf { space: [Param; SPACE], biome: u16 },
    Sub { space: [Param; SPACE], children: Vec<RNode> },
}

impl RNode {
    fn space(&self) -> &[Param; SPACE] {
        match self {
            RNode::Leaf { space, .. } | RNode::Sub { space, .. } => space,
        }
    }

    #[inline]
    fn distance(&self, t: &[f64; SPACE]) -> f64 {
        let s = self.space();
        let mut r = 0.0;
        for i in 0..SPACE {
            let d = s[i].distance(t[i]);
            r += d * d;
        }
        r
    }

    fn sub(children: Vec<RNode>) -> RNode {
        let mut space = [Param { min: f64::INFINITY, max: f64::NEG_INFINITY }; SPACE];
        for c in &children {
            for (i, p) in c.space().iter().enumerate() {
                space[i] = space[i].union(p);
            }
        }
        RNode::Sub { space, children }
    }

    /// Returns (leaf biome, distance) of the closest leaf, starting from the best so far.
    fn search(&self, t: &[f64; SPACE], best: Option<(u16, f64)>) -> Option<(u16, f64)> {
        match self {
            RNode::Leaf { biome, .. } => Some((*biome, self.distance(t))),
            RNode::Sub { children, .. } => {
                let mut best = best;
                for c in children {
                    let d1 = c.distance(t);
                    if best.is_some_and(|(_, d)| d <= d1) {
                        continue;
                    }
                    if let Some((b, d2)) = c.search(t, best) {
                        if d2 == 0.0 {
                            return Some((b, 0.0));
                        }
                        if best.is_none_or(|(_, d)| d2 < d) {
                            best = Some((b, d2));
                        }
                    }
                }
                best
            }
        }
    }
}

fn mid(p: &Param) -> f64 {
    (p.min + p.max) / 2.0
}

fn build(mut nodes: Vec<RNode>) -> RNode {
    if nodes.len() == 1 {
        return nodes.pop().unwrap();
    }
    if nodes.len() <= 10 {
        nodes.sort_by(|a, b| {
            let ka: f64 = a.space().iter().map(|p| mid(p).abs()).sum();
            let kb: f64 = b.space().iter().map(|p| mid(p).abs()).sum();
            ka.total_cmp(&kb)
        });
        return RNode::sub(nodes);
    }
    let mut best_area = f64::INFINITY;
    let mut best_dim = 0;
    for dim in 0..SPACE {
        sort_dim(&mut nodes, dim, false);
        let buckets = bucketize(nodes.clone());
        let area: f64 = buckets.iter().map(|b| b.space().iter().map(|p| (p.max - p.min).abs()).sum::<f64>()).sum();
        if best_area > area {
            best_area = area;
            best_dim = dim;
        }
    }
    sort_dim(&mut nodes, best_dim, false);
    let mut buckets = bucketize(nodes);
    sort_dim(&mut buckets, best_dim, true);
    RNode::sub(
        buckets
            .into_iter()
            .map(|b| match b {
                RNode::Sub { children, .. } => build(children),
                leaf => leaf,
            })
            .collect(),
    )
}

fn sort_dim(nodes: &mut [RNode], dim: usize, abs: bool) {
    nodes.sort_by(|a, b| {
        let (ka, kb) = (mid(&a.space()[dim]), mid(&b.space()[dim]));
        if abs { ka.abs().total_cmp(&kb.abs()) } else { ka.total_cmp(&kb) }
    });
}

fn bucketize(nodes: Vec<RNode>) -> Vec<RNode> {
    let n = 10f64.powf(((nodes.len() as f64 - 0.01).ln() / 10f64.ln()).floor()) as usize;
    let mut out = Vec::new();
    let mut cur = Vec::new();
    for node in nodes {
        cur.push(node);
        if cur.len() >= n.max(1) {
            out.push(RNode::sub(std::mem::take(&mut cur)));
        }
    }
    if !cur.is_empty() {
        out.push(RNode::sub(cur));
    }
    out
}

/// The six climate density functions of the router.
#[derive(Clone, Copy, Debug)]
pub struct Sampler {
    pub temperature: Df,
    pub humidity: Df,
    pub continentalness: Df,
    pub erosion: Df,
    pub depth: Df,
    pub weirdness: Df,
}

pub enum BiomeSource {
    Fixed(u16),
    Checkerboard { biomes: Vec<u16>, shift: i32 },
    MultiNoise(Box<RNode>),
    End { end: u16, highlands: u16, midlands: u16, islands: u16, barrens: u16 },
}

/// Biome ids by name (the biome source returns small indices).
#[derive(Default, Clone)]
pub struct BiomeNames {
    pub names: Vec<String>,
}

impl BiomeNames {
    pub fn id(&mut self, name: &str) -> u16 {
        let name = full_id(name);
        if let Some(i) = self.names.iter().position(|n| *n == name) {
            return i as u16;
        }
        self.names.push(name);
        (self.names.len() - 1) as u16
    }
}

impl BiomeSource {
    pub fn from_json(v: &Value, registry: &Registry, names: &mut BiomeNames) -> BiomeSource {
        let ty = v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:");
        match ty {
            "fixed" => BiomeSource::Fixed(names.id(v["biome"].as_str().unwrap_or("minecraft:plains"))),
            "checkerboard" => {
                let biomes = registry.holder_set("worldgen/biome", &v["biomes"]).iter().map(|b| names.id(b)).collect::<Vec<_>>();
                BiomeSource::Checkerboard { biomes, shift: v["scale"].as_i64().unwrap_or(2) as i32 + 2 }
            }
            "the_end" => BiomeSource::End {
                end: names.id("minecraft:the_end"),
                highlands: names.id("minecraft:end_highlands"),
                midlands: names.id("minecraft:end_midlands"),
                islands: names.id("minecraft:small_end_islands"),
                barrens: names.id("minecraft:end_barrens"),
            },
            _ => {
                // multi_noise: an inline list, or a preset (parameter list) by id
                let list = if v["biomes"].is_array() {
                    v["biomes"].as_array().cloned().unwrap_or_default()
                } else {
                    let preset = v["preset"].as_str().unwrap_or("minecraft:overworld");
                    registry
                        .get("worldgen/multi_noise_biome_source_parameter_list", preset)
                        .and_then(|p| p["biomes"].as_array().cloned())
                        .unwrap_or_default()
                };
                let leaves: Vec<RNode> = list
                    .iter()
                    .map(|b| {
                        let p = &b["parameters"];
                        let off = p["offset"].as_f64().unwrap_or(0.0);
                        let space = [
                            Param::from_json(&p["temperature"]),
                            Param::from_json(&p["humidity"]),
                            Param::from_json(&p["continentalness"]),
                            Param::from_json(&p["erosion"]),
                            Param::from_json(&p["depth"]),
                            Param::from_json(&p["weirdness"]),
                            Param { min: off, max: off },
                        ];
                        RNode::Leaf { space, biome: names.id(b["biome"].as_str().unwrap_or("minecraft:plains")) }
                    })
                    .collect();
                if leaves.is_empty() {
                    BiomeSource::Fixed(names.id("minecraft:plains"))
                } else {
                    BiomeSource::MultiNoise(Box::new(build(leaves)))
                }
            }
        }
    }

    /// The biome at quart (4-block) coordinates.
    pub fn biome(&self, g: &Graph, s: &Sampler, e: &mut Eval, qx: i32, qy: i32, qz: i32) -> u16 {
        match self {
            BiomeSource::Fixed(b) => *b,
            BiomeSource::Checkerboard { biomes, shift } => {
                let n = biomes.len() as i32;
                biomes[(((qx >> (shift - 2)) + (qz >> (shift - 2))).rem_euclid(n.max(1))) as usize]
            }
            BiomeSource::MultiNoise(tree) => {
                let (x, y, z) = (qx << 2, qy << 2, qz << 2);
                let t = [
                    g.compute(s.temperature, e, x, y, z),
                    g.compute(s.humidity, e, x, y, z),
                    g.compute(s.continentalness, e, x, y, z),
                    g.compute(s.erosion, e, x, y, z),
                    g.compute(s.depth, e, x, y, z),
                    g.compute(s.weirdness, e, x, y, z),
                    0.0,
                ];
                // vanilla quantizes the target to 1/10000
                let t = t.map(|v| (v * 10000.0) as i64 as f64 / 10000.0);
                tree.search(&t, None).map(|(b, _)| b).unwrap_or(0)
            }
            BiomeSource::End { end, highlands, midlands, islands, barrens } => {
                let (bx, by, bz) = (qx << 2, qy << 2, qz << 2);
                let (sx, sz) = (bx >> 4, bz >> 4);
                if (sx as i64) * (sx as i64) + (sz as i64) * (sz as i64) <= 4096 {
                    return *end;
                }
                let erosion = g.compute(s.erosion, e, (sx * 2 + 1) * 8, by, (sz * 2 + 1) * 8);
                if erosion > 0.25 {
                    *highlands
                } else if erosion >= -0.0625 {
                    *midlands
                } else if erosion >= -0.21875 {
                    *barrens
                } else {
                    *islands
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtree_finds_closest() {
        let leaf = |t: f64, b: u16| RNode::Leaf { space: [Param { min: t, max: t }, Param { min: 0.0, max: 0.0 }, Param { min: 0.0, max: 0.0 }, Param { min: 0.0, max: 0.0 }, Param { min: 0.0, max: 0.0 }, Param { min: 0.0, max: 0.0 }, Param { min: 0.0, max: 0.0 }], biome: b };
        let leaves: Vec<RNode> = (0..200).map(|i| leaf(i as f64 / 100.0 - 1.0, i as u16)).collect();
        let tree = build(leaves);
        for i in 0..200 {
            let t = [i as f64 / 100.0 - 1.0 + 0.002, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
            assert_eq!(tree.search(&t, None).unwrap().0, i as u16);
        }
    }
}
