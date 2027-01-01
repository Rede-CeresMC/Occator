//! Who gets each packet. With thousands of players nothing may go through all of them for every step
//! of each one: a player's packets go to those who have them on the screen (`watchers`), and what
//! happens at a place goes to those who have its chunk.

use super::*;
use ceres_protocol::{PlayerInfo, SharedBatch};

/// Side of the regions players are looked for in, in blocks.
const REGION: f32 = 64.0;
/// A packet this large is compressed once for everyone, instead of once for each.
const SHARE_FROM: usize = 1024;
/// A sound this loud, or more, is heard further than the chunks of the player go.
const LOUD: f32 = 4.0;

/// A player as the others see it.
#[derive(Clone, Copy)]
struct Body {
    sid: SessionId,
    pos: [f32; 3],
    spawned: bool,
}

/// Where the players are, made again every tick. What it says is up to a tick old.
#[derive(Default)]
pub(crate) struct Crowd {
    regions: FastMap<(usize, i32, i32), Vec<Body>>,
    /// blocks from a player to the furthest chunk anyone has
    reach: f32,
    /// blocks to the furthest entity anyone gets
    pub(super) sight: f32,
}

fn region(v: f32) -> i32 {
    (v / REGION).floor() as i32
}

impl Crowd {
    fn rebuild(&mut self, players: &BySession<Player>, entity_distance: f32) {
        self.regions.retain(|_, r| {
            let used = !r.is_empty();
            r.clear();
            used
        });
        (self.reach, self.sight) = (0.0, entity_distance);
        for (sid, p) in players.iter().filter(|(_, p)| matches!(p.state, State::PreSpawn | State::Spawned)) {
            // one chunk stays past the radius, and a player walks a little until the next tick
            self.reach = self.reach.max((p.radius as f32 + 3.0) * 16.0);
            self.sight = self.sight.max(p.ext.sight.entities.unwrap_or(0.0));
            self.add(*sid, p);
        }
    }

    /// Someone who was not there when it was made. Where they were stays until it is made again.
    fn add(&mut self, sid: SessionId, p: &Player) {
        let body = Body { sid, pos: p.pos, spawned: p.state == State::Spawned };
        self.regions.entry((p.world, region(p.pos[0]), region(p.pos[2]))).or_default().push(body);
    }

    /// Everybody in the regions up to `range` blocks from here, and some more.
    fn around(&self, world: usize, x: f32, z: f32, range: f32) -> Vec<Body> {
        let ([x0, x1], [z0, z1]) = ([x - range, x + range].map(region), [z - range, z + range].map(region));
        let inside = |rx: i32, rz: i32| (x0..=x1).contains(&rx) && (z0..=z1).contains(&rz);
        let mut out = Vec::new();
        if ((x1 - x0 + 1) as usize) * ((z1 - z0 + 1) as usize) > self.regions.len() {
            for (_, bodies) in self.regions.iter().filter(|((w, rx, rz), _)| *w == world && inside(*rx, *rz)) {
                out.extend_from_slice(bodies);
            }
        } else {
            for bodies in (x0..=x1).flat_map(|rx| (z0..=z1).filter_map(move |rz| self.regions.get(&(world, rx, rz)))) {
                out.extend_from_slice(bodies);
            }
        }
        out
    }
}

/// How far the game carries a sound of ordinary volume, in blocks.
const HEARING: f32 = 16.0;

/// Where a packet takes place: only those with the chunk need it. None: everyone in the world does.
fn place_of(pk: &[u8]) -> Option<[f32; 2]> {
    let mut r = R::new(pk);
    let id = r.uvarint().ok()? & 0x3ff;
    let blocks = |r: &mut R| Some([r.varint().ok()? as f32, r.varint().ok()? as f32, r.varint().ok()? as f32]);
    let floats = |r: &mut R| Some([r.f32_le().ok()?, r.f32_le().ok()?, r.f32_le().ok()?]);
    let at = match id {
        protocol::UPDATE_BLOCK | protocol::BLOCK_ACTOR_DATA => return blocks(&mut r).map(|p| [p[0], p[2]]),
        protocol::LEVEL_EVENT => {
            r.varint().ok()?;
            floats(&mut r)?
        }
        protocol::LEVEL_SOUND_EVENT => {
            r.string().ok()?;
            floats(&mut r)?
        }
        protocol::SPAWN_PARTICLE => {
            r.u8().ok()?;
            r.varlong().ok()?;
            floats(&mut r)?
        }
        protocol::PLAY_SOUND => {
            r.string().ok()?;
            let at = blocks(&mut r)?.map(|v| v / 8.0);
            if r.f32_le().ok()? >= LOUD {
                return None;
            }
            at
        }
        _ => return None,
    };
    // the weather has no place
    (at != [0.0; 3]).then_some([at[0], at[2]])
}

/// The same packet for many players, in the version of each. Made as they are asked for.
struct Large<'a> {
    pk: &'a [u8],
    made: Vec<(u32, SharedBatch)>,
}

impl Large<'_> {
    fn to(&mut self, p: &mut Player, gd: &GameData) {
        if self.pk.len() < SHARE_FROM {
            p.out.push(self.pk);
            return;
        }
        let at = self.made.iter().position(|(v, _)| *v == p.protocol).unwrap_or_else(|| {
            self.made.push((p.protocol, shared_for(p.protocol, self.pk, gd)));
            self.made.len() - 1
        });
        p.out.share(self.made[at].1.clone());
    }
}

fn shared_for(protocol: u32, pk: &[u8], gd: &GameData) -> SharedBatch {
    let pk = protocol::compat::rewrite(protocol, pk, gd.client_blocks(protocol)).unwrap_or_else(|| pk.to_vec());
    SharedBatch::new(vec![pk])
}

impl Server {
    /// Queues a packet for every spawned player matching `filter`.
    pub(crate) fn broadcast(&mut self, pk: &[u8], filter: impl Fn(SessionId, &Player) -> bool) {
        let mut pk = Large { pk, made: Vec::new() };
        for (sid, p) in self.players.iter_mut() {
            if p.state == State::Spawned && filter(*sid, p) {
                pk.to(p, &self.gd);
            }
        }
    }

    /// Queues a packet for the players of a world; one about a place, only for those who have its chunk.
    pub(crate) fn tell_world(&mut self, world: usize, pk: &[u8]) {
        let Some([x, z]) = place_of(pk) else { return self.broadcast(pk, |_, q| q.world == world) };
        let chunk = ((x.floor() as i32) >> 4, (z.floor() as i32) >> 4);
        // who is coming in already has chunks: a block that changes meanwhile would stay as it was
        let blocks = matches!(pk[0] as u32, protocol::UPDATE_BLOCK | protocol::BLOCK_ACTOR_DATA);
        let mut pk = Large { pk, made: Vec::new() };
        let mut tell = |p: &mut Player| {
            if p.world == world && (p.state == State::Spawned || (blocks && p.state == State::PreSpawn)) && p.sent.contains(&chunk) {
                pk.to(p, &self.gd);
            }
        };
        if self.players.len() <= 32 {
            self.players.values_mut().for_each(tell);
        } else {
            for body in self.crowd.around(world, x, z, self.crowd.reach) {
                if let Some(p) = self.players.get_mut(&body.sid) {
                    tell(p);
                }
            }
        }
    }

    /// Queues a packet about a player for those who have them on the screen (not for the player).
    pub(crate) fn tell_watchers(&mut self, sid: SessionId, pk: &[u8]) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let watchers = std::mem::take(&mut p.ext.watchers);
        let mut pk = Large { pk, made: Vec::new() };
        for w in &watchers {
            if let Some(q) = self.players.get_mut(w) {
                pk.to(q, &self.gd);
            }
        }
        if let Some(p) = self.players.get_mut(&sid) {
            p.ext.watchers = watchers;
        }
    }

    /// Queues a sound a player makes at `at` for them and for those who see them from near enough to
    /// hear it.
    pub(crate) fn tell_hearers(&mut self, sid: SessionId, at: [f32; 3], pk: &[u8]) {
        let Some(p) = self.players.get_mut(&sid).filter(|p| p.state == State::Spawned) else { return };
        let watchers = std::mem::take(&mut p.ext.watchers);
        let mut pk = Large { pk, made: Vec::new() };
        for who in watchers.iter().chain([&sid]) {
            if let Some(q) = self.players.get_mut(who).filter(|q| (0..3).all(|i| (q.pos[i] - at[i]).abs() <= HEARING)) {
                pk.to(q, &self.gd);
            }
        }
        if let Some(p) = self.players.get_mut(&sid) {
            p.ext.watchers = watchers;
        }
    }

    /// Queues a packet about a player for them and for those who have them on the screen.
    pub(crate) fn tell_both(&mut self, sid: SessionId, pk: &[u8]) {
        if let Some(p) = self.players.get_mut(&sid).filter(|p| p.state == State::Spawned) {
            p.out.push(pk);
        }
        self.tell_watchers(sid, pk);
    }

    /// Queues a packet about a player for those who know them from the player list.
    pub(crate) fn tell_acquaintances(&mut self, sid: SessionId, pk: &[u8]) {
        self.broadcast(pk, |_, q| q.ext.listed.contains(&sid));
    }

    /// Where those who walked since the last time are now.
    pub(crate) fn relay_steps(&mut self) {
        for sid in std::mem::take(&mut self.walked) {
            let Some(p) = self.players.get_mut(&sid) else { continue };
            let Some(on_ground) = p.ext.step.take() else { continue };
            if !p.ext.watchers.is_empty() {
                let pk = protocol::move_entity(p.entity_id, p.pos, p.rot[0], p.rot[1], p.rot[2], on_ground);
                self.tell_watchers(sid, &pk);
            }
        }
    }

    // ------------------------------------------------------------ the players each one sees

    pub(crate) fn map_players(&mut self) {
        self.crowd.rebuild(&self.players, self.cfg.entity_distance);
    }

    /// The players up to `range` blocks from a place, and some more.
    pub(crate) fn players_around(&self, world: usize, at: [f32; 3], range: f32) -> Vec<SessionId> {
        if self.players.len() <= 32 {
            return self.players.iter().filter(|(_, p)| p.world == world).map(|(s, _)| *s).collect();
        }
        self.crowd.around(world, at[0], at[2], range).iter().map(|b| b.sid).collect()
    }

    /// The players something could touch around a place: whole, alive, up to `range` blocks from it.
    pub(crate) fn bodies_around(&self, world: usize, at: [f32; 3], range: f32) -> Vec<SessionId> {
        let mut out = self.players_around(world, at, range);
        out.retain(|s| {
            self.players.get(s).is_some_and(|q| {
                let near = (0..3).all(|i| (q.pos[i] - at[i]).abs() <= range + 2.0);
                near && q.world == world && q.state == State::Spawned && !q.dead && !q.bodiless()
            })
        });
        out
    }

    /// Blocks from which this player gets the others: as far as their world goes, unless something
    /// asked for less (or more).
    fn player_range(&self, p: &Player) -> f32 {
        let chunks = (p.radius.max(4) as f32 + 1.0) * 16.0;
        p.ext.sight.players.or((self.cfg.player_distance > 0.0).then_some(self.cfg.player_distance)).unwrap_or(chunks)
    }

    /// `viewer` gets the body of `target`, unless it has it already.
    fn show_player(&mut self, viewer: SessionId, target: SessionId) {
        let Some(t) = self.players.get(&target).filter(|t| t.state == State::Spawned) else { return };
        let Some(v) = self.players.get(&viewer).filter(|v| v.state == State::Spawned) else { return };
        if viewer == target || v.world != t.world || v.ext.near.contains(&target) || v.ext.hidden.contains(&t.entity_id) {
            return;
        }
        let Some(bundle) = self.add_player_bundle(t) else { return };
        // someone sitting: on what, when the viewer has it (it may come later, with who sits on it)
        let seat = t.riding.map(|on| match self.puppets.iter().position(|u| u.eid == on) {
            Some(i) if self.puppets[i].seen_by(v) => self.seat_packets(i, |r| r == target),
            Some(_) => Vec::new(),
            None => vec![protocol::set_actor_link(on, t.entity_id, 1, true, false)],
        });
        self.introduce(viewer, target);
        let v = self.players.get_mut(&viewer).unwrap();
        v.ext.near.insert(target);
        v.out.extend(bundle);
        v.out.extend(seat.into_iter().flatten());
        self.players.get_mut(&target).unwrap().ext.watchers.push(viewer);
    }

    /// `viewer` loses the body of `target`, if it had it.
    fn take_player_away(&mut self, viewer: SessionId, target: SessionId) {
        let Some(t) = self.players.get_mut(&target) else { return };
        let eid = t.entity_id;
        t.ext.watchers.retain(|w| *w != viewer);
        let Some(v) = self.players.get_mut(&viewer) else { return };
        if v.ext.near.remove(&target) {
            v.out.push(protocol::remove_actor(eid));
        }
    }

    /// A body as good as new for those who have it (the game drops it after the death animation).
    pub(crate) fn respawn_for_others(&mut self, sid: SessionId) {
        let Some(me) = self.players.get(&sid) else { return };
        let Some(bundle) = self.add_player_bundle(me) else { return };
        let gone = protocol::remove_actor(me.entity_id);
        for pk in std::iter::once(gone).chain(bundle) {
            self.tell_watchers(sid, &pk);
        }
    }

    /// Those who came close to a player appear, those who went away disappear.
    pub(crate) fn look_for_players(&mut self, sid: SessionId) {
        let Some(p) = self.players.get(&sid) else { return };
        let range = self.player_range(p);
        let limit = if self.cfg.player_limit == 0 { usize::MAX } else { self.cfg.player_limit };
        let mut around: Vec<(f32, SessionId)> = self
            .crowd
            .around(p.world, p.pos[0], p.pos[2], range)
            .into_iter()
            .filter(|b| b.spawned && b.sid != sid)
            .filter_map(|b| {
                let d = (0..3).map(|i| (p.pos[i] - b.pos[i]).powi(2)).sum::<f32>().sqrt();
                // whoever is already there stays a little longer: nobody blinks on the edge
                let d = if p.ext.near.contains(&b.sid) { d - sight::EDGE } else { d };
                (d <= range - sight::EDGE).then_some((d, b.sid))
            })
            .collect();
        if around.len() > limit {
            around.select_nth_unstable_by(limit, |a, b| a.0.total_cmp(&b.0));
            around.truncate(limit);
        }
        let stay: FastSet<SessionId> = around.iter().map(|(_, s)| *s).collect();
        // (the map may still say where they were)
        let here = |s: &SessionId| self.players.get(s).is_some_and(|q| q.world == p.world && !p.too_far(q.pos, range, 0));
        let new: Vec<SessionId> = stay.iter().copied().filter(|s| !p.ext.near.contains(s) && here(s)).collect();
        if !p.ext.near.is_subset(&stay) {
            let gone: Vec<SessionId> = p.ext.near.iter().copied().filter(|s| !stay.contains(s)).collect();
            for target in gone {
                self.take_player_away(sid, target);
            }
        }
        for target in new {
            self.show_player(sid, target);
        }
    }

    /// The player is somewhere else at once (just came in, changed worlds, was teleported): everybody
    /// sees it now, without waiting for their turn to look around.
    pub(crate) fn appear(&mut self, sid: SessionId) {
        let Some(p) = self.players.get(&sid).filter(|p| p.state == State::Spawned) else { return };
        self.crowd.add(sid, p);
        self.look_for_players(sid);
        let p = &self.players[&sid];
        let limit = if self.cfg.player_limit == 0 { usize::MAX } else { self.cfg.player_limit };
        let who: Vec<SessionId> = self
            .players
            .iter()
            .filter(|(o, q)| {
                let d2: f32 = (0..3).map(|i| (p.pos[i] - q.pos[i]).powi(2)).sum();
                **o != sid && q.world == p.world && q.ext.near.len() < limit && d2 <= (self.player_range(q) - sight::EDGE).powi(2)
            })
            .map(|(o, _)| *o)
            .collect();
        for viewer in who {
            self.show_player(viewer, sid);
        }
    }

    /// The player leaves the world: nobody has its body anymore, nor it the others'.
    pub(crate) fn disappear(&mut self, sid: SessionId) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let eid = p.entity_id;
        let (near, watchers) = (std::mem::take(&mut p.ext.near), std::mem::take(&mut p.ext.watchers));
        self.part(sid, eid, &near, &watchers);
        let gone: Vec<i64> = near.iter().filter_map(|t| self.players.get(t)).map(|t| t.entity_id).collect();
        if let Some(p) = self.players.get_mut(&sid) {
            p.out.extend(gone.into_iter().map(protocol::remove_actor));
        }
    }

    /// Undoes both sides of what a player saw and who saw them.
    fn part(&mut self, sid: SessionId, eid: i64, near: &FastSet<SessionId>, watchers: &[SessionId]) {
        for t in near {
            if let Some(t) = self.players.get_mut(t) {
                t.ext.watchers.retain(|w| *w != sid);
            }
        }
        for w in watchers {
            if let Some(w) = self.players.get_mut(w)
                && w.ext.near.remove(&sid)
            {
                w.out.push(protocol::remove_actor(eid));
            }
        }
    }

    /// The player is gone for good (and no longer among the players): out of sight and out of the list.
    pub(crate) fn forget_player(&mut self, sid: SessionId, p: &Player) {
        self.part(sid, p.entity_id, &p.ext.near, &p.ext.watchers);
        self.forget_viewer(sid, p);
        let Some(info) = &p.info else { return };
        let pk = protocol::player_list_remove(&info.uuid);
        for q in self.players.values_mut() {
            if q.ext.listed.remove(&sid) {
                q.out.push(&pk);
            }
        }
    }

    /// `viewer` stops (or starts again) seeing `target`: body, name and tab list stay consistent.
    pub(crate) fn set_visible(&mut self, viewer: SessionId, target: SessionId, visible: bool) {
        let Some(eid) = self.players.get(&target).filter(|_| viewer != target).map(|t| t.entity_id) else { return };
        let Some(v) = self.players.get_mut(&viewer) else { return };
        if !visible {
            v.ext.hidden.insert(eid);
            self.take_player_away(viewer, target);
            self.unlist_vanished(viewer, target);
        } else if v.ext.hidden.remove(&eid) {
            if self.players.len() <= self.cfg.player_list_limit {
                self.introduce(viewer, target);
            }
            let (v, t) = (&self.players[&viewer], &self.players[&target]);
            if !v.too_far(t.pos, self.player_range(v), eid) {
                self.show_player(viewer, target);
            }
        }
    }

    /// Is `target` in vanish, and hidden from `viewer`?
    pub(crate) fn secret(&self, viewer: SessionId, target: &Player) -> bool {
        target.ext.vanished && self.players.get(&viewer).is_some_and(|v| v.ext.hidden.contains(&target.entity_id))
    }

    fn unlist_vanished(&mut self, viewer: SessionId, target: SessionId) {
        let Some(uuid) = self.players.get(&target).filter(|t| t.ext.vanished).and_then(|t| t.info.as_ref()).map(|i| i.uuid) else { return };
        if let Some(v) = self.players.get_mut(&viewer)
            && v.ext.listed.remove(&target)
        {
            v.out.push(protocol::player_list_remove(&uuid));
        }
    }

    /// Who comes in sees nobody in vanish, not even for a moment: a plugin shows them to the staff.
    pub(crate) fn hide_vanished(&mut self, sid: SessionId) {
        let who: Vec<i64> = self.players.iter().filter(|(o, p)| **o != sid && p.ext.vanished).map(|(_, p)| p.entity_id).collect();
        if let Some(p) = self.players.get_mut(&sid) {
            p.ext.hidden.extend(who);
        }
    }

    // ------------------------------------------------------------ the player list

    /// The entry of a player in the list (name and skin), for a client on `protocol`.
    fn list_entry(&mut self, target: SessionId, protocol: u32) -> Option<SharedBatch> {
        let t = self.players.get_mut(&target)?;
        if let Some((_, b)) = t.ext.list_entry.iter().find(|(v, _)| *v == protocol) {
            return Some(b.clone());
        }
        let batch = shared_for(protocol, &protocol::player_list_add(&[t.info.as_ref()?]), &self.gd);
        t.ext.list_entry.push((protocol, batch.clone()));
        Some(batch)
    }

    /// `viewer` learns the name and the skin of `target`: a body without them does not show.
    fn introduce(&mut self, viewer: SessionId, target: SessionId) {
        let Some(protocol) = self.players.get(&viewer).filter(|v| !v.ext.listed.contains(&target)).map(|v| v.protocol) else { return };
        if self.players.get(&target).is_some_and(|t| self.secret(viewer, t)) {
            return;
        }
        if let Some(entry) = self.list_entry(target, protocol) {
            let v = self.players.get_mut(&viewer).unwrap();
            v.ext.listed.insert(target);
            v.out.share(entry);
        }
    }

    /// Up to `player-list-limit` players online, everybody is in everybody's list. Beyond that, whoever
    /// comes in only learns of those they meet: each skin for each player would be most of the traffic.
    pub(crate) fn introduce_all(&mut self, sid: SessionId) {
        self.introduce(sid, sid);
        let online: Vec<SessionId> = self.players.iter().filter(|(o, p)| **o != sid && p.state == State::Spawned).map(|(o, _)| *o).collect();
        if online.len() < self.cfg.player_list_limit {
            for other in online {
                self.introduce(sid, other);
                if self.players.get(&sid).is_some_and(|p| p.state == State::Spawned) {
                    self.introduce(other, sid);
                }
            }
        }
    }

    /// The name or the skin of a player changed.
    pub(crate) fn change_info(&mut self, sid: SessionId, change: impl FnOnce(&mut PlayerInfo)) {
        if let Some(p) = self.players.get_mut(&sid) {
            p.ext.list_entry.clear();
            if let Some(info) = p.info.as_mut() {
                change(info);
            }
        }
    }

    /// The entry again, for those who had it (a new name in the list).
    pub(crate) fn list_again(&mut self, sid: SessionId) {
        let Some(uuid) = self.players.get(&sid).and_then(|p| p.info.as_ref()).map(|i| i.uuid) else { return };
        let who: Vec<SessionId> = self.players.iter().filter(|(_, q)| q.ext.listed.contains(&sid)).map(|(o, _)| *o).collect();
        for viewer in who {
            let v = self.players.get_mut(&viewer).unwrap();
            v.ext.listed.remove(&sid);
            v.out.push(protocol::player_list_remove(&uuid));
            self.introduce(viewer, sid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_know_their_place() {
        assert_eq!(place_of(&protocol::update_block([-20, 64, 300], 1)), Some([-20.0, 300.0]));
        assert_eq!(place_of(&protocol::level_event(2001, [1.5, 64.0, -7.5], 9)), Some([1.5, -7.5]));
        assert_eq!(place_of(&protocol::level_sound_event("step", [8.0, 1.0, 9.0], -1)), Some([8.0, 9.0]));
        assert_eq!(place_of(&protocol::spawn_particle("minecraft:heart", [3.0, 1.0, 4.0], None, None)), Some([3.0, 4.0]));
        assert_eq!(place_of(&protocol::play_sound("note.pling", [-16.0, 70.0, 32.0], 1.0, 1.0)), Some([-16.0, 32.0]));
        // for everyone: a loud sound, the weather, anything about no place
        assert_eq!(place_of(&protocol::play_sound("mob.wither.spawn", [5.0, 70.0, 5.0], 100.0, 1.0)), None);
        assert_eq!(place_of(&protocol::level_event(3001, [0.0; 3], 65535)), None);
        assert_eq!(place_of(&protocol::system_message("hi")), None);
    }

    #[test]
    fn a_crowd_is_found_by_region() {
        let mut crowd = Crowd::default();
        for i in 0..100 {
            let pos = [i as f32 * 100.0 - 5000.0, 64.0, 0.0];
            crowd.regions.entry((0, region(pos[0]), 0)).or_default().push(Body { sid: i, pos, spawned: true });
        }
        crowd.regions.entry((1, 0, 0)).or_default().push(Body { sid: 1000, pos: [0.0; 3], spawned: true });
        for range in [150.0, 100_000.0] {
            let near = |b: &Body| b.pos[0].abs() <= range;
            let mut found: Vec<SessionId> = crowd.around(0, 0.0, 0.0, range).iter().filter(|b| near(b)).map(|b| b.sid).collect();
            found.sort();
            let expected: Vec<SessionId> = (0..100).filter(|i| (*i as f32 * 100.0 - 5000.0).abs() <= range).collect();
            assert_eq!(found, expected);
        }
    }
}
