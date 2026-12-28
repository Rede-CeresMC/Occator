//! Blocks: what the hand holds, where the player looks and how fast blocks break.
//!
//! A real game says which slot is in the hand before it uses it, and takes the clicked point from the
//! ray of the look (of the finger, on a touch screen). A program that builds under the feet writes the
//! packet by itself: a block that was never in the hand, no point, or a point behind the player.

use super::hits::{Look, looks_between, off_line};
use super::screen::distance;
use std::collections::VecDeque;

/// Inputs to wait for the slot to be told: whoever switches and clicks at once may have it after the click.
const WAIT: u32 = 5;
/// Switching to the block, placing it and switching back in this many inputs is not a hand.
const FLASH: u32 = 1;
/// degrees between any look around the click and the point
const AWAY: f32 = 60.0;
/// blocks from the eye to a block that is broken or clicked (the game stops before 6)
const REACH: f32 = 7.0;
/// of the last blocks placed, how many wrong make a flag
const PLACED: (u32, u32) = (10, 4);
const LOOKED: (u32, u32) = (12, 5);

struct Place {
    slot: u8,
    input: u32,
    /// the slot was not one that could be in the hand
    out: bool,
    since: Option<u32>,
    flash: bool,
}

/// A click on a block, waiting for the next look.
struct Click {
    eye: [f32; 3],
    point: Option<[f32; 3]>,
}

pub(crate) struct Hands {
    /// slots that may be in the hand on the player's screen
    may: u16,
    expected: Option<u8>,
    announced: Option<(u8, u32)>,
    pending: VecDeque<Place>,
    places: u16,
    clicks: Vec<Click>,
    looks: u16,
    /// blocks broken since the last input, and score of breaking too many or too fast
    broken: Vec<[i32; 3]>,
    many: f32,
    fast: f32,
    far: f32,
}

impl Default for Hands {
    fn default() -> Self {
        Hands {
            may: 1,
            expected: None,
            announced: None,
            pending: VecDeque::new(),
            places: 0,
            clicks: Vec::new(),
            looks: 0,
            broken: Vec::new(),
            many: 0.0,
            fast: 0.0,
            far: 0.0,
        }
    }
}

type Found = Option<(&'static str, String)>;

impl Hands {
    /// The game says another slot is in the hand.
    pub(super) fn announce(&mut self, slot: u8, input: u32) {
        for p in self.pending.iter_mut() {
            if p.slot == slot {
                if p.out {
                    (p.out, p.since) = (false, Some(input)); // it was told right after the click
                }
            } else if p.since.is_some_and(|s| input.wrapping_sub(s) <= FLASH) {
                p.flash = true;
            }
        }
        self.announced = Some((slot, input));
        self.may = 1 << (slot & 15);
        self.expected = Some(slot);
    }

    /// The item of a slot was used. `held`: the slot the server had; `block`: a block, on a block.
    pub(super) fn used(&mut self, slot: u8, held: u8, input: u32, block: bool) {
        if self.expected != Some(held) {
            self.may |= 1 << (held & 15); // just came in, or a plugin moved the hand
        }
        self.expected = Some(slot);
        // holding the button sends many clicks in one input: one is enough
        if !block || self.pending.back().is_some_and(|p| p.input == input) {
            return;
        }
        let since = self.announced.filter(|(s, _)| *s == slot).map(|(_, i)| i);
        self.pending.push_back(Place { slot, input, out: self.may & 1 << (slot & 15) == 0, since, flash: false });
    }

    /// The game of the player may be back at the first slot without a word (died, changed worlds).
    pub(super) fn unsure(&mut self) {
        self.may |= 1;
        self.clicks.clear();
        self.broken.clear();
    }

    /// A click on a block, from `eye` at `point` (None: the player clicked, and there is no point).
    pub(super) fn click(&mut self, eye: [f32; 3], point: Option<[f32; 3]>) {
        if self.clicks.len() < 8 {
            self.clicks.push(Click { eye, point });
        }
    }

    pub(super) fn broke(&mut self, pos: [i32; 3]) {
        if self.broken.len() < 64 && !self.broken.contains(&pos) {
            self.broken.push(pos);
        }
    }

    /// A block said to be broken before its time.
    pub(super) fn too_fast(&mut self, took: f32, needed: f32) -> Found {
        self.fast += 1.0;
        if self.fast < 4.0 {
            return None;
        }
        self.fast = 1.0;
        Some(("fast_break", format!("{took:.2} s for a block of {needed:.2} s")))
    }

    /// A block used or broken from `eye`.
    pub(super) fn reached(&mut self, eye: [f32; 3], pos: [i32; 3]) -> Found {
        let c = pos.map(|v| v as f32);
        let d = distance(eye, std::array::from_fn(|i| eye[i].clamp(c[i], c[i] + 1.0)));
        if d <= REACH {
            self.far = (self.far - 0.1).max(0.0);
            return None;
        }
        self.far += 1.0;
        if self.far < 3.0 {
            return None;
        }
        self.far = 0.0;
        Some(("block_reach", format!("{d:.1} blocks")))
    }

    /// One input of the player. `path`: the last ones, this one included. `points`: the points of the
    /// clicks say something (not those of a finger).
    pub(super) fn input(&mut self, input: u32, path: &[Look], points: bool) -> Found {
        let mut found = None;
        self.fast = (self.fast - 0.005).max(0.0);
        let broken = self.broken.len();
        self.broken.clear();
        self.many = if broken > 1 { self.many + (broken - 1) as f32 } else { (self.many - 0.02).max(0.0) };
        if self.many >= 6.0 {
            self.many = 0.0;
            found = Some(("nuker", format!("{broken} blocks at once")));
        }
        if !points {
            self.clicks.clear();
        }
        if !self.clicks.is_empty() {
            let looks = looks_between(path);
            for c in std::mem::take(&mut self.clicks) {
                let bad = match c.point {
                    None => Some("no point clicked".to_string()),
                    Some(at) => {
                        let far = distance(c.eye, at);
                        let off = looks.iter().map(|l| off_line(c.eye, *l, at)).fold(f32::MAX, f32::min);
                        // (close to the eye any step of the player turns everything)
                        (far > 0.7 && off > far * AWAY.to_radians().sin()).then(|| format!("clicked {off:.1} blocks away from the look"))
                    }
                };
                self.looks = self.looks << 1 | bad.is_some() as u16;
                let n = (self.looks & ((1 << LOOKED.0) - 1)).count_ones();
                if let Some(how) = bad.filter(|_| n >= LOOKED.1) {
                    found = Some(("scaffold", how));
                }
            }
        }
        while self.pending.front().is_some_and(|p| input.wrapping_sub(p.input) >= WAIT) {
            let p = self.pending.pop_front().unwrap();
            let bad = p.out || p.flash;
            self.places = self.places << 1 | bad as u16;
            let n = (self.places & ((1 << PLACED.0) - 1)).count_ones();
            if bad && n >= PLACED.1 {
                found = Some(("scaffold", format!("{n} blocks placed without having them in the hand (slot {})", p.slot + 1)));
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EYE: [f32; 3] = [0.0, 65.62, 0.0];

    #[test]
    fn the_block_must_be_in_the_hand() {
        let path = [(EYE, [0.0, 0.0])];
        let run = |mut each: Box<dyn FnMut(&mut Hands, u32)>| {
            let mut h = Hands::default();
            (0..200).any(|t| {
                each(&mut h, t);
                h.input(t, &path, true).is_some()
            })
        };
        // switches, builds, switches back a little later; the word may come after the click
        assert!(!run(Box::new(|h, t| match t % 20 {
            2 => h.announce(3, t),
            4 | 8 => h.used(3, 3, t, true),
            12 => h.announce(0, t),
            15 => h.used(4, 0, t, true),
            16 => h.announce(4, t),
            _ => {}
        })));
        assert!(run(Box::new(|h, t| if t % 6 == 0 { h.used(3, 0, t, true) })), "never told");
        assert!(
            run(Box::new(|h, t| if t % 6 == 0 {
                h.announce(3, t);
                h.used(3, 3, t, true);
                h.announce(0, t);
            })),
            "there and back at once"
        );
    }

    #[test]
    fn the_look_must_be_at_the_block() {
        // looking ahead, a little down
        let path = [(EYE, [40.0, 0.0])];
        let run = |point: Option<[f32; 3]>| {
            let mut h = Hands::default();
            (0..40).any(|t| {
                h.click(EYE, point);
                h.input(t, &path, true).is_some()
            })
        };
        assert!(!run(Some([0.0, 64.0, 1.9])));
        assert!(!run(Some([0.4, 64.0, 1.5])));
        assert!(run(Some([0.0, 63.0, -1.5])), "behind the feet");
        assert!(run(None));
    }

    #[test]
    fn many_blocks_at_once() {
        let path = [(EYE, [0.0, 0.0])];
        let mut h = Hands::default();
        // one at each input is a creative player with the button down
        assert!(!(0..100).any(|t| {
            h.broke([t, 64, 0]);
            h.input(t as u32, &path, true).is_some()
        }));
        assert!((0..10).any(|t| {
            (0..5).for_each(|k| h.broke([t, 64, k]));
            h.input(t as u32, &path, true).is_some()
        }));
        assert_eq!(h.reached(EYE, [5, 65, 0]), None);
        assert!((0..4).any(|_| h.reached(EYE, [9, 65, 0]).is_some()));
    }
}
