//! The wind charge of a player, with the numbers of the original game, measured in its own server:
//! it flies straight, bursts at the first thing in the way and throws who is around, its thrower
//! too, away from the burst. (The ones of a breeze are in mobs/fight.rs.)

use super::*;
use mobs::Ent;
use projectiles::Projectile;

/// blocks per tick it flies
pub(crate) const SPEED: f32 = 2.25;
/// from this far of the feet on, the burst does nothing
const REACH: f32 = 2.4;
/// blocks per tick it gives to who has it at the feet
const STRENGTH: f32 = 1.22;
/// how far from the face of a block it bursts
const OFF_FACE: f32 = 0.25;
/// what it takes from who it hits, and the push of that hit
const DAMAGE: f32 = 1.0;
const HIT_PUSH: f32 = 0.4;

fn plus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

/// What a burst at `at` adds to the movement of a body: weaker with the distance to the feet, and
/// away from it towards the eyes.
fn gust(at: [f32; 3], feet: [f32; 3], eyes: [f32; 3]) -> [f32; 3] {
    let far = mobs::filters_dist(at, feet);
    let way: [f32; 3] = std::array::from_fn(|i| eyes[i] - at[i]);
    let len = way.iter().map(|v| v * v).sum::<f32>().sqrt();
    if far >= REACH || len < 1e-4 {
        return [0.0; 3];
    }
    way.map(|v| v / len * STRENGTH * (1.0 - far / REACH))
}

impl Server {
    /// The part of a body the burst reaches without a block in between.
    fn exposed(&mut self, world: usize, at: [f32; 3], feet: [f32; 3], tall: f32) -> f32 {
        let seen = [0.1, 0.5, 0.9].into_iter().filter(|h| self.can_see(world, at, [feet[0], feet[1] + tall * h, feet[2]])).count();
        seen as f32 / 3.0
    }

    /// `hit`: where it stopped; `struck` or `body` (of a plugin): who it hit, if anyone.
    pub(crate) fn burst_wind_charge(&mut self, pr: &Projectile, hit: [f32; 3], struck: Option<Ent>, body: Option<i64>) {
        let (world, owner, motion, face) = pr.flight();
        let at = plus(hit, face.map(|f| f * OFF_FACE));
        self.tell_world(world, &protocol::level_event(3614, at, 0)); // the particles of the burst
        self.tell_world(world, &protocol::level_sound_event("wind_charge.burst", at, -1));
        if face != [0.0; 3] {
            self.blow_on_block(owner, world, plus(hit, face.map(|f| f * -0.1)).map(|v| v.floor() as i32));
        }
        let rules = *self.rules(world);
        let flat = motion[0].hypot(motion[2]).max(0.01);
        let push = [motion[0] / flat * HIT_PUSH, HIT_PUSH, motion[2] / flat * HIT_PUSH];
        let src = combat::Source::shot("wind_charge", owner);
        if let Some(eid) = body {
            if let Some((feet, tall)) = self.puppets.iter().find(|p| p.eid == eid).map(|p| (p.pos, p.body()[1])) {
                let gust = gust(at, feet, [feet[0], feet[1] + tall * 0.9, feet[2]]);
                self.tell_puppet_hit(eid, &src, DAMAGE, plus(push, gust), serde_json::json!({}));
            }
        }
        self.blow_pearls(pr, at);
        // a world that says how it pushes: up for everyone, sideways more at the edge
        let set = rules.push_of(Pusher::WindCharge);
        let set = |feet: [f32; 3]| set.map(|[side, up]| [(feet[0] - at[0]) * side / 2.0, up, (feet[2] - at[2]) * side / 2.0]);
        for e in self.entities_near(world, at, REACH, None) {
            match e {
                Ent::Player(sid) => {
                    let Some(p) = self.players.get(&sid) else { continue };
                    if sid != owner && !rules.pvp || p.flying {
                        continue;
                    }
                    let (eid, eyes, feet, hurting, moving) = (p.entity_id, p.pos, p.feet(), p.hurt_cooldown > 0, p.ext.velocity);
                    let gust = gust(at, feet, eyes).map(|v| v * self.exposed(world, at, feet, 1.8));
                    if struck == Some(e) {
                        let name = |s: &Self, who: SessionId| s.players.get(&who).map(|p| p.name.clone()).unwrap_or_default();
                        let msg = format!("§c{} foi atingido pelo vento de {}", name(self, sid), name(self, owner));
                        let whole = set(feet).unwrap_or(plus(push, gust));
                        let hurt = self.damage_player(sid, DAMAGE, &msg, false, Some(whole), src);
                        if hurt && whole[1] > 0.0 {
                            self.soften_fall(sid, at[1]);
                        }
                        // (one still hurt by the last hit is thrown all the same; not one the game protects)
                        if hurt || !hurting {
                            continue;
                        }
                    }
                    if set(feet).is_none() && gust == [0.0; 3] {
                        continue;
                    }
                    let whole = set(feet).unwrap_or(plus(moving, gust));
                    if whole[1] > 0.0 {
                        self.soften_fall(sid, at[1]);
                    }
                    self.tell_both(sid, &protocol::set_actor_motion(eid, whole));
                }
                Ent::Mob(eid) => {
                    let Some((feet, tall)) = self.mob_ref(eid).map(|m| (m.pos, m.t.height)) else { continue };
                    let gust = gust(at, feet, [feet[0], feet[1] + tall * 0.85, feet[2]]).map(|v| v * self.exposed(world, at, feet, tall));
                    let from = [at[0] - motion[0], at[1], at[2] - motion[2]];
                    self.with_mob(eid, |s, m| {
                        if struck == Some(e) {
                            s.hurt(m, DAMAGE, "projectile", Some(Ent::Player(owner)), Some(from));
                        }
                        m.motion = plus(m.motion, gust);
                        m.fall = 0.0;
                    });
                }
            }
        }
    }

    /// Pearls in the air fly on with the wind: one hit from below goes up, and takes its thrower there.
    fn blow_pearls(&mut self, pr: &Projectile, at: [f32; 3]) {
        let (world, _, motion, _) = pr.flight();
        let speed = motion.iter().map(|v| v * v).sum::<f32>().sqrt().max(0.01);
        let mut told = Vec::new();
        for p in self.projectiles.iter_mut().filter(|p| p.world == world) {
            let away: [f32; 3] = std::array::from_fn(|i| p.at()[i] - at[i]);
            let far = away.iter().map(|v| v * v).sum::<f32>().sqrt();
            // hit in full it goes where the charge was going; beside a burst, away from it
            let by = match pr.met == Some(p.eid()) {
                true => motion.map(|v| v / speed * STRENGTH),
                false if far < REACH => away.map(|v| v / far.max(0.01) * STRENGTH * (1.0 - far / REACH)),
                false => continue,
            };
            told.extend(p.blown(by));
        }
        for (eid, motion) in told {
            self.tell_thing(eid, &protocol::set_actor_motion(eid, motion));
        }
    }

    /// Doors, trapdoors, gates, levers and buttons move with the wind that hits them.
    fn blow_on_block(&mut self, owner: SessionId, world: usize, pos: [i32; 3]) {
        if !self.worlds.worlds[world].is_loaded(pos) || !self.players.contains_key(&owner) {
            return;
        }
        let id = self.worlds.worlds[world].get_block(pos, &self.gd);
        let button = self.gd.block_name(id).ends_with("_button");
        if !button && self.opened(id).is_none() {
            return;
        }
        let ev = self.block_event_json("block_interact", owner, world, pos, id);
        if !self.plugins_allow(ev) {
            return;
        }
        if button {
            self.use_button(owner, pos);
        } else {
            self.open_by_hand(world, pos, id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gust_is_the_one_of_the_original() {
        let body = |x: f32, y: f32| ([x, y, 0.0], [x, y + 1.62, 0.0]);
        // at the feet: straight up
        let (feet, eyes) = body(0.0, 0.0);
        let up = gust([0.0, 0.25, 0.0], feet, eyes);
        assert!(up[0].abs() < 1e-6 && (up[1] - 1.22 * (1.0 - 0.25 / 2.4)).abs() < 1e-4, "{up:?}");
        // to the side: away from it, weaker, and nothing beyond its reach
        let (feet, eyes) = body(1.5, 0.0);
        let side = gust([0.0, 0.25, 0.0], feet, eyes);
        assert!(side[0] > 0.2 && side[1] > 0.0 && side[1] < up[1], "{side:?}");
        let (feet, eyes) = body(2.4, 0.0);
        assert_eq!(gust([0.0, 0.25, 0.0], feet, eyes), [0.0; 3]);
    }
}
