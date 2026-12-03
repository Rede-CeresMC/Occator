//! Server metrics for `/tps` (and `/status`): real ticks per second over the last 5 s and 1 min
//! (counted, not estimated from the tick time), average and worst tick time, memory in use,
//! players, chunks, mobs and items. A tick slower than 250 ms is reported on the console (at
//! most once every 10 s).

use super::*;

const SLOW_TICK_MS: f32 = 250.0;
const KEEP_TICKS: usize = 1200;

/// Resident memory of this process in MB (Linux; None elsewhere).
fn memory_mb() -> Option<f64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024.0)
}

fn colour_tps(tps: f32) -> &'static str {
    if tps >= 19.0 {
        "§a"
    } else if tps >= 15.0 {
        "§e"
    } else {
        "§c"
    }
}

impl Server {
    pub(crate) fn record_tick(&mut self, start: Instant, ms: f32) {
        if self.tick_starts.len() >= KEEP_TICKS {
            self.tick_starts.pop_front();
        }
        self.tick_starts.push_back(start);
        if ms >= SLOW_TICK_MS && self.slow_tick_warned.is_none_or(|t| t.elapsed().as_secs() >= 10) {
            self.slow_tick_warned = Some(Instant::now());
            println!("[Server] tick lento: {ms:.0} ms (o normal é até 50 ms)");
        }
    }

    /// Ticks per second actually run over the last `secs` seconds (at most 20).
    fn tps_over(&self, secs: f32) -> f32 {
        let Some(last) = self.tick_starts.back() else { return 20.0 };
        let since = *last - std::time::Duration::from_secs_f32(secs);
        let n = self.tick_starts.iter().filter(|t| **t > since).count();
        // a server that just started has not run `secs` seconds yet
        let span = self.started_at.elapsed().as_secs_f32().min(secs).max(1.0);
        (n as f32 / span).min(20.0)
    }

    pub(crate) fn status_line(&self) -> String {
        let avg = if self.tick_ms.is_empty() { 0.0 } else { self.tick_ms.iter().sum::<f32>() / self.tick_ms.len() as f32 };
        let worst = self.tick_ms.iter().copied().fold(0.0f32, f32::max);
        let (t5, t60) = (self.tps_over(5.0), self.tps_over(60.0));
        let chunks: usize = self.worlds.worlds.iter().map(|w| w.loaded_chunk_count()).sum();
        let online = self.players.values().filter(|p| p.state == State::Spawned).count();
        let up = self.started_at.elapsed().as_secs();
        let mem = memory_mb().map_or("?".to_string(), |m| format!("{m:.0} MB"));
        format!(
            "§6TPS:§r {}{t5:.1}§7 (5s) {}{t60:.1}§7 (1min) §6| Tick:§f {avg:.1} ms§7 (pior {worst:.0} ms) §6| Memória:§f {mem}\n\
             §6Online:§f {online}/{} §6| Mundos:§f {} §6| Chunks:§f {chunks} §6| Mobs:§f {} §6| Itens:§f {} §6| Ligado há:§f {}h{:02}m",
            colour_tps(t5),
            colour_tps(t60),
            self.cfg.max_players,
            self.worlds.worlds.len(),
            self.mobs.len(),
            self.items.len(),
            up / 3600,
            up / 60 % 60
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn memory_is_read_on_linux() {
        if cfg!(target_os = "linux") {
            assert!(super::memory_mb().is_some_and(|m| m > 0.0));
        }
    }
}
