//! How much of the world each player is sent: chunks, small plants and entities. Phones draw all
//! of it, so a player (or a world) may ask for less than the server allows.

use super::*;

/// Entities come back this many blocks before they would leave, so that one on the edge does not blink.
const EDGE: f32 = 6.0;
/// Every player is looked at once in this many ticks.
const EVERY: u64 = 10;

/// What the client says about the device it runs on.
#[derive(Default, Clone)]
pub(crate) struct Device {
    /// 1 Android, 2 iOS, 7 Windows, 11 PlayStation, 12 Switch, 13 Xbox...
    pub os: i64,
    /// 0 unknown, 1 super low, 2 low, 3 medium, 4 high, 5 super high
    pub memory: i64,
    /// the furthest view distance its settings offer
    pub max_view: i64,
    /// 1 simple, 2 fancy, 3 advanced, 4 ray traced
    pub graphics: i64,
}

impl Device {
    pub(crate) fn read(cd: &serde_json::Value) -> Device {
        let n = |k: &str| cd[k].as_i64().unwrap_or(0);
        Device { os: n("DeviceOS"), memory: n("MemoryTier"), max_view: n("MaxViewDistance"), graphics: n("GraphicsMode") }
    }
}

impl Device {
    pub(crate) fn to_json(&self) -> serde_json::Value {
        serde_json::json!({"os": self.os, "memory": self.memory, "max_view": self.max_view, "graphics": self.graphics})
    }
}

/// Limits of one player; None: as the server or the world says.
#[derive(Default, Clone, PartialEq)]
pub(crate) struct Sight {
    /// chunks
    pub view: Option<i32>,
    /// chunks: further than this they come without grass and flowers
    pub plants: Option<i32>,
    /// blocks
    pub entities: Option<f32>,
    /// so many mobs and nameless entities, the closest ones
    pub crowd: Option<usize>,
    /// blocks (players are seen from anywhere unless this is set)
    pub players: Option<f32>,
    /// blocks, for the particles of plugins
    pub particles: Option<f32>,
}

impl Sight {
    /// One of the fields plugins set; false when it is another field.
    pub(crate) fn set(&mut self, field: &str, v: &serde_json::Value) -> bool {
        let chunks = |least: i64| v.as_i64().map(|n| n.clamp(least, 32) as i32);
        let blocks = |least: f64| v.as_f64().filter(|n| n.is_finite()).map(|n| n.clamp(least, 512.0) as f32);
        match field {
            "view_distance" => self.view = chunks(2),
            "plant_distance" => self.plants = chunks(0),
            "entity_distance" => self.entities = blocks(8.0),
            "entity_limit" => self.crowd = v.as_u64().map(|n| n.min(10_000) as usize),
            "player_distance" => self.players = blocks(8.0),
            "particle_distance" => self.particles = blocks(0.0),
            _ => return false,
        }
        true
    }
}

impl Player {
    /// The client was given this entity (or player) and still has it.
    pub(crate) fn sees(&self, eid: i64) -> bool {
        !self.ext.hidden.contains(&eid) && !self.ext.far.contains(&eid)
    }

    /// Whether something at `pos` is out of the player's reach of `range` blocks.
    pub(crate) fn too_far(&self, pos: [f32; 3], range: f32, eid: i64) -> bool {
        let d2: f32 = (0..3).map(|i| (self.pos[i] - pos[i]).powi(2)).sum();
        let range = if self.ext.far.contains(&eid) { range - EDGE } else { range };
        d2 > range * range
    }
}

impl Server {
    /// The chunks a player gets: what the client asked for, within the limits of the world and theirs.
    pub(crate) fn fit_radius(&mut self, sid: SessionId, answer: bool) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        if p.asked_radius <= 0 {
            return;
        }
        let w = &self.worlds.worlds[p.world];
        let world = w.view_distance.or_else(|| self.cfg.world_view.get(&w.folder.to_lowercase()).copied()).unwrap_or(self.cfg.view_distance);
        let radius = p.asked_radius.min(world).min(p.ext.sight.view.unwrap_or(i32::MAX)).max(2);
        if radius == p.radius && !answer {
            return;
        }
        p.radius = radius;
        p.out.push(protocol::chunk_radius_updated(radius));
        p.center = None; // force a full re-queue
        self.update_view(sid);
    }

    /// The limits of a player are no longer what they were in `before`.
    pub(crate) fn sight_changed(&mut self, sid: SessionId, before: &Sight) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        if p.ext.sight.plants != before.plants {
            p.ext.bare.clear();
            p.sent.clear();
            p.center = None;
        }
        self.fit_radius(sid, false);
        self.update_view(sid);
    }

    pub(crate) fn entity_range(&self, p: &Player) -> f32 {
        p.ext.sight.entities.unwrap_or(self.cfg.entity_distance)
    }

    /// Takes away the entities a player got too far from and brings back the others.
    pub(crate) fn tick_sight(&mut self) {
        let turn = self.ticks;
        let due: Vec<SessionId> =
            self.players.iter().filter(|(_, p)| p.state == State::Spawned && (p.entity_id as u64 + turn) % EVERY == 0).map(|(s, _)| *s).collect();
        for sid in due {
            self.look_around(sid);
        }
    }

    /// The mobs and nameless entities beyond the number this player gets, the furthest ones.
    fn crowd_of(&self, p: &Player, range: f32) -> HashSet<i64> {
        let Some(limit) = p.ext.sight.crowd.or((self.cfg.entity_limit > 0).then_some(self.cfg.entity_limit)) else { return HashSet::new() };
        let puppets = self.puppets.iter().filter(|e| e.name.is_empty() && matches!(e.look, puppets::Look::Entity(_)) && e.allowed(p)).map(|e| (e.eid, e.pos));
        let mobs = self.mobs.iter().filter(|m| m.world == p.world && m.alive()).map(|m| (m.entity_id, m.pos));
        let mut near: Vec<(f32, i64)> = puppets
            .chain(mobs)
            .filter(|(eid, _)| p.riding != Some(*eid))
            .map(|(eid, pos)| {
                let d = (0..3).map(|i| (p.pos[i] - pos[i]).powi(2)).sum::<f32>().sqrt();
                // whoever is already there stays until another is clearly closer
                (if p.ext.far.contains(&eid) { d + EDGE } else { d }, eid)
            })
            .filter(|(d, _)| *d <= range + EDGE)
            .collect();
        if near.len() <= limit {
            return HashSet::new();
        }
        near.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        near[limit..].iter().map(|(_, eid)| *eid).collect()
    }

    pub(crate) fn look_around(&mut self, sid: SessionId) {
        let Some(p) = self.players.get(&sid) else { return };
        let range = self.entity_range(p);
        let known: HashSet<i64> = match p.ext.far.len() > 2000 {
            true => self.puppets.iter().map(|e| e.eid).chain(self.mobs.iter().map(|m| m.entity_id)).chain(self.players.values().map(|q| q.entity_id)).collect(),
            false => HashSet::new(),
        };
        let crowd = self.crowd_of(p, range);
        let mut out = Vec::new();
        let (mut left, mut back) = (Vec::new(), Vec::new());
        let mut check = |eid: i64, pos: [f32; 3], range: f32| match (p.too_far(pos, range, eid) || crowd.contains(&eid), p.ext.far.contains(&eid)) {
            (true, false) => {
                left.push(eid);
                false
            }
            (false, true) => {
                back.push(eid);
                true
            }
            _ => false,
        };
        for (i, pup) in self.puppets.iter().enumerate().filter(|(_, pup)| pup.world == p.world && pup.allowed(p)) {
            if p.riding != Some(pup.eid) && check(pup.eid, pup.pos, range * pup.stature()) {
                out.extend(pup.packets(self.gd.air_id));
                out.extend(self.rider_packets(i));
            }
        }
        for m in self.mobs.iter().filter(|m| m.world == p.world && m.alive()) {
            if p.riding != Some(m.entity_id) && check(m.entity_id, m.pos, range * (m.t.height / 2.0).max(1.0)) {
                out.extend(self.spawn_packets(m));
            }
        }
        let players = p.ext.sight.players.unwrap_or(f32::INFINITY);
        for (other, q) in self.players.iter().filter(|(o, q)| **o != sid && q.world == p.world && q.state == State::Spawned) {
            if !p.ext.hidden.contains(&q.entity_id) && q.riding.is_none() && check(q.entity_id, q.pos, players) {
                out.extend(self.add_player_bundle(&self.players[other]).into_iter().flatten());
            }
        }
        let p = self.players.get_mut(&sid).unwrap();
        for eid in back {
            p.ext.far.remove(&eid);
        }
        p.out.extend(left.iter().map(|eid| protocol::remove_actor(*eid)));
        p.ext.far.extend(left);
        if p.ext.far.len() > 2000 {
            p.ext.far.retain(|eid| known.contains(eid)); // the rest no longer exist
        }
        p.out.extend(out);
    }
}
