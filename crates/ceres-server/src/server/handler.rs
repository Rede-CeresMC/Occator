//! Packet handling: login flow, moderation checks, resource packs, StartGame, input, equipment,
//! combat, signs and chat.

use super::*;
use base64::Engine;
use ceres_protocol::{InvTransaction, entity_use_action, window};

/// a connection with nothing from the game for this long gives its place to who comes back
const QUIET_SECONDS: u64 = 3;

impl Server {
    /// Sends ServerToClientHandshake (still in the clear) and switches the session to encryption.
    fn start_encryption(&mut self, sid: SessionId, cpk: &str) -> Res<()> {
        let (token, ciphers) = self.server_key.handshake(cpk)?;
        let p = self.players.get_mut(&sid).unwrap();
        // anything queued so far must go out before the switch, unencrypted
        let mut packets = std::mem::take(&mut p.out);
        packets.push(protocol::server_to_client_handshake(&token));
        protocol::compat::rewrite_all(p.protocol, &mut packets, self.gd.client_blocks(p.protocol));
        let batch = protocol::encode_batch(&packets, p.compression);
        p.ciphers = Some(ciphers);
        p.state = State::AwaitHandshake;
        p.handshake_since = Some(Instant::now());
        if let Some(t) = self.transport(sid) {
            t.send(sid, &batch);
        }
        Ok(())
    }

    /// Login accepted: LoginSuccess and the resource packs.
    fn login_success(&mut self, sid: SessionId) {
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
            // first packet of each kind (inventory transactions and sounds by subtype) -> server.log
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
            if p.seen_packets.len() < 300 && p.seen_packets.insert((pid, kind)) {
                crate::logfile::log(&format!("[Packets] {} sent 0x{pid:02x} (kind {kind}) for the first time", p.name));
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
                let settings = protocol::network_settings();
                let settings = protocol::compat::layout(proto, &settings).unwrap_or(settings);
                let batch = protocol::encode_batch(&[settings], false);
                if let Some(t) = self.transport(sid) {
                    t.send(sid, &batch);
                }
                let p = self.players.get_mut(&sid).unwrap();
                p.compression = true;
                p.protocol = proto;
                p.state = State::AwaitLogin;
            }
            (State::AwaitLogin, id::LOGIN) => {
                let _proto = r.u32_be()?;
                let blob_len = r.uvarint()? as usize;
                let mut blob = R::new(r.take(blob_len)?);
                let auth_len = blob.u32_le()? as usize;
                let auth_json = blob.take(auth_len)?;
                let cd_len = blob.u32_le()? as usize;
                let client_data = blob.take(cd_len)?;
                let cd = jwt_payload(client_data).unwrap_or_default();
                let (chain_name, mut xuid, identity_uuid) = extract_auth_claims(auth_json);
                let mut name = chain_name
                    .or_else(|| cd["ThirdPartyName"].as_str().filter(|s| !s.is_empty()).map(str::to_string))
                    .unwrap_or_else(|| format!("Player{sid}"));

                // Xbox Live verification: the token's gamertag and XUID replace whatever the client claims
                let keys = self.auth_keys.read().unwrap().clone();
                // A proxy of ours checked the account and says whose it is (WaterdogPE, use_login_extras)
                let from = self.players[&sid].addr.ip().to_canonical();
                let proxied = self.cfg.proxies.contains(&from).then(|| proxy_word(&cd)).flatten();
                if keys.is_none() && self.cfg.xbox_auth && proxied.is_none() {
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
                let mut result = crate::auth::verify_login(auth_json, client_data, keys.as_deref());
                // NetherNet: the login must come from the key that signed the connection's offer
                if let (Ok(v), Some(bound)) = (&result, &self.players[&sid].transport_key) {
                    if v.cpk != *bound {
                        result = Err("login identity does not match the connection's identity".into());
                    }
                }
                let mut cpk = None;
                let verified = match result {
                    _ if proxied.is_some() => {
                        let (id, address) = proxied.unwrap();
                        xuid = id;
                        let p = self.players.get_mut(&sid).unwrap();
                        p.ext.proxied = true;
                        if let Some(address) = address {
                            p.addr.set_ip(address); // bans and plugins see the player's, not the proxy's
                        }
                        true
                    }
                    Ok(v) => {
                        name = v.gamertag;
                        xuid = v.xuid;
                        cpk = Some(v.cpk);
                        true
                    }
                    Err(e) => {
                        if self.cfg.xbox_auth {
                            println!("[Auth] refused login from {} ({name}): {e}", self.players[&sid].addr);
                            self.kick(sid, &format!("§cFalha ao verificar sua conta Xbox: {e}"));
                            return Ok(());
                        }
                        if ceres_net::debug_enabled() {
                            println!("[Auth] unverified login ({name}): {e}");
                        }
                        false
                    }
                };

                // operators need a verified account (or allow-unverified-ops for local tests)
                let is_op =
                    (verified || self.cfg.allow_unverified_ops) && self.ops.contains(&name.to_ascii_lowercase());
                let ip = self.players[&sid].addr.ip();
                if let Err(reason) = self.moderation.check_login(&name, ip, self.cfg.white_list, is_op) {
                    self.kick(sid, &reason);
                    return Ok(());
                }
                let ev = serde_json::json!({
                    "event": "login", "player": name, "xuid": xuid, "verified": verified, "address": ip.to_string(), "op": is_op,
                    "device": sight::Device::read(&cd).to_json(),
                });
                let answer = self.plugins_ask(ev);
                let refused = match &answer {
                    None => Some("§cVocê não pode entrar agora."),
                    Some(set) => set.get("reason").and_then(|r| r.as_str()),
                };
                if let Some(reason) = refused {
                    let reason = reason.to_string();
                    println!("[Game] a plugin refused {name}: {reason}");
                    self.kick(sid, &reason);
                    return Ok(());
                }
                let sight = answer.as_ref().and_then(|a| a.get("sight")).cloned().unwrap_or_default();
                // The same name is online. The same account (verified) takes its place, and so does
                // anyone when that connection went quiet: a game that crashed comes back at once
                // instead of waiting for the timeout. Otherwise the one who is playing stays, or
                // anybody could push others out.
                let same_name = |(o, q): (&SessionId, &Player)| (*o != sid && q.name.eq_ignore_ascii_case(&name)).then_some(*o);
                if let Some(old) = self.players.iter().find_map(same_name) {
                    let q = &self.players[&old];
                    let same_account = verified && !xuid.is_empty() && q.info.as_ref().is_some_and(|i| i.xuid == xuid);
                    let quiet = self.started_at.elapsed().as_secs().saturating_sub(q.pkt_sec) >= QUIET_SECONDS;
                    if !same_account && !quiet {
                        self.kick(sid, "§cJá existe um jogador com esse nome online.");
                        return Ok(());
                    }
                    self.kick(old, "§cSua conta entrou por outra conexão.");
                    self.flush_players(); // sends the reason, saves the player and closes
                }
                let online = self.players.values().filter(|q| q.state == State::Spawned).count();
                if online >= self.cfg.max_players && !is_op {
                    self.kick(sid, "§cO servidor está cheio!");
                    return Ok(());
                }

                let p = self.players.get_mut(&sid).unwrap();
                p.op = is_op;
                p.name = name;
                p.ext.device = sight::Device::read(&cd);
                for (k, v) in sight.as_object().into_iter().flatten() {
                    p.ext.sight.set(k, v);
                }
                p.entity_id = self.next_entity_id;
                self.next_entity_id += 1;
                let uuid =
                    identity_uuid.map(|u| skin::uuid_wire(&u)).unwrap_or_else(|| skin::wire(skin::random_uuid()));
                p.info = Some(PlayerInfo {
                    uuid,
                    entity_id: p.entity_id,
                    name: p.name.clone(),
                    xuid,
                    device_id: cd["DeviceId"].as_str().unwrap_or("").to_string(),
                    build_platform: cd["DeviceOS"].as_i64().unwrap_or(0) as i32,
                    skin: std::rc::Rc::new(skin::encode(&cd)),
                });
                println!("[Game] {} is logging in from {}", p.name, p.addr);
                // RakNet only: NetherNet is already encrypted by DTLS and the client does not
                // encrypt on top of it (it answers the handshake in the clear); there the key is
                // proven by the identity bound to the connection (transport_key, checked above)
                let raknet = self.transport(sid).is_some_and(|t| t.name() == "RakNet");
                match cpk.filter(|_| self.cfg.encryption && raknet) {
                    // prove the player holds the token's key before letting them in
                    Some(cpk) => self.start_encryption(sid, &cpk)?,
                    None => self.login_success(sid),
                }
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
                    3 => self.start_game(sid), // completed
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
                println!("[Game] {} spawned in \"{}\"", p.name, self.worlds.worlds[p.world].folder);
                self.on_spawned(sid);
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
                let line = protocol::read_command_request(&mut r)?;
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
                        InvTransaction::UseOnEntity { target_eid, action, hotbar_slot } => {
                            if (0..9).contains(&hotbar_slot) {
                                if let Some(p) = self.players.get_mut(&sid) {
                                    p.inventory.held_slot = hotbar_slot as u8;
                                }
                            }
                            // the 2225 client sends hits on a player as ITEM_INTERACT (ATTACK is kept for
                            // other clients); on itself ITEM_INTERACT is just using the held item
                            let me = self.players.get(&sid).map(|p| p.entity_id);
                            if self.click_puppet(sid, target_eid, action == entity_use_action::ATTACK) {
                                return Ok(());
                            }
                            if action != entity_use_action::INTERACT && self.return_fireball(sid, target_eid) {
                                return Ok(());
                            }
                            if action == entity_use_action::INTERACT {
                                self.interact_mob(sid, target_eid);
                            }
                            if action == entity_use_action::ATTACK
                                || (action == entity_use_action::ITEM_INTERACT && Some(target_eid) != me)
                            {
                                self.on_attack_entity(sid, target_eid);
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
                eprintln!(
                    "[Game] {} reports a bad packet 0x{packet:02x} (type {ty}, severity {severity}): {msg:?}",
                    p.name
                );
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
        let dimension = self.worlds.worlds[p_world].bedrock_dimension();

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
            world_name: &self.cfg.motd,
            software: &self.software,
            block_definitions: &self.gd.block_definitions,
            block_definition_count: self.gd.block_definition_count,
            mods: !ceres_world::mods::get().names.is_empty(),
            pvp: self.cfg.pvp,
            dimension: dimension as i32,
        }));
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

/// The XUID and address a proxy wrote in the client data of the login.
fn proxy_word(cd: &serde_json::Value) -> Option<(String, Option<std::net::IpAddr>)> {
    let xuid = cd["Waterdog_XUID"].as_str().filter(|x| (1..=20).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit()))?;
    Some((xuid.to_string(), cd["Waterdog_IP"].as_str().and_then(|a| a.parse().ok())))
}

/// Extracts `(displayName, XUID, identityUUID)` from the Xbox/OpenID login auth JSON if present.
fn extract_auth_claims(auth_json: &[u8]) -> (Option<String>, String, Option<String>) {
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(auth_json) else {
        return (None, String::new(), None);
    };
    // Modern Token (1.21.50+) or legacy Certificate chain
    if let Some(tok) = v["Token"].as_str().filter(|t| !t.is_empty()) {
        if let Some(claims) = jwt_payload(tok.as_bytes()) {
            let name = claims["xname"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
            let xuid = claims["xid"].as_str().unwrap_or("").to_string();
            return (name, xuid, None);
        }
    }
    if let Some(cert_str) = v["Certificate"].as_str() {
        if let Ok(cert) = serde_json::from_str::<serde_json::Value>(cert_str) {
            if let Some(chain) = cert["chain"].as_array() {
                for link in chain {
                    if let Some(s) = link.as_str() {
                        if let Some(p) = jwt_payload(s.as_bytes()) {
                            let extra = &p["extraData"];
                            if extra.is_object() {
                                let name = extra["displayName"].as_str().filter(|n| !n.is_empty()).map(str::to_string);
                                let xuid = extra["XUID"].as_str().unwrap_or("").to_string();
                                let id = extra["identity"].as_str().filter(|u| !u.is_empty()).map(str::to_string);
                                return (name, xuid, id);
                            }
                        }
                    }
                }
            }
        }
    }
    (None, String::new(), None)
}
