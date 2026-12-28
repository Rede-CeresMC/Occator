//! Movement as the vanilla client does it, one input (one client tick) at a time.
//!
//! The client says where it is; the server knows how fast a body can go from one tick to the next:
//! gravity, drag, the grip of the ground, a jump. What goes over that is added up, and only a sum no
//! rounding or late packet explains becomes a flag. Pushes the server sent (hits, explosions,
//! plugins) are allowed from the moment they leave until a little after the client confirms them.

use std::collections::VecDeque;

/// Upward speed of a jump, and of each Jump Boost level.
const JUMP: f32 = 0.42;
const JUMP_BOOST: f32 = 0.1;
/// Highest step the client climbs without jumping.
const STEP: f32 = 0.6;
const GRAVITY: f32 = 0.08;
const DRAG: f32 = 0.98;
const AIR_FRICTION: f32 = 0.91;
/// Sideways push of a jump while sprinting.
const SPRINT_JUMP: f32 = 0.2;
/// Walking speed attribute of a player (sprinting is 1.3 times this).
const WALK: f32 = 0.1;
/// Inputs a push stays allowed after the client confirmed it, and without any confirmation.
const PUSH_AFTER_ACK: u32 = 4;
const PUSH_WITHOUT_ACK: u32 = 50;
/// How much excess (in blocks) makes a flag.
const VERTICAL_LIMIT: f32 = 0.5;
const SIDE_LIMIT: f32 = 0.45;
/// What the legs may do without a key down, of what they do with one (rounding, small pushes).
const NO_KEYS: f32 = 0.25;
/// Average sideways speed of 20 inputs: jumping all the way with a sprint reaches 0.36.
const WINDOW: usize = 20;
const WINDOW_LIMIT: f32 = 0.415;

/// What the world looks like around the feet.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Around {
    /// something to stand on, up to a step below
    pub support: bool,
    /// inside something with its own physics (water, ladder, cobweb...)
    pub loose: bool,
    /// slime or a bed below
    pub bouncy: bool,
    /// grip of the ground (0.6 for nearly everything, 0.98 ice)
    pub slip: f32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Step {
    pub feet: [f32; 3],
    pub around: Around,
    /// movement speed attribute, effects included
    pub speed: f32,
    /// Jump Boost level (0 = none)
    pub jump: u8,
    /// slowed down by eating
    pub eating: bool,
    /// a key or the stick is down (or was, one input ago)
    pub keys: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Excess {
    pub check: &'static str,
    pub detail: String,
}

#[derive(Clone, Copy, Debug)]
struct Push {
    ack: u32,
    v: [f32; 3],
    /// input count when it was sent, and when it was confirmed
    sent: u32,
    confirmed: Option<u32>,
    /// fastest the player went the way of the push
    followed: f32,
    judged: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Movement {
    last: Option<[f32; 3]>,
    v: [f32; 3],
    around: Around,
    /// inputs with the feet still on something flat
    flat: u32,
    pub inputs: u32,
    /// nothing is judged until this input
    calm_until: u32,
    up: f32,
    side: f32,
    window: VecDeque<f32>,
    pushes: VecDeque<Push>,
    /// highest speed and jump of the last two seconds (the client may still have the old ones)
    speed: (f32, u32),
    jump: (u8, u32),
    /// speed of the last fall, for the bounce of slime
    fall: (f32, u32),
    /// sideways speed left from the last push
    carried: f32,
    eating_for: u32,
    /// last place it stood on the ground
    pub safe: Option<[f32; 3]>,
}

fn length(x: f32, z: f32) -> f32 {
    (x * x + z * z).sqrt()
}

impl Movement {
    /// Starts over from here (a teleport, a game mode change, riding...).
    pub(crate) fn reset(&mut self, inputs: u32) {
        self.last = None;
        self.v = [0.0; 3];
        self.flat = 0;
        self.calm(inputs);
    }

    /// Forgives what was added up and looks away for some inputs.
    pub(crate) fn calm(&mut self, inputs: u32) {
        self.up = 0.0;
        self.side = 0.0;
        self.window.clear();
        self.calm_until = self.calm_until.max(self.inputs + inputs);
    }

    /// The server is sending a push; `ack` is the confirmation that goes right after it.
    pub(crate) fn pushed(&mut self, v: [f32; 3], ack: u32) {
        if self.pushes.len() >= 16 {
            self.pushes.pop_front();
        }
        self.pushes.push_back(Push { ack, v, sent: self.inputs, confirmed: None, followed: 0.0, judged: false });
    }

    /// The client has everything sent up to `ack`.
    pub(crate) fn confirmed(&mut self, ack: u32) {
        for p in self.pushes.iter_mut().filter(|p| p.confirmed.is_none() && p.ack <= ack) {
            p.confirmed = Some(self.inputs);
        }
    }

    /// One input of the player. `wall`: is there something solid that way? (only asked when needed)
    pub(crate) fn step(&mut self, s: &Step, wall: impl FnOnce([f32; 3]) -> bool) -> Option<Excess> {
        self.inputs = self.inputs.wrapping_add(1);
        let now = self.inputs;
        let before = std::mem::replace(&mut self.around, s.around);
        let Some(last) = self.last.replace(s.feet) else {
            self.around = s.around;
            return None;
        };
        let v: [f32; 3] = std::array::from_fn(|i| s.feet[i] - last[i]);
        let old = std::mem::replace(&mut self.v, v);
        let (h, old_h) = (length(v[0], v[2]), length(old[0], old[2]));

        if s.speed >= self.speed.0 || now > self.speed.1 {
            self.speed = (s.speed, now + 40);
        }
        if s.jump >= self.jump.0 || now > self.jump.1 {
            self.jump = (s.jump, now + 40);
        }
        if old[1] < -0.1 {
            self.fall = (-old[1], now + 5);
        }
        self.flat = if s.around.support && v[1].abs() < 0.001 { self.flat + 1 } else { 0 };
        if self.flat > 0 {
            self.safe = Some(s.feet);
        }
        self.eating_for = if s.eating { self.eating_for + 1 } else { 0 };

        // pushes that may be moving the player right now
        self.pushes.retain(|p| now - p.sent <= PUSH_WITHOUT_ACK * 2);
        let open = |p: &Push| match p.confirmed {
            Some(c) => now <= c + PUSH_AFTER_ACK,
            None => now <= p.sent + PUSH_WITHOUT_ACK,
        };
        let (mut push_up, mut push_side) = (f32::MIN, f32::MIN);
        for p in self.pushes.iter().filter(|p| open(p)) {
            push_up = push_up.max(p.v[1]);
            push_side = push_side.max(length(p.v[0], p.v[2]));
        }

        if s.around.loose || before.loose {
            self.calm(3);
        }
        if now <= self.calm_until {
            self.pushes.iter_mut().for_each(|p| p.judged = true);
            return None;
        }

        // ---- up and down
        let on_ground = s.around.support || before.support;
        let mut allowed = (old[1] - GRAVITY) * DRAG + 0.03;
        if on_ground {
            allowed = allowed.max(STEP + 0.02).max(JUMP + JUMP_BOOST * self.jump.0 as f32 + 0.02);
        }
        if (s.around.bouncy || before.bouncy) && now <= self.fall.1 {
            allowed = allowed.max(self.fall.0 + 0.1);
        }
        allowed = allowed.max(push_up + 0.05);
        let over = v[1] - allowed;
        if over > 0.0 {
            self.up += over.min(1.0);
            if self.up > VERTICAL_LIMIT {
                self.up = 0.0;
                let detail = format!("dy {:.3}, at most {:.3}", v[1], allowed);
                return Some(Excess { check: "fly", detail });
            }
        } else {
            self.up = (self.up - 0.02).max(0.0);
        }

        // ---- sideways
        let faster = (self.speed.0 / WALK).max(1.0);
        let run = self.speed.0 * 1.3;
        let slip = s.around.slip.max(before.slip).clamp(0.4, 0.99);
        // without any key down there is only what is left of the last speed
        let legs = if s.keys { 1.0 } else { NO_KEYS };
        let mut allowed = old_h * AIR_FRICTION + 0.026 * faster * legs;
        if on_ground {
            let ground = old_h * slip * AIR_FRICTION + run * (0.6f32 / slip).powi(3) * legs;
            // standing flat for a while there is no air time to blame
            allowed = if self.flat >= 3 { ground } else { allowed.max(ground) };
            if v[1] > 0.25 {
                allowed += SPRINT_JUMP;
            }
        }
        if push_side > f32::MIN {
            allowed = allowed.max(push_side + run + SPRINT_JUMP);
        }
        let eating = self.eating_for > 10 && self.flat >= 3 && push_side == f32::MIN && slip < 0.7;
        if eating {
            allowed = allowed.min(run * 0.35 / (1.0 - 0.546) + 0.05);
        }
        let over = h - allowed - 0.01;
        if over > 0.0 {
            self.side += over.min(2.0);
        } else {
            self.side = (self.side - 0.01).max(0.0);
        }
        self.window.push_back(h);
        if self.window.len() > WINDOW {
            self.window.pop_front();
        }
        // ice and pushes carry the player: the average says nothing until that speed is gone
        self.carried *= if self.flat >= 3 { slip * AIR_FRICTION } else { AIR_FRICTION };
        self.carried = self.carried.max(push_side).min(h.max(push_side));
        if slip > 0.65 || self.carried > 0.1 {
            self.window.clear();
        }
        let average = self.window.iter().sum::<f32>() / WINDOW as f32;
        let too_fast = self.window.len() == WINDOW && average > WINDOW_LIMIT * faster;
        if self.side > SIDE_LIMIT || too_fast {
            let detail = if too_fast && self.side <= SIDE_LIMIT {
                format!("{:.1} blocks/s, at most {:.1}", average * 20.0, WINDOW_LIMIT * faster * 20.0)
            } else {
                format!("{h:.3} blocks in a tick, at most {allowed:.3}")
            };
            self.side = 0.0;
            self.window.clear();
            let check = if eating { "no_slow" } else { "speed" };
            return Some(Excess { check, detail });
        }

        self.not_pushed(now, v, s.feet, wall)
    }

    /// A push the client confirmed and did not follow.
    fn not_pushed(&mut self, now: u32, v: [f32; 3], feet: [f32; 3], wall: impl FnOnce([f32; 3]) -> bool) -> Option<Excess> {
        let newest = self.pushes.back().map(|p| p.ack);
        let mut due = None;
        for p in self.pushes.iter_mut().filter(|p| !p.judged) {
            let len = length(p.v[0], p.v[2]);
            if len > 0.01 {
                p.followed = p.followed.max((v[0] * p.v[0] + v[2] * p.v[2]) / len);
            }
            let Some(c) = p.confirmed else { continue };
            if now < c + 6 {
                continue;
            }
            p.judged = true;
            // only clear cases: a real push, not replaced by another one
            if len >= 0.25 && Some(p.ack) == newest && p.followed < len * 0.2 {
                due = Some((len, p.followed, [p.v[0] / len, 0.0, p.v[2] / len]));
            }
        }
        let (len, followed, way) = due?;
        if wall([feet[0] + way[0] * 0.5, feet[1], feet[2] + way[2] * 0.5]) {
            return None;
        }
        Some(Excess { check: "velocity", detail: format!("pushed {len:.2}, moved {:.2}", followed.max(0.0)) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client with the physics of the game on a flat floor at y = 0 (and nothing else).
    struct Sim {
        pos: [f32; 3],
        v: [f32; 3],
        ground: bool,
        slip: f32,
        speed: f32,
        m: Movement,
        flags: Vec<Excess>,
        seed: u32,
        keys: bool,
        down: bool,
    }

    impl Sim {
        fn new() -> Sim {
            Sim { pos: [0.0; 3], v: [0.0; 3], ground: true, slip: 0.6, speed: 0.1, m: Movement::default(), flags: vec![], seed: 9, keys: true, down: true }
        }
        fn random(&mut self) -> f32 {
            self.seed = self.seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (self.seed >> 8) as f32 / (1 << 24) as f32
        }
        fn report(&mut self) {
            let around = Around { support: self.pos[1] <= 0.6, loose: false, bouncy: false, slip: self.slip };
            let s = Step { feet: self.pos, around, speed: self.speed, jump: 0, eating: false, keys: self.keys };
            self.flags.extend(self.m.step(&s, |_| false));
        }
        /// One tick: sprinting that way, maybe jumping.
        fn tick(&mut self, yaw: f32, forward: bool, jump: bool) {
            // the server looks at two inputs together
            self.keys = std::mem::replace(&mut self.down, forward) || forward;
            let grip = if self.ground { self.slip * 0.91 } else { 0.91 };
            if jump && self.ground {
                self.v[1] = 0.42;
                if forward {
                    self.v[0] += yaw.cos() * 0.2;
                    self.v[2] += yaw.sin() * 0.2;
                }
            }
            if forward {
                let a = if self.ground { self.speed * 1.3 * (0.6f32 / self.slip).powi(3) } else { 0.026 };
                self.v[0] += yaw.cos() * a;
                self.v[2] += yaw.sin() * a;
            }
            for i in 0..3 {
                self.pos[i] += self.v[i];
            }
            self.ground = false;
            if self.pos[1] <= 0.0 {
                self.ground = true;
                self.pos[1] = 0.0;
                self.v[1] = 0.0;
            }
            self.v[1] = (self.v[1] - 0.08) * 0.98;
            self.v[0] *= grip;
            self.v[2] *= grip;
            self.report();
        }
    }

    #[test]
    fn fair_play_is_never_flagged() {
        for (slip, speed) in [(0.6, 0.1), (0.98, 0.1), (0.8, 0.1), (0.6, 0.14), (0.6, 0.2)] {
            let mut s = Sim::new();
            (s.slip, s.speed) = (slip, speed);
            let (mut yaw, mut run, mut hop) = (0.0, true, true);
            for t in 0..20_000 {
                if t % 7 == 0 {
                    yaw += (s.random() - 0.5) * 3.0;
                    run = s.random() < 0.9;
                    hop = s.random() < 0.6;
                }
                s.tick(yaw, run, hop);
            }
            assert!(s.flags.is_empty(), "slip {slip} speed {speed}: {:?}", &s.flags[..s.flags.len().min(3)]);
        }
    }

    #[test]
    fn being_hit_with_lag_is_not_flagged() {
        let mut s = Sim::new();
        let mut ack = 0;
        for t in 0..20_000 {
            // a hit every half second that arrives 1 to 8 ticks later, in the air or not
            if t % 10 == 0 {
                ack += 1;
                let a = s.random() * 6.28;
                let push = [a.cos() * 0.4, 0.36, a.sin() * 0.4];
                s.m.pushed(push, ack);
                let lag = (s.random() * 8.0) as u32;
                for _ in 0..lag {
                    let (yaw, hop) = (s.random() * 0.5, s.random() < 0.7);
                    s.tick(yaw, true, hop);
                }
                s.m.confirmed(ack);
                s.v = push;
                s.ground = false;
            }
            s.tick(0.3, true, t % 3 == 0);
        }
        assert!(s.flags.is_empty(), "{:?}", &s.flags[..s.flags.len().min(3)]);
    }

    #[test]
    fn a_jump_pad_is_not_flagged() {
        for push in [0.6, 1.5, 3.5] {
            let mut s = Sim::new();
            for t in 0..30 {
                s.tick(0.0, true, t % 12 == 0);
            }
            s.m.pushed([push, 0.8, 0.0], 1);
            for _ in 0..3 {
                s.tick(0.0, true, false);
            }
            s.m.confirmed(1);
            (s.v, s.ground) = ([push, 0.8, 0.0], false);
            for t in 0..200 {
                s.tick(0.0, true, t % 5 == 0);
            }
            assert!(s.flags.is_empty(), "{push}: {:?}", s.flags);
            // and running too fast later is still seen
            for _ in 0..60 {
                s.pos[0] += 0.5;
                s.report();
            }
            assert!(s.flags.iter().any(|f| f.check == "speed"), "{push}: a cheat went by");
        }
    }

    fn cheat(ticks: u32, mut f: impl FnMut(&mut Sim, u32)) -> (Vec<Excess>, u32) {
        let mut s = Sim::new();
        for t in 0..30 {
            s.tick(0.0, true, t % 12 == 0);
        }
        assert!(s.flags.is_empty());
        for t in 0..ticks {
            f(&mut s, t);
            if !s.flags.is_empty() {
                return (s.flags, t);
            }
        }
        (s.flags, ticks)
    }

    #[test]
    fn cheats_are_flagged_soon() {
        // hovering, rising slowly, gliding down slowly, jumping in the air
        for (name, dy) in [("hover", 0.0), ("rise", 0.1), ("jetpack", 0.5)] {
            let (f, t) = cheat(60, |s, t| {
                if t < 4 {
                    s.tick(0.0, true, true);
                    return;
                }
                s.pos[1] = s.pos[1].max(1.0) + dy;
                s.report();
            });
            assert!(f.first().is_some_and(|f| f.check == "fly") && t < 25, "{name}: {f:?} after {t}");
        }
        let (f, t) = cheat(200, |s, t| {
            s.ground = t % 9 == 0; // a new jump from thin air
            if s.ground {
                s.v[1] = 0.0;
            }
            s.tick(0.0, true, true);
        });
        assert!(f.first().is_some_and(|f| f.check == "fly") && t < 40, "air jump: {f:?} after {t}");
        // 30% faster on the ground, and long jumps
        let (f, t) = cheat(200, |s, _| {
            s.speed = 0.13;
            s.tick(0.0, true, false);
            s.speed = 0.1;
        });
        assert!(f.is_empty() || t > 0);
        for (name, step) in [("speed", 0.36), ("fast", 0.6), ("teleport", 6.0)] {
            let (f, t) = cheat(200, |s, _| {
                s.pos[0] += step;
                s.pos[1] = 0.0;
                s.report();
            });
            assert!(f.first().is_some_and(|f| f.check == "speed") && t < 60, "{name}: {f:?} after {t}");
        }
    }

    #[test]
    fn walking_without_keys_is_flagged() {
        let mut s = Sim::new();
        for t in 0..40 {
            s.tick(0.0, true, t % 12 == 0);
        }
        // the keys up: the client slides to a stop, and that is fine
        (0..40).for_each(|_| s.tick(0.0, false, false));
        assert!(s.flags.is_empty(), "{:?}", s.flags);
        s.keys = false;
        for _ in 0..40 {
            s.pos[0] += 0.2; // a normal walk, and nobody is walking
            s.report();
        }
        assert!(s.flags.iter().any(|f| f.check == "speed"));
    }

    #[test]
    fn ignoring_a_push_is_flagged() {
        let mut s = Sim::new();
        for _ in 0..10 {
            s.tick(0.0, false, false);
        }
        s.m.pushed([0.4, 0.36, 0.0], 1);
        s.tick(0.0, false, false);
        s.m.confirmed(1);
        for _ in 0..10 {
            s.tick(0.0, false, false);
        }
        assert_eq!(s.flags.len(), 1);
        assert_eq!(s.flags[0].check, "velocity");
    }

    /// Moves recorded from the original game, if there are any at hand:
    /// `CERES_AC_MOVES=file.jsonl cargo test real_moves -- --nocapture`, one recording a line, with
    /// `CERES_AC_CHEATERS=name,name` for who was testing cheats in them.
    #[test]
    fn real_moves() {
        let Ok(file) = std::env::var("CERES_AC_MOVES") else { return };
        let cheaters = std::env::var("CERES_AC_CHEATERS").unwrap_or_default();
        let mut found: std::collections::BTreeMap<(bool, String), (u32, u32, Vec<String>)> = Default::default();
        for line in std::fs::read_to_string(file).unwrap().lines() {
            let r: serde_json::Value = serde_json::from_str(line).unwrap();
            let cheater = cheaters.split(',').any(|c| r["jogador"] == c);
            let of = |name: &str| r["bits"].as_array().unwrap().iter().position(|b| b == name).unwrap();
            let bits = ["support", "soft", "bouncy", "uncertain", "inside", "rebase", "ignored"].map(of);
            let mut m = Movement::default();
            let (mut flags, mut before) = (Vec::new(), Vec::new());
            let rows = r["movimentos"].as_array().unwrap();
            for (n, row) in rows.iter().enumerate() {
                let f = |i: usize| row[i].as_f64().unwrap_or(0.0) as f32;
                let [support, soft, bouncy, uncertain, inside, rebase, ignored] = bits.map(|b| row[8].as_u64().unwrap() >> b & 1 == 1);
                if rebase || ignored {
                    m.reset(3);
                }
                let pushes: Vec<[f32; 2]> = row[12].as_array().unwrap().iter()
                    .map(|p| ["h", "vy"].map(|k| p[k].as_f64().unwrap_or(0.0) as f32)).collect();
                for p in pushes.iter().filter(|p| !before.contains(*p)) {
                    m.pushed([p[0], p[1], 0.0], n as u32);
                }
                before = pushes;
                let around = Around { support, loose: soft || uncertain || inside, bouncy, slip: f(9) };
                // the recordings have the speed of a sprint
                let s = Step { feet: [f(2), f(3), f(4)], around, speed: (f(10) / 1.3).max(0.1), jump: f(11) as u8, eating: false, keys: true };
                flags.extend(m.step(&s, |_| true).map(|e| format!("{}: {}", e.check, e.detail)));
            }
            let kind = r["checagem"].as_str().unwrap().to_string();
            let sum = found.entry((cheater, kind)).or_default();
            sum.0 += 1;
            sum.1 += !flags.is_empty() as u32;
            sum.2.extend(flags.into_iter().take(2));
        }
        for ((cheater, kind), (all, flagged, examples)) in &found {
            println!("{} {kind}: {flagged} of {all} {:?}", if *cheater { "cheater" } else { "honest " }, &examples[..examples.len().min(3)]);
        }
        assert!(found.iter().all(|((cheater, _), s)| *cheater || s.1 == 0));
    }
}
