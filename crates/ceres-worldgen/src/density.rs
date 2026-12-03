//! Density functions (`worldgen/density_function` and the inline ones of noise settings),
//! translated from deepslate's DensityFunction.ts. The functions of one world are built once
//! into a graph (`Graph`): every node is an index, references to the same id share their node,
//! noises are made with the world seed, and each node knows its value range. Evaluation keeps its
//! caches (interpolation corners, `cache`) in an `Eval`, one per thread.

use crate::interval::{self, Interval};
use crate::math::{clamp, clamped_lerp, float_lerp, lerp3};
use crate::noise::{BlendedNoise, NoiseParams, NormalNoise, SimplexNoise};
use crate::random::{LegacyRandom, PositionalRandom, Random};
use crate::registry::{Registry, full_id};
use serde_json::Value;
use std::collections::HashMap;

pub type Df = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unary {
    Abs,
    Square,
    Cube,
    Sqrt,
    HalfNegative,
    QuarterNegative,
    Squeeze,
    Reciprocal,
    Negate,
    Log,
    Sign,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binary {
    Add,
    Sub,
    Mul,
    Div,
    Min,
    Max,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tiling {
    Clamp,
    Repeat,
    Mirrored,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rounding {
    Floor,
    Round,
    Ceil,
    Truncate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metric {
    Euclidean,
    EuclideanSquared,
    Manhattan,
    Chebyshev,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShiftKind {
    A,
    B,
    Full,
}

#[derive(Clone, Debug)]
pub enum SplineValue {
    Constant(f32),
    Spline(Box<Spline>),
}

#[derive(Clone, Debug)]
pub struct Spline {
    pub coordinate: Df,
    pub locations: Vec<f32>,
    pub values: Vec<SplineValue>,
    pub derivatives: Vec<f32>,
}

#[derive(Clone, Debug)]
pub enum Node {
    Constant(f64),
    OldBlended(Box<BlendedNoise>),
    Cache(Df),
    Interpolated { input: Df, xz: i32, y: i32 },
    Noise { noise: u32, xz_scale: f64, y_scale: f64, shift_x: Df, shift_y: Df, shift_z: Df },
    EndIslands(Box<SimplexNoise>),
    FindTopSurface { density: Df, upper: Df, lower: i32, cell: i32 },
    RangeChoice { input: Df, min: f64, max: f64, in_range: Df, out_of_range: Df },
    Shift { kind: ShiftKind, noise: u32 },
    Clamp { input: Df, min: f64, max: f64 },
    IntervalSelect { input: Df, thresholds: Vec<f64>, functions: Vec<Df> },
    Unary(Unary, Df),
    Binary { op: Binary, left: Df, right: Df },
    /// mul/add with a constant
    MulOrAdd { mul: bool, input: Df, value: f64 },
    Spline(Box<Spline>),
    Gradient { axis: Axis, tiling: Tiling, from: i32, to: i32, from_value: f64, to_value: f64 },
    Lerp { alpha: Df, first: Df, second: Df },
    Round { op: Rounding, input: Df, multiple: Df },
    Pow { base: Df, exponent: Df },
    DistanceToPoint { point: [f64; 3], metric: Metric },
    Slice { axis: Axis, coordinate: i32, input: Df },
}

/// The density functions of one world, ready to evaluate.
pub struct Graph {
    pub nodes: Vec<Node>,
    pub ranges: Vec<Interval>,
    /// the node's value does not depend on y (cached per column)
    pub flat: Vec<bool>,
    pub noises: Vec<NormalNoise>,
    noise_ids: HashMap<String, u32>,
    refs: HashMap<String, Df>,
    zero: Df,
    pub missing: Vec<String>,
}

/// What building a graph needs: the packs, the world's random and seed.
pub struct Builder<'a> {
    pub registry: &'a Registry,
    pub random: PositionalRandom,
    pub seed: i64,
    pub legacy: bool,
}

impl Graph {
    pub fn new() -> Graph {
        let mut g = Graph { nodes: Vec::new(), ranges: Vec::new(), flat: Vec::new(), noises: Vec::new(), noise_ids: HashMap::new(), refs: HashMap::new(), zero: 0, missing: Vec::new() };
        g.zero = g.push(Node::Constant(0.0));
        g
    }

    fn push(&mut self, n: Node) -> Df {
        let range = self.range_of(&n);
        let flat = self.flat_of(&n);
        self.nodes.push(n);
        self.ranges.push(range);
        self.flat.push(flat);
        (self.nodes.len() - 1) as Df
    }

    pub fn range(&self, n: Df) -> Interval {
        self.ranges[n as usize]
    }

    fn constant(&mut self, v: f64) -> Df {
        if v == 0.0 { self.zero } else { self.push(Node::Constant(v)) }
    }

    fn constant_range(&mut self, v: f64, range: Interval) -> Df {
        self.nodes.push(Node::Constant(v));
        self.ranges.push(range);
        self.flat.push(true);
        (self.nodes.len() - 1) as Df
    }

    /// The noise with this id, made from the world random (RandomState.getOrCreateNoise).
    pub fn noise(&mut self, b: &Builder, id: &str) -> u32 {
        let id = full_id(id);
        if let Some(i) = self.noise_ids.get(&id) {
            return *i;
        }
        let params = match b.registry.get("worldgen/noise", &id) {
            Some(v) => NoiseParams::from_json(v),
            None => match builtin_noise(&id) {
                Some(p) => p,
                None => {
                    self.missing.push(format!("noise {id}"));
                    NoiseParams::new(0.0, 0, &[0.0])
                }
            },
        };
        let noise = if b.legacy && id == "minecraft:temperature" {
            NormalNoise::legacy_nether(&mut LegacyRandom::new(b.seed), &params)
        } else if b.legacy && id == "minecraft:vegetation" {
            NormalNoise::legacy_nether(&mut LegacyRandom::new(b.seed.wrapping_add(1)), &params)
        } else {
            NormalNoise::create(&mut b.random.from_hash_of(&id), &params)
        };
        self.noises.push(noise);
        let i = (self.noises.len() - 1) as u32;
        self.noise_ids.insert(id, i);
        i
    }

    fn noise_ref(&mut self, b: &Builder, v: &Value) -> u32 {
        match v {
            Value::String(s) => self.noise(b, s),
            Value::Object(_) => {
                // an inline noise: made from a hash of its definition
                let key = format!("inline:{v}");
                if let Some(i) = self.noise_ids.get(&key) {
                    return *i;
                }
                let params = NoiseParams::from_json(v);
                self.noises.push(NormalNoise::create(&mut b.random.from_hash_of(&key), &params));
                let i = (self.noises.len() - 1) as u32;
                self.noise_ids.insert(key, i);
                i
            }
            _ => self.noise(b, "minecraft:zero"),
        }
    }

    /// Builds (or reuses) the node of a density function given by id, number or object.
    pub fn build(&mut self, b: &Builder, v: &Value) -> Df {
        match v {
            Value::Number(n) => self.constant(n.as_f64().unwrap_or(0.0)),
            Value::String(id) => {
                let id = full_id(id);
                if let Some(n) = self.refs.get(&id) {
                    return *n;
                }
                let Some(def) = b.registry.get("worldgen/density_function", &id) else {
                    self.missing.push(format!("density function {id}"));
                    return self.zero;
                };
                let def = def.clone();
                // guard against reference loops while building
                self.refs.insert(id.clone(), self.zero);
                let n = self.build(b, &def);
                self.refs.insert(id, n);
                n
            }
            Value::Object(_) => self.build_object(b, v),
            _ => self.zero,
        }
    }

    fn build_object(&mut self, b: &Builder, v: &Value) -> Df {
        let ty = v["type"].as_str().unwrap_or("").trim_start_matches("minecraft:");
        let num = |k: &str, d: f64| v[k].as_f64().unwrap_or(d);
        let int = |k: &str, d: i64| v[k].as_i64().unwrap_or(d) as i32;
        let arg = |g: &mut Graph, k: &str, alt: &str| -> Df {
            let x = if v[k].is_null() { &v[alt] } else { &v[k] };
            g.build(b, x)
        };
        match ty {
            "blend_alpha" => self.constant_range(1.0, Interval::of(0.0, 1.0)),
            "blend_offset" | "beardifier" => self.constant_range(0.0, interval::INFINITE),
            "old_blended_noise" => {
                let mut r = if b.legacy { crate::random::AnyRandom::Legacy(LegacyRandom::new(b.seed)) } else { b.random.from_hash_of("minecraft:terrain") };
                let n = BlendedNoise::new(&mut r, num("xz_scale", 1.0), num("y_scale", 1.0), num("xz_factor", 80.0), num("y_factor", 160.0), num("smear_scale_multiplier", 8.0));
                self.push(Node::OldBlended(Box::new(n)))
            }
            "interpolated" => {
                let input = arg(self, "input", "argument");
                self.push(Node::Interpolated { input, xz: int("cell_size_xz", 4).max(1), y: int("cell_size_y", 4).max(1) })
            }
            "cache" | "flat_cache" | "cache_2d" | "cache_once" | "cache_all_in_cell" => {
                let input = arg(self, "input", "argument");
                self.push(Node::Cache(input))
            }
            "noise" => {
                let noise = self.noise_ref(b, &v["noise"]);
                let sx = if v["shift_x"].is_null() { self.zero } else { self.build(b, &v["shift_x"]) };
                let sy = if v["shift_y"].is_null() { self.zero } else { self.build(b, &v["shift_y"]) };
                let sz = if v["shift_z"].is_null() { self.zero } else { self.build(b, &v["shift_z"]) };
                self.push(Node::Noise { noise, xz_scale: num("xz_scale", 1.0), y_scale: num("y_scale", 1.0), shift_x: sx, shift_y: sy, shift_z: sz })
            }
            "end_outer_islands" | "end_islands" => {
                let mut r = LegacyRandom::new(b.seed);
                r.consume(17292);
                self.push(Node::EndIslands(Box::new(SimplexNoise::new(&mut r))))
            }
            "find_top_surface" => {
                let density = self.build(b, &v["density"]);
                let upper = self.build(b, &v["upper_bound"]);
                self.push(Node::FindTopSurface { density, upper, lower: int("lower_bound", 0), cell: int("cell_height", 1).max(1) })
            }
            "range_choice" => {
                let input = self.build(b, &v["input"]);
                let in_range = self.build(b, &v["when_in_range"]);
                let out_of_range = self.build(b, &v["when_out_of_range"]);
                self.push(Node::RangeChoice { input, min: num("min_inclusive", 0.0), max: num("max_exclusive", 1.0), in_range, out_of_range })
            }
            "shift_a" | "shift_b" | "shift" => {
                let nv = if v["noise"].is_null() { &v["argument"] } else { &v["noise"] };
                let noise = self.noise_ref(b, nv);
                let kind = match ty {
                    "shift_a" => ShiftKind::A,
                    "shift_b" => ShiftKind::B,
                    _ => ShiftKind::Full,
                };
                self.push(Node::Shift { kind, noise })
            }
            // the blender (old chunks next to new ones) is not used: plain input
            "blend_density" => arg(self, "input", "argument"),
            "clamp" => {
                let input = self.build(b, &v["input"]);
                self.push(Node::Clamp { input, min: num("min", 0.0), max: num("max", 1.0) })
            }
            "interval_select" => {
                let input = self.build(b, &v["input"]);
                let mut thresholds: Vec<f64> = v["thresholds"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
                let mut functions: Vec<Df> = v["functions"].as_array().map(|a| a.iter().map(|x| self.build(b, x)).collect()).unwrap_or_default();
                if functions.is_empty() {
                    functions.push(self.zero);
                }
                let count = thresholds.len().min(functions.len() - 1);
                thresholds.truncate(count);
                functions.truncate(count + 1);
                self.push(Node::IntervalSelect { input, thresholds, functions })
            }
            "abs" | "square" | "cube" | "sqrt" | "half_negative" | "quarter_negative" | "squeeze" | "reciprocal" | "negate" | "log" | "sign" => {
                let op = match ty {
                    "abs" => Unary::Abs,
                    "square" => Unary::Square,
                    "cube" => Unary::Cube,
                    "sqrt" => Unary::Sqrt,
                    "half_negative" => Unary::HalfNegative,
                    "quarter_negative" => Unary::QuarterNegative,
                    "squeeze" => Unary::Squeeze,
                    "reciprocal" => Unary::Reciprocal,
                    "negate" => Unary::Negate,
                    "log" => Unary::Log,
                    _ => Unary::Sign,
                };
                let input = arg(self, "input", "argument");
                self.push(Node::Unary(op, input))
            }
            "add" | "sub" | "mul" | "div" | "min" | "max" => {
                let op = match ty {
                    "add" => Binary::Add,
                    "sub" => Binary::Sub,
                    "mul" => Binary::Mul,
                    "div" => Binary::Div,
                    "min" => Binary::Min,
                    _ => Binary::Max,
                };
                let left = arg(self, "left", "argument1");
                let right = arg(self, "right", "argument2");
                // a constant side: one cheaper node (Binary.trySimplify)
                if matches!(op, Binary::Add | Binary::Mul) {
                    if let Node::Constant(c) = self.nodes[left as usize] {
                        if self.ranges[left as usize] == Interval::exact(c) {
                            return self.push(Node::MulOrAdd { mul: op == Binary::Mul, input: right, value: c });
                        }
                    }
                    if let Node::Constant(c) = self.nodes[right as usize] {
                        if self.ranges[right as usize] == Interval::exact(c) {
                            return self.push(Node::MulOrAdd { mul: op == Binary::Mul, input: left, value: c });
                        }
                    }
                }
                self.push(Node::Binary { op, left, right })
            }
            "spline" => {
                let s = self.build_spline(b, &v["spline"]);
                match s {
                    SplineValue::Constant(c) => self.constant(c as f64),
                    SplineValue::Spline(s) => self.push(Node::Spline(s)),
                }
            }
            "constant" => {
                let c = if v["value"].is_null() { num("argument", 0.0) } else { num("value", 0.0) };
                self.constant(c)
            }
            "gradient" | "y_clamped_gradient" => {
                let axis = axis(v["axis"].as_str().unwrap_or("y"));
                let tiling = match v["tiling"].as_str().unwrap_or("clamp_to_edge") {
                    "repeat" => Tiling::Repeat,
                    "mirrored_repeat" => Tiling::Mirrored,
                    _ => Tiling::Clamp,
                };
                let (from, to) = if ty == "y_clamped_gradient" { (int("from_y", -2048), int("to_y", 2048)) } else { (int("from_coordinate", 0), int("to_coordinate", 1)) };
                self.push(Node::Gradient { axis, tiling, from, to, from_value: num("from_value", 0.0), to_value: num("to_value", 1.0) })
            }
            "lerp" => {
                let alpha = self.build(b, &v["alpha"]);
                let first = self.build(b, &v["first"]);
                let second = self.build(b, &v["second"]);
                self.push(Node::Lerp { alpha, first, second })
            }
            "floor" | "round" | "ceil" | "truncate" => {
                let op = match ty {
                    "floor" => Rounding::Floor,
                    "round" => Rounding::Round,
                    "ceil" => Rounding::Ceil,
                    _ => Rounding::Truncate,
                };
                let input = self.build(b, &v["input"]);
                let multiple = self.build(b, &v["multiple"]);
                self.push(Node::Round { op, input, multiple })
            }
            "pow" => {
                let base = self.build(b, &v["base"]);
                let exponent = self.build(b, &v["exponent"]);
                self.push(Node::Pow { base, exponent })
            }
            "distance_to_point" => {
                let p: Vec<f64> = v["point"].as_array().map(|a| a.iter().map(|x| x.as_f64().unwrap_or(0.0)).collect()).unwrap_or_default();
                let metric = match v["metric"].as_str().unwrap_or("euclidean") {
                    "euclidean_squared" => Metric::EuclideanSquared,
                    "manhattan" => Metric::Manhattan,
                    "chebyshev" => Metric::Chebyshev,
                    _ => Metric::Euclidean,
                };
                self.push(Node::DistanceToPoint { point: [p.first().copied().unwrap_or(0.0), p.get(1).copied().unwrap_or(0.0), p.get(2).copied().unwrap_or(0.0)], metric })
            }
            "slice" => {
                let input = self.build(b, &v["input"]);
                self.push(Node::Slice { axis: axis(v["axis"].as_str().unwrap_or("y")), coordinate: int("coordinate", 0), input })
            }
            other => {
                self.missing.push(format!("density function type {other}"));
                self.zero
            }
        }
    }

    fn build_spline(&mut self, b: &Builder, v: &Value) -> SplineValue {
        if let Some(n) = v.as_f64() {
            return SplineValue::Constant(n as f32);
        }
        let coordinate = self.build(b, &v["coordinate"]);
        let points = v["points"].as_array().cloned().unwrap_or_default();
        if points.is_empty() {
            return SplineValue::Constant(0.0);
        }
        let mut s = Spline { coordinate, locations: Vec::new(), values: Vec::new(), derivatives: Vec::new() };
        for p in &points {
            s.locations.push(p["location"].as_f64().unwrap_or(0.0) as f32);
            s.values.push(self.build_spline(b, &p["value"]));
            s.derivatives.push(p["derivative"].as_f64().unwrap_or(0.0) as f32);
        }
        SplineValue::Spline(Box::new(s))
    }

    // ------------------------------------------------------------ y independence

    fn flat_of(&self, n: &Node) -> bool {
        let f = |d: &Df| self.flat[*d as usize];
        match n {
            Node::Constant(_) | Node::EndIslands(_) => true,
            Node::OldBlended(_) | Node::DistanceToPoint { .. } => false,
            Node::Cache(i) | Node::Interpolated { input: i, .. } => f(i),
            Node::Noise { y_scale, shift_x, shift_y, shift_z, .. } => *y_scale == 0.0 && f(shift_x) && f(shift_y) && f(shift_z),
            Node::FindTopSurface { upper, .. } => f(upper),
            Node::RangeChoice { input, in_range, out_of_range, .. } => f(input) && f(in_range) && f(out_of_range),
            Node::Shift { kind, .. } => *kind != ShiftKind::Full,
            Node::Clamp { input, .. } | Node::Unary(_, input) | Node::MulOrAdd { input, .. } => f(input),
            Node::IntervalSelect { input, functions, .. } => f(input) && functions.iter().all(f),
            Node::Binary { left, right, .. } => f(left) && f(right),
            Node::Spline(sp) => self.spline_flat(sp),
            Node::Gradient { axis, .. } => *axis != Axis::Y,
            Node::Lerp { alpha, first, second } => f(alpha) && f(first) && f(second),
            Node::Round { input, multiple, .. } => f(input) && f(multiple),
            Node::Pow { base, exponent } => f(base) && f(exponent),
            Node::Slice { axis, input, .. } => *axis == Axis::Y || f(input),
        }
    }

    fn spline_flat(&self, s: &Spline) -> bool {
        self.flat[s.coordinate as usize]
            && s.values.iter().all(|v| match v {
                SplineValue::Constant(_) => true,
                SplineValue::Spline(inner) => self.spline_flat(inner),
            })
    }

    // ------------------------------------------------------------ ranges

    fn range_of(&self, n: &Node) -> Interval {
        let r = |d: Df| self.ranges[d as usize];
        match n {
            Node::Constant(v) => Interval::exact(*v),
            Node::OldBlended(b) => b.range(),
            Node::Cache(i) | Node::Interpolated { input: i, .. } => r(*i),
            Node::Noise { noise, .. } => self.noises[*noise as usize].range(),
            Node::EndIslands(_) => Interval::of(-0.84375, 0.5625),
            Node::FindTopSurface { upper, lower, .. } => Interval::of(*lower as f64, (*lower as f64).max(r(*upper).max)),
            Node::RangeChoice { in_range, out_of_range, .. } => Interval::encapsulating(&[r(*in_range), r(*out_of_range)]),
            Node::Shift { noise, .. } => Interval::mul(self.noises[*noise as usize].range(), Interval::exact(4.0)),
            Node::Clamp { input, min, max } => Interval::clamp(r(*input), *min, *max),
            Node::IntervalSelect { functions, .. } => Interval::encapsulating(&functions.iter().map(|f| r(*f)).collect::<Vec<_>>()),
            Node::Unary(op, i) => {
                let ir = r(*i);
                match op {
                    Unary::Abs => Interval::abs(ir),
                    Unary::Square => Interval::square(ir),
                    Unary::Reciprocal => Interval::reciprocal(ir),
                    Unary::Negate => Interval::sub(Interval::exact(0.0), ir),
                    Unary::Sqrt => Interval::pow(ir, Interval::exact(0.5)),
                    Unary::Log => Interval::log(ir),
                    Unary::Sign => Interval::sign(ir),
                    _ => Interval::map_monotonic(ir, |x| unary(*op, x)),
                }
            }
            Node::Binary { op, left, right } => {
                let (a, b) = (r(*left), r(*right));
                match op {
                    Binary::Add => Interval::add(a, b),
                    Binary::Sub => Interval::sub(a, b),
                    Binary::Mul => Interval::mul(a, b),
                    Binary::Div => Interval::div(a, b),
                    Binary::Min => Interval::min_of(a, b),
                    Binary::Max => Interval::max_of(a, b),
                }
            }
            Node::MulOrAdd { mul, input, value } => {
                if *mul { Interval::mul(r(*input), Interval::exact(*value)) } else { Interval::add(r(*input), Interval::exact(*value)) }
            }
            Node::Spline(s) => self.spline_range(s),
            Node::Gradient { from_value, to_value, .. } => Interval::between(*from_value, *to_value),
            Node::Lerp { alpha, first, second } => Interval::lerp(r(*alpha), r(*first), r(*second)),
            Node::Round { input, multiple, .. } => {
                let m = r(*multiple);
                Interval::mul(Interval::div(r(*input), m), m)
            }
            Node::Pow { base, exponent } => Interval::pow(r(*base), r(*exponent)),
            Node::DistanceToPoint { .. } => Interval::of(0.0, f64::INFINITY),
            Node::Slice { input, .. } => r(*input),
        }
    }

    fn spline_value_range(&self, v: &SplineValue) -> Interval {
        match v {
            SplineValue::Constant(c) => Interval::exact(*c as f64),
            SplineValue::Spline(s) => self.spline_range(s),
        }
    }

    fn spline_range(&self, s: &Spline) -> Interval {
        let input = self.ranges[s.coordinate as usize];
        if input.is_nai() {
            return input;
        }
        let last = s.locations.len() - 1;
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        let ranges: Vec<Interval> = s.values.iter().map(|v| self.spline_value_range(v)).collect();
        let extend = |loc: f64, value: f64, i: usize| -> f64 {
            let d = s.derivatives[i] as f64;
            if d == 0.0 { value } else { value + d * (loc - s.locations[i] as f64) }
        };
        if input.min < s.locations[0] as f64 {
            let a = extend(input.min, ranges[0].min, 0);
            let b = extend(input.min, ranges[0].max, 0);
            lo = lo.min(a.min(b));
            hi = hi.max(a.max(b));
        }
        if input.max > s.locations[last] as f64 {
            let a = extend(input.max, ranges[last].min, last);
            let b = extend(input.max, ranges[last].max, last);
            lo = lo.min(a.min(b));
            hi = hi.max(a.max(b));
        }
        for r in &ranges {
            lo = lo.min(r.min);
            hi = hi.max(r.max);
        }
        for i in 0..last {
            let delta = (s.locations[i + 1] - s.locations[i]) as f64;
            let (l, r) = (ranges[i], ranges[i + 1]);
            let (dl, dr) = (s.derivatives[i] as f64, s.derivatives[i + 1] as f64);
            if dl != 0.0 || dr != 0.0 {
                let (ml, mr) = (dl * delta, dr * delta);
                let min_v = l.min.min(r.min);
                let max_v = l.max.max(r.max);
                let min_dl = ml - r.max + l.min;
                let max_dl = ml - r.min + l.max;
                let min_dr = -mr + r.min - l.max;
                let max_dr = -mr + r.max - l.min;
                lo = lo.min(min_v + 0.25 * min_dl.min(min_dr));
                hi = hi.max(max_v + 0.25 * max_dl.max(max_dr));
            }
        }
        Interval::of(lo, hi)
    }

    // ------------------------------------------------------------ evaluation

    pub fn compute(&self, n: Df, e: &mut Eval, x: i32, y: i32, z: i32) -> f64 {
        if let Some(c) = e.counts.as_mut() {
            if c.len() < self.nodes.len() {
                c.resize(self.nodes.len(), 0);
            }
            c[n as usize] += 1;
        }
        match &self.nodes[n as usize] {
            Node::Constant(v) => *v,
            Node::OldBlended(b) => b.sample(x as f64, y as f64, z as f64),
            Node::Cache(i) => {
                if self.flat[n as usize] {
                    if let Some(v) = e.columns.get(&(n, x, 0, z)) {
                        return *v;
                    }
                    let v = self.compute(*i, e, x, y, z);
                    e.columns.insert((n, x, 0, z), v);
                    return v;
                }
                if let Some(Some((cx, cy, cz, v))) = e.cache.get(n as usize) {
                    if (*cx, *cy, *cz) == (x, y, z) {
                        return *v;
                    }
                }
                let v = self.compute(*i, e, x, y, z);
                if e.cache.len() <= n as usize {
                    e.cache.resize(self.nodes.len(), None);
                }
                e.cache[n as usize] = Some((x, y, z, v));
                v
            }
            Node::Interpolated { input, xz, y: h } => {
                let (w, h) = (*xz, *h);
                let fx = x.div_euclid(w) * w;
                let fy = y.div_euclid(h) * h;
                let fz = z.div_euclid(w) * w;
                let tx = (x - fx) as f64 / w as f64;
                let ty = (y - fy) as f64 / h as f64;
                let tz = (z - fz) as f64 / w as f64;
                let corner = |cx: i32, cy: i32, cz: i32, e: &mut Eval| -> f64 {
                    let key = (n, cx, cy, cz);
                    if let Some(v) = e.corners.get(&key) {
                        return *v;
                    }
                    let v = self.compute(*input, e, cx, cy, cz);
                    e.corners.insert(key, v);
                    v
                };
                if tx == 0.0 && ty == 0.0 && tz == 0.0 {
                    return corner(fx, fy, fz, e);
                }
                let c000 = corner(fx, fy, fz, e);
                let c100 = corner(fx + w, fy, fz, e);
                let c010 = corner(fx, fy + h, fz, e);
                let c110 = corner(fx + w, fy + h, fz, e);
                let c001 = corner(fx, fy, fz + w, e);
                let c101 = corner(fx + w, fy, fz + w, e);
                let c011 = corner(fx, fy + h, fz + w, e);
                let c111 = corner(fx + w, fy + h, fz + w, e);
                lerp3(tx, ty, tz, c000, c100, c010, c110, c001, c101, c011, c111)
            }
            Node::Noise { noise, xz_scale, y_scale, shift_x, shift_y, shift_z } => {
                let sx = x as f64 * xz_scale + self.compute(*shift_x, e, x, y, z);
                let sy = y as f64 * y_scale + self.compute(*shift_y, e, x, y, z);
                let sz = z as f64 * xz_scale + self.compute(*shift_z, e, x, y, z);
                self.noises[*noise as usize].get(sx, sy, sz)
            }
            Node::EndIslands(s) => (end_height(s, x.div_euclid(8), z.div_euclid(8)) - 8.0) / 128.0,
            Node::FindTopSurface { density, upper, lower, cell } => {
                let top = (self.compute(*upper, e, x, y, z) / *cell as f64).floor() as i32 * cell;
                if top < *lower {
                    return *lower as f64;
                }
                let mut by = top;
                while by >= *lower {
                    if self.compute(*density, e, x, by, z) > 0.0 {
                        return by as f64;
                    }
                    by -= cell;
                }
                *lower as f64
            }
            Node::RangeChoice { input, min, max, in_range, out_of_range } => {
                let v = self.compute(*input, e, x, y, z);
                if *min <= v && v < *max { self.compute(*in_range, e, x, y, z) } else { self.compute(*out_of_range, e, x, y, z) }
            }
            Node::Shift { kind, noise } => {
                let (a, b, c) = match kind {
                    ShiftKind::A => (x, 0, z),
                    ShiftKind::B => (z, x, 0),
                    ShiftKind::Full => (x, y, z),
                };
                self.noises[*noise as usize].get(a as f64 * 0.25, b as f64 * 0.25, c as f64 * 0.25) * 4.0
            }
            Node::Clamp { input, min, max } => clamp(self.compute(*input, e, x, y, z), *min, *max),
            Node::IntervalSelect { input, thresholds, functions } => {
                let v = self.compute(*input, e, x, y, z);
                for (i, t) in thresholds.iter().enumerate() {
                    if v < *t {
                        return self.compute(functions[i], e, x, y, z);
                    }
                }
                self.compute(*functions.last().unwrap(), e, x, y, z)
            }
            Node::Unary(op, i) => unary(*op, self.compute(*i, e, x, y, z)),
            Node::Binary { op, left, right } => {
                let a = self.compute(*left, e, x, y, z);
                match op {
                    Binary::Add => a + self.compute(*right, e, x, y, z),
                    Binary::Sub => a - self.compute(*right, e, x, y, z),
                    Binary::Mul => {
                        if a == 0.0 { 0.0 } else { a * self.compute(*right, e, x, y, z) }
                    }
                    Binary::Div => {
                        if a == 0.0 { 0.0 } else { a / self.compute(*right, e, x, y, z) }
                    }
                    Binary::Min => {
                        if a < self.ranges[*right as usize].min { a } else { a.min(self.compute(*right, e, x, y, z)) }
                    }
                    Binary::Max => {
                        if a > self.ranges[*right as usize].max { a } else { a.max(self.compute(*right, e, x, y, z)) }
                    }
                }
            }
            Node::MulOrAdd { mul, input, value } => {
                let v = self.compute(*input, e, x, y, z);
                if *mul { v * value } else { v + value }
            }
            Node::Spline(s) => self.spline(s, e, x, y, z) as f64,
            Node::Gradient { axis, tiling, from, to, from_value, to_value } => {
                let range = (to - from) as f64;
                let c = match axis {
                    Axis::X => x,
                    Axis::Y => y,
                    Axis::Z => z,
                };
                let mut coord = (c - from) as f64;
                match tiling {
                    Tiling::Clamp => {}
                    Tiling::Repeat => coord = coord.rem_euclid(range),
                    Tiling::Mirrored => {
                        let tile = (coord / range).floor();
                        let local = coord - tile * range;
                        coord = if (tile as i64) & 1 == 0 { local } else { range - local };
                    }
                }
                clamped_lerp(coord / range, *from_value, *to_value)
            }
            Node::Lerp { alpha, first, second } => {
                let a = self.compute(*alpha, e, x, y, z);
                if a == 0.0 {
                    self.compute(*first, e, x, y, z)
                } else if a == 1.0 {
                    self.compute(*second, e, x, y, z)
                } else {
                    float_lerp(a, self.compute(*first, e, x, y, z), self.compute(*second, e, x, y, z))
                }
            }
            Node::Round { op, input, multiple } => {
                let a = self.compute(*input, e, x, y, z);
                let m = self.compute(*multiple, e, x, y, z);
                if m == 0.0 {
                    return a;
                }
                let q = a / m;
                let r = match op {
                    Rounding::Floor => q.floor(),
                    Rounding::Round => (q + 0.5).floor(),
                    Rounding::Ceil => q.ceil(),
                    Rounding::Truncate => q.trunc(),
                };
                r * m
            }
            Node::Pow { base, exponent } => self.compute(*base, e, x, y, z).powf(self.compute(*exponent, e, x, y, z)),
            Node::DistanceToPoint { point, metric } => {
                let d = [point[0] - x as f64, point[1] - y as f64, point[2] - z as f64];
                match metric {
                    Metric::Euclidean => (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt(),
                    Metric::EuclideanSquared => d[0] * d[0] + d[1] * d[1] + d[2] * d[2],
                    Metric::Manhattan => d[0].abs() + d[1].abs() + d[2].abs(),
                    Metric::Chebyshev => d[0].abs().max(d[1].abs()).max(d[2].abs()),
                }
            }
            Node::Slice { axis, coordinate, input } => match axis {
                Axis::X => self.compute(*input, e, *coordinate, y, z),
                Axis::Y => self.compute(*input, e, x, *coordinate, z),
                Axis::Z => self.compute(*input, e, x, y, *coordinate),
            },
        }
    }

    fn spline_value(&self, v: &SplineValue, e: &mut Eval, x: i32, y: i32, z: i32) -> f32 {
        match v {
            SplineValue::Constant(c) => *c,
            SplineValue::Spline(s) => self.spline(s, e, x, y, z),
        }
    }

    fn spline(&self, s: &Spline, e: &mut Eval, x: i32, y: i32, z: i32) -> f32 {
        let c = self.compute(s.coordinate, e, x, y, z) as f32;
        let n = s.locations.len() as i32;
        let i = crate::math::binary_search(0, n, |k| c < s.locations[k as usize]) - 1;
        let last = (n - 1) as usize;
        if i < 0 {
            return self.spline_value(&s.values[0], e, x, y, z) + s.derivatives[0] * (c - s.locations[0]);
        }
        let i = i as usize;
        if i == last {
            return self.spline_value(&s.values[last], e, x, y, z) + s.derivatives[last] * (c - s.locations[last]);
        }
        let (l0, l1) = (s.locations[i], s.locations[i + 1]);
        let (d0, d1) = (s.derivatives[i], s.derivatives[i + 1]);
        let f = (c - l0) / (l1 - l0);
        let v0 = self.spline_value(&s.values[i], e, x, y, z);
        let v1 = self.spline_value(&s.values[i + 1], e, x, y, z);
        let f8 = d0 * (l1 - l0) - (v1 - v0);
        let f9 = -d1 * (l1 - l0) + (v1 - v0);
        let lerp = |t: f32, a: f32, b: f32| a + t * (b - a);
        lerp(f, v0, v1) + f * (1.0 - f) * lerp(f, f8, f9)
    }
}

impl Default for Graph {
    fn default() -> Self {
        Graph::new()
    }
}

fn axis(s: &str) -> Axis {
    match s {
        "x" => Axis::X,
        "z" => Axis::Z,
        _ => Axis::Y,
    }
}

fn unary(op: Unary, d: f64) -> f64 {
    match op {
        Unary::Abs => d.abs(),
        Unary::Square => d * d,
        Unary::Cube => d * d * d,
        Unary::HalfNegative => {
            if d > 0.0 { d } else { d * 0.5 }
        }
        Unary::QuarterNegative => {
            if d > 0.0 { d } else { d * 0.25 }
        }
        Unary::Squeeze => {
            let c = clamp(d, -1.0, 1.0);
            c / 2.0 - c * c * c / 24.0
        }
        Unary::Reciprocal => 1.0 / d,
        Unary::Negate => -d,
        Unary::Sqrt => d.sqrt(),
        Unary::Log => d.ln(),
        Unary::Sign => interval::sign(d),
    }
}

/// Height of the End's outer islands at a 2-block grid cell.
fn end_height(noise: &SimplexNoise, x: i32, z: i32) -> f64 {
    let (x0, z0) = (x / 2, z / 2);
    let (x1, z1) = (x % 2, z % 2);
    let mut f = clamp(100.0 - ((x * x + z * z) as f64).sqrt() * 8.0, -100.0, 80.0);
    for i in -12..=12 {
        for j in -12..=12 {
            let (x2, z2) = ((x0 + i) as i64, (z0 + j) as i64);
            if x2 * x2 + z2 * z2 <= 4096 || noise.get2d(x2 as f64, z2 as f64) >= -0.9 {
                continue;
            }
            let f1 = ((x2.abs() as f64 * 3439.0 + z2.abs() as f64 * 147.0) % 13.0) + 9.0;
            let (x3, z3) = ((x1 - i * 2) as f64, (z1 - j * 2) as f64);
            let f2 = 100.0 - (x3 * x3 + z3 * z3).sqrt() * f1;
            f = f.max(clamp(f2, -100.0, 80.0));
        }
    }
    f
}

/// Noises vanilla defines in code rather than data.
fn builtin_noise(id: &str) -> Option<NoiseParams> {
    match id {
        "minecraft:surface" => Some(NoiseParams::new(0.9381732587751008, -6, &[1.0, 1.0, 1.0])),
        "minecraft:surface_secondary" => Some(NoiseParams::new(1.0582769165096106, -6, &[1.0, 1.0, 0.0, 1.0])),
        _ => None,
    }
}

/// Per-thread evaluation state: interpolation corners and `cache` values. Clear it between chunks.
#[derive(Default)]
pub struct Eval {
    /// profiling: evaluations per node
    pub counts: Option<Vec<u64>>,
    corners: HashMap<(Df, i32, i32, i32), f64, FastHash>,
    /// values of y-independent `cache` nodes, per column
    columns: HashMap<(Df, i32, i32, i32), f64, FastHash>,
    cache: Vec<Option<(i32, i32, i32, f64)>>,
}

impl Eval {
    pub fn clear(&mut self) {
        self.corners.clear();
        self.columns.clear();
        for c in self.cache.iter_mut() {
            *c = None;
        }
    }
}

/// A quick hasher for small integer keys (the caches are hit millions of times per chunk).
#[derive(Default, Clone, Copy)]
pub struct FastHash;

pub struct FastHasher(u64);

impl std::hash::BuildHasher for FastHash {
    type Hasher = FastHasher;
    fn build_hasher(&self) -> FastHasher {
        FastHasher(0)
    }
}

impl std::hash::Hasher for FastHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(*b as u64);
        }
    }
    #[inline]
    fn write_u32(&mut self, v: u32) {
        self.write_u64(v as u64);
    }
    #[inline]
    fn write_i32(&mut self, v: i32) {
        self.write_u64(v as u32 as u64);
    }
    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn builder(reg: &Registry) -> Builder<'_> {
        Builder { registry: reg, random: PositionalRandom::Xoroshiro(1, 2), seed: 0, legacy: false }
    }

    #[test]
    fn arithmetic_and_ranges() {
        let reg = Registry::default();
        let b = builder(&reg);
        let mut g = Graph::new();
        let n = g.build(&b, &json!({"type": "minecraft:add", "left": 2.0, "right": {"type": "minecraft:mul", "left": 3.0, "right": {"type": "minecraft:gradient", "axis": "y", "from_coordinate": 0, "to_coordinate": 10, "from_value": 0.0, "to_value": 1.0}}}));
        let mut e = Eval::default();
        assert_eq!(g.compute(n, &mut e, 0, 5, 0), 3.5);
        assert_eq!(g.compute(n, &mut e, 0, 50, 0), 5.0);
        assert_eq!(g.range(n), Interval::of(2.0, 5.0));
    }

    #[test]
    fn spline_through_points() {
        let reg = Registry::default();
        let b = builder(&reg);
        let mut g = Graph::new();
        let n = g.build(&b, &json!({"type": "spline", "spline": {"coordinate": {"type": "gradient", "axis": "x", "from_coordinate": 0, "to_coordinate": 1, "from_value": 0.0, "to_value": 1.0}, "points": [
            {"location": 0.0, "value": 0.0, "derivative": 0.0},
            {"location": 1.0, "value": 10.0, "derivative": 0.0}
        ]}}));
        let mut e = Eval::default();
        assert_eq!(g.compute(n, &mut e, 0, 0, 0), 0.0);
        assert_eq!(g.compute(n, &mut e, 1, 0, 0), 10.0);
    }

    #[test]
    fn interpolated_matches_corners() {
        let reg = Registry::default();
        let b = builder(&reg);
        let mut g = Graph::new();
        let n = g.build(&b, &json!({"type": "interpolated", "input": {"type": "gradient", "axis": "x", "from_coordinate": 0, "to_coordinate": 100, "from_value": 0.0, "to_value": 100.0}}));
        let mut e = Eval::default();
        for x in 0..20 {
            assert!((g.compute(n, &mut e, x, 0, 0) - x as f64).abs() < 1e-9);
        }
    }
}
