//! Where a player was on another one's screen.
//!
//! Everything sent goes out in numbered lots (one per flush), and the last thing in the lots of a
//! fight is a confirmation. Its answer says what the other game already had when it hit; from there
//! the way its screen moves a body (to the new place in three steps, one per tick) is done again.

use std::collections::VecDeque;

pub(crate) type Feet = [f32; 3];

/// Places kept of each player, one per lot.
const KEPT: usize = 80;
/// Ticks the client takes to glide another player to a new place.
const STEPS: u32 = 3;

/// The last lot a game had at some moment: the one it confirmed, and the last one before the next
/// confirmation (nobody knows about those).
#[derive(Clone, Copy, Debug)]
pub(super) struct Had {
    pub surely: u64,
    pub maybe: u64,
}

/// The places a player was shown in, by the lot that told them (and whether it was put there at once).
#[derive(Default)]
pub(crate) struct Trail(VecDeque<(u64, Feet, bool)>);

impl Trail {
    pub(crate) fn put(&mut self, lot: u64, feet: Feet) {
        self.add(lot, feet, false);
    }

    /// A teleport, a new life: nobody saw it going there.
    pub(crate) fn jump(&mut self, lot: u64, feet: Feet) {
        self.add(lot, feet, true);
    }

    fn add(&mut self, lot: u64, feet: Feet, jump: bool) {
        match self.0.back_mut() {
            Some(last) if last.0 == lot => (last.1, last.2) = (feet, last.2 || jump),
            _ => {
                if self.0.len() >= KEPT {
                    self.0.pop_front();
                }
                self.0.push_back((lot, feet, jump));
            }
        }
    }

    /// Where they were for who had everything up to `lot` (the oldest place known, if it is older).
    fn at(&self, lot: u64) -> Option<Feet> {
        self.0.iter().rev().find(|(l, ..)| *l <= lot).or(self.0.front()).map(|(_, f, _)| *f)
    }

    /// Every place since the one that was theirs at `lot`.
    pub(super) fn since(&self, lot: u64) -> impl Iterator<Item = Feet> + '_ {
        let from = self.0.iter().rposition(|(l, ..)| *l <= lot).unwrap_or(0);
        self.0.iter().skip(from).map(|(_, f, _)| *f)
    }

    /// What was drawn around a hit: the place at the start and at the end of each of the last ticks of
    /// the client. `views`: what it had at each of its inputs; `now`: at the hit. Nothing when the
    /// player was put somewhere else meanwhile: some of it is shown at once and some is not.
    pub(super) fn drawn(&self, views: &VecDeque<Had>, now: Had) -> Vec<(Feet, Feet)> {
        let mut out = Vec::with_capacity(4);
        // (a new place every tick starts the three steps again: a jump takes many ticks to be made)
        let recent = views.front().unwrap_or(&now).surely;
        if self.0.iter().any(|(l, _, jump)| *jump && *l > recent && *l <= now.maybe) {
            return out;
        }
        // with what it had for sure, and with everything it may have had
        for lot in [|h: &Had| h.surely, |h: &Had| h.maybe] {
            let views = || views.iter().chain([&now]).map(lot);
            let Some(mut to) = views().next().and_then(|lot| self.at(lot)) else { break };
            let (mut cur, mut left) = (to, 0u32);
            let mut ticks = [(cur, cur); 2];
            for there in views().skip(1).filter_map(|lot| self.at(lot)) {
                if there != to {
                    (to, left) = (there, STEPS);
                }
                let before = cur;
                if left > 0 {
                    cur = std::array::from_fn(|i| cur[i] + (to[i] - cur[i]) / left as f32);
                    left -= 1;
                }
                ticks = [ticks[1], (before, cur)];
            }
            out.extend(ticks);
        }
        out
    }
}

/// Smallest and largest corner of what a body goes through from one place to another.
pub(super) fn swept((a, b): &(Feet, Feet)) -> ([f32; 3], [f32; 3]) {
    let lo = std::array::from_fn(|i| a[i].min(b[i]) - if i == 1 { 0.0 } else { 0.3 });
    let hi = std::array::from_fn(|i| a[i].max(b[i]) + if i == 1 { 1.8 } else { 0.3 });
    (lo, hi)
}

/// The point of a box closest to `p`.
pub(super) fn nearest(p: [f32; 3], (lo, hi): ([f32; 3], [f32; 3])) -> [f32; 3] {
    std::array::from_fn(|i| p[i].clamp(lo[i], hi[i]))
}

pub(super) fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_glides_in_three_steps() {
        let mut t = Trail::default();
        t.put(1, [0.0; 3]);
        t.put(2, [3.0, 0.0, 0.0]);
        t.put(2, [3.0, 0.0, 0.0]);
        let had = |lot| Had { surely: lot, maybe: lot };
        let x = |t: &Trail, views: &[u64], now| t.drawn(&views.iter().map(|l| had(*l)).collect(), had(now)).iter().map(|(a, b)| (a[0], b[0])).collect::<Vec<_>>();
        // it had only the first lot: still there, or starting to move
        assert!(x(&t, &[1, 1, 1], 1).contains(&(0.0, 0.0)));
        // the second one came two inputs ago: two thirds of the way
        assert!(x(&t, &[1, 1, 2], 2).contains(&(1.0, 2.0)), "{:?}", x(&t, &[1, 1, 2], 2));
        assert!(x(&t, &[1, 2, 2, 2, 2], 2).contains(&(3.0, 3.0)));
        // one that may have come and was not confirmed
        let late = t.drawn(&[had(1), Had { surely: 1, maybe: 2 }].into(), Had { surely: 1, maybe: 2 });
        assert!(late.contains(&([0.0; 3], [0.0; 3])) && late.contains(&([1.0, 0.0, 0.0], [2.0, 0.0, 0.0])), "{late:?}");
        t.jump(3, [5.0, 0.0, 0.0]);
        assert!(x(&t, &[1, 1, 2], 3).is_empty() && x(&t, &[1, 2, 3], 3).is_empty());
        assert_eq!(x(&t, &[3; 6], 3), vec![(5.0, 5.0); 4]);
        assert_eq!(t.since(1).count(), 3);
        assert_eq!(t.since(9).count(), 1);
    }
}
