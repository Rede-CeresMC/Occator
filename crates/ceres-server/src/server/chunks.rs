//! Chunk streaming, world daylight/weather ticking, survival/entity ticks and packet flushing.

use super::*;
use ceres_protocol::level_event;
use ceres_world::Weather;

/// Changed chunks are written to disk every 5 seconds.
const SAVE_INTERVAL_TICKS: u64 = 100;

impl Server {
    /// Re-queues chunks when the player crosses a chunk border.
    pub(crate) fn update_view(&mut self, sid: SessionId) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        if p.radius <= 0 {
            return;
        }
        let c = ((p.pos[0].floor() as i32) >> 4, (p.pos[2].floor() as i32) >> 4);
        if p.center == Some(c) {
            return;
        }
        p.center = Some(c);
        let r = p.radius;
        // close enough to see the grass that was left out
        let near = p.ext.sight.plants.unwrap_or(i32::MAX);
        let (bare, sent) = (&mut p.ext.bare, &mut p.sent);
        bare.retain(|(x, z)| {
            let keep = near != i32::MAX && (x - c.0).pow(2) + (z - c.1).pow(2) > near * near;
            if !keep {
                sent.remove(&(*x, *z));
            }
            keep
        });
        p.sent.retain(|(x, z)| (x - c.0).pow(2) + (z - c.1).pow(2) <= (r + 1) * (r + 1));
        let mut want: Vec<(i32, i32)> = Vec::new();
        for dx in -r..=r {
            for dz in -r..=r {
                if dx * dx + dz * dz <= r * r && !p.sent.contains(&(c.0 + dx, c.1 + dz)) {
                    want.push((c.0 + dx, c.1 + dz));
                }
            }
        }
        want.sort_by_key(|(x, z)| (x - c.0).pow(2) + (z - c.1).pow(2));
        p.queue = want.into();
        p.out.push(protocol::network_chunk_publisher_update(
            [p.pos[0] as i32, p.pos[1] as i32, p.pos[2] as i32],
            (r * 16) as u32,
        ));
    }

    fn tick_worlds(&mut self) {
        let mut time_syncs: Vec<(usize, i32)> = Vec::new();
        let mut weather_cleared: Vec<usize> = Vec::new();

        let tick = self.ticks;
        for (wi, w) in self.worlds.worlds.iter_mut().enumerate() {
            w.now = tick;
            if w.do_daylight_cycle {
                w.time = w.time.wrapping_add(1);
                if self.ticks % 200 == 0 {
                    w.mark_level_dat_dirty();
                    time_syncs.push((wi, w.time as i32));
                }
            }
            if w.weather != Weather::Clear && w.weather_ticks > 0 {
                w.weather_ticks -= 1;
                if w.weather_ticks == 0 {
                    w.weather = Weather::Clear;
                    weather_cleared.push(wi);
                }
            }
        }

        for (wi, t) in time_syncs {
            self.broadcast(&protocol::set_time(t), |_, p| p.world == wi);
        }
        for wi in weather_cleared {
            self.broadcast(&protocol::level_event(level_event::STOP_THUNDER, [0.0; 3], 0), |_, p| p.world == wi);
            self.broadcast(&protocol::level_event(level_event::STOP_RAIN, [0.0; 3], 0), |_, p| p.world == wi);
        }
    }

    pub(crate) fn tick(&mut self) {
        self.retry_pending_logins();
        let stuck: Vec<SessionId> = self
            .players
            .iter()
            .filter(|(_, p)| p.state == State::AwaitHandshake && p.close.is_none())
            .filter(|(_, p)| p.handshake_since.is_some_and(|t| t.elapsed() > HANDSHAKE_TIMEOUT))
            .map(|(sid, _)| *sid)
            .collect();
        for sid in stuck {
            self.kick(sid, "§cTempo esgotado ao iniciar a conexão segura.");
        }
        let tick_start = Instant::now();
        self.ticks += 1;
        if self.ticks % SAVE_INTERVAL_TICKS == 0 {
            self.save_worlds();
        }
        if self.ticks % 20 == 0 {
            for b in self.gd.take_unknown_blocks() {
                println!("[Worlds] a map has a block no version knows: {b}");
            }
        }
        self.tick_worlds();
        self.tick_players_survival();
        self.tick_furnaces();
        self.tick_beacons();
        self.tick_backups();
        self.tick_brewing();
        self.tick_items();
        self.tick_falling();
        self.tick_xp_orbs();
        self.tick_mobs();
        self.natural_spawning();
        self.tick_liquids();
        self.random_ticks();
        self.tick_projectiles();
        self.tick_mob_projectiles();
        self.tick_fishing();
        self.tick_spawners();
        self.tick_lightning();
        self.tick_maps();
        self.tick_redstone();
        self.tick_spear_charges();
        self.tick_fireworks();
        self.check_sleep();
        self.tick_hoppers();
        self.tick_punch_effects();
        self.tick_menus();
        self.tick_puppets();
        self.tick_sight();
        self.tick_walkers();
        self.poll_plugin_reload();
        self.tick_plugin_tasks();

        // chunks the Java generators finished
        for (i, w) in self.worlds.worlds.iter_mut().enumerate() {
            w.poll_generated(&self.gd);
            // springs start flowing (only the spring itself: its neighbours may not be loaded)
            for p in std::mem::take(&mut w.fluid_ticks) {
                self.liquid_queue.entry((i, p)).or_insert(self.ticks + 1);
            }
        }
        let (tick, guarding) = (self.ticks, self.anticheat != anticheat::Mode::Off);
        let sids: Vec<SessionId> = self.players.keys().copied().collect();
        for sid in sids {
            let Some(p) = self.players.get_mut(&sid) else { continue };
            if p.state != State::PreSpawn && p.state != State::Spawned {
                continue;
            }
            // anything queued before the chunks must reach the client first (publisher update)
            if !p.out.is_empty() {
                if p.state == State::Spawned {
                    p.ext.guard.before_send(p.entity_id, tick, guarding, &mut p.out);
                }
                // packets are built for 1.26.60: rewrite the ones whose layout changed in the player's version
                protocol::compat::rewrite_all(p.protocol, &mut p.out, self.gd.client_blocks(p.protocol));
                let batch = protocol::encode_batch(&p.out, p.compression);
                p.out.clear();
                if let (Some(ti), Some(batch)) = (self.owner.get(&sid), p.seal(&batch)) {
                    self.transports[*ti].send(sid, &batch);
                }
            }
            let Some(p) = self.players.get_mut(&sid) else { continue };
            let budget = if p.spawn_sent { self.cfg.chunks_per_tick } else { self.cfg.chunks_per_tick * 4 };
            let world = &mut self.worlds.worlds[p.world];
            let (center, near) = (p.center.unwrap_or_default(), p.ext.sight.plants.unwrap_or(i32::MAX));
            let ti = self.owner.get(&sid).copied();
            // chunks the Java generator is still making wait in the queue, in order
            let mut waiting = Vec::new();
            let mut sent = 0;
            let mut looked = 0;
            let max_look = p.queue.len();
            while sent < budget && looked < max_look {
                looked += 1;
                let Some((x, z)) = p.queue.pop_front() else { break };
                if !world.chunk_ready(x, z, &self.gd) {
                    waiting.push((x, z));
                    continue;
                }
                sent += 1;
                let bare = near != i32::MAX && (x - center.0).pow(2) + (z - center.1).pow(2) > near * near;
                let batch = world.chunk_batch(x, z, &self.gd, p.protocol, bare);
                p.sent.insert((x, z));
                if bare {
                    p.ext.bare.insert((x, z));
                } else {
                    p.ext.bare.remove(&(x, z));
                }
                if let (Some(ti), Some(batch)) = (ti, p.seal(&batch)) {
                    self.transports[ti].send(sid, &batch);
                }
            }
            for c in waiting.into_iter().rev() {
                p.queue.push_front(c);
            }
            if p.queue.is_empty() && !p.spawn_sent {
                p.spawn_sent = true;
                p.out.push(protocol::play_status(play_status::PLAYER_SPAWN));
            }
        }
        // drop cached chunks nobody is near
        for (wi, w) in self.worlds.worlds.iter_mut().enumerate() {
            let views: Vec<((i32, i32), i32)> = self
                .players
                .values()
                .filter(|p| p.world == wi)
                .filter_map(|p| p.center.map(|c| (c, p.radius + 2)))
                .collect();
            w.evict_except(|x, z| views.iter().any(|((cx, cz), r)| (x - cx).pow(2) + (z - cz).pow(2) <= r * r));
        }

        let ms = tick_start.elapsed().as_secs_f32() * 1000.0;
        if self.tick_ms.len() >= 100 {
            self.tick_ms.pop_front();
        }
        self.tick_ms.push_back(ms);
        self.record_tick(tick_start, ms);
    }

    pub(crate) fn flush_players(&mut self) {
        let mut closing = Vec::new();
        let (tick, guarding) = (self.ticks, self.anticheat != anticheat::Mode::Off);
        for (sid, p) in self.players.iter_mut() {
            crate::prof::time(crate::prof::Stage::Sidebar, || p.flush_sidebar());
            if p.state == State::Spawned {
                p.ext.guard.before_send(p.entity_id, tick, guarding, &mut p.out);
            }
            if !p.out.is_empty() {
                if ceres_net::debug_enabled() && p.state != State::Spawned {
                    let ids: Vec<String> =
                        p.out.iter().map(|pk| format!("0x{:02x}", R::new(pk).uvarint().unwrap_or(0))).collect();
                    println!("[Debug] {sid} -> {}", ids.join(" "));
                }
                // packets are built for 1.26.60: rewrite the ones whose layout changed in the player's version
                protocol::compat::rewrite_all(p.protocol, &mut p.out, self.gd.client_blocks(p.protocol));
                let batch = crate::prof::time(crate::prof::Stage::Encode, || protocol::encode_batch(&p.out, p.compression));
                p.out.clear();
                if let (Some(ti), Some(batch)) = (self.owner.get(sid), p.seal(&batch)) {
                    crate::prof::time(crate::prof::Stage::Send, || self.transports[*ti].send(*sid, &batch));
                }
            }
            if p.close.is_some() {
                closing.push(*sid);
            }
        }
        for sid in closing {
            self.close_session(sid);
        }
    }

    /// Logins held until Mojang's keys are loaded: resumed when they arrive, refused after 15 s.
    fn retry_pending_logins(&mut self) {
        if self.pending_logins.is_empty() {
            return;
        }
        let ready = self.auth_keys.read().unwrap().is_some();
        let pending = std::mem::take(&mut self.pending_logins);
        for (sid, packet, since) in pending {
            if !self.players.contains_key(&sid) {
                continue;
            }
            if ready {
                if let Err(e) = self.handle_packet(sid, &packet) {
                    eprintln!("[Net] session {sid}: {e}");
                    self.kick(sid, "Pacote inválido");
                }
            } else if since.elapsed().as_secs() >= 15 {
                self.kick(sid, "§cNão foi possível verificar contas Xbox agora. Tente de novo em instantes.");
            } else {
                self.pending_logins.push((sid, packet, since));
            }
        }
    }
}
