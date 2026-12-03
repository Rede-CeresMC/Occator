//! Aquifers: underground water and lava at their own levels, separated by barriers (deepslate's
//! NoiseAquifer; the surface sampling uses the X offset for X, which deepslate mixed up).

use crate::block::{AIR, LAVA};
use crate::density::{Eval, Graph};
use crate::math::{clamp, clamped_map, int_floor, map, quantize};
use crate::random::{PositionalRandom, Random};
use crate::settings::AquiferConfig;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FluidStatus {
    pub level: i32,
    pub fluid: u16,
}

impl FluidStatus {
    #[inline]
    pub fn at(&self, y: i32) -> u16 {
        if y < self.level { self.fluid } else { AIR }
    }
}

/// Sea below the sea level, lava below y -54.
#[derive(Clone, Copy, Debug)]
pub struct GlobalFluid {
    pub sea: FluidStatus,
    pub lava: FluidStatus,
}

impl GlobalFluid {
    #[inline]
    pub fn pick(&self, y: i32) -> FluidStatus {
        if y < (-54).min(self.sea.level) { self.lava } else { self.sea }
    }
}

const SURFACE_SAMPLING: [(i32, i32); 13] = [(-2, -1), (-1, -1), (0, -1), (1, -1), (-3, 0), (-2, 0), (-1, 0), (0, 0), (1, 0), (-2, 1), (-1, 1), (0, 1), (1, 1)];

pub struct Aquifer<'a> {
    config: Option<AquiferConfig>,
    random: PositionalRandom,
    global: GlobalFluid,
    graph: &'a Graph,
    min_gx: i32,
    min_gy: i32,
    min_gz: i32,
    size_x: i32,
    size_z: i32,
    status: Vec<Option<FluidStatus>>,
    location: Vec<Option<[i32; 3]>>,
    surface_cache: HashMap<(i32, i32), i32>,
    skip_above_y: i32,
}

fn grid_x(c: i32) -> i32 {
    c.div_euclid(16)
}
fn grid_y(c: i32) -> i32 {
    c.div_euclid(12)
}
fn from_grid_x(g: i32, o: i32) -> i32 {
    g * 16 + o
}
fn from_grid_y(g: i32, o: i32) -> i32 {
    g * 12 + o
}

fn similarity(a: i32, b: i32) -> f64 {
    1.0 - (b - a).abs() as f64 / 25.0
}

impl<'a> Aquifer<'a> {
    /// For the chunk whose blocks start at `min` (x, y, z) with this size.
    pub fn new(graph: &'a Graph, config: Option<AquiferConfig>, random: PositionalRandom, global: GlobalFluid, min: [i32; 3], size: [i32; 3], e: &mut Eval) -> Aquifer<'a> {
        let max = [min[0] + size[0] - 1, min[1] + size[1] - 1, min[2] + size[2] - 1];
        let min_gx = grid_x(min[0] - 5);
        let max_gx = grid_x(max[0] - 5) + 1;
        let min_gy = grid_y(min[1] + 1) - 1;
        let max_gy = grid_y(max[1] + 1) + 1;
        let min_gz = grid_x(min[2] - 5);
        let max_gz = grid_x(max[2] - 5) + 1;
        let (size_x, size_y, size_z) = (max_gx - min_gx + 1, max_gy - min_gy + 1, max_gz - min_gz + 1);
        let total = (size_x * size_y * size_z).max(0) as usize;
        let mut a = Aquifer {
            config,
            random,
            global,
            graph,
            min_gx,
            min_gy,
            min_gz,
            size_x,
            size_z,
            status: vec![None; total],
            location: vec![None; total],
            surface_cache: HashMap::new(),
            skip_above_y: i32::MAX,
        };
        if let Some(c) = a.config {
            // the highest preliminary surface around: above it only the global fluid matters
            let (x0, z0) = (from_grid_x(min_gx, 0) >> 2, from_grid_x(min_gz, 0) >> 2);
            let (x1, z1) = (from_grid_x(max_gx, 9) >> 2, from_grid_x(max_gz, 9) >> 2);
            let mut max_level = i32::MIN;
            for qx in x0..=x1 {
                for qz in z0..=z1 {
                    let (bx, bz) = (qx << 2, qz << 2);
                    let level = int_floor(graph.compute(c.surface_level, e, bx, 0, bz));
                    a.surface_cache.insert((bx, bz), level);
                    max_level = max_level.max(level);
                }
            }
            a.skip_above_y = from_grid_y(grid_y(max_level + 8 + 12) + 1, 11);
        }
        a
    }

    fn index(&self, gx: i32, gy: i32, gz: i32) -> usize {
        let (x, y, z) = (gx - self.min_gx, gy - self.min_gy, gz - self.min_gz);
        ((y * self.size_z + z) * self.size_x + x) as usize
    }

    /// The fluid (or air) at a block where the terrain density is `density`; None = solid.
    pub fn substance(&mut self, e: &mut Eval, x: i32, y: i32, z: i32, density: f64) -> Option<u16> {
        if density > 0.0 {
            return None;
        }
        let global = self.global.pick(y);
        let Some(cfg) = self.config else { return Some(global.at(y)) };
        if y > self.skip_above_y {
            return Some(global.at(y));
        }
        if global.at(y) == LAVA {
            return Some(LAVA);
        }
        let (ax, ay, az) = (grid_x(x - 5), grid_y(y + 1), grid_x(z - 5));
        let (mut d1, mut d2, mut d3) = (i32::MAX, i32::MAX, i32::MAX);
        let (mut i1, mut i2, mut i3) = (0usize, 0usize, 0usize);
        for ox in 0..=1 {
            for oy in -1..=1 {
                for oz in 0..=1 {
                    let (gx, gy, gz) = (ax + ox, ay + oy, az + oz);
                    let idx = self.index(gx, gy, gz);
                    let loc = match self.location.get(idx).copied().flatten() {
                        Some(l) => l,
                        None => {
                            let mut r = self.random.at(gx, gy, gz);
                            let l = [from_grid_x(gx, r.next_int_bounded(10)), from_grid_y(gy, r.next_int_bounded(9)), from_grid_x(gz, r.next_int_bounded(10))];
                            if let Some(slot) = self.location.get_mut(idx) {
                                *slot = Some(l);
                            }
                            l
                        }
                    };
                    let (dx, dy, dz) = (loc[0] - x, loc[1] - y, loc[2] - z);
                    let d = dx * dx + dy * dy + dz * dz;
                    if d1 >= d {
                        i3 = i2;
                        i2 = i1;
                        i1 = idx;
                        d3 = d2;
                        d2 = d1;
                        d1 = d;
                    } else if d2 >= d {
                        i3 = i2;
                        i2 = idx;
                        d3 = d2;
                        d2 = d;
                    } else if d3 >= d {
                        i3 = idx;
                        d3 = d;
                    }
                }
            }
        }
        let s1 = self.status_at(e, i1);
        let sim12 = similarity(d1, d2);
        let fluid = s1.at(y);
        if sim12 <= 0.0 {
            return Some(fluid);
        }
        if fluid != AIR && fluid != LAVA && self.global.pick(y - 1).at(y - 1) == LAVA {
            return Some(fluid);
        }
        let mut barrier: Option<f64> = None;
        let s2 = self.status_at(e, i2);
        let b12 = sim12 * self.pressure(e, &cfg, x, y, z, &mut barrier, s1, s2);
        if density + b12 > 0.0 {
            return None;
        }
        let s3 = self.status_at(e, i3);
        let sim13 = similarity(d1, d3);
        if sim13 > 0.0 {
            let b13 = sim12 * sim13 * self.pressure(e, &cfg, x, y, z, &mut barrier, s1, s3);
            if density + b13 > 0.0 {
                return None;
            }
        }
        let sim23 = similarity(d2, d3);
        if sim23 > 0.0 {
            let b23 = sim12 * sim23 * self.pressure(e, &cfg, x, y, z, &mut barrier, s2, s3);
            if density + b23 > 0.0 {
                return None;
            }
        }
        Some(fluid)
    }

    #[allow(clippy::too_many_arguments)]
    fn pressure(&self, e: &mut Eval, cfg: &AquiferConfig, x: i32, y: i32, z: i32, barrier: &mut Option<f64>, a: FluidStatus, b: FluidStatus) -> f64 {
        let (ta, tb) = (a.at(y), b.at(y));
        let lava_water = |p: u16, q: u16| p == LAVA && q != LAVA && q != AIR;
        if lava_water(ta, tb) || lava_water(tb, ta) {
            return 2.0;
        }
        let diff = (a.level - b.level).abs();
        if diff == 0 {
            return 0.0;
        }
        let avg = (a.level + b.level) as f64 / 2.0;
        let rel = y as f64 + 0.5 - avg;
        let p = diff as f64 / 2.0 - rel.abs();
        let gradient = if rel > 0.0 {
            if p > 0.0 { p / 1.5 } else { p / 2.5 }
        } else if p + 3.0 > 0.0 {
            (p + 3.0) / 3.0
        } else {
            (p + 3.0) / 10.0
        };
        if !(-2.0..=2.0).contains(&gradient) {
            return 2.0 * gradient;
        }
        let n = *barrier.get_or_insert_with(|| self.graph.compute(cfg.barrier, e, x, y, z));
        2.0 * (gradient + n)
    }

    fn status_at(&mut self, e: &mut Eval, idx: usize) -> FluidStatus {
        if let Some(Some(s)) = self.status.get(idx) {
            return *s;
        }
        let loc = self.location.get(idx).copied().flatten().unwrap_or([0, 0, 0]);
        let s = self.compute_fluid(e, loc[0], loc[1], loc[2]);
        if let Some(slot) = self.status.get_mut(idx) {
            *slot = Some(s);
        }
        s
    }

    fn surface_level(&mut self, e: &mut Eval, x: i32, z: i32) -> i32 {
        let (qx, qz) = ((x >> 2) << 2, (z >> 2) << 2);
        if let Some(v) = self.surface_cache.get(&(qx, qz)) {
            return *v;
        }
        let cfg = self.config.unwrap();
        let v = int_floor(self.graph.compute(cfg.surface_level, e, qx, 0, qz));
        self.surface_cache.insert((qx, qz), v);
        v
    }

    fn compute_fluid(&mut self, e: &mut Eval, x: i32, y: i32, z: i32) -> FluidStatus {
        let cfg = self.config.unwrap();
        let global = self.global.pick(y);
        let mut lowest = i32::MAX;
        let mut center_under_fluid = false;
        for (ox, oz) in SURFACE_SAMPLING {
            let (sx, sz) = (x + (ox << 4), z + (oz << 4));
            let level = self.surface_level(e, sx, sz);
            let adjusted = level + 8;
            let start = ox == 0 && oz == 0;
            if start && y - 12 > adjusted {
                return global;
            }
            if start || y + 12 > adjusted {
                let at_surface = self.global.pick(adjusted);
                if at_surface.at(adjusted) != AIR {
                    if start {
                        center_under_fluid = true;
                    } else {
                        return at_surface;
                    }
                }
            }
            lowest = lowest.min(level);
        }
        // how flooded this spot is
        let level = {
            let (partial, full) = if self.graph.compute(cfg.exclusion, e, x, y, z) > 0.0 {
                (-1.0, -1.0)
            } else {
                let below = (lowest + 8 - y) as f64;
                let factor = if center_under_fluid { clamped_map(below, 0.0, 64.0, 1.0, 0.0) } else { 0.0 };
                let noise = clamp(self.graph.compute(cfg.floodedness, e, x, y, z), -1.0, 1.0);
                let full_t = map(factor, 1.0, 0.0, -0.3, 0.8);
                let partial_t = map(factor, 1.0, 0.0, -0.8, 0.4);
                (noise - partial_t, noise - full_t)
            };
            if full > 0.0 {
                global.level
            } else if partial > 0.0 {
                let (cx, cy, cz) = (x.div_euclid(16), y.div_euclid(40), z.div_euclid(16));
                let middle = cy * 40 + 20;
                let spread = self.graph.compute(cfg.spread, e, cx, cy, cz);
                lowest.min(middle + quantize(spread * 10.0, 3))
            } else {
                i32::MIN / 2
            }
        };
        // deep pockets may be lava
        let mut fluid = global.fluid;
        if level <= -10 && global.fluid != LAVA && level != i32::MIN / 2 {
            let lava = self.graph.compute(cfg.lava, e, x.div_euclid(64), y.div_euclid(40), z.div_euclid(64));
            if lava.abs() > 0.3 {
                fluid = LAVA;
            }
        }
        FluidStatus { level, fluid }
    }
}
