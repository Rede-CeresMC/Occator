//! Chunk streaming, world daylight/weather ticking, survival/entity ticks and packet flushing.

use super::*;
use ceres_protocol::level_event;
use ceres_world::Weather;

/// Time of a tick that goes to reading chunks that came from the disk.
const POLL_BUDGET: Duration = Duration::from_millis(5);
const FORGET_EVERY: u64 = 20;
/// Time of a tick for showing moved previews faster than other chunks go, all players together.
const PREVIEW_TIME: Duration = Duration::from_millis(8);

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
            self.tell_world(wi, &protocol::set_time(t));
        }
        for wi in weather_cleared {
            self.tell_world(wi, &protocol::level_event(level_event::STOP_THUNDER, [0.0; 3], 0));
            self.tell_world(wi, &protocol::level_event(level_event::STOP_RAIN, [0.0; 3], 0));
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
        self.ticks += 1;
        self.save_some();
        if self.ticks % 20 == 0 {
            for b in self.gd.take_unknown_blocks() {
                println!("[Worlds] a map has a block no version knows: {b}");
            }
        }
        use crate::prof::time;
        time("tick: worlds", || self.tick_worlds());
        time("tick: opening worlds", || self.tick_opening_worlds());
        time("tick: players survival", || self.tick_players_survival());
        time("tick: furnaces", || self.tick_furnaces());
        time("tick: beacons", || self.tick_beacons());
        time("tick: backups", || self.tick_backups());
        time("tick: brewing", || self.tick_brewing());
        time("tick: items", || self.tick_items());
        time("tick: falling", || self.tick_falling());
        time("tick: xp orbs", || self.tick_xp_orbs());
        time("tick: mobs", || self.tick_mobs());
        time("tick: natural spawning", || self.natural_spawning());
        time("tick: liquids", || self.tick_liquids());
        time("tick: random ticks", || self.random_ticks());
        time("tick: projectiles", || self.tick_projectiles());
        time("tick: mob projectiles", || self.tick_mob_projectiles());
        time("tick: fishing", || self.tick_fishing());
        time("tick: spawners", || self.tick_spawners());
        time("tick: lightning", || self.tick_lightning());
        time("tick: maps", || self.tick_maps());
        time("tick: redstone", || self.tick_redstone());
        time("tick: spear charges", || self.tick_spear_charges());
        time("tick: fireworks", || self.tick_fireworks());
        time("tick: check sleep", || self.check_sleep());
        time("tick: hoppers", || self.tick_hoppers());
        time("tick: punch effects", || self.tick_punch_effects());
        time("tick: written blocks", || {
            self.tell_written();
            self.tell_tiles();
        });
        time("tick: menus", || self.tick_menus());
        time("tick: form images", || self.tick_form_images());
        time("tick: puppets", || self.tick_puppets());
        time("tick: previews", || self.tick_previews());
        time("tick: sight", || self.tick_sight());
        time("tick: walkers", || self.tick_walkers());
        time("tick: poll plugin reload", || self.poll_plugin_reload());
        time("tick: plugin tasks", || self.tick_plugin_tasks());

        time("tick: generated chunks", || self.take_generated());
        time("tick: send chunks", || self.send_chunks());
        time("tick: forget chunks", || self.forget_chunks());
        // (part of the time of whoever asked for them: a system or a packet)
        for w in &mut self.worlds.worlds {
            let (n, took) = std::mem::take(&mut w.at_once);
            if n > 0 {
                crate::prof::add("chunks nobody waited for", took);
            }
        }
    }

    fn take_generated(&mut self) {
        let start = Instant::now();
        for (i, w) in self.worlds.worlds.iter_mut().enumerate() {
            w.poll_chunks(&self.gd, POLL_BUDGET.saturating_sub(start.elapsed()));
            // springs start flowing (only the spring itself: its neighbours may not be loaded)
            for p in std::mem::take(&mut w.fluid_ticks) {
                self.liquid_queue.entry((i, p)).or_insert(self.ticks + 1);
            }
        }
    }

    fn send_chunks(&mut self) {
        let mut spare = PREVIEW_TIME;
        for p in self.players.values_mut().filter(|p| matches!(p.state, State::PreSpawn | State::Spawned)) {
            if p.queue.is_empty() && p.spawn_sent {
                continue;
            }
            // what a preview changes is already in memory and on the screen: a building of millions of blocks
            // moves in a fraction of a second, as long as it takes little of the tick
            let hurry = p.ext.preview_moved.then(Instant::now);
            let budget = if p.spawn_sent && hurry.is_none() { self.cfg.chunks_per_tick } else { self.cfg.chunks_per_tick * 4 };
            let world = &mut self.worlds.worlds[p.world];
            let (center, near) = (p.center.unwrap_or_default(), p.ext.sight.plants.unwrap_or(i32::MAX));
            // chunks the Java generator is still making wait in the queue, in order
            let mut waiting = Vec::new();
            let mut sent = 0;
            for _ in 0..p.queue.len() {
                // and not everything at once: what is asked for takes memory until it is sent
                if sent >= budget || waiting.len() >= budget * 4 {
                    break;
                }
                if sent >= self.cfg.chunks_per_tick && hurry.is_some_and(|began| began.elapsed() > spare) {
                    break;
                }
                let Some((x, z)) = p.queue.pop_front() else { break };
                if !world.chunk_ready(x, z, &self.gd) {
                    waiting.push((x, z));
                    continue;
                }
                sent += 1;
                let bare = near != i32::MAX && (x - center.0).pow(2) + (z - center.1).pow(2) > near * near;
                let batch = match &p.ext.preview {
                    Some(v) => world.chunk_batch_under(x, z, &self.gd, p.protocol, bare, |at, cells| v.lay(at, cells)),
                    None => None,
                };
                p.out.share(batch.unwrap_or_else(|| world.chunk_batch(x, z, &self.gd, p.protocol, bare)));
                p.sent.insert((x, z));
                // the chunk has what is really there, not the chest that waited for a menu
                p.ext.ready_chest.take_if(|c| c.in_chunk(x, z));
                if bare {
                    p.ext.bare.insert((x, z));
                } else {
                    p.ext.bare.remove(&(x, z));
                }
            }
            for c in waiting.into_iter().rev() {
                p.queue.push_front(c);
            }
            spare = spare.saturating_sub(hurry.map_or(Duration::ZERO, |began| began.elapsed()));
            p.ext.preview_moved &= !p.queue.is_empty();
            if p.queue.is_empty() && !p.spawn_sent {
                p.spawn_sent = true;
                p.out.push(protocol::play_status(play_status::PLAYER_SPAWN));
            }
        }
    }

    /// Drops the cached chunks nobody is near: each world once a second.
    fn forget_chunks(&mut self) {
        let turn = self.ticks;
        for (wi, w) in self.worlds.worlds.iter_mut().enumerate().filter(|(wi, _)| (*wi as u64 + turn) % FORGET_EVERY == 0) {
            // players by region, with regions wider than any view: a chunk looks at the nine around it
            let mut views: FastMap<(i32, i32), HashSet<(i32, i32, i32)>> = FastMap::default();
            for p in self.players.values().filter(|p| p.world == wi) {
                if let Some((x, z)) = p.center {
                    views.entry((x >> 6, z >> 6)).or_default().insert((x, z, p.radius + 2));
                }
            }
            w.evict_except(|x, z| {
                let around = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (i, j)));
                around
                    .filter_map(|(i, j)| views.get(&((x >> 6) + i, (z >> 6) + j)))
                    .flatten()
                    .any(|(cx, cz, r)| (x - cx).pow(2) + (z - cz).pow(2) <= r * r)
            });
        }
    }

    pub(crate) fn flush_players(&mut self) {
        self.relay_steps();
        let mut closing = Vec::new();
        let (lot, tick, guarding) = (self.lot, self.ticks, self.anticheat != anticheat::Mode::Off);
        self.lot += 1;
        for (sid, p) in self.players.iter_mut() {
            p.flush_sidebar();
            if p.state == State::Spawned {
                p.ext.guard.before_send(p.entity_id, lot, tick, guarding, &mut p.out);
            }
            if !p.out.is_empty() {
                if ceres_net::debug_enabled() && p.state != State::Spawned {
                    let ids: Vec<String> = p.out.packets().map(|pk| format!("0x{:02x}", R::new(pk).uvarint().unwrap_or(0))).collect();
                    println!("[Debug] {sid} -> {}", ids.join(" "));
                }
                let mail = p.mail(&self.gd);
                if let Some(ti) = self.owner.get(sid) {
                    self.transports[*ti].send(*sid, mail);
                }
            }
            if p.close.is_some() {
                closing.push(*sid);
            }
        }
        for t in self.transports.iter_mut() {
            t.flush();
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
