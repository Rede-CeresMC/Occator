//! Entities that belong to plugins: shopkeepers, floating text, items and blocks on show, primed
//! TNT. They do nothing by themselves (no AI, no physics, no saving): the plugin moves them and
//! gets the clicks. They can be shown to everyone in the world or to some players only.
//!
//! A `hittable` one is a body in a fight: hits and projectiles reach it as they reach a player, and
//! the plugin hears of each with the damage it would do (`entity_hit`). What it loses, how it is
//! pushed and when it dies is up to the plugin.

use super::*;
use ceres_protocol::{ItemDesc, Meta, PlayerInfo, meta_key};
use serde_json::json;
use std::cell::Cell;

const CLICK_REACH: f32 = 8.0;
/// metadata: which seat steers
const CONTROLLING_SEAT: u32 = 74;

pub(crate) enum Look {
    /// any entity of the game or of a pack ("minecraft:villager_v2")
    Entity(String),
    Text,
    Item(ItemDesc),
    Block(i32),
    /// a person, with the skin of someone who was online
    Person(Box<PlayerInfo>),
}

/// How a body is held.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub(crate) struct Pose {
    pub sneaking: bool,
    pub sprinting: bool,
    /// drawing a bow, eating, blocking
    pub using: bool,
    pub burning: bool,
    pub invisible: bool,
    /// for the walking animation of one the plugin moves itself ([`walkers`] says so of the others)
    pub moving: bool,
    pub swimming: bool,
    pub sitting: bool,
    pub sleeping: bool,
    pub eating: bool,
    pub baby: bool,
    /// in the middle of the hop of a rabbit
    pub hopping: bool,
}

impl Pose {
    /// The bits of FLAGS and of FLAGS2.
    fn flags(self) -> (i64, i64) {
        let first = [
            (self.burning, 0),
            (self.sneaking, 1),
            (self.sprinting, 3),
            (self.using, 4),
            (self.invisible, 5),
            (self.baby, 11),
            (self.sitting, 24),
            (self.moving, 34),
            (self.swimming, 57),
            (self.eating, 63),
        ];
        let second = [(self.sleeping, 76), (self.hopping, 103)];
        let all = |list: &[(bool, i32)], from: i32| list.iter().fold(0i64, |f, (on, bit)| f | (*on as i64) << (bit - from));
        (all(&first, 0), all(&second, 64))
    }
}

/// Ticks of the hop of a rabbit.
const HOP_TICKS: u8 = 18;

pub(crate) struct Puppet {
    pub eid: i64,
    pub plugin: String,
    pub world: usize,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub look: Look,
    /// text over it (or the floating text itself); lines split by \n
    pub name: String,
    /// the name only shows to who aims at it
    pub name_near: bool,
    pub scale: f32,
    pub hand: ItemDesc,
    pub armor: [ItemDesc; 4],
    pub offhand: ItemDesc,
    pub pose: Pose,
    /// hits and projectiles count on it
    pub hittable: bool,
    /// names (lowercase) of the only players who see it
    pub viewers: Option<HashSet<String>>,
    /// turns to players closer than this
    pub watches: f32,
    /// ticks of the TNT flash
    pub fuse: Option<i32>,
    /// numbers the pack of the entity reads: `query.variant` and `query.mark_variant`
    pub variant: Option<i32>,
    pub mark_variant: Option<i32>,
    /// `[width, height]` of the box that is clicked (before the scale)
    pub size: Option<[f32; 2]>,
    /// who sits on it, and where
    pub riders: Vec<(SessionId, [f32; 3])>,
    /// steered by whoever sits in front: the jump key does not throw them off
    pub vehicle: bool,
    /// a person stretched out on the ground, as in a bed
    pub lying: bool,
    /// how many more times to say so: a game still loading the skin forgets the pose
    pub lay_again: Cell<u8>,
    /// blocks it is seen from, whatever the player asked for: a landmark. None: like any entity
    pub range: Option<f32>,
    /// on its way somewhere
    pub walk: Option<walkers::Walk>,
    /// what the walk does now: `moving` and `swimming`, on top of the pose
    pub gait: (bool, bool),
    pub on_ground: bool,
    /// animation it repeats, told to whoever starts seeing it
    pub looping: Option<String>,
}

/// The controller of the animations of plugins: a new one takes the place of the last.
const ANIMATIONS: &str = "ceres_plugin";

/// Plays an animation once, or over and over until another comes.
pub(crate) fn animation_packet(eid: i64, animation: &str, looping: bool) -> Vec<u8> {
    protocol::animate_entity(animation, "default", if looping { "0" } else { "query.any_animation_finished" }, ANIMATIONS, 0.0, &[eid])
}

/// Ends the one that repeats.
pub(crate) fn animation_over(eid: i64, animation: &str) -> Vec<u8> {
    protocol::animate_entity(animation, "default", "1", ANIMATIONS, 0.0, &[eid])
}

impl Puppet {
    /// The entity of the game it looks like; "text", "item", "block" or "person" for the others.
    pub fn kind(&self) -> &str {
        match &self.look {
            Look::Entity(kind) => kind,
            Look::Text => "text",
            Look::Item(_) => "item",
            Look::Block(_) => "block",
            Look::Person(_) => "person",
        }
    }

    /// Width and height of its body.
    pub fn body(&self) -> [f32; 2] {
        let size = match (&self.look, self.size) {
            (_, Some(size)) => size,
            (Look::Item(_), _) => [0.25, 0.25],
            (Look::Block(_), _) => [1.0, 1.0],
            _ => [0.6, 1.8],
        };
        size.map(|s| s * self.scale)
    }

    /// The client of this player has it.
    pub(super) fn seen_by(&self, p: &Player) -> bool {
        self.allowed(p) && !p.ext.far.contains(&self.eid)
    }

    /// How many times further than others it is seen from.
    pub(super) fn stature(&self) -> f32 {
        let huge = matches!(&self.look, Look::Entity(k) if ["dragon", "wither", "ghast"].iter().any(|n| k.contains(n)));
        if huge { 4.0 } else { (self.body()[1] / 3.0).max(1.0) }
    }

    /// Blocks it is seen from, by someone who gets entities up to `range`.
    pub(super) fn reach(&self, range: f32) -> f32 {
        self.range.unwrap_or(range * self.stature())
    }

    /// It is there for this player, however far.
    pub(super) fn allowed(&self, p: &Player) -> bool {
        p.world == self.world && self.viewers.as_ref().is_none_or(|v| v.contains(&p.name.to_ascii_lowercase()))
    }

    fn meta(&self, air: i32) -> Vec<Meta> {
        let mut flags: i64 = 1 << 16; // immobile, no gravity
        let mut m = Vec::new();
        if self.vehicle {
            flags |= (1 << 8) | (1 << 44) | (1 << 45); // saddled, steered with the keys, jumps
            m.push(Meta::Byte(CONTROLLING_SEAT, 0));
        }
        if !self.name.is_empty() {
            flags |= (1 << 14) | ((!self.name_near as i64) << 15); // name shown, from any distance
        }
        let pose = Pose { moving: self.pose.moving || self.gait.0, swimming: self.pose.swimming || self.gait.1, ..self.pose };
        let (first, second) = pose.flags();
        flags |= first;
        if let Some(f) = self.fuse {
            flags |= 1 << 10; // ignited
            m.push(Meta::Int(meta_key::FUSE_LENGTH, f));
        }
        m.push(Meta::Long(meta_key::FLAGS, flags));
        m.push(Meta::Long(meta_key::FLAGS2, second));
        m.push(Meta::Byte(meta_key::JUMP_DURATION, if pose.hopping { HOP_TICKS } else { 0 }));
        m.push(Meta::Str(meta_key::NAMETAG, self.name.clone()));
        m.push(Meta::Byte(meta_key::ALWAYS_SHOW_NAMETAG, (!self.name.is_empty() && !self.name_near) as u8));
        match self.look {
            Look::Text => {
                // an air block no one can see or hit: only its name is left
                m.push(Meta::Int(meta_key::VARIANT, air));
                m.push(Meta::Float(meta_key::SCALE, 0.01));
                m.push(Meta::Float(meta_key::BOUNDING_BOX_WIDTH, 0.0));
                m.push(Meta::Float(meta_key::BOUNDING_BOX_HEIGHT, 0.0));
            }
            Look::Block(id) => {
                m.push(Meta::Int(meta_key::VARIANT, id));
                m.push(Meta::Float(meta_key::SCALE, self.scale));
            }
            _ => {
                m.push(Meta::Float(meta_key::SCALE, self.scale));
                if let Some(v) = self.variant {
                    m.push(Meta::Int(meta_key::VARIANT, v));
                }
                if let Some(v) = self.mark_variant {
                    m.push(Meta::Int(meta_key::MARK_VARIANT, v));
                }
                if let Some([w, h]) = self.size {
                    m.push(Meta::Float(meta_key::BOUNDING_BOX_WIDTH, w));
                    m.push(Meta::Float(meta_key::BOUNDING_BOX_HEIGHT, h));
                }
            }
        }
        m
    }

    /// Lays a person down. With only the "sleeping" flag and no bed the game left it standing: it is told to
    /// play the animation instead (never both: it would turn twice).
    fn lay_packet(&self) -> Vec<u8> {
        protocol::animate_entity("animation.player.sleeping", "default", "0", "ceres_lying", 0.0, &[self.eid])
    }

    pub(super) fn packets(&self, air: i32) -> Vec<Vec<u8>> {
        let meta = self.meta(air);
        // no bar over the hotbar while the jump key is held
        let attributes: &[_] = if self.vehicle { &[("minecraft:horse.jump_strength", 0.0, 0.0, 0.0)] } else { &[] };
        let entity = |kind: &str| protocol::add_entity(self.eid, kind, self.pos, [0.0; 3], self.pitch, self.yaw, self.yaw, attributes, &meta);
        let mut out = match &self.look {
            Look::Entity(kind) => vec![entity(kind)],
            Look::Text | Look::Block(_) => vec![entity("minecraft:falling_block")],
            Look::Item(it) => vec![protocol::add_item_actor(self.eid, it, self.pos, [0.0; 3]), protocol::set_actor_metadata(self.eid, &meta)],
            Look::Person(info) => {
                let abilities = protocol::Abilities {
                    entity_id: self.eid,
                    operator: false,
                    creative: false,
                    spectator: false,
                    flying: false,
                    no_clip: false,
                    may_fly: false,
                    fly_speed: 0.05,
                    walk_speed: 0.1,
                };
                let state = ActorState { immobile: true, ..Default::default() };
                let mut pos = self.pos;
                if self.lying {
                    pos[1] += 0.13 * self.scale; // half the thickness of a body
                }
                let mut out = vec![
                    protocol::player_list_add(&[info]),
                    protocol::add_player(info, pos, self.pitch, self.yaw, self.yaw, 0, &self.hand, &self.name, &state, &abilities),
                    protocol::set_actor_metadata(self.eid, &meta),
                    // out of the tab list: it was only needed for the skin
                    protocol::player_list_remove(&info.uuid),
                ];
                if self.lying {
                    out.push(self.lay_packet());
                    self.lay_again.set(3);
                }
                out
            }
        };
        if matches!(self.look, Look::Entity(_) | Look::Person(_)) {
            if !self.hand.is_empty() {
                out.push(self.hand_packet());
            }
            if !self.offhand.is_empty() {
                out.push(self.offhand_packet());
            }
            if self.armor.iter().any(|a| !a.is_empty()) {
                out.push(self.armor_packet());
            }
            if let Some(a) = &self.looping {
                out.push(animation_packet(self.eid, a, true));
            }
        }
        out
    }

    pub(super) fn hand_packet(&self) -> Vec<u8> {
        protocol::mob_equipment(self.eid, &self.hand, 0, 0, protocol::window::INVENTORY)
    }

    pub(super) fn offhand_packet(&self) -> Vec<u8> {
        protocol::mob_equipment(self.eid, &self.offhand, 1, 0, protocol::window::OFFHAND)
    }

    pub(super) fn armor_packet(&self) -> Vec<u8> {
        protocol::mob_armor_equipment(self.eid, &self.armor, &ItemDesc::default())
    }
}

impl Server {
    pub(crate) fn to_viewers(&mut self, i: usize, pks: Vec<Vec<u8>>) {
        let pup = &self.puppets[i];
        for p in self.players.values_mut().filter(|p| p.state == State::Spawned && pup.seen_by(p)) {
            p.out.extend(pks.iter().cloned());
        }
    }

    pub(crate) fn add_puppet(&mut self, mut pup: Puppet) -> i64 {
        pup.eid = self.next_entity_id;
        self.next_entity_id += 1;
        if let Look::Person(info) = &mut pup.look {
            info.entity_id = pup.eid;
        }
        let eid = pup.eid;
        self.puppets.push(pup);
        self.show_puppet(self.puppets.len() - 1);
        eid
    }

    fn show_puppet(&mut self, i: usize) {
        self.leave_out_far(i);
        let mut pks = self.puppets[i].packets(self.gd.air_id);
        pks.extend(self.rider_packets(i));
        self.to_viewers(i, pks);
    }

    /// Those too far from a puppet will not be told about it until they come closer.
    fn leave_out_far(&mut self, i: usize) {
        let (pup, range) = (&self.puppets[i], self.cfg.entity_distance);
        for p in self.players.values_mut().filter(|p| p.state == State::Spawned && p.world == pup.world) {
            if p.riding != Some(pup.eid) && p.too_far(pup.pos, pup.reach(p.ext.sight.entities.unwrap_or(range)), pup.eid) {
                p.ext.far.insert(pup.eid);
            } else {
                p.ext.far.remove(&pup.eid);
            }
        }
    }

    fn hide_puppet(&mut self, i: usize) {
        let pk = protocol::remove_actor(self.puppets[i].eid);
        self.to_viewers(i, vec![pk]);
    }

    /// The puppet of this plugin with this entity id.
    pub(crate) fn puppet_index(&self, plugin: &str, eid: i64) -> Option<usize> {
        self.puppets.iter().position(|p| p.eid == eid && p.plugin == plugin)
    }

    pub(crate) fn remove_puppet(&mut self, i: usize) {
        let eid = self.puppets[i].eid;
        while let Some((sid, _)) = self.puppets[i].riders.pop() {
            self.dismount(sid);
        }
        // a plugin may have answered by removing others
        let Some(i) = self.puppets.iter().position(|p| p.eid == eid) else { return };
        self.hide_puppet(i);
        for p in self.players.values_mut() {
            p.ext.far.remove(&eid);
        }
        self.puppets.swap_remove(i);
    }

    /// Changes a puppet; `rebuild` when it must be drawn again from scratch.
    pub(crate) fn change_puppet(&mut self, i: usize, rebuild: bool, change: impl FnOnce(&mut Puppet)) {
        if rebuild {
            self.hide_puppet(i);
            change(&mut self.puppets[i]);
            self.show_puppet(i);
        } else {
            change(&mut self.puppets[i]);
            let pk = protocol::set_actor_metadata(self.puppets[i].eid, &self.puppets[i].meta(self.gd.air_id));
            self.to_viewers(i, vec![pk]);
        }
    }

    /// Who sees it from now on. Those who already saw it and still do get nothing: no flicker.
    pub(crate) fn change_viewers(&mut self, i: usize, viewers: Option<HashSet<String>>) {
        let before = std::mem::replace(&mut self.puppets[i].viewers, viewers);
        let range = self.cfg.entity_distance;
        let mut show = self.puppets[i].packets(self.gd.air_id);
        show.extend(self.rider_packets(i));
        let pup = &self.puppets[i];
        let hide = protocol::remove_actor(pup.eid);
        for p in self.players.values_mut().filter(|p| p.state == State::Spawned && p.world == pup.world) {
            let saw = before.as_ref().is_none_or(|v| v.contains(&p.name.to_ascii_lowercase())) && !p.ext.far.contains(&pup.eid);
            if !saw && p.riding != Some(pup.eid) && p.too_far(pup.pos, pup.reach(p.ext.sight.entities.unwrap_or(range)), pup.eid) {
                p.ext.far.insert(pup.eid);
            } else {
                p.ext.far.remove(&pup.eid);
            }
            match (saw, pup.seen_by(p)) {
                (false, true) => p.out.extend(show.iter().cloned()),
                (true, false) => p.out.push(hide.clone()),
                _ => {}
            }
        }
    }

    /// One more, or one less, of those who see it (when it is not for everyone).
    pub(crate) fn change_viewer(&mut self, i: usize, sid: SessionId, on: bool) {
        let Some(name) = self.players.get(&sid).map(|p| p.name.to_ascii_lowercase()) else { return };
        let Some(list) = self.puppets[i].viewers.as_mut() else { return };
        if !(if on { list.insert(name) } else { list.remove(&name) }) {
            return;
        }
        let range = self.cfg.entity_distance;
        let show = if on { [self.puppets[i].packets(self.gd.air_id), self.rider_packets(i)].concat() } else { Vec::new() };
        let pup = &self.puppets[i];
        let Some(p) = self.players.get_mut(&sid).filter(|p| p.state == State::Spawned && p.world == pup.world) else { return };
        let far = p.ext.far.contains(&pup.eid);
        if !on {
            p.ext.far.remove(&pup.eid);
            if !far {
                p.out.push(protocol::remove_actor(pup.eid));
            }
        } else if p.riding != Some(pup.eid) && p.too_far(pup.pos, pup.reach(p.ext.sight.entities.unwrap_or(range)), pup.eid) {
            p.ext.far.insert(pup.eid);
        } else {
            p.ext.far.remove(&pup.eid);
            p.out.extend(show);
        }
    }

    pub(crate) fn move_puppet(&mut self, i: usize, pos: [f32; 3], yaw: f32, pitch: f32) {
        let p = &mut self.puppets[i];
        (p.pos, p.yaw, p.pitch) = (pos, yaw, pitch);
        for (sid, seat) in &self.puppets[i].riders {
            let eyes = self.puppets[i].eyes_in(*seat);
            if let Some(q) = self.players.get_mut(sid) {
                q.pos = eyes;
            }
        }
        let pk = self.puppet_move_packet(i, yaw, pitch);
        self.to_viewers(i, vec![pk]);
    }

    fn puppet_move_packet(&self, i: usize, yaw: f32, pitch: f32) -> Vec<u8> {
        let p = &self.puppets[i];
        match p.look {
            // a person is moved like a player, by the eyes
            Look::Person(_) => protocol::move_entity(p.eid, [p.pos[0], p.pos[1] + 1.62, p.pos[2]], pitch, yaw, yaw, p.on_ground),
            _ => protocol::move_entity(p.eid, p.pos, pitch, yaw, yaw, p.on_ground),
        }
    }

    pub(crate) fn remove_puppets_of(&mut self, plugin: &str) {
        while let Some(i) = self.puppets.iter().position(|p| p.plugin == plugin) {
            self.remove_puppet(i);
        }
    }

    pub(crate) fn send_world_puppets(&mut self, sid: SessionId) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let range = p.ext.sight.entities.unwrap_or(self.cfg.entity_distance);
        for pup in self.puppets.iter().filter(|pup| pup.world == p.world) {
            if p.riding != Some(pup.eid) && p.too_far(pup.pos, pup.reach(range), pup.eid) {
                p.ext.far.insert(pup.eid);
            }
        }
        let p = &self.players[&sid];
        let mut out = Vec::new();
        for (i, pup) in self.puppets.iter().enumerate().filter(|(_, pup)| pup.seen_by(p)) {
            out.extend(pup.packets(self.gd.air_id));
            out.extend(self.seat_packets(i, |r| r == sid || p.ext.near.contains(&r)));
        }
        self.players.get_mut(&sid).unwrap().out.extend(out);
    }

    /// A click on an entity: true when it was a puppet. Its plugin hears about it.
    pub(crate) fn click_puppet(&mut self, sid: SessionId, eid: i64, attack: bool) -> bool {
        let Some(pup) = self.puppets.iter().find(|p| p.eid == eid) else { return false };
        let tick = self.ticks;
        let Some(p) = self.players.get(&sid) else { return true };
        let d2: f32 = (0..3).map(|i| (p.pos[i] - pup.pos[i]).powi(2)).sum();
        let hit = attack && pup.hittable;
        // a click arrives as more than one packet: once is enough (and a hit counts at every tick)
        let again = tick < p.ext.last_puppet_click + if hit { 1 } else { 4 };
        if p.dead || !pup.seen_by(p) || d2 > CLICK_REACH * CLICK_REACH || again {
            return true;
        }
        let (plugin, name) = (pup.plugin.clone(), p.name.clone());
        let (world, feet) = (pup.world, pup.pos);
        self.players.get_mut(&sid).unwrap().ext.last_puppet_click = tick;
        if hit {
            self.hit_puppet(sid, eid);
            return true;
        }
        if attack {
            self.hit_sound(world, feet, false); // nobody hurts it
        }
        if let Some(idx) = self.plugins.index_of(&plugin) {
            self.plugin_event(idx, json!({"event": "entity_click", "player": name, "entity": eid, "attack": attack}));
        }
        true
    }

    /// The ones that watch turn to each player nearby (every player sees them looking at themselves).
    pub(crate) fn tick_puppets(&mut self) {
        if self.ticks % 4 != 0 {
            return;
        }
        for i in 0..self.puppets.len() {
            let pup = &self.puppets[i];
            if self.ticks % 20 == 0 && pup.lay_again.get() > 0 {
                pup.lay_again.set(pup.lay_again.get() - 1);
                let pk = pup.lay_packet();
                self.to_viewers(i, vec![pk]);
            }
            let pup = &self.puppets[i];
            if pup.watches <= 0.0 || pup.walk.is_some() {
                continue;
            }
            let (at, range) = (pup.pos, pup.watches);
            let mut turned = Vec::new();
            for (sid, p) in self.players.iter().filter(|(_, p)| p.state == State::Spawned && pup.seen_by(p)) {
                let d = [p.pos[0] - at[0], p.pos[1] - (at[1] + 1.62), p.pos[2] - at[2]];
                let flat = (d[0] * d[0] + d[2] * d[2]).sqrt();
                if flat < range && flat > 0.1 {
                    turned.push((*sid, (-d[0]).atan2(d[2]).to_degrees(), (-d[1]).atan2(flat).to_degrees()));
                }
            }
            for (sid, yaw, pitch) in turned {
                let pk = self.puppet_move_packet(i, yaw, pitch);
                if let Some(p) = self.players.get_mut(&sid) {
                    p.out.push(pk);
                }
            }
        }
    }
}
