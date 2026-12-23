//! Multiplayer: seeing other players (player list, AddPlayer, equipment, movement, animations,
//! sneaking/sprinting/swimming/gliding, emotes, skin changes), joining/leaving and chat.

use super::*;
use ceres_protocol::{Abilities, PlayerInfo, input_flag, level_event};
use ceres_world::Weather;

const EYE_HEIGHT: f32 = 1.62;

impl Server {
    /// Queues a packet for every spawned player matching `filter`.
    pub(crate) fn broadcast(&mut self, pk: &[u8], filter: impl Fn(SessionId, &Player) -> bool) {
        for (sid, p) in self.players.iter_mut() {
            if p.state == State::Spawned && filter(*sid, p) {
                p.out.push(pk.to_vec());
            }
        }
    }

    pub(crate) fn nametag_of(&self, p: &Player) -> String {
        if let Some(tag) = &p.ext.nametag {
            return tag.clone();
        }
        if p.op { format!("§c[OP] §f{}", p.name) } else { p.name.clone() }
    }

    pub(crate) fn abilities_of(&self, p: &Player) -> Abilities {
        Abilities {
            entity_id: p.entity_id,
            operator: p.op,
            creative: p.gamemode == 1,
            spectator: p.gamemode == 6,
            flying: p.flying && p.can_fly(),
            no_clip: p.noclip,
            may_fly: p.noclip || p.ext.may_fly,
            fly_speed: p.ext.fly_speed,
            walk_speed: p.ext.walk_speed,
        }
    }

    pub(crate) fn sync_actor_state(&mut self, sid: SessionId) {
        let Some(p) = self.players.get(&sid) else { return };
        let (world, eid, state) = (p.world, p.entity_id, p.actor_state);
        let tag = self.nametag_of(p);
        let pk = protocol::set_actor_data_state(eid, &tag, &state);
        if let Some(me) = self.players.get_mut(&sid) {
            me.out.push(pk.clone());
        }
        self.broadcast(&pk, |other, q| other != sid && q.world == world);
    }

    /// Every tick: what others see the player doing that no packet of its client announces (using an
    /// item, riding, spinning, effects around it).
    pub(crate) fn tick_pose(&mut self, sid: SessionId) {
        let now = self.ticks;
        let Some(p) = self.players.get(&sid) else { return };
        let held = self.gd.items_by_id.get(&p.inventory.held_item().id).map_or("", |i| i.name.as_str());
        let drawn = matches!(held, "minecraft:bow" | "minecraft:crossbow" | "minecraft:trident") || held.ends_with("_spear");
        let old = p.actor_state;
        let mut new = old;
        new.using_item = p.eating.is_some() || (p.bow_since.is_some() && drawn);
        new.riding = p.riding.is_some();
        new.spinning = now < p.ext.spin_until;
        new.unseen = p.effects.contains_key(&effects::effect::INVISIBILITY);
        // bubbles would show where a hidden player is
        new.effects = if old.invisible { 0 } else { protocol::pack_effects(p.effects.iter().filter(|(_, e)| e.visible).map(|(id, _)| *id)) };
        if new == old {
            return;
        }
        let (world, eid) = (p.world, p.entity_id);
        if let Some(p) = self.players.get_mut(&sid) {
            p.actor_state = new;
        }
        if (ActorState { using_item: old.using_item, ..new }) == old {
            // the player's own game started it: hearing it back late would undo a quick second use
            let pk = protocol::set_actor_data_change(eid, &old, &new, 0);
            self.broadcast(&pk, |other, q| other != sid && q.world == world);
        } else {
            let pk = protocol::set_actor_data_change(eid, &old, &new, 0);
            self.broadcast(&pk, |_, q| q.world == world);
        }
    }

    pub(crate) fn swing_arm(&mut self, sid: SessionId) {
        let tick = self.ticks;
        let Some(p) = self.players.get_mut(&sid) else { return };
        if p.state != State::Spawned || p.last_swing_tick == tick {
            return;
        }
        p.last_swing_tick = tick;
        while p.ext.clicks.front().is_some_and(|t| tick.saturating_sub(*t) >= 20) {
            p.ext.clicks.pop_front();
        }
        p.ext.clicks.push_back(tick);
        let (world, eid) = (p.world, p.entity_id);
        let pk = protocol::animate_swing(eid);
        self.broadcast(&pk, |other, q| other != sid && q.world == world);
        if self.any_listener("swing") {
            let name = self.players.get(&sid).map(|p| p.name.clone()).unwrap_or_default();
            self.plugin_event_all(serde_json::json!({"event": "swing", "player": name}));
        }
    }

    pub(crate) fn add_player_bundle(&self, p: &Player) -> Option<Vec<Vec<u8>>> {
        let info = p.info.as_ref()?;
        let feet = [p.pos[0], p.pos[1] - EYE_HEIGHT, p.pos[2]];
        let nametag = self.nametag_of(p);
        let abilities = Abilities {
            entity_id: p.entity_id,
            operator: false,
            creative: false,
            spectator: p.gamemode == 6,
            flying: false,
            no_clip: false,
            may_fly: false,
            fly_speed: 0.05,
            walk_speed: 0.1,
        };
        let mut out = vec![protocol::add_player(
            info,
            feet,
            p.rot[0],
            p.rot[1],
            p.rot[2],
            p.gamemode,
            p.inventory.held_item(),
            &nametag,
            &p.actor_state,
            &abilities,
        )];
        out.extend(self.equipment_packets_of(p));
        if !p.ext.score_tag.is_empty() {
            out.push(protocol::set_actor_metadata(p.entity_id, &[protocol::Meta::Str(84, p.ext.score_tag.clone())]));
        }
        Some(out)
    }

    /// Sends current world weather state to `sid`.
    pub(crate) fn send_weather_to(&mut self, sid: SessionId) {
        let Some(world) = self.players.get(&sid).map(|p| p.world) else { return };
        let weather = self.worlds.worlds[world].weather;
        let Some(p) = self.players.get_mut(&sid) else { return };
        match weather {
            Weather::Clear => {}
            Weather::Rain => {
                p.out.push(protocol::level_event(level_event::START_RAIN, [0.0; 3], 65535));
            }
            Weather::Thunder => {
                p.out.push(protocol::level_event(level_event::START_RAIN, [0.0; 3], 65535));
                p.out.push(protocol::level_event(level_event::START_THUNDER, [0.0; 3], 65535));
            }
        }
    }

    /// Sent during StartGame: abilities plus the player list (everyone online and ourselves).
    pub(crate) fn send_pre_spawn_players(&mut self, sid: SessionId) {
        let Some(me) = self.players.get(&sid) else { return };
        let abilities = protocol::update_abilities(&self.abilities_of(me));
        let infos: Vec<&PlayerInfo> = self
            .players
            .iter()
            .filter(|(other, p)| **other == sid || p.state == State::Spawned)
            .filter_map(|(_, p)| p.info.as_ref())
            .collect();
        let list = protocol::player_list_add(&infos);
        let me = self.players.get_mut(&sid).unwrap();
        me.out.push(abilities);
        me.out.push(list);
    }

    /// The client finished loading: show it to everyone and everyone (+ world items + weather) to it.
    pub(crate) fn on_spawned(&mut self, sid: SessionId) {
        let Some(me) = self.players.get(&sid) else { return };
        let Some(info) = me.info.clone() else { return };
        let (world, my_eid) = (me.world, me.entity_id);
        let list_add = protocol::player_list_add(&[&info]);
        let my_bundle = self.add_player_bundle(me);

        let others: Vec<Vec<u8>> = self
            .players
            .iter()
            .filter(|(other, p)| **other != sid && p.state == State::Spawned && p.world == world && !me.ext.hidden.contains(&p.entity_id))
            .filter_map(|(_, p)| self.add_player_bundle(p))
            .flatten()
            .collect();

        self.broadcast(&list_add, |other, _| other != sid);
        if let Some(bundle) = my_bundle {
            for pk in bundle {
                self.broadcast(&pk, |other, p| other != sid && p.world == world && !p.ext.hidden.contains(&my_eid));
            }
        }
        let me = self.players.get_mut(&sid).unwrap();
        me.out.extend(others);

        self.send_world_items(sid);
        self.send_world_mobs(sid);
        self.send_world_orbs(sid);
        self.send_world_puppets(sid);
        self.send_weather_to(sid);

        self.plugin_event_all(serde_json::json!({"event": "join", "player": info.name}));
        if let Some(msg) = self.join_message.as_ref().map(|m| m.replace("{player}", &info.name)) {
            self.broadcast(&protocol::system_message(&msg), |_, _| true);
        }
    }

    /// AddPlayer + equipment between `sid` and everyone already in its world (used when changing worlds).
    pub(crate) fn show_players_in_world(&mut self, sid: SessionId) {
        let Some(me) = self.players.get(&sid) else { return };
        let (world, my_eid) = (me.world, me.entity_id);
        let my_bundle = self.add_player_bundle(me);
        let others: Vec<Vec<u8>> = self
            .players
            .iter()
            .filter(|(other, p)| **other != sid && p.state == State::Spawned && p.world == world && !me.ext.hidden.contains(&p.entity_id))
            .filter_map(|(_, p)| self.add_player_bundle(p))
            .flatten()
            .collect();
        if let Some(bundle) = my_bundle {
            for pk in bundle {
                self.broadcast(&pk, |other, p| other != sid && p.world == world && !p.ext.hidden.contains(&my_eid));
            }
        }
        self.players.get_mut(&sid).unwrap().out.extend(others);
        self.send_world_items(sid);
        self.send_world_mobs(sid);
        self.send_world_orbs(sid);
        self.send_world_puppets(sid);
        self.send_weather_to(sid);
    }

    /// Removes and adds `sid` again for the other players in its world (after respawning).
    pub(crate) fn respawn_for_others(&mut self, sid: SessionId) {
        let Some(me) = self.players.get(&sid) else { return };
        let (world, eid) = (me.world, me.entity_id);
        let Some(bundle) = self.add_player_bundle(me) else { return };
        self.broadcast(&protocol::remove_actor(eid), |other, q| other != sid && q.world == world);
        for pk in bundle {
            self.broadcast(&pk, |other, q| other != sid && q.world == world && !q.ext.hidden.contains(&eid));
        }
    }

    /// The session is gone: save its data and remove it from everyone's list and world.
    pub(crate) fn on_left(&mut self, p: &Player) {
        self.save_player_state_of(p);
        let Some(info) = &p.info else { return };
        if p.state != State::Spawned {
            return;
        }
        let world = p.world;
        if let Some(m) = &p.menu {
            self.menu_closed_event(&p.name, m);
        }
        self.plugin_event_all(serde_json::json!({"event": "quit", "player": p.name}));
        self.broadcast(&protocol::player_list_remove(&info.uuid), |_, _| true);
        self.broadcast(&protocol::remove_actor(info.entity_id), |_, q| q.world == world);
        if let Some(msg) = self.quit_message.as_ref().map(|m| m.replace("{player}", &info.name)) {
            self.broadcast(&protocol::system_message(&msg), |_, _| true);
        }
    }

    /// PlayerAuthInput: pitch, yaw, position (eyes), move vector, head yaw + flags/actions.
    pub(crate) fn on_input(&mut self, sid: SessionId, r: &mut R) -> Res<()> {
        let pitch = r.f32_le()?;
        let yaw = r.f32_le()?;
        let mut pos = [r.f32_le()?, r.f32_le()?, r.f32_le()?];
        let move_x = r.f32_le()?;
        let move_z = r.f32_le()?;
        let head_yaw = r.f32_le()?;
        if !pos.iter().chain([pitch, yaw, head_yaw].iter()).all(|v| v.is_finite()) {
            return Ok(());
        }
        if let Some(p) = self.players.get_mut(&sid) {
            p.move_forward = if move_z.is_finite() { move_z.clamp(-1.0, 1.0) } else { 0.0 };
        }
        // the world border: nothing beyond 30 million blocks (or far above/below the world)
        if pos[0].abs() > 30_000_000.0 || pos[2].abs() > 30_000_000.0 || pos[1].abs() > 20_000.0 {
            return Ok(());
        }
        let Some(p) = self.players.get_mut(&sid) else { return Ok(()) };
        if p.dead {
            p.ext.guard.moved_by_server(40);
            return Ok(());
        }
        let riding = p.riding.is_some();
        let seat = riding.then(|| self.seated_at(sid)).flatten();
        if let Some(at) = seat {
            pos = at;
        }
        let Some(p) = self.players.get_mut(&sid) else { return Ok(()) };
        if let Some(t) = p.teleport_to {
            let d2: f32 = (0..3).map(|i| (pos[i] - t[i]).powi(2)).sum();
            if d2 > 1.0 {
                self.keys_only(sid, r); // still moving from before the teleport
                return Ok(());
            }
            p.teleport_to = None;
            p.ext.guard.arrived(t);
        }
        if !self.guard_input(sid, pos, pitch) || !self.move_allowed(sid, pos) {
            self.keys_only(sid, r);
            return Ok(());
        }
        let Some(p) = self.players.get_mut(&sid) else { return Ok(()) };
        let moved = p.pos != pos || p.rot != [pitch, yaw, head_yaw];
        if p.actor_state.sprinting && (p.gamemode == 0 || p.gamemode == 2) {
            let d = ((pos[0] - p.pos[0]).powi(2) + (pos[2] - p.pos[2]).powi(2)).sqrt();
            if d < 2.0 {
                p.exhaustion = (p.exhaustion + d * food::exhaustion::SPRINT_PER_BLOCK).min(40.0);
            }
        }
        p.ext.velocity = std::array::from_fn(|i| pos[i] - p.pos[i]);
        p.pos = pos;
        p.rot = [pitch, yaw, head_yaw];
        let (world, eid, spawned) = (p.world, p.entity_id, p.state == State::Spawned);
        let tail = self.read_tail(sid, r);
        if moved && spawned {
            // as their own game says; one that says nothing (a bot) counts as standing
            let on_ground = tail.as_ref().map_or(true, |t| t.flags.is_empty() || t.has_flag(input_flag::VERTICAL_COLLISION));
            let pk = protocol::move_entity(eid, pos, pitch, yaw, head_yaw, on_ground);
            self.broadcast(&pk, |other, q| other != sid && q.world == world && !q.ext.hidden.contains(&eid));
        }
        self.update_view(sid);
        if !spawned {
            return Ok(());
        }
        match tail {
            Ok(tail) => {
                self.apply_input_flags(sid, &tail);
                if seat.is_some() {
                    let key = |v: f32| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
                    let (jump, sprint) = (tail.has_flag(input_flag::JUMP_DOWN), tail.has_flag(input_flag::SPRINT_DOWN));
                    self.drive(sid, seats::Keys { side: key(move_x), forward: key(move_z), jump, sprint });
                }
                if let Some(u) = tail.use_item {
                    self.on_use_item(sid, u);
                }
                if let Some(req) = tail.stack_request {
                    self.handle_single_stack_request(sid, req);
                }
                for (action, bpos, face) in tail.block_actions {
                    self.on_block_action(sid, action, bpos, face);
                }
            }
            Err(e) => {
                if ceres_net::debug_enabled() {
                    eprintln!("[Debug] {sid}: could not read PlayerAuthInput tail: {e}");
                }
            }
        }
        Ok(())
    }

    fn read_tail(&self, sid: SessionId, r: &mut R) -> Res<protocol::AuthInputTail> {
        let legacy = self.players.get(&sid).is_some_and(|p| p.protocol == protocol::compat::PROTOCOL_2193);
        protocol::read_auth_input_tail(r, legacy)
    }

    /// An input whose position does not count. The game tells only once that a key was pressed or let
    /// go: without this, whoever stops sneaking during a teleport stays sneaking.
    fn keys_only(&mut self, sid: SessionId, r: &mut R) {
        if self.players.get(&sid).is_some_and(|p| p.state == State::Spawned)
            && let Ok(tail) = self.read_tail(sid, r)
        {
            self.apply_input_flags(sid, &tail);
        }
    }

    fn apply_input_flags(&mut self, sid: SessionId, tail: &protocol::AuthInputTail) {
        if tail.flags.is_empty() {
            return;
        }
        if tail.has_flag(input_flag::MISSED_SWING) {
            self.swing_arm(sid);
        }
        if tail.has_flag(input_flag::START_JUMPING) {
            let sprinting = self.players.get(&sid).is_some_and(|p| p.actor_state.sprinting);
            self.exhaust(sid, if sprinting { food::exhaustion::SPRINT_JUMP } else { food::exhaustion::JUMP });
            self.toggle_allowed(sid, "jump", true);
        }
        let may_fly = self.players.get(&sid).is_some_and(|p| p.can_fly());
        let wants_to_fly = tail.has_flag(input_flag::START_FLYING) && may_fly;
        if wants_to_fly && !self.toggle_allowed(sid, "fly", true) {
            // back to walking, on the player's screen too
            if let Some(p) = self.players.get_mut(&sid) {
                p.flying = false;
            }
            if let Some(pk) = self.players.get(&sid).map(|p| protocol::update_abilities(&self.abilities_of(p))) {
                self.players.get_mut(&sid).unwrap().out.push(pk);
            }
            return;
        }
        let was_flying = self.players.get(&sid).is_some_and(|p| p.flying);
        let Some(p) = self.players.get_mut(&sid) else { return };
        let old = p.actor_state;
        if tail.has_flag(input_flag::START_SNEAKING) {
            p.actor_state.sneaking = true;
        } else if tail.has_flag(input_flag::STOP_SNEAKING) {
            p.actor_state.sneaking = false;
        }
        if tail.has_flag(input_flag::START_SPRINTING) {
            p.actor_state.sprinting = true;
        } else if tail.has_flag(input_flag::STOP_SPRINTING) {
            p.actor_state.sprinting = false;
        }
        if tail.has_flag(input_flag::START_SWIMMING) {
            p.actor_state.swimming = true;
        } else if tail.has_flag(input_flag::STOP_SWIMMING) {
            p.actor_state.swimming = false;
        }
        if tail.has_flag(input_flag::START_GLIDING) {
            p.actor_state.gliding = true;
        } else if tail.has_flag(input_flag::STOP_GLIDING) {
            p.actor_state.gliding = false;
        }
        if tail.has_flag(input_flag::START_CRAWLING) {
            p.actor_state.crawling = true;
        } else if tail.has_flag(input_flag::STOP_CRAWLING) {
            p.actor_state.crawling = false;
        }
        if wants_to_fly {
            p.flying = true;
            p.fall_start_y = None;
        } else if tail.has_flag(input_flag::STOP_FLYING) {
            p.flying = false;
        }
        let (new, stopped_flying) = (p.actor_state, was_flying && !p.flying);
        if new != old {
            let (world, eid) = (p.world, p.entity_id);
            p.out.push(protocol::set_actor_data_change(eid, &old, &new, tail.tick));
            let pk = protocol::set_actor_data_change(eid, &old, &new, 0);
            self.broadcast(&pk, |other, q| other != sid && q.world == world);
        }
        if stopped_flying {
            self.toggle_allowed(sid, "fly", false);
        }
        for (action, a, b) in [
            ("sneak", old.sneaking, new.sneaking),
            ("sprint", old.sprinting, new.sprinting),
            ("swim", old.swimming, new.swimming),
            ("glide", old.gliding, new.gliding),
            ("crawl", old.crawling, new.crawling),
        ] {
            if a != b {
                self.toggle_allowed(sid, action, b);
            }
        }
    }

    pub(crate) fn on_animate(&mut self, sid: SessionId, r: &mut R) -> Res<()> {
        let (action, _eid) = protocol::read_animate(r)?;
        if action == 1 {
            self.swing_arm(sid);
        }
        Ok(())
    }

    pub(crate) fn on_emote(&mut self, sid: SessionId, r: &mut R) -> Res<()> {
        let (emote_id, ticks, flags) = protocol::read_emote(r)?;
        if emote_id.len() > 128 {
            return Ok(());
        }
        let Some(p) = self.players.get(&sid) else { return Ok(()) };
        let (world, eid) = (p.world, p.entity_id);
        let xuid = p.info.as_ref().map(|i| i.xuid.clone()).unwrap_or_default();
        // nothing to undo when refused: the player's own game already plays it
        if !self.plugins_allow(serde_json::json!({"event": "emote", "player": p.name, "emote": emote_id})) {
            return Ok(());
        }
        let pk = protocol::emote(eid, &emote_id, ticks, &xuid, "", flags | 1);
        self.broadcast(&pk, |other, q| other != sid && q.world == world);
        Ok(())
    }

    pub(crate) fn on_player_skin(&mut self, sid: SessionId, r: &mut R) -> Res<()> {
        let (skin_bytes, old_name, new_name) = protocol::read_player_skin(r)?;
        if skin_bytes.len() > 1024 * 1024 || old_name.len() > 64 || new_name.len() > 64 {
            return Ok(());
        }
        let Some(p) = self.players.get_mut(&sid) else { return Ok(()) };
        // every change is sent to everyone: at most one every 10 seconds
        if p.last_skin_change.is_some_and(|t| t.elapsed().as_secs() < 10) {
            return Ok(());
        }
        p.last_skin_change = Some(Instant::now());
        let name = p.name.clone();
        if !self.plugins_allow(serde_json::json!({"event": "skin", "player": name})) {
            // the player's own game goes back to the old one too
            if let Some(p) = self.players.get_mut(&sid) {
                if let Some(info) = &p.info {
                    let pk = protocol::player_skin(&info.uuid, &info.skin, "", "");
                    p.out.push(pk);
                }
            }
            return Ok(());
        }
        let Some(p) = self.players.get_mut(&sid) else { return Ok(()) };
        let Some(info) = p.info.as_mut() else { return Ok(()) };
        let uuid = info.uuid;
        if p.ext.own_skin.is_some() {
            // a plugin chose what they wear: the new one waits, and their game goes back to that
            p.ext.own_skin = Some(std::rc::Rc::new(skin_bytes));
            let pk = protocol::player_skin(&uuid, &info.skin, "", "");
            p.out.push(pk);
            return Ok(());
        }
        info.skin = std::rc::Rc::new(skin_bytes.clone());
        let pk = protocol::player_skin(&uuid, &skin_bytes, &old_name, &new_name);
        self.broadcast(&pk, |_, _| true);
        Ok(())
    }

    /// Changes what everybody sees the player wearing; None: their own skin again.
    pub(crate) fn wear_skin(&mut self, sid: SessionId, skin: Option<std::rc::Rc<Vec<u8>>>) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let Some(info) = p.info.as_mut() else { return };
        let new = match skin {
            Some(s) => {
                p.ext.own_skin.get_or_insert_with(|| info.skin.clone());
                s
            }
            None => match p.ext.own_skin.take() {
                Some(own) => own,
                None => return,
            },
        };
        info.skin = new;
        let pk = protocol::player_skin(&info.uuid, &info.skin, "", "");
        self.broadcast(&pk, |_, _| true);
    }

    pub(crate) fn on_text(&mut self, sid: SessionId, r: &mut R) -> Res<()> {
        let (ty, msg) = protocol::read_text(r)?;
        if ty != 1 {
            return Ok(());
        }
        let msg: String = msg.chars().filter(|c| !c.is_control()).take(512).collect();
        if msg.trim().is_empty() {
            return Ok(());
        }
        let Some((name, op)) = self.players.get(&sid).map(|p| (p.name.clone(), p.op)) else { return Ok(()) };
        if !self.plugins_allow(serde_json::json!({"event": "chat", "player": name, "message": msg})) {
            return Ok(());
        }
        println!("<{name}> {msg}");
        let display = if op { format!("§c[OP] §f{name}") } else { name };
        self.broadcast(&protocol::chat(&display, &msg), |_, _| true);
        Ok(())
    }
}
