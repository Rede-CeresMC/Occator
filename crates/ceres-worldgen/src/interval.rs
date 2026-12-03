//! Value ranges of density functions (minValue/maxValue): used to skip work, e.g. `min`/`max`
//! that do not need their right side.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    pub min: f64,
    pub max: f64,
}

pub const NAI: Interval = Interval { min: f64::NAN, max: f64::NAN };
pub const INFINITE: Interval = Interval { min: f64::NEG_INFINITY, max: f64::INFINITY };

impl Interval {
    pub fn of(min: f64, max: f64) -> Interval {
        if max < min || min.is_nan() || max.is_nan() {
            return NAI;
        }
        Interval { min, max }
    }

    pub fn symmetric(r: f64) -> Interval {
        Interval::of(-r, r)
    }

    pub fn exact(v: f64) -> Interval {
        Interval::of(v, v)
    }

    pub fn is_nai(&self) -> bool {
        self.min.is_nan()
    }

    pub fn contains(&self, v: f64) -> bool {
        self.min <= v && v <= self.max
    }

    pub fn between(a: f64, b: f64) -> Interval {
        match (a.is_nan(), b.is_nan()) {
            (true, true) => NAI,
            (true, false) => Interval::exact(b),
            (false, true) => Interval::exact(a),
            _ => Interval::of(a.min(b), a.max(b)),
        }
    }

    pub fn encapsulating(list: &[Interval]) -> Interval {
        let mut min = f64::INFINITY;
        let mut max = f64::NEG_INFINITY;
        for i in list.iter().filter(|i| !i.is_nai()) {
            min = min.min(i.min);
            max = max.max(i.max);
        }
        if max < min { NAI } else { Interval::of(min, max) }
    }

    pub fn add(a: Interval, b: Interval) -> Interval {
        Interval::of(a.min + b.min, a.max + b.max)
    }

    pub fn sub(a: Interval, b: Interval) -> Interval {
        Interval::of(a.min - b.max, a.max - b.min)
    }

    fn mul_bound(a: f64, b: f64) -> f64 {
        if a == 0.0 || b == 0.0 { 0.0 } else { a * b }
    }

    pub fn mul(a: Interval, b: Interval) -> Interval {
        if a.is_nai() || b.is_nai() {
            return NAI;
        }
        let v = [
            Interval::mul_bound(a.min, b.min),
            Interval::mul_bound(a.min, b.max),
            Interval::mul_bound(a.max, b.min),
            Interval::mul_bound(a.max, b.max),
        ];
        Interval::of(v.iter().copied().fold(f64::INFINITY, f64::min), v.iter().copied().fold(f64::NEG_INFINITY, f64::max))
    }

    pub fn reciprocal(i: Interval) -> Interval {
        if i.is_nai() || (i.min == 0.0 && i.max == 0.0) {
            return NAI;
        }
        if i.contains(0.0) {
            if i.max == 0.0 {
                return Interval::of(f64::NEG_INFINITY, 1.0 / i.min);
            }
            if i.min == 0.0 {
                return Interval::of(1.0 / i.max, f64::INFINITY);
            }
            return INFINITE;
        }
        Interval::of(1.0 / i.max, 1.0 / i.min)
    }

    pub fn div(a: Interval, b: Interval) -> Interval {
        Interval::mul(a, Interval::reciprocal(b))
    }

    pub fn min_of(a: Interval, b: Interval) -> Interval {
        if a.is_nai() || b.is_nai() {
            return NAI;
        }
        Interval::of(a.min.min(b.min), a.max.min(b.max))
    }

    pub fn max_of(a: Interval, b: Interval) -> Interval {
        if a.is_nai() || b.is_nai() {
            return NAI;
        }
        Interval::of(a.min.max(b.min), a.max.max(b.max))
    }

    pub fn clamp(i: Interval, min: f64, max: f64) -> Interval {
        if min > max || i.is_nai() {
            NAI
        } else if i.min >= max {
            Interval::exact(max)
        } else if i.max <= min {
            Interval::exact(min)
        } else {
            Interval::of(i.min.max(min), i.max.min(max))
        }
    }

    pub fn abs(i: Interval) -> Interval {
        if i.is_nai() {
            return NAI;
        }
        let max = i.min.abs().max(i.max.abs());
        if i.contains(0.0) { Interval::of(0.0, max) } else { Interval::of(i.min.abs().min(i.max.abs()), max) }
    }

    pub fn square(i: Interval) -> Interval {
        if i.is_nai() {
            return NAI;
        }
        let max = (i.min * i.min).max(i.max * i.max);
        if i.contains(0.0) { Interval::of(0.0, max) } else { Interval::of((i.min * i.min).min(i.max * i.max), max) }
    }

    pub fn map_monotonic(i: Interval, op: impl Fn(f64) -> f64) -> Interval {
        if i.is_nai() {
            return NAI;
        }
        let (a, b) = (op(i.min), op(i.max));
        Interval::of(a.min(b), a.max(b))
    }

    pub fn log(i: Interval) -> Interval {
        if i.max < 0.0 {
            return NAI;
        }
        Interval::map_monotonic(Interval::max_of(i, Interval::exact(0.0)), f64::ln)
    }

    pub fn sign(i: Interval) -> Interval {
        if i.is_nai() {
            return NAI;
        }
        if i.min == i.max {
            Interval::exact(sign(i.min))
        } else if !i.contains(0.0) {
            Interval::exact(if i.min > 0.0 { 1.0 } else { -1.0 })
        } else if i.min == 0.0 {
            Interval::of(0.0, 1.0)
        } else if i.max == 0.0 {
            Interval::of(-1.0, 0.0)
        } else {
            Interval::of(-1.0, 1.0)
        }
    }

    fn lerp_finite(a: f64, first: f64, second: f64) -> f64 {
        first + Interval::mul_bound(a, second - first)
    }

    fn lerp_infinite(a: f64, first: f64, second: f64) -> f64 {
        let p1 = Interval::mul_bound(1.0 - a, first);
        let p2 = Interval::mul_bound(a, second);
        if p1.is_finite() || p2.is_finite() {
            p1 + p2
        } else if a <= 0.0 {
            if second > first { f64::NEG_INFINITY } else { f64::INFINITY }
        } else if a >= 1.0 {
            if second > first { f64::INFINITY } else { f64::NEG_INFINITY }
        } else {
            f64::NAN
        }
    }

    fn lerp_nums(alpha: Interval, first: f64, second: f64) -> Interval {
        if alpha.is_nai() || first.is_nan() || second.is_nan() {
            return NAI;
        }
        if first.is_finite() && second.is_finite() {
            return Interval::between(Interval::lerp_finite(alpha.min, first, second), Interval::lerp_finite(alpha.max, first, second));
        }
        if first == second {
            return Interval::exact(first);
        }
        let (a, b) = (Interval::lerp_infinite(alpha.min, first, second), Interval::lerp_infinite(alpha.max, first, second));
        if a.is_nan() || b.is_nan() { NAI } else { Interval::between(a, b) }
    }

    pub fn lerp(alpha: Interval, first: Interval, second: Interval) -> Interval {
        if alpha.is_nai() || first.is_nai() || second.is_nai() {
            return NAI;
        }
        Interval::encapsulating(&[
            Interval::lerp_nums(alpha, first.min, second.min),
            Interval::lerp_nums(alpha, first.max, second.min),
            Interval::lerp_nums(alpha, first.min, second.max),
            Interval::lerp_nums(alpha, first.max, second.max),
        ])
    }

    /// Range of a power: not narrowed (as deepslate), only exact when both sides are.
    pub fn pow(base: Interval, exp: Interval) -> Interval {
        if base.is_nai() || exp.is_nai() {
            return NAI;
        }
        if base.min == base.max && exp.min == exp.max {
            return Interval::exact(base.min.powf(exp.min));
        }
        INFINITE
    }
}

pub fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}
