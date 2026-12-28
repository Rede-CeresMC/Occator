//! Players sitting on the entities of plugins: chairs, benches, vehicles. The entity carries them
//! wherever it goes; what they press reaches the plugin ("drive"), which moves the entity.

use super::*;
use ceres_protocol::Meta;
use serde_json::json;

/// The game places a rider by the hips: this much above the seat.
const HIPS: f32 = 0.95;
/// metadata: where the rider sits, from the vehicle
const SEAT: u32 = 56;
const MAX_RIDERS: usize = 16;

/// What the player pressed in one input.
#[derive(Default)]
pub(crate) struct Keys {
    pub side: f32,
    pub forward: f32,
    pub jump: bool,
    pub sprint: bool,
}

impl puppets::Puppet {
    /// The eyes of someone in this seat (blocks to the left, up and to the front of the entity).
    pub(crate) fn eyes_in(&self, seat: [f32; 3]) -> [f32; 3] {
        let (sin, cos) = self.yaw.to_radians().sin_cos();
        [self.pos[0] + seat[0] * cos - seat[2] * sin, self.pos[1] + seat[1] + HIPS, self.pos[2] + seat[0] * sin + seat[2] * cos]
    }
}

impl Server {
    /// Everything a client needs to draw who sits on a puppet.
    pub(crate) fn rider_packets(&self, i: usize) -> Vec<Vec<u8>> {
        self.seat_packets(i, |_| true)
    }

    /// The same, only for the riders that `who` picks.
    pub(crate) fn seat_packets(&self, i: usize, who: impl Fn(SessionId) -> bool) -> Vec<Vec<u8>> {
        let pup = &self.puppets[i];
        let mut out = Vec::new();
        for (n, (sid, seat)) in pup.riders.iter().enumerate().filter(|(_, r)| who(r.0)) {
            let Some(p) = self.players.get(sid) else { continue };
            // the first one drives, the others are passengers
            out.push(protocol::set_actor_link(pup.eid, p.entity_id, if n == 0 { 1 } else { 2 }, true, false));
            out.push(protocol::set_actor_metadata(p.entity_id, &[Meta::Vec3(SEAT, [seat[0], seat[1] + HIPS, seat[2]])]));
        }
        out
    }

    pub(crate) fn sit(&mut self, sid: SessionId, eid: i64, seat: [f32; 3]) -> Result<(), String> {
        self.dismount(sid);
        self.close_container(sid, true);
        self.stop_sleeping(sid);
        let i = self.puppets.iter().position(|p| p.eid == eid).ok_or("that entity is gone")?;
        let p = self.players.get_mut(&sid).ok_or("not online")?;
        let pup = &mut self.puppets[i];
        if p.world != pup.world || p.dead {
            return Err("the player is dead or in another world".into());
        }
        if pup.riders.len() >= MAX_RIDERS {
            return Err("no seat left".into());
        }
        p.riding = Some(eid);
        p.teleport_to = None;
        p.fall_start_y = None;
        p.pos = pup.eyes_in(seat);
        pup.riders.push((sid, seat));
        let pks = self.rider_packets(i);
        self.to_viewers(i, pks);
        Ok(())
    }

    /// The player left the puppet they were on. Its plugin hears about it.
    pub(crate) fn left_puppet(&mut self, sid: SessionId, eid: i64) {
        let Some(i) = self.puppets.iter().position(|p| p.eid == eid) else { return };
        let pup = &mut self.puppets[i];
        pup.riders.retain(|r| r.0 != sid);
        let plugin = pup.plugin.clone();
        // someone else may be in front now
        let pks = self.rider_packets(i);
        self.to_viewers(i, pks);
        let Some(p) = self.players.get_mut(&sid) else { return };
        p.fall_start_y = None;
        p.ext.guard.moved_by_server(40);
        let ev = json!({"event": "stand_up", "player": p.name, "entity": eid});
        if let Some(idx) = self.plugins.index_of(&plugin) {
            self.plugin_event(idx, ev);
        }
    }

    /// Where someone on a puppet is, whatever their game says. None: they are on foot.
    pub(crate) fn seated_at(&self, sid: SessionId) -> Option<[f32; 3]> {
        let eid = self.players.get(&sid)?.riding?;
        let pup = self.puppets.iter().find(|p| p.eid == eid)?;
        pup.riders.iter().find(|r| r.0 == sid).map(|r| pup.eyes_in(r.1))
    }

    /// The keys of someone on a puppet, for the plugins that asked for "drive".
    pub(crate) fn drive(&mut self, sid: SessionId, keys: Keys) {
        if !self.any_listener("drive") {
            return;
        }
        let Some(p) = self.players.get(&sid) else { return };
        let Some(pup) = p.riding.and_then(|eid| self.puppets.iter().find(|u| u.eid == eid)) else { return };
        let ev = json!({
            "event": "drive", "player": p.name, "entity": pup.eid, "side": keys.side, "forward": keys.forward,
            "jump": keys.jump, "sprint": keys.sprint, "pitch": p.rot[0], "yaw": p.rot[1],
        });
        if let Some(idx) = self.plugins.index_of(&pup.plugin).filter(|i| self.wants(*i, "drive")) {
            self.plugin_event(idx, ev);
        }
    }
}
