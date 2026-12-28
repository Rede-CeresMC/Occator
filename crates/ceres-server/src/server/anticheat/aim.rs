//! Aim that follows a body like a machine: while both move around each other a hand is always a
//! little behind or ahead; a program that turns the head keeps the same angle to a fraction of a degree.

use super::screen::Feet;

/// Inputs looked at together, and how much the way to the target must turn in them (degrees).
const WINDOW: u32 = 24;
const TURN: f32 = 45.0;
/// Spread (standard deviation, in degrees) of the angle to the target that no hand keeps.
const SPREAD: f32 = 0.35;
/// So many windows like that in a row.
const WINDOWS: u32 = 2;

#[derive(Default, Clone, Copy)]
struct Window {
    n: u32,
    sum: f32,
    squares: f32,
    turned: f32,
    want: Option<f32>,
}

#[derive(Default)]
pub(crate) struct Aim {
    target: i64,
    /// against each place the target may have had, from each place of the eye
    ways: [Window; 8],
    steady: u32,
}

fn wrap(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

impl Aim {
    /// One input in a fight: where `target` was on the screen and which way the player looks. An input has
    /// the look of the start of the tick and the place of its end: `eyes` are the ones of both.
    pub(super) fn input(&mut self, target: i64, eyes: [[f32; 3]; 2], yaw: f32, places: [Feet; 4]) -> Option<String> {
        if self.target != target {
            *self = Aim { target, ..Aim::default() };
        }
        let pairs = eyes.into_iter().flat_map(|eye| places.map(|at| (eye, at)));
        for (w, (eye, at)) in self.ways.iter_mut().zip(pairs) {
            let (x, z) = (at[0] - eye[0], at[2] - eye[2]);
            if x.hypot(z) < 0.8 {
                *w = Window::default(); // so close that any step turns everything
                continue;
            }
            let want = (-x).atan2(z).to_degrees();
            let off = wrap(yaw - want);
            w.turned += w.want.map_or(0.0, |old| wrap(want - old).abs());
            w.want = Some(want);
            w.n += 1;
            w.sum += off;
            w.squares += off * off;
        }
        if self.ways.iter().all(|w| w.n < WINDOW) {
            return None;
        }
        let machine = self.ways.iter().filter(|w| w.n >= WINDOW && w.turned >= TURN).map(|w| (w.squares / w.n as f32 - (w.sum / w.n as f32).powi(2)).max(0.0).sqrt());
        let best = machine.fold(f32::MAX, f32::min);
        let turned = self.ways.iter().map(|w| w.turned).fold(0.0, f32::max);
        self.ways = Default::default();
        if turned < TURN {
            return None; // nobody moved: says nothing, for or against
        }
        self.steady = if best < SPREAD { self.steady + 1 } else { 0 };
        if self.steady < WINDOWS {
            return None;
        }
        self.steady = 0;
        Some(format!("followed the target through {turned:.0}° within {best:.2}°"))
    }

    pub(super) fn rest(&mut self) {
        *self = Aim::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fight(mut hand: impl FnMut(u32) -> f32) -> bool {
        let mut a = Aim::default();
        (0..200).any(|t| {
            let angle = t as f32 * 4.0;
            let at = [3.0 * angle.to_radians().sin(), 0.0, 3.0 * angle.to_radians().cos()];
            let yaw = (-at[0]).atan2(at[2]).to_degrees() + hand(t);
            a.input(7, [[0.0, 1.62, 0.0]; 2], yaw, [at; 4]).is_some()
        })
    }

    #[test]
    fn a_hand_wanders_and_a_program_does_not() {
        assert!(fight(|_| 0.0));
        assert!(fight(|_| 6.0), "always at the same side of the body");
        assert!(!fight(|t| (t as f32 * 0.7).sin() * 3.0));
        assert!(!fight(|t| if t % 9 == 0 { 2.0 } else { 0.2 }));
    }
}
