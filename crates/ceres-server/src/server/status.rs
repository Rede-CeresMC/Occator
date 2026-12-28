//! What the panel and the simple console show about the server, made once a second and only while one
//! of them is on.

use super::commands::strip_colors;
use super::*;
use crate::console::{Commands, EventRow, PlayerRow, PluginRow, Snapshot, WorldRow};
use crate::lang::tr;
use ceres_net::LinkStats;

/// the seconds the Plugins tab looks at
const SECONDS: usize = 60;

fn device(os: i64) -> &'static str {
    match os {
        1 => "Android",
        2 => "iPhone/iPad",
        3 => "Mac",
        4 => "Amazon",
        7 | 8 => "Windows",
        11 => "PlayStation",
        12 => "Switch",
        13 => "Xbox",
        15 => "Linux",
        _ => "?",
    }
}

fn mode(gamemode: i32) -> String {
    match gamemode {
        0 => tr!("Sobrevivência", "Survival"),
        1 => tr!("Criativo", "Creative"),
        2 => tr!("Aventura", "Adventure"),
        _ => tr!("Espectador", "Spectator"),
    }
}

impl Server {
    pub(crate) fn show_status(&mut self, links: &[(SessionId, LinkStats)]) {
        let up = self.started_at.elapsed();
        let second = up.as_secs();
        if self.commands.list.is_empty() || second.is_multiple_of(5) {
            let (list, enums) = self.command_list();
            self.commands = std::sync::Arc::new(Commands { list, enums });
            // this one looks at every chunk
            self.world_mb = self.worlds.worlds.iter().map(|w| w.memory()).map(|(blocks, ready)| (blocks + ready) as f32 / (1 << 20) as f32).collect();
        }
        let (tps, tick, worst, history, cpu, memory, (kb_in, kb_out)) = self.metrics.brief(up.as_secs_f32());

        let pings: HashMap<SessionId, f32> = links.iter().filter(|(_, l)| l.ping_ms > 0.0).map(|(s, l)| (*s, l.ping_ms)).collect();
        let mut players: Vec<PlayerRow> = self
            .players
            .iter()
            .filter(|(_, p)| p.state == State::Spawned)
            .map(|(sid, p)| PlayerRow {
                name: p.name.clone(),
                ping: pings.get(sid).copied().or(p.ext.guard.ping),
                device: device(p.ext.device.os),
                world: self.worlds.worlds[p.world].folder.clone(),
                mode: mode(p.gamemode),
                op: p.op,
                minutes: p.ext.since.elapsed().as_secs() / 60,
            })
            .collect();
        players.sort_by_cached_key(|p| p.name.to_lowercase());

        let mut worlds: Vec<WorldRow> = self
            .worlds
            .worlds
            .iter()
            .enumerate()
            .filter(|(_, w)| w.is_open())
            .map(|(i, w)| WorldRow {
                folder: w.folder.clone(),
                open: true,
                default: i == self.worlds.default,
                players: self.players.values().filter(|p| p.world == i && p.state == State::Spawned).count(),
                chunks: w.loaded_chunk_count(),
                mb: self.world_mb.get(i).copied().unwrap_or_default(),
            })
            .collect();
        worlds.sort_by_cached_key(|w| (!w.default, w.folder.to_lowercase()));
        // the folders that are only on disk come with the list of commands
        let on_disk = self.commands.enums.iter().find(|(n, _)| n == "World").map(|(_, v)| v.as_slice()).unwrap_or_default();
        let closed: Vec<WorldRow> = on_disk.iter().filter(|f| !worlds.iter().any(|w| w.folder == **f)).map(|f| WorldRow { folder: f.clone(), ..Default::default() }).collect();
        worlds.extend(closed);

        let ticks = (second.clamp(1, SECONDS as u64) * 20) as f32;
        let ms = |t: Duration| t.as_secs_f32() * 1000.0;
        let row = |name: &str, c: &timings::Cost| EventRow {
            name: name.to_string(),
            each: ms(c.time) / ticks,
            worst: ms(c.worst),
            per_second: c.calls as f32 * 20.0 / ticks,
        };
        let mut plugins: Vec<PluginRow> = self
            .plugins
            .list
            .iter()
            .map(|p| {
                let (all, events) = p.costs.last(SECONDS);
                PluginRow {
                    name: p.name.clone(),
                    version: p.version.clone(),
                    enabled: p.enabled,
                    all: row("", &all),
                    events: events.iter().take(8).map(|(n, c)| row(n, c)).collect(),
                }
            })
            .collect();
        // the ones that take the most first; steps of 0.1 ms, or they would change places all the time
        plugins.sort_by_cached_key(|p| (!p.enabled, std::cmp::Reverse((p.all.each * 10.0) as u32), p.name.to_lowercase()));

        crate::console::publish(Snapshot {
            name: strip_colors(&self.cfg.motd),
            port: self.cfg.port,
            max: self.cfg.max_players,
            up: second,
            tps,
            tick,
            worst,
            history,
            cpu,
            memory,
            kb_in,
            kb_out,
            players,
            worlds,
            plugins,
            commands: self.commands.clone(),
        });
    }
}
