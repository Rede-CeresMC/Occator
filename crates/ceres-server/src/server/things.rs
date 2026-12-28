//! The small things of the worlds: dropped items, experience orbs, projectiles, falling blocks,
//! rockets, hooks, bolts. A player only has those nearby, and only hears about those they have:
//! an arrow of one fight is nothing to a player in another corner of the map.

use super::*;

/// Side of the regions things are looked for in, in blocks.
const REGION: f32 = 32.0;
/// What flies is seen from further than what lies on the ground.
const FLYING: f32 = 1.5;

struct Thing {
    world: usize,
    pos: [f32; 3],
    /// shows it to someone who comes later, and the last that was told of how it moves
    add: Box<[u8]>,
    moved: Vec<u8>,
    flying: bool,
    /// who threw it: sees it wherever it goes
    owner: Option<SessionId>,
    viewers: Vec<SessionId>,
}

#[derive(Default)]
pub(crate) struct Things {
    all: FastMap<i64, Thing>,
    /// by region, not to go through all of them for each player
    places: FastMap<(usize, i32, i32), Vec<i64>>,
}

fn place(world: usize, pos: [f32; 3]) -> (usize, i32, i32) {
    (world, (pos[0] / REGION).floor() as i32, (pos[2] / REGION).floor() as i32)
}

impl Things {
    fn put(&mut self, eid: i64, t: Thing) {
        self.take(eid);
        self.places.entry(place(t.world, t.pos)).or_default().push(eid);
        self.all.insert(eid, t);
    }

    fn take(&mut self, eid: i64) -> Option<Thing> {
        let t = self.all.remove(&eid)?;
        self.leave(place(t.world, t.pos), eid);
        Some(t)
    }

    fn leave(&mut self, at: (usize, i32, i32), eid: i64) {
        if let Some(here) = self.places.get_mut(&at) {
            here.retain(|e| *e != eid);
            if here.is_empty() {
                self.places.remove(&at);
            }
        }
    }

    fn walk(&mut self, eid: i64, pos: [f32; 3]) {
        let Some(t) = self.all.get_mut(&eid) else { return };
        let (from, to) = (place(t.world, t.pos), place(t.world, pos));
        t.pos = pos;
        if from != to {
            self.leave(from, eid);
            self.places.entry(to).or_default().push(eid);
        }
    }

    /// The things up to `range` blocks away (those that fly, a little more).
    fn near(&self, world: usize, at: [f32; 3], range: f32) -> Vec<i64> {
        let far = range * FLYING;
        let (from, to) = (place(world, at.map(|v| v - far)), place(world, at.map(|v| v + far)));
        let inside = |k: &(usize, i32, i32)| k.0 == world && (from.1..=to.1).contains(&k.1) && (from.2..=to.2).contains(&k.2);
        let mut out = Vec::new();
        let mut look = |eids: &Vec<i64>| out.extend(eids.iter().filter(|e| self.all.get(e).is_some_and(|t| t.within(at, range))));
        if ((to.1 - from.1 + 1) as usize) * ((to.2 - from.2 + 1) as usize) > self.places.len() {
            self.places.iter().filter(|(k, _)| inside(k)).for_each(|(_, eids)| look(eids));
        } else {
            for k in (from.1..=to.1).flat_map(|x| (from.2..=to.2).map(move |z| (world, x, z))) {
                self.places.get(&k).into_iter().for_each(&mut look);
            }
        }
        out
    }
}

impl Thing {
    fn within(&self, at: [f32; 3], range: f32) -> bool {
        let range = if self.flying { range * FLYING } else { range };
        (0..3).map(|i| (self.pos[i] - at[i]).powi(2)).sum::<f32>() <= range * range
    }
}

impl Server {
    /// Something new in a world, that `add` shows: those nearby get it.
    pub(crate) fn thing_appears(&mut self, eid: i64, world: usize, pos: [f32; 3], add: Vec<u8>) {
        self.show_thing(eid, world, pos, add, false, None);
    }

    /// The same for something that flies, thrown by `owner`.
    pub(crate) fn thing_flies(&mut self, eid: i64, world: usize, pos: [f32; 3], add: Vec<u8>, owner: SessionId) {
        self.show_thing(eid, world, pos, add, true, Some(owner));
    }

    fn show_thing(&mut self, eid: i64, world: usize, pos: [f32; 3], add: Vec<u8>, flying: bool, owner: Option<SessionId>) {
        self.thing_goes(eid);
        let mut t = Thing { world, pos, add: add.into(), moved: Vec::new(), flying, owner, viewers: Vec::new() };
        for sid in self.players_around(world, pos, self.crowd.sight * FLYING) {
            let Some(p) = self.players.get(&sid) else { continue };
            let sees = p.state == State::Spawned && p.world == world && (owner == Some(sid) || t.within(p.pos, self.entity_range(p)));
            if let Some(p) = self.players.get_mut(&sid).filter(|_| sees) {
                p.out.push(&t.add);
                p.ext.things.insert(eid);
                t.viewers.push(sid);
            }
        }
        self.things.put(eid, t);
    }

    /// It is at `pos` now, and `pk` says so.
    pub(crate) fn thing_moves(&mut self, eid: i64, pos: [f32; 3], pk: &[u8]) {
        self.things.walk(eid, pos);
        if let Some(t) = self.things.all.get_mut(&eid) {
            t.moved.clear();
            t.moved.extend_from_slice(pk);
        }
        self.tell_thing(eid, pk);
    }

    /// Something about a thing, for those who have it.
    pub(crate) fn tell_thing(&mut self, eid: i64, pk: &[u8]) {
        let Some(t) = self.things.all.get(&eid) else { return };
        for sid in &t.viewers {
            if let Some(p) = self.players.get_mut(sid) {
                p.out.push(pk);
            }
        }
    }

    pub(crate) fn thing_goes(&mut self, eid: i64) {
        let Some(t) = self.things.take(eid) else { return };
        let gone = protocol::remove_actor(eid);
        for sid in t.viewers {
            if let Some(p) = self.players.get_mut(&sid)
                && p.ext.things.remove(&eid)
            {
                p.out.push(&gone);
            }
        }
    }

    /// Every thing of a world goes.
    pub(crate) fn things_go(&mut self, world: usize) {
        let gone: Vec<i64> = self.things.all.iter().filter(|(_, t)| t.world == world).map(|(eid, _)| *eid).collect();
        gone.into_iter().for_each(|eid| self.thing_goes(eid));
    }

    /// The player gets the things they came close to, and loses those they went away from.
    pub(crate) fn look_for_things(&mut self, sid: SessionId) {
        let Some(p) = self.players.get(&sid) else { return };
        let range = self.entity_range(p);
        let keeps = |t: &Thing| t.world == p.world && (t.owner == Some(sid) || t.within(p.pos, range));
        let gone: Vec<i64> = p.ext.things.iter().copied().filter(|e| self.things.all.get(e).is_none_or(|t| !keeps(t))).collect();
        let mut new = self.things.near(p.world, p.pos, range - sight::EDGE);
        new.retain(|e| !p.ext.things.contains(e));
        self.lose_things(sid, gone);
        let p = self.players.get_mut(&sid).unwrap();
        for eid in new {
            let Some(t) = self.things.all.get_mut(&eid) else { continue };
            p.out.push(&t.add);
            if !t.moved.is_empty() {
                p.out.push(&t.moved);
            }
            p.ext.things.insert(eid);
            t.viewers.push(sid);
        }
    }

    fn lose_things(&mut self, sid: SessionId, gone: Vec<i64>) {
        for eid in gone {
            if let Some(t) = self.things.all.get_mut(&eid) {
                t.viewers.retain(|v| *v != sid);
            }
            if let Some(p) = self.players.get_mut(&sid) {
                p.ext.things.remove(&eid);
                p.out.push(protocol::remove_actor(eid));
            }
        }
    }

    /// The player leaves the world: none of its things stay with them.
    pub(crate) fn leave_things(&mut self, sid: SessionId) {
        let Some(p) = self.players.get(&sid) else { return };
        let all = p.ext.things.iter().copied().collect();
        self.lose_things(sid, all);
    }

    /// The player is gone (and no longer among the players).
    pub(crate) fn forget_viewer(&mut self, sid: SessionId, p: &Player) {
        for eid in &p.ext.things {
            if let Some(t) = self.things.all.get_mut(eid) {
                t.viewers.retain(|v| *v != sid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(world: usize, x: f32, flying: bool) -> Thing {
        Thing { world, pos: [x, 64.0, 0.0], add: Box::new([]), moved: Vec::new(), flying, owner: None, viewers: Vec::new() }
    }

    #[test]
    fn only_what_is_near() {
        let mut t = Things::default();
        t.put(1, thing(0, 10.0, false));
        t.put(2, thing(0, 80.0, false));
        t.put(3, thing(0, 80.0, true));
        t.put(4, thing(1, 10.0, false));
        let near = |t: &Things| {
            let mut n = t.near(0, [0.0, 64.0, 0.0], 64.0);
            n.sort_unstable();
            n
        };
        assert_eq!(near(&t), [1, 3]);
        // one that walks is found where it is, not where it was
        t.walk(2, [-20.0, 64.0, 0.0]);
        t.walk(1, [500.0, 64.0, 0.0]);
        assert_eq!(near(&t), [2, 3]);
        assert!(t.take(3).is_some());
        assert_eq!(near(&t), [2]);
        t.take(1);
        t.take(2);
        t.take(4);
        assert!(t.places.is_empty() && t.all.is_empty());
    }
}
