//! Entities of plugins that walk by themselves: to a place, or after a player, around walls, up
//! steps and down ledges. The plugin says where and hears when it got there.

use super::mobs::nav::Walker;
use super::*;
use serde_json::json;

const GRAVITY: f32 = 0.08;
const DRAG: f32 = 0.98;
pub(crate) const JUMP: f32 = 0.42;
/// Ticks without getting closer before it gives up on a place.
const PATIENCE: u32 = 60;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Goal {
    Place([f32; 3]),
    Player(String),
    /// just the fall that is left
    Nothing,
}

#[derive(Clone, Debug)]
pub(crate) struct Walk {
    pub goal: Goal,
    /// blocks per tick
    pub speed: f32,
    /// close enough
    pub near: f32,
    pub path: Vec<[i32; 3]>,
    /// goal the path was made for, and when
    pub made_for: Option<([i32; 3], u64)>,
    pub fall: f32,
    pub on_ground: bool,
    /// it is there (said once, until the goal goes away again)
    pub there: bool,
    pub stuck: u32,
    /// on its way, and in water
    pub going: bool,
    pub swims: bool,
    /// told to jump: this tick goes up, whatever is ahead
    pub leaps: bool,
}

impl Walk {
    pub fn new(goal: Goal, speed: f32, near: f32) -> Walk {
        Walk { goal, speed, near, path: vec![], made_for: None, fall: 0.0, on_ground: false, there: false, stuck: 0, going: false, swims: false, leaps: false }
    }
}

fn cell(p: [f32; 3]) -> [i32; 3] {
    p.map(|v| v.floor() as i32)
}

impl Server {
    pub(crate) fn tick_walkers(&mut self) {
        let mut news = Vec::new();
        for i in 0..self.puppets.len() {
            let Some(mut w) = self.puppets[i].walk.take() else { continue };
            let said = self.walk_puppet(i, &mut w);
            // the legs move while it goes somewhere
            let over = w.goal == Goal::Nothing && w.on_ground;
            let gait = if over { (false, false) } else { (w.going, w.swims) };
            if self.puppets[i].gait != gait {
                self.change_puppet(i, false, |p| p.gait = gait);
            }
            let p = &mut self.puppets[i];
            if let Some(reached) = said {
                news.push((p.plugin.clone(), p.eid, reached));
            }
            p.walk = (!over).then_some(w);
        }
        for (plugin, eid, reached) in news {
            if let Some(idx) = self.plugins.index_of(&plugin) {
                self.plugin_event(idx, json!({"event": "entity_arrive", "entity": eid, "reached": reached}));
            }
        }
    }

    /// One tick; says when it got there (true) or gave up (false).
    fn walk_puppet(&mut self, i: usize, w: &mut Walk) -> Option<bool> {
        let p = &self.puppets[i];
        let (world, mut pos, [width, height]) = (p.world, p.pos, p.body());
        if !self.worlds.worlds[world].is_loaded(cell(pos)) {
            return None;
        }
        let goal = match &w.goal {
            Goal::Place(at) => Some(*at),
            Goal::Player(name) => {
                let there = self.player_by_name(name).and_then(|s| self.players.get(&s)).filter(|q| q.world == world && q.state == State::Spawned && !q.dead);
                Some(match there {
                    Some(q) => [q.pos[0], q.pos[1] - 1.62, q.pos[2]],
                    None => {
                        w.goal = Goal::Nothing;
                        return Some(false);
                    }
                })
            }
            Goal::Nothing => None,
        };
        let mut said = None;
        let mut way = None;
        if let Some(goal) = goal {
            let far = ((goal[0] - pos[0]).powi(2) + (goal[2] - pos[2]).powi(2)).sqrt();
            if far <= w.near.max(0.15) && (goal[1] - pos[1]).abs() < 2.0 {
                w.path.clear();
                w.stuck = 0;
                if !w.there {
                    w.there = true;
                    said = Some(true);
                    if matches!(w.goal, Goal::Place(_)) {
                        w.goal = Goal::Nothing;
                    }
                }
            } else {
                w.there = false;
                way = Some(self.walk_way(world, w, pos, goal, height));
            }
        }
        // where to
        let mut step = [0.0f32; 2];
        let mut yaw = self.puppets[i].yaw;
        let look = way.or(goal);
        if let Some(to) = look {
            let d = [to[0] - pos[0], to[2] - pos[2]];
            let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
            if len > 0.05 {
                yaw = (-d[0]).atan2(d[1]).to_degrees();
                if way.is_some() {
                    let s = w.speed.min(len);
                    step = [d[0] / len * s, d[1] / len * s];
                }
            }
        }
        let water = self.class_at(world, cell([pos[0], pos[1] + 0.3, pos[2]])) & mobs::nav::WATER != 0;
        w.fall = if water { (w.fall + 0.05).min(0.12) } else { ((w.fall - GRAVITY) * DRAG).max(-3.0) };
        (w.going, w.swims) = (way.is_some(), water);
        let climbs = way.is_some_and(|to| to[1] > pos[1] + 0.1);
        let ahead = [pos[0] + step[0], pos[1], pos[2] + step[1]];
        if std::mem::take(&mut w.leaps) {
            w.fall = JUMP;
        } else if climbs && w.on_ground && self.box_blocked(world, ahead, width, height) {
            w.fall = JUMP;
        }
        let before = pos;
        // up and down, then to the sides
        let to = [pos[0], pos[1] + w.fall, pos[2]];
        w.on_ground = false;
        if !self.box_blocked(world, to, width, height) {
            pos = to;
        } else {
            if w.fall < 0.0 {
                w.on_ground = true;
                // down to the top of the block (fences are half a block taller)
                let top = [to[1].floor() + 1.0, to[1].floor() + 0.5, to[1].floor() + 1.5];
                if let Some(y) = top.into_iter().filter(|y| *y <= pos[1] && *y >= to[1]).find(|y| !self.box_blocked(world, [pos[0], *y, pos[2]], width, height)) {
                    pos[1] = y;
                }
            }
            w.fall = 0.0;
        }
        for (axis, d) in [(0, step[0]), (2, step[1])] {
            let mut to = pos;
            to[axis] += d;
            if d != 0.0 && !self.box_blocked(world, to, width, height) {
                pos = to;
            }
        }
        // no closer for a while?
        let moved = ((pos[0] - before[0]).powi(2) + (pos[2] - before[2]).powi(2)).sqrt();
        if way.is_some() && moved < w.speed * 0.2 {
            w.stuck += 1;
            if w.stuck % 20 == 0 {
                w.made_for = None;
            }
            if w.stuck > PATIENCE && matches!(w.goal, Goal::Place(_)) {
                w.goal = Goal::Nothing;
                return Some(false);
            }
        } else if way.is_some() {
            w.stuck = w.stuck.saturating_sub(1);
        }
        let landed = w.on_ground != self.puppets[i].on_ground;
        self.puppets[i].on_ground = w.on_ground;
        let turned = (yaw - self.puppets[i].yaw + 180.0).rem_euclid(360.0) - 180.0;
        if pos != before || turned.abs() > 2.0 || landed {
            self.move_puppet(i, pos, yaw, 0.0);
        }
        // out of the world
        if pos[1] < ceres_world::MIN_Y as f32 - 32.0 {
            w.goal = Goal::Nothing;
            w.on_ground = true;
            return Some(false);
        }
        said
    }

    /// The next place on the way, making or renewing the path when it is time.
    fn walk_way(&mut self, world: usize, w: &mut Walk, pos: [f32; 3], goal: [f32; 3], height: f32) -> [f32; 3] {
        let end = cell([goal[0], goal[1] + 0.1, goal[2]]);
        let old = match w.made_for {
            None => true,
            Some((g, when)) => {
                let moved = (0..3).map(|i| (g[i] - end[i]).abs()).sum::<i32>();
                (moved > 0 && self.ticks >= when + 10) || (w.path.is_empty() && self.ticks >= when + 20)
            }
        };
        if old && self.mobsys.paths_left > 0 {
            self.mobsys.paths_left -= 1;
            w.made_for = Some((end, self.ticks));
            let far = ((goal[0] - pos[0]).powi(2) + (goal[2] - pos[2]).powi(2)).sqrt();
            let body = Walker { world, height, swims: true, lava_ok: false, avoid_water: true };
            let from = cell([pos[0], pos[1] + 0.1, pos[2]]);
            w.path = self.find_path(&body, from, end, ((far * 40.0) as usize).clamp(128, 1500)).unwrap_or_default();
        }
        while let Some(n) = w.path.first() {
            let at = [n[0] as f32 + 0.5, n[1] as f32, n[2] as f32 + 0.5];
            let (dx, dz) = (at[0] - pos[0], at[2] - pos[2]);
            if dx * dx + dz * dz < (w.speed * 1.1).max(0.25).powi(2) && (at[1] - pos[1]).abs() < 0.6 {
                w.path.remove(0);
                continue;
            }
            return at;
        }
        goal
    }
}
