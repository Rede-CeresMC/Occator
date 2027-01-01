//! Packet handling: login flow, moderation checks, resource packs, StartGame, input, equipment,
//! combat, signs and chat.

use super::*;
use base64::Engine;
use ceres_protocol::{InvTransaction, entity_use_action, window};

impl Server {
    /// Sends ServerToClientHandshake (still in the clear) and switches the session to encryption.
    pub(super) fn start_encryption(&mut self, sid: SessionId, token: &str, ciphers: crate::crypto::Ciphers) {
        let p = self.players.get_mut(&sid).unwrap();
        // it and anything queued so far go out before the switch, unencrypted
        p.out.push(protocol::server_to_client_handshake(token));
        let mail = p.mail(&self.gd);
        p.ciphers = Some(ciphers);
        p.state = State::AwaitHandshake;
        p.handshake_since = Some(Instant::now());
        if let Some(t) = self.transport(sid) {
            t.send(sid, mail);
        }
    }

    /// Login accepted: LoginSuccess and the resource packs.
    pub(super) fn login_success(&mut self, sid: SessionId) {
        let entries = self.pack_entries();
        let pk = protocol::resource_packs_info(&entries, self.cfg.force_resource_packs && !self.packs.is_empty());
        let Some(p) = self.players.get_mut(&sid) else { return };
        p.out.push(protocol::play_status(play_status::LOGIN_SUCCESS));
        p.state = State::ResourcePacks;
        p.out.push(pk);
    }

    pub(crate) fn handle_packet(&mut self, sid: SessionId, buf: &[u8]) -> Res<()> {
        let mut r = R::new(buf);
        let pid = r.uvarint()? & 0x3ff;
        if self.players.get(&sid).is_some_and(|p| p.state == State::Spawned) && !self.packet_allowed(sid, pid, &buf[buf.len() - r.remaining()..]) {
            return Ok(());
        }
        let Some(p) = self.players.get_mut(&sid) else { return Ok(()) };
        if p.state == State::Spawned && pid != id::PLAYER_AUTH_INPUT {
            // the first of each kind that any client sends (inventory transactions and sounds by subtype) -> server.log
            let mut sub = R::new(&buf[buf.len() - r.remaining()..]);
            let kind = match pid {
                0x1e => sub.varint().ok().and_then(|req| {
                    if req != 0 { return None; }
                    if sub.bool().ok()? { return None; }
                    sub.uvarint().ok()
                }).unwrap_or(999),
                0x7b => sub.uvarint().unwrap_or(999),
                _ => 0,
            };
            if self.seen_packets.len() < 1000 && self.seen_packets.insert((p.protocol, pid, kind)) {
                crate::logfile::log(&format!("[Packets] 0x{pid:02x} (kind {kind}) for the first time, from {} (protocol {})", p.name, p.protocol));
            }
        }
        if ceres_net::debug_enabled() && pid != id::PLAYER_AUTH_INPUT {
            println!("[Debug] {sid} <- 0x{pid:02x} ({} bytes) in {:?}", buf.len(), p.state);
        }
        match (p.state, pid) {
            (State::AwaitNetworkSettings, id::REQUEST_NETWORK_SETTINGS) => {
                let proto = r.u32_be()?;
                if !protocol::compat::supported(proto) {
                    println!("[Net] {} uses protocol {proto}, we speak {} ({}..={})", p.addr, protocol::compat::VERSIONS, protocol::compat::OLDEST, protocol::compat::NEWEST);
                    let status = if proto < protocol::compat::OLDEST {
                        play_status::LOGIN_FAILED_CLIENT
                    } else {
                        play_status::LOGIN_FAILED_SERVER
                    };
                    p.out.push(protocol::play_status(status));
                    p.close = Some("Versão incompatível do Minecraft".into());
                    return Ok(());
                }
                // NetworkSettings itself goes out uncompressed; everything after is compressed
                p.protocol = proto;
                p.out.push(protocol::network_settings());
                let mail = p.mail(&self.gd);
                if let Some(t) = self.transport(sid) {
                    t.send(sid, mail);
                }
                let p = self.players.get_mut(&sid).unwrap();
                p.compression = true;
                p.state = State::AwaitLogin;
            }
            (State::AwaitLogin, id::LOGIN) => {
                let _proto = r.u32_be()?;
                let blob_len = r.uvarint()? as usize;
                let blob = r.take(blob_len)?;
                // A proxy of ours checked the account and says whose it is (WaterdogPE, use_login_extras)
                let from_proxy = self.cfg.proxies.contains(&p.addr.ip().to_canonical());
                let keys = self.auth_keys.read().unwrap().clone();
                if keys.is_none() && self.cfg.xbox_auth && !from_proxy {
                    // Mojang's keys are still downloading (server just started): hold the login
                    // one held login per session, and a bounded queue overall
                    self.pending_logins.retain(|(other, _, _)| *other != sid);
                    if self.pending_logins.len() >= 64 || buf.len() > 2 * 1024 * 1024 {
                        self.kick(sid, "§cServidor iniciando, tente de novo em instantes.");
                        return Ok(());
                    }
                    self.pending_logins.push((sid, buf.to_vec(), Instant::now()));
                    return Ok(());
                }
                // RakNet only: NetherNet is already encrypted by DTLS and the client does not
                // encrypt on top of it (it answers the handshake in the clear); there the key is
                // proven by the identity bound to the connection (transport_key)
                let raknet = self.transport(sid).is_some_and(|t| t.name() == "RakNet");
                let p = self.players.get_mut(&sid).unwrap();
                p.state = State::CheckingLogin;
                self.logins.check(login::Login {
                    sid,
                    blob: blob.to_vec(),
                    keys,
                    from_proxy,
                    transport_key: p.transport_key.clone(),
                    encrypt: raknet && self.cfg.encryption,
                    encrypt_unverified: self.cfg.encrypt_unverified,
                });
            }
            (State::AwaitHandshake, id::CLIENT_TO_SERVER_HANDSHAKE) => {
                // the batch decrypted with a valid checksum: the client derived the same key
                p.handshake_since = None;
                self.login_success(sid);
            }
            (State::ResourcePacks, id::RESOURCE_PACK_CLIENT_RESPONSE) => {
                let (status, ids) = protocol::read_resource_pack_response(&mut r)?;
                match status {
                    1 => self.send_pack_infos(sid, &ids)?, // download these
                    2 => {
                        // have all packs: the stack to apply
                        let entries = self.pack_entries();
                        let pk = protocol::resource_pack_stack(&entries, self.cfg.force_resource_packs && !self.packs.is_empty(), !ceres_world::mods::get().names.is_empty());
                        self.players.get_mut(&sid).unwrap().out.push(pk);
                    }
                    3 => {
                        let start = Instant::now();
                        self.start_game(sid); // completed
                        self.entered_for(start.elapsed());
                    }
                    0 if self.cfg.force_resource_packs && !self.packs.is_empty() => {
                        self.kick(sid, "§cVocê precisa aceitar os pacotes de recursos para entrar.")
                    }
                    0 => {
                        let pk = protocol::resource_pack_stack(&[], false, !ceres_world::mods::get().names.is_empty());
                        self.players.get_mut(&sid).unwrap().out.push(pk);
                    }
                    _ => {}
                }
            }
            (State::ResourcePacks, 0x54) => {
                let (id, index) = protocol::read_resource_pack_chunk_request(&mut r)?;
                self.send_pack_chunk(sid, &id, index)?;
            }
            (State::PreSpawn | State::Spawned, id::REQUEST_CHUNK_RADIUS) => {
                let requested = r.varint()?;
                p.asked_radius = requested.clamp(2, 96);
                self.fit_radius(sid, true);
            }
            (State::PreSpawn, id::SET_LOCAL_PLAYER_AS_INITIALIZED) => {
                p.state = State::Spawned;
                crate::logfile::log(&format!("[Game] {} spawned in \"{}\"", p.name, self.worlds.worlds[p.world].folder));
                let start = Instant::now();
                self.on_spawned(sid);
                self.entered_for(start.elapsed());
                self.update_status();
            }
            (State::PreSpawn | State::Spawned, id::PLAYER_AUTH_INPUT) => self.on_input(sid, &mut r)?,
            (State::Spawned, protocol::mp::TEXT) => self.on_text(sid, &mut r)?,
            (State::PreSpawn | State::Spawned, protocol::ITEM_STACK_REQUEST) => {
                self.on_item_stack_request(sid, &mut r)?
            }
            (State::Spawned, protocol::MOB_EQUIPMENT) => self.on_mob_equipment(sid, &mut r)?,
            (State::Spawned, protocol::BLOCK_PICK_REQUEST) => self.on_block_pick(sid, &mut r)?,
            (State::Spawned, protocol::BLOCK_ACTOR_DATA) => self.on_block_actor_data(sid, &mut r)?,
            (State::Spawned, protocol::mp::ANIMATE) => self.on_animate(sid, &mut r)?,
            (State::Spawned, 0x61) => self.on_book_edit(sid, &mut r)?, // BookEdit
            (State::Spawned, 0x7d) => self.on_lectern_update(sid, &mut r)?, // LecternUpdate
            (State::Spawned, protocol::mp::EMOTE) => self.on_emote(sid, &mut r)?,
            (State::Spawned, 0xb1) => {
                // ScriptMessage: the proxy talks to the server through the player's connection ("ceres:*")
                let channel = r.string()?;
                let value = r.string()?;
                // only from the proxy: a player who is not behind it could say anything
                if !self.players[&sid].ext.proxied {
                } else if channel == "ceres:ping" {
                    // here only the way to the proxy is measured
                    let ping = value.parse::<u32>().ok().filter(|v| *v < 100_000);
                    self.players.get_mut(&sid).unwrap().ext.proxy_ping = ping;
                } else if channel.starts_with("ceres:") && value.len() <= 4096 {
                    // per player (what the proxy knows about this player, e.g. "ceres:beta") and per server
                    if let Some(p) = self.players.get_mut(&sid) {
                        if p.proxy_values.len() < 32 || p.proxy_values.contains_key(&channel) {
                            p.proxy_values.insert(channel.clone(), value.clone());
                        }
                    }
                    if self.proxy_values.len() < 64 || self.proxy_values.contains_key(&channel) {
                        self.proxy_values.insert(channel, value);
                    }
                }
            }
            (State::Spawned, protocol::mp::PLAYER_SKIN) => {
                // 1.26.50/52 keeps the PlayFab id inside the skin: read it in the 1.26.60 layout
                let old = self.players.get(&sid).is_some_and(|p| p.protocol == protocol::compat::PROTOCOL_2193);
                match old.then(|| protocol::compat::player_skin_from_2193(buf)).flatten() {
                    Some(fixed) => {
                        let mut r2 = R::new(&fixed);
                        r2.uvarint()?;
                        self.on_player_skin(sid, &mut r2)?
                    }
                    None => self.on_player_skin(sid, &mut r)?,
                }
            }
            (State::Spawned, protocol::mp::RESPAWN) => self.on_respawn(sid, &mut r)?,
            (State::Spawned, protocol::COMMAND_REQUEST) => {
                // a line break or an escape code in it would forge lines of the log and of the console
                let line = protocol::read_command_request(&mut r)?.replace(char::is_control, " ");
                if self.typed_too_many(sid) {
                    return Ok(());
                }
                self.run_command(commands::Sender::Player(sid), &line);
            }
            (State::Spawned, protocol::INTERACT) => {
                let action = r.u8()?;
                let target = r.uvarlong()? as i64;
                if action == protocol::INTERACT_OPEN_INVENTORY && target == p.entity_id {
                    p.out.push(protocol::open_own_inventory(p.entity_id));
                }
                if action == 3 {
                    self.dismount(sid); // StopRiding
                }
            }
            (State::Spawned, sleep::PLAYER_ACTION) => self.on_player_action(sid, &mut r)?,
            (State::Spawned, anticheat::LATENCY) => {
                let value = r.f64_le()?.to_bits();
                p.ext.guard.on_answer(value);
            }
            (State::Spawned, 0x44) => {
                // MapInfoRequest: map id (the pixels the client lists are not needed)
                let id = r.varlong()?;
                self.on_map_request(sid, id);
            }
            (State::Spawned, 0x65) => {
                let (id, data) = protocol::read_modal_form_response(&mut r)?;
                self.on_form_response(sid, id, data);
            }
            (State::Spawned, protocol::CONTAINER_CLOSE) => {
                let (win, ty) = (r.u8()?, r.u8()?);
                if self.on_menu_window_closed(sid, win) {
                    if let Some(p) = self.players.get_mut(&sid) {
                        p.out.push(protocol::container_close(win, ty, false));
                    }
                    return Ok(());
                }
                let Some(p) = self.players.get_mut(&sid) else { return Ok(()) };
                let block_window = p.inventory.container.as_ref().is_some_and(|c| c.window == win);
                p.out.push(protocol::container_close(win, ty, false));
                if block_window {
                    self.close_container(sid, false);
                } else {
                    self.return_craft_grid(sid);
                }
            }
            (State::Spawned, protocol::INVENTORY_TRANSACTION) => {
                let hand_slot = self.players.get(&sid).is_none_or(|p| p.protocol >= protocol::PROTOCOL);
                if let Some(tx) = protocol::read_inventory_transaction(&mut r, hand_slot)? {
                    match tx {
                        InvTransaction::UseItem(u) => self.on_use_item(sid, u),
                        InvTransaction::Release => self.on_release_item(sid),
                        InvTransaction::Drop { slot, count, expected } => {
                            let locked = self.players.get(&sid).is_some_and(|p| {
                                let it = p.inventory.main.get(slot as usize);
                                p.ext.lock_inventory || (p.gamemode != 1 && it.is_some_and(|it| plugins::lock_of(it) != 0))
                            });
                            if locked || !self.item_drop_allowed(sid, expected.id) {
                                self.sync_full_inventory(sid);
                                return Ok(());
                            }
                            let drop_opt = self.players.get_mut(&sid).and_then(|p| {
                                let cur = p.inventory.main.get(slot as usize)?;
                                if cur.id != expected.id || cur.count < count {
                                    return None;
                                }
                                let mut dropped = cur.clone();
                                dropped.count = count;
                                dropped.stack_id = 0;
                                let rem = p.inventory.consume_slot(slot, count)?;
                                p.out.push(protocol::inventory_slot(window::INVENTORY as u32, slot as u32, &rem));
                                Some(dropped)
                            });
                            match drop_opt {
                                Some(dropped) => {
                                    self.broadcast_equipment(sid);
                                    self.drop_from_player(sid, dropped);
                                }
                                None => self.sync_full_inventory(sid),
                            }
                        }
                        InvTransaction::UseOnEntity { target_eid, action, hotbar_slot, player_pos, click_pos, .. } => {
                            if (0..9).contains(&hotbar_slot) {
                                if let Some(p) = self.players.get_mut(&sid) {
                                    p.inventory.held_slot = hotbar_slot as u8;
                                }
                            }
                            let me = self.players.get(&sid).map(|p| p.entity_id);
                            // using an item on someone else is a click too, with or without a swing
                            if action == entity_use_action::ITEM_INTERACT && Some(target_eid) != me {
                                let tick = self.ticks;
                                if let Some(p) = self.players.get_mut(&sid) {
                                    p.count_click(tick);
                                }
                            }
                            if self.click_puppet(sid, target_eid, action == entity_use_action::ATTACK) {
                                return Ok(());
                            }
                            if action != entity_use_action::INTERACT && self.return_fireball(sid, target_eid) {
                                return Ok(());
                            }
                            if action == entity_use_action::INTERACT {
                                self.interact_mob(sid, target_eid);
                            }
                            if action == entity_use_action::ATTACK && Some(target_eid) != me {
                                self.on_attack_entity(sid, target_eid, player_pos, click_pos);
                            }
                        }
                        InvTransaction::Mismatch => self.sync_full_inventory(sid),
                    }
                }
            }
            (_, id::CLIENT_CACHE_STATUS) => {}
            (_, 0x9c) => {
                // PacketViolationWarning: the client rejected something we sent
                let (ty, severity, packet) = (r.varint()?, r.varint()?, r.varint()?);
                let msg = r.string()?;
                // a few tell the whole story; a broken client would fill the log
                if p.ext.complaints < 5 {
                    p.ext.complaints += 1;
                    eprintln!(
                        "[Game] {} reports a bad packet 0x{packet:02x} (type {ty}, severity {severity}): {msg:?}",
                        p.name
                    );
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(crate) fn start_game(&mut self, sid: SessionId) {
        self.load_player_state(sid);
        let Some(p_world) = self.players.get(&sid).map(|p| p.world) else { return };
        let spawn = self.worlds.worlds[p_world].safe_spawn(&self.gd);
        let time = self.worlds.worlds[p_world].time as i32;
        let daylight = self.worlds.worlds[p_world].do_daylight_cycle;
        let dimension = self.worlds.worlds[p_world].bedrock_dimension();
        let void = self.worlds.worlds[p_world].void_world;

        let nametag = self.nametag_of(&self.players[&sid]);
        let p = self.players.get_mut(&sid).unwrap();
        p.pos = [spawn[0] as f32 + 0.5, spawn[1] as f32 + 1.62, spawn[2] as f32 + 0.5];
        p.out.push(self.gd.jigsaw_structures.clone());
        p.out.push(self.gd.voxel_shapes.clone());
        p.out.push(protocol::start_game(&protocol::StartGame {
            entity_id: p.entity_id,
            gamemode: p.gamemode,
            position: p.pos,
            pitch: 0.0,
            yaw: 0.0,
            spawn,
            difficulty: self.cfg.difficulty,
            time,
            daylight,
            world_name: &self.cfg.motd,
            software: &self.software,
            block_definitions: &self.gd.block_definitions,
            block_definition_count: self.gd.block_definition_count,
            mods: !ceres_world::mods::get().names.is_empty(),
            pvp: self.cfg.pvp,
            dimension: dimension as i32,
            generator: if void { ceres_world::world::GENERATOR_VOID } else { 1 },
            crawling: self.cfg.crawling,
        }));
        // with the sun standing still, the game forgets the time above and shows a sunrise
        p.out.push(protocol::set_time(time));
        p.dimension = dimension;
        // taller nether and end, for worlds made by the Java generator (Incendium, Nullscape)
        p.out.push(protocol::dimension_data(&ceres_world::DIMENSION_HEIGHTS));
        p.out.push(self.gd.item_registry.clone());
        p.out.push(self.gd.actor_identifiers.clone());
        p.out.push(self.gd.biome_definitions.clone());
        p.out.push(self.gd.creative_content.clone());
        let pk = p.vitals_with_movement();
        p.out.push(pk);
        p.out.push(protocol::set_actor_data_state(p.entity_id, &nametag, &p.actor_state));
        p.state = State::PreSpawn;
        self.sync_recipes(sid);
        self.sync_full_inventory(sid);
        self.send_pre_spawn_players(sid);
        self.send_available_commands(sid);
        let p = self.players.get_mut(&sid).unwrap();
        p.asked_radius = 8;
        self.fit_radius(sid, true);
    }
}

pub(crate) fn jwt_payload(token: &[u8]) -> Option<serde_json::Value> {
    let s = std::str::from_utf8(token).ok()?;
    let part = s.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(part.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&bytes).ok()
}
