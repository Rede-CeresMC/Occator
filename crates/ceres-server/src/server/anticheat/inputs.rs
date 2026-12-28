//! What no game writes in its inputs: numbers out of any range, keys that do not match what the player
//! is doing, a connection that only holds its packets back in the middle of a fight.

use std::time::Instant;

/// What one input says, besides the movement.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Said {
    pub pitch: f32,
    pub yaw: f32,
    /// sideways and forward, -1 to 1
    pub keys: [f32; 2],
    pub tick: u64,
    pub mode: u32,
    pub sprinting: bool,
    /// too hungry to run
    pub hungry: bool,
    /// a window (chest, furnace...) has been on the screen for a while
    pub window: bool,
}

/// Inputs in a row of something impossible before it counts: the server and the game may not agree at once.
const BACKWARDS: u32 = 15;
const HUNGRY: u32 = 60;
const WINDOW: u32 = 15;

#[derive(Default)]
pub(crate) struct Inputs {
    tick: u64,
    frozen: f32,
    odd: f32,
    backwards: u32,
    hungry: u32,
    window: u32,
}

type Found = Option<(&'static str, String)>;

fn row(n: &mut u32, wrong: bool, most: u32) -> bool {
    *n = if wrong { *n + 1 } else { 0 };
    if *n < most {
        return false;
    }
    *n = 0;
    true
}

impl Inputs {
    pub(super) fn input(&mut self, s: &Said) -> Found {
        // the clock of the client goes one up at each input (a client that sends none has none)
        let stuck = s.tick != 0 && s.tick <= self.tick;
        self.tick = s.tick;
        self.frozen = if stuck { self.frozen + 1.0 } else { (self.frozen - 0.05).max(0.0) };
        if self.frozen >= 10.0 {
            self.frozen = 0.0;
            return Some(("bad_packet", "the clock of the game stands still".into()));
        }
        let odd = if s.pitch.abs() > 90.5 {
            Some(format!("pitch {:.1}", s.pitch))
        } else if s.yaw.abs() > 100_000.0 {
            Some(format!("yaw {:.0}", s.yaw))
        } else if s.keys.iter().any(|k| !(-1.01..=1.01).contains(k)) {
            Some(format!("keys at {:.2}, {:.2}", s.keys[0], s.keys[1]))
        } else if s.mode > 4 {
            Some(format!("input mode {}", s.mode))
        } else {
            None
        };
        if let Some(what) = odd {
            self.odd += 1.0;
            if self.odd >= 3.0 {
                self.odd = 0.0;
                return Some(("bad_packet", what));
            }
        } else {
            self.odd = (self.odd - 0.01).max(0.0);
        }
        if row(&mut self.backwards, s.sprinting && s.keys[1] < -0.1, BACKWARDS) {
            return Some(("sprint", "running backwards".into()));
        }
        if row(&mut self.hungry, s.sprinting && s.hungry && s.keys[1] > 0.1, HUNGRY) {
            return Some(("sprint", "running too hungry to run".into()));
        }
        if row(&mut self.window, s.window && (s.keys[0].abs() > 0.5 || s.keys[1].abs() > 0.5), WINDOW) {
            return Some(("inventory_move", "walking with a window open".into()));
        }
        None
    }
}

/// Packets held back and let go at once, much more in fights than out of them. A bad connection does
/// it all the time, so one hole proves nothing: the same player on the same connection is compared.
#[derive(Default)]
pub(crate) struct Holes {
    last: Option<Instant>,
    /// since when it was silent, and what came right after
    hole: Option<(Instant, u32, bool)>,
    /// seconds and holes, out of fights and in them
    calm: (f32, u32),
    fight: (f32, u32),
}

const HOLE: f32 = 0.3;
const RELEASE: f32 = 0.15;
/// at least so many of them, so many in a minute of fight, and so many times the rate of outside
const HOLES: u32 = 8;
const PER_MINUTE: f32 = 6.0;
const TIMES: f32 = 5.0;

impl Holes {
    pub(super) fn input(&mut self, now: Instant, fighting: bool) -> Found {
        let last = self.last.replace(now)?;
        let gap = now.saturating_duration_since(last).as_secs_f32();
        if gap > 10.0 {
            return None;
        }
        (if fighting { &mut self.fight } else { &mut self.calm }).0 += gap;
        if gap >= HOLE {
            self.hole = Some((now, (gap / 0.05) as u32, fighting));
            return None;
        }
        let (since, missing, fight) = self.hole?;
        if now.saturating_duration_since(since).as_secs_f32() <= RELEASE {
            self.hole = Some((since, missing.saturating_sub(1), fight));
            return None;
        }
        self.hole = None;
        // a game that froze does not send what was missing: those ticks never existed
        if missing > 2 {
            return None;
        }
        (if fight { &mut self.fight } else { &mut self.calm }).1 += 1;
        let rate = |(time, n): (f32, u32)| n as f32 / (time / 60.0).max(0.25);
        let (inside, outside) = (rate(self.fight), rate(self.calm));
        if !fight || self.calm.0 < 60.0 || self.fight.0 < 60.0 || self.fight.1 < HOLES || inside < PER_MINUTE || inside < outside * TIMES {
            return None;
        }
        self.fight = (0.0, 0);
        Some(("lag_switch", format!("{inside:.0} times a minute in fights, {outside:.1} out of them")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_normal_game_says_nothing_odd() {
        let mut i = Inputs::default();
        for t in 1..2000u64 {
            let back = t % 100 < 10; // lets go of the run a few ticks late
            let s = Said { pitch: 90.0, yaw: -179.0, keys: [0.7, if back { -1.0 } else { 0.7 }], tick: t, mode: 1, sprinting: true, ..Said::default() };
            assert_eq!(i.input(&s), None);
        }
        let caught = |s: fn(u64) -> Said| {
            let mut i = Inputs::default();
            (1..200).find_map(|t| i.input(&s(t))).map(|f| f.0)
        };
        assert_eq!(caught(|t| Said { tick: t, pitch: 180.0, ..Said::default() }), Some("bad_packet"));
        assert_eq!(caught(|_| Said { tick: 7, ..Said::default() }), Some("bad_packet"));
        assert_eq!(caught(|_| Said::default()), None);
        assert_eq!(caught(|t| Said { tick: t, keys: [0.0, 3.0], ..Said::default() }), Some("bad_packet"));
        assert_eq!(caught(|t| Said { tick: t, sprinting: true, keys: [0.0, -1.0], ..Said::default() }), Some("sprint"));
        assert_eq!(caught(|t| Said { tick: t, window: true, keys: [0.0, 1.0], ..Said::default() }), Some("inventory_move"));
    }

    /// `holes`: every how many inputs six are held back, in fights and out of them.
    fn play(fight_every: u32, calm_every: u32) -> bool {
        let (mut h, mut now) = (Holes::default(), Instant::now());
        for n in 0..20_000u32 {
            let fighting = n / 1000 % 2 == 1;
            let every = if fighting { fight_every } else { calm_every };
            let at = n % every;
            now += Duration::from_millis(match at {
                0 => 350,
                1..=6 => 0,
                _ => 50,
            });
            if h.input(now, fighting).is_some() {
                return true;
            }
        }
        false
    }

    #[test]
    fn holes_only_in_fights() {
        assert!(play(100, 5000));
        assert!(!play(100, 100), "a bad connection is bad everywhere");
        assert!(!play(5000, 5000));
    }
}
