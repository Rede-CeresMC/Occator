//! Hits, by what the game of the attacker says of each one.
//!
//! The real game looks for a body with the ray of the crosshair, in a box 0.1 larger than the body,
//! and only takes one whose body is at most 3 blocks from the eye in a straight line. It sends the eye
//! and the point the ray touched. So the point of an honest hit is on the line of the look and at most
//! 0.1 from the body. A cheat that calls the attack by itself has no ray: it sends nothing, garbage,
//! or the point of the body closest to the eye; one with larger bodies sends a point in the air.
//! Eye, point and look are of the same moment of the same game: lag changes nothing in them.
//!
//! Measured with the original game (mouse): of 4,000 honest hits 99 in 100 were at most 0.05 off the line and
//! 0.14 out of the body, and none was on the closest point; of 11,000 made with cheats, two in three were.

use super::screen::{Feet, distance, nearest, swept};

pub(super) const REACH: f32 = 3.0;
/// what a hit may be over the reach before it is counted
pub(super) const REACH_COUNTED: f32 = 0.12;
/// a point this far from the line of the look, or from the body, was not made by the ray
const OFF_LINE: f32 = 0.25;
const OUT_OF_BODY: f32 = 0.25;
/// so far from the body it is not even of a larger box
const NOWHERE: f32 = 1.0;
/// touching the body the closest point and the eye are the same
const TOUCHING: f32 = 0.3;
/// so close to the closest point of the body is that point
const CLOSEST: f32 = 0.01;
/// how far from where the player went through the eye may be
const EYE_OFF: f32 = 1.0;

/// An eye and where it looked (pitch, yaw), at each input.
pub(super) type Look = ([f32; 3], [f32; 2]);

/// A hit waiting for the input after it, which says where the player looked next.
pub(super) struct Hit {
    pub eye: [f32; 3],
    pub point: [f32; 3],
    pub drawn: Vec<(Feet, Feet)>,
    /// a block was in the way
    pub wall: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Verdict {
    /// from the eye to the body
    pub distance: f32,
    /// from the point to the line of the look, and to the body
    pub off_line: f32,
    pub outside: f32,
    /// no ray made this point: which way it was wrong
    pub forged: Option<&'static str>,
    /// the ray made it, in a body larger than the real one
    pub larger: bool,
}

/// Unit vector of a look.
fn direction(pitch: f32, yaw: f32) -> [f32; 3] {
    let (p, y) = (pitch.to_radians(), yaw.to_radians());
    [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]
}

/// Distance from a point to the line of a look.
pub(super) fn off_line(eye: [f32; 3], look: [f32; 2], point: [f32; 3]) -> f32 {
    let d = direction(look[0], look[1]);
    let to: [f32; 3] = std::array::from_fn(|i| point[i] - eye[i]);
    let along = (0..3).map(|i| to[i] * d[i]).sum::<f32>().max(0.0);
    (0..3).map(|i| (to[i] - d[i] * along).powi(2)).sum::<f32>().sqrt()
}

/// Every look between the ones of the inputs around a click: it happens in a frame, not in a tick.
pub(crate) fn looks_between(path: &[Look]) -> Vec<[f32; 2]> {
    let mut out: Vec<[f32; 2]> = path.first().map(|(_, l)| *l).into_iter().collect();
    for w in path.windows(2) {
        let (a, b) = (w[0].1, w[1].1);
        let turn = (b[1] - a[1] + 180.0).rem_euclid(360.0) - 180.0;
        let n = ((turn.abs() + (b[0] - a[0]).abs()) / 2.0).ceil().clamp(1.0, 45.0);
        out.extend((1..=n as i32).map(|k| {
            let f = k as f32 / n;
            [a[0] + (b[0] - a[0]) * f, a[1] + turn * f]
        }));
    }
    out
}

/// The smallest distance from where the player went through to a body.
fn reach_of_path(path: &[Look], body: ([f32; 3], [f32; 3])) -> f32 {
    let mut best = path.first().map_or(f32::MAX, |(e, _)| distance(*e, nearest(*e, body)));
    for w in path.windows(2) {
        for k in 1..=5 {
            let e: [f32; 3] = std::array::from_fn(|i| w[0].0[i] + (w[1].0[i] - w[0].0[i]) * k as f32 / 5.0);
            best = best.min(distance(e, nearest(e, body)));
        }
    }
    best
}

/// `path`: the inputs around the hit, the one after it included. None: nobody knows what was there.
pub(super) fn judge(hit: &Hit, path: &[Look]) -> Option<Verdict> {
    let (eye, point) = (hit.eye, hit.point);
    if hit.drawn.is_empty() || path.is_empty() || !eye.iter().chain(&point).all(|v| v.is_finite()) {
        return None;
    }
    let bodies: Vec<_> = hit.drawn.iter().map(swept).collect();
    let least = |f: &dyn Fn(([f32; 3], [f32; 3])) -> f32| bodies.iter().map(|b| f(*b)).fold(f32::MAX, f32::min);
    let own = path.iter().map(|(e, _)| distance(*e, eye)).fold(f32::MAX, f32::min);
    let from_eye = least(&|b| distance(eye, nearest(eye, b)));
    let near = if own <= EYE_OFF { from_eye } else { least(&|b| reach_of_path(path, b)) };
    let outside = least(&|b| distance(point, nearest(point, b)));
    let mut off = looks_between(path).into_iter().map(|l| off_line(eye, l, point)).fold(f32::MAX, f32::min);
    // where the closest point is, in any place of the way (the cheat takes the place of the tick)
    let closest = hit.drawn.iter().flat_map(|(a, b)| [*a, *b]).map(|f| distance(point, nearest(eye, swept(&(f, f))))).fold(f32::MAX, f32::min);
    let forged = if point == [0.0; 3] {
        off = 0.0;
        Some("no point")
    } else if own > EYE_OFF {
        Some("eye somewhere else")
    } else if closest < CLOSEST && from_eye > TOUCHING {
        Some("closest point")
    } else if off > OFF_LINE {
        Some("off the look")
    } else if outside > NOWHERE || (distance(eye, point) < 0.05 && from_eye > TOUCHING) {
        Some("far from the body")
    } else {
        None
    };
    Some(Verdict { distance: near, off_line: off, outside, forged, larger: forged.is_none() && outside > OUT_OF_BODY })
}

/// What the last hits looked like.
#[derive(Default)]
pub(crate) struct Record {
    /// one bit per hit, the last one first
    forged: u16,
    larger: u64,
    walls: u16,
    pub judged: u32,
    reach: f32,
    pub longest: f32,
}

/// how many of the last hits, and how many of them wrong, make a flag
const FORGED: (u32, u32) = (12, 6);
const LARGER: (u32, u32) = (60, 5);
const WALLS: (u32, u32) = (12, 4);

fn last(bits: u64, n: u32) -> u32 {
    (bits & ((1u64 << n) - 1)).count_ones()
}

impl Record {
    /// Adds a hit. `points`: the point of the hit says something (nobody measured touch screens).
    pub(super) fn add(&mut self, v: &Verdict, wall: bool, points: bool) -> Option<(&'static str, String)> {
        self.judged += 1;
        self.forged = self.forged << 1 | (points && v.forged.is_some()) as u16;
        self.larger = self.larger << 1 | (points && v.larger) as u64;
        self.walls = self.walls << 1 | wall as u16;
        self.longest = self.longest.max(v.distance);
        let over = v.distance - REACH;
        self.reach = if over > REACH_COUNTED { self.reach + over.min(1.0) } else { (self.reach - 0.05).max(0.0) };
        if self.reach > 1.0 {
            self.reach = 0.0;
            return Some(("reach", format!("{:.2} blocks", v.distance)));
        }
        let forged = last(self.forged as u64, FORGED.0);
        if let Some(how) = v.forged.filter(|_| points && forged >= FORGED.1) {
            return Some(("aura", format!("{forged} of the last {} hits not made with the crosshair: {how}", self.judged.min(FORGED.0))));
        }
        let larger = last(self.larger, LARGER.0);
        if points && v.larger && larger >= LARGER.1 {
            return Some(("hitbox", format!("{larger} hits {:.2} blocks out of the body", v.outside)));
        }
        let walls = last(self.walls as u64, WALLS.0);
        if wall && walls >= WALLS.1 {
            return Some(("aura", format!("{walls} hits through blocks")));
        }
        None
    }

    /// The last hits were made without the crosshair: the next one like them does not count.
    pub(super) fn distrusted(&self) -> bool {
        last(self.forged as u64, FORGED.0) >= FORGED.1 / 2 || last(self.walls as u64, WALLS.0) >= WALLS.1 / 2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(eye: [f32; 3], point: [f32; 3], feet: Feet) -> Hit {
        Hit { eye, point, drawn: vec![(feet, feet)], wall: false }
    }

    #[test]
    fn only_the_crosshair_makes_a_good_point() {
        // looking at +z, a body 2.3 blocks away
        let (eye, feet) = ([0.0, 1.62, 0.0], [0.0, 0.0, 2.6]);
        let path = [(eye, [0.0, 0.0]), (eye, [0.0, 5.0])];
        let judged = |point| judge(&hit(eye, point, feet), &path).unwrap();
        // the ray stops in the box 0.1 larger
        let v = judged([0.0, 1.62, 2.2]);
        assert_eq!((v.forged, v.larger), (None, false));
        assert!((v.distance - 2.3).abs() < 0.001);
        assert_eq!(judged([0.0, 1.62, 2.3]).forged, Some("closest point"));
        assert_eq!(judged([0.0; 3]).forged, Some("no point"));
        assert_eq!(judged([0.6, 1.0, 2.2]).forged, Some("off the look"));
        assert_eq!(judged(eye).forged, Some("far from the body"));
        // the front of a body half a block larger
        let v = judged([0.0, 1.62, 1.8]);
        assert_eq!((v.forged, v.larger), (None, true));
        // an eye that is not where the player is does not make the reach longer
        let v = judge(&hit([0.0, 1.62, 3.0], [0.0, 1.62, 6.0], [0.0, 0.0, 6.0]), &path).unwrap();
        assert!(v.forged.is_some() && v.distance > 5.0);
    }

    #[test]
    fn a_flick_between_two_ticks_is_fair() {
        let eye = [0.0, 1.62, 0.0];
        let path = [(eye, [0.0, 90.0]), (eye, [0.0, -90.0])];
        // the click came while the crosshair went by the body
        let v = judge(&hit(eye, [0.0, 1.62, 2.2], [0.0, 0.0, 2.6]), &path).unwrap();
        assert_eq!(v.forged, None, "{v:?}");
    }

    /// The hits recorded by CeresAC (one JSON per line: `de`, `ponto`, `caixas`, `caminho`, `jogador`)
    /// with the original game: CERES_AC_HITS=file CERES_AC_CHEATERS=name,name cargo test -- real_hits --nocapture
    #[test]
    fn real_hits() {
        let Ok(file) = std::env::var("CERES_AC_HITS") else { return };
        let cheaters = std::env::var("CERES_AC_CHEATERS").unwrap_or_default();
        let mut players: std::collections::BTreeMap<String, (Record, std::collections::BTreeMap<&'static str, u32>, u32)> = Default::default();
        for line in std::fs::read_to_string(file).unwrap().lines() {
            let h: serde_json::Value = serde_json::from_str(line).unwrap();
            let v3 = |v: &serde_json::Value, at: usize| -> [f32; 3] { std::array::from_fn(|i| v[at + i].as_f64().unwrap_or(0.0) as f32) };
            let feet = |b: &serde_json::Value| {
                let (lo, hi) = (v3(b, 0), v3(b, 3));
                [(lo[0] + hi[0]) / 2.0, lo[1], (lo[2] + hi[2]) / 2.0]
            };
            let list = |v: &serde_json::Value| v.as_array().cloned().unwrap_or_default();
            let drawn = list(&h["caixas"]).iter().map(|s| (feet(&s[0]), feet(&s[1]))).collect();
            // [feet, [yaw, pitch], ...]
            let look = |p: &serde_json::Value| -> Look {
                let ([x, y, z], n) = (v3(&p[0], 0), |i: usize| p[1][i].as_f64().unwrap_or(0.0) as f32);
                ([x, y + 1.62, z], [n(1), n(0)])
            };
            let path: Vec<Look> = list(&h["caminho"]).iter().map(look).collect();
            let hit = Hit { eye: v3(&h["de"], 0), point: v3(&h["ponto"], 0), drawn, wall: false };
            let who = players.entry(h["jogador"].as_str().unwrap_or("?").to_string()).or_default();
            let Some(v) = judge(&hit, &path) else { continue };
            if let Some((check, _)) = who.0.add(&v, false, h["controle"] != 2) {
                *who.1.entry(check).or_default() += 1;
            }
            who.2 += (v.forged.is_some() || v.larger) as u32;
        }
        for (i, (name, (r, flags, wrong))) in players.iter().enumerate() {
            let cheats = cheaters.split(',').any(|c| c == name);
            println!("player {i} (cheats: {cheats}): {} hits, {wrong} with a wrong point, longest {:.2}: {flags:?}", r.judged, r.longest);
            assert!(cheats != flags.is_empty(), "player {i}");
        }
    }
}
