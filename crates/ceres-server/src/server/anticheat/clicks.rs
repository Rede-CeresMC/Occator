//! Clicks. There is no such thing as too many of them (some hands do 20 a second): what no hand does
//! is to click always the same, or without ever getting tired. Seconds are those of the client (20
//! inputs), so that lag changes nothing.

use std::collections::VecDeque;

/// Whole seconds of clicking (those in the middle of it, pauses aside) inside a band this narrow, above
/// this many a second. An honest hand was measured inside the band for 31 of them at 8 a second: below
/// 11 it says nothing.
const STEADY: usize = 30;
const BAND: u32 = 1;
const STEADY_FROM: u32 = 11;
/// An average this high for this long without a second under half of it.
const TIRELESS: usize = 25;
const TIRELESS_FROM: f32 = 14.0;

#[derive(Default)]
pub(crate) struct Clicks {
    now: u32,
    inputs: u32,
    seconds: VecDeque<u32>,
    /// the seconds with clicks before and after them: the others are cut by a pause
    whole: VecDeque<u32>,
}

impl Clicks {
    pub(super) fn click(&mut self) {
        self.now += 1;
    }

    /// Clicks in the last whole second.
    pub(super) fn per_second(&self) -> u32 {
        self.seconds.back().copied().unwrap_or(0)
    }

    /// One input went by.
    pub(super) fn input(&mut self) -> Option<String> {
        self.inputs += 1;
        if self.inputs < 20 {
            return None;
        }
        self.inputs = 0;
        let clicks = std::mem::take(&mut self.now);
        if self.seconds.len() >= TIRELESS {
            self.seconds.pop_front();
        }
        self.seconds.push_back(clicks);
        // the second before this one is whole when both of its neighbours have clicks too
        let mut recent = self.seconds.iter().rev().take(3).copied();
        if let (Some(after), Some(middle), Some(before)) = (recent.next(), recent.next(), recent.next())
            && after.min(before) * 2 >= STEADY_FROM
            && middle * 2 >= STEADY_FROM
        {
            if self.whole.len() >= STEADY {
                self.whole.pop_front();
            }
            self.whole.push_back(middle);
            let (least, most) = (self.whole.iter().min().copied().unwrap_or(0), self.whole.iter().max().copied().unwrap_or(0));
            // (at 20 a second the game sends no more: everybody there looks the same)
            if self.whole.len() == STEADY && least >= STEADY_FROM && most - least <= BAND && least < 19 {
                self.whole.clear();
                return Some(format!("{least} to {most} clicks a second for {STEADY} seconds"));
            }
        }
        let last = |n: usize| (self.seconds.len() >= n).then(|| self.seconds.iter().rev().take(n).copied());
        let average = |n: usize| self.seconds.iter().rev().take(n).sum::<u32>() as f32 / n as f32;
        if let Some(mut l) = last(TIRELESS) {
            let avg = average(TIRELESS);
            if avg >= TIRELESS_FROM && l.all(|c| c as f32 >= avg * 0.5) {
                self.seconds.clear();
                return Some(format!("{avg:.0} clicks a second for {TIRELESS} seconds"));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(seconds: u32, mut cps: impl FnMut(u32) -> u32) -> Option<String> {
        let mut c = Clicks::default();
        for s in 0..seconds {
            (0..cps(s)).for_each(|_| c.click());
            for _ in 0..20 {
                if let Some(f) = c.input() {
                    return Some(f);
                }
            }
        }
        None
    }

    #[test]
    fn hands_vary_and_machines_do_not() {
        let hand = [14, 17, 11, 15, 19, 12, 9, 16, 13, 6, 0, 0, 12, 15, 10];
        assert_eq!(run(200, |s| hand[s as usize % hand.len()]), None);
        assert_eq!(run(60, |_| 6), None); // slow and steady is nothing
        assert!(run(28, |s| 12 + s % 2).is_none() && run(40, |s| 12 + s % 2).is_some());
        // eating now and then does not hide it
        assert!(run(80, |s| if s % 9 < 2 { 0 } else { 12 }).is_some());
        // the steadiest hand measured
        assert_eq!(run(300, |s| 8 + s % 2), None);
        assert!(run(40, |s| 15 + s % 4).is_some());
    }
}
