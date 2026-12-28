//! Server metrics: what every second cost, measured where it happens.
//!
//! - `/tps` (and `/status`): the short version; `/metrics [seconds]`: everything, over the last ones;
//! - `metrics=on` (or a file name) in server.properties, or `CERES_METRICS=<file>`: one line of JSON a
//!   second, for graphs and load tests. At 64 MB the file becomes `<file>.1` and starts again;
//! - `server.log` gets a summary every minute with players online, and every tick that took too long
//!   with what made it slow.
//!
//! TPS is counted (ticks run over the time they took), never guessed from how long a tick lasts. The
//! work of a tick is all the game thread did since the last one: players' packets, the tick and
//! handing over the answers. `input delay` is how long a packet waited between the network thread and
//! the game: what lag the server itself adds.

use super::commands::Sender;
use super::*;
use ceres_net::{NET, Totals};
use serde_json::{Value, json};
use std::io::Write;

/// A tick must fit in 50 ms; one that takes this long made the players wait.
const SLOW_TICK_MS: f32 = 100.0;
const KEEP_TICKS: usize = 1200;
/// seconds kept for `/metrics`
const KEEP_SECONDS: usize = 600;
const FILE_LIMIT: u64 = 64 << 20;

/// How many times each duration happened, in steps of 5%: enough for percentiles, whatever the number.
#[derive(Clone)]
pub(crate) struct Histogram {
    counts: Vec<u32>,
    n: u64,
    max: f32,
}

const STEP: f32 = 1.05;
/// the first step, in milliseconds
const FIRST: f32 = 0.001;

impl Default for Histogram {
    fn default() -> Self {
        Histogram { counts: vec![0; 440], n: 0, max: 0.0 }
    }
}

impl Histogram {
    pub(crate) fn add(&mut self, ms: f32) {
        let i = if ms <= FIRST { 0 } else { ((ms / FIRST).ln() / STEP.ln()) as usize };
        let last = self.counts.len() - 1;
        self.counts[i.min(last)] += 1;
        self.n += 1;
        self.max = self.max.max(ms);
    }

    pub(crate) fn merge(&mut self, other: &Histogram) {
        for (a, b) in self.counts.iter_mut().zip(&other.counts) {
            *a += b;
        }
        self.n += other.n;
        self.max = self.max.max(other.max);
    }

    /// The value `p` (0 to 1) of them do not pass.
    pub(crate) fn at(&self, p: f32) -> f32 {
        let want = ((self.n as f64 * p as f64).ceil() as u64).max(1);
        let mut seen = 0;
        for (i, c) in self.counts.iter().enumerate() {
            seen += *c as u64;
            if seen >= want {
                return (FIRST * STEP.powi(i as i32 + 1)).min(self.max);
            }
        }
        0.0
    }

    fn json(&self) -> Value {
        json!({"p50": round(self.at(0.5)), "p95": round(self.at(0.95)), "p99": round(self.at(0.99)), "max": round(self.max)})
    }

    fn text(&self) -> String {
        format!("{:.1} / {:.1} / {:.1} / {:.1} ms", self.at(0.5), self.at(0.95), self.at(0.99), self.max)
    }
}

fn round(v: f32) -> f64 {
    (v as f64 * 100.0).round() / 100.0
}

/// One kind of packet: how many, how many bytes and the time they took.
#[derive(Clone, Copy, Default)]
pub(crate) struct Kind {
    count: u32,
    bytes: u32,
    took: Duration,
}

/// Things that happened and are worth counting.
#[derive(Clone, Copy, Default)]
pub(crate) struct Events {
    pub joins: u32,
    pub leaves: u32,
    pub kicks: u32,
    /// batches or packets that could not be read
    pub bad_packets: u32,
    /// what the anti-cheat noticed, and the times it sent someone back
    pub cheats: u32,
    pub corrections: u32,
}

/// One second (or several, added up).
#[derive(Clone, Default)]
pub(crate) struct Second {
    /// milliseconds since 1970 when it ended
    at: u64,
    took: Duration,
    ticks: u32,
    /// how long those ticks took to happen, from the start of the one before them
    ticks_span: Duration,
    /// of the game thread, everything it did
    busy: Duration,
    tick: Histogram,
    work: Histogram,
    /// how late the ticks started
    late: Histogram,
    input_delay: Histogram,
    pings: Histogram,
    /// by packet number
    kinds: FastMap<u32, Kind>,
    /// names of the stages of the game thread, their time and calls
    stages: Vec<(&'static str, Duration, u64)>,
    /// processor time by thread
    cpu: Vec<(String, Duration)>,
    net: Totals,
    /// pieces waiting to be sent or confirmed: everybody's, and the worst player's
    waiting: (u64, u32),
    backlog: usize,
    pub events: Events,
    players: usize,
    joining: usize,
    chunks: usize,
    entities: [usize; 4],
}

const ENTITIES: [&str; 4] = ["mobs", "items", "puppets", "projectiles"];

impl Second {
    fn tps(&self) -> f32 {
        if self.ticks_span.is_zero() { 0.0 } else { self.ticks as f32 / self.ticks_span.as_secs_f32() }
    }

    /// Processor time as a share of one core, in percent.
    fn cpu_percent(&self) -> f32 {
        100.0 * self.cpu.iter().map(|(_, t)| t.as_secs_f32()).sum::<f32>() / self.took.as_secs_f32().max(0.001)
    }

    fn busy_percent(&self) -> f32 {
        100.0 * self.busy.as_secs_f32() / self.took.as_secs_f32().max(0.001)
    }

    /// The next one, after this.
    fn join(&mut self, next: &Second) {
        for (a, b) in [(&mut self.took, next.took), (&mut self.ticks_span, next.ticks_span), (&mut self.busy, next.busy)] {
            *a += b;
        }
        self.at = next.at;
        self.ticks += next.ticks;
        for (a, b) in [
            (&mut self.tick, &next.tick),
            (&mut self.work, &next.work),
            (&mut self.late, &next.late),
            (&mut self.input_delay, &next.input_delay),
        ] {
            a.merge(b);
        }
        for (id, k) in &next.kinds {
            let mine = self.kinds.entry(*id).or_default();
            mine.count += k.count;
            mine.bytes = mine.bytes.saturating_add(k.bytes);
            mine.took += k.took;
        }
        for (name, took, calls) in &next.stages {
            match self.stages.iter_mut().find(|(n, ..)| n == name) {
                Some(s) => (s.1, s.2) = (s.1 + *took, s.2 + calls),
                None => self.stages.push((name, *took, *calls)),
            }
        }
        for (name, t) in &next.cpu {
            match self.cpu.iter_mut().find(|(n, _)| n == name) {
                Some(c) => c.1 += *t,
                None => self.cpu.push((name.clone(), *t)),
            }
        }
        self.net = self.net.plus(&next.net);
        let (a, b) = (&mut self.events, &next.events);
        a.joins += b.joins;
        a.leaves += b.leaves;
        a.kicks += b.kicks;
        a.bad_packets += b.bad_packets;
        a.cheats += b.cheats;
        a.corrections += b.corrections;
        self.waiting = (next.waiting.0, self.waiting.1.max(next.waiting.1));
        self.backlog = self.backlog.max(next.backlog);
        // these are how things are, not how much
        self.pings = next.pings.clone();
        (self.players, self.joining, self.chunks, self.entities) = (next.players, next.joining, next.chunks, next.entities);
    }

    fn json(&self, memory: Memory) -> Value {
        let per_second = |v: f64| (v / self.took.as_secs_f64().max(0.001) * 10.0).round() / 10.0;
        let packets: serde_json::Map<String, Value> = self
            .kinds
            .iter()
            .map(|(id, k)| {
                (format!("0x{id:02x}"), json!([per_second(k.count as f64), per_second(k.bytes as f64), per_second(k.took.as_secs_f64() * 1000.0)]))
            })
            .collect();
        let stages: serde_json::Map<String, Value> =
            self.stages.iter().map(|(n, t, _)| (n.to_string(), per_second(t.as_secs_f64() * 1000.0).into())).collect();
        let cpu: serde_json::Map<String, Value> =
            self.cpu.iter().map(|(n, t)| (n.clone(), per_second(t.as_secs_f64() * 100.0).into())).collect();
        let (n, e) = (&self.net, &self.events);
        let entities: serde_json::Map<String, Value> = ENTITIES.iter().zip(self.entities).map(|(n, v)| (n.to_string(), v.into())).collect();
        json!({
            "at": self.at, "tps": round(self.tps()),
            "tick_ms": self.tick.json(), "work_ms": self.work.json(), "late_ms": self.late.json(),
            "game_busy": round(self.busy_percent()), "cpu": round(self.cpu_percent()), "cpu_threads": cpu,
            "rss_mb": round(memory.resident), "swap_mb": round(memory.swapped),
            "players": self.players, "joining": self.joining, "chunks": self.chunks, "entities": entities,
            "ping_ms": self.pings.json(), "input_delay_ms": self.input_delay.json(),
            "net": {
                "datagrams_in": n.datagrams_in, "datagrams_out": n.datagrams_out,
                "bytes_in": n.datagram_bytes_in, "bytes_out": n.datagram_bytes_out,
                "resent": n.resent, "missed": n.missed, "bad": n.bad_datagrams,
                "batches_in": n.batches_in, "batches_out": n.batches_out,
                "batch_bytes_in": n.batch_bytes_in, "batch_bytes_out": n.batch_bytes_out,
                "waiting": self.waiting.0, "waiting_worst": self.waiting.1, "backlog": self.backlog,
            },
            "events": {
                "joins": e.joins, "leaves": e.leaves, "kicks": e.kicks, "bad_packets": e.bad_packets,
                "cheats": e.cheats, "corrections": e.corrections,
            },
            "packets": packets, "stages": stages,
        })
    }
}

#[derive(Clone, Copy, Default)]
struct Memory {
    /// MB in RAM, and MB of it the system took to the disk
    resident: f32,
    swapped: f32,
}

impl Memory {
    fn total(self) -> f32 {
        self.resident + self.swapped
    }
}

/// Memory of this process.
#[cfg(windows)]
fn memory() -> Memory {
    use windows_sys::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    // SAFETY: only writes to the memory given
    let m = unsafe {
        let mut m = std::mem::zeroed::<PROCESS_MEMORY_COUNTERS>();
        GetProcessMemoryInfo(GetCurrentProcess(), &mut m, size_of::<PROCESS_MEMORY_COUNTERS>() as u32);
        m
    };
    let mb = |bytes: usize| bytes as f32 / (1 << 20) as f32;
    Memory { resident: mb(m.WorkingSetSize), swapped: mb(m.PagefileUsage.saturating_sub(m.WorkingSetSize)) }
}

/// Processor time of the whole process: Windows does not name the threads this cheaply.
#[cfg(windows)]
fn thread_times() -> HashMap<u32, (String, Duration)> {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::*};
    let time = |t: FILETIME| Duration::from_nanos(((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) * 100);
    // SAFETY: only writes to the memory given
    let (kernel, user) = unsafe {
        let mut t = [std::mem::zeroed::<FILETIME>(); 4];
        let [a, b, k, u] = &mut t;
        GetProcessTimes(GetCurrentProcess(), a, b, k, u);
        (t[2], t[3])
    };
    HashMap::from([(0, ("server".to_string(), time(kernel) + time(user)))])
}

/// Memory of this process (Linux; zeros elsewhere).
#[cfg(not(windows))]
fn memory() -> Memory {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mb = |key: &str| {
        let line = status.lines().find(|l| l.starts_with(key));
        line.and_then(|l| l.split_whitespace().nth(1)?.parse::<f32>().ok()).unwrap_or(0.0) / 1024.0
    };
    Memory { resident: mb("VmRSS:"), swapped: mb("VmSwap:") }
}

/// Processor time of each thread since it started, by number (Linux; nothing elsewhere).
#[cfg(not(windows))]
fn thread_times() -> HashMap<u32, (String, Duration)> {
    let mut all = HashMap::new();
    let main = std::process::id();
    for t in std::fs::read_dir("/proc/self/task").into_iter().flatten().flatten() {
        let Some(id) = t.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        // nanoseconds on a processor are the first number
        let Ok(stat) = std::fs::read_to_string(t.path().join("schedstat")) else { continue };
        let Some(ns) = stat.split_whitespace().next().and_then(|n| n.parse().ok()) else { continue };
        let name = std::fs::read_to_string(t.path().join("comm")).unwrap_or_default();
        // threads that share the same work are one ("raknet-out-3")
        let name = name.trim().trim_end_matches(|c: char| c.is_ascii_digit() || c == '-').to_string();
        let name = if id == main { "game".into() } else if name.is_empty() { "other".into() } else { name };
        all.insert(id, (name, Duration::from_nanos(ns)));
    }
    all
}

pub(crate) struct Metrics {
    /// being filled, since when
    now: Second,
    since: Instant,
    /// the last ones, oldest first
    kept: VecDeque<Second>,
    /// when each of the last ticks started, and the start of the last one of the second before
    starts: VecDeque<Instant>,
    before: Option<Instant>,
    /// work since the last tick ended
    cycle: Duration,
    net: Totals,
    threads: HashMap<u32, (String, Duration)>,
    memory: Memory,
    slow_warned: Option<Instant>,
    /// slow ticks not told about
    slow_hidden: u32,
    file: Option<(std::path::PathBuf, std::io::BufWriter<std::fs::File>, u64)>,
    minute: Second,
}

impl Metrics {
    pub(crate) fn new(file: Option<&str>) -> Metrics {
        let file = file.and_then(|name| {
            let path = std::path::PathBuf::from(name);
            match open(&path) {
                Ok((f, size)) => {
                    println!("[Metrics] one line a second goes to {name}");
                    Some((path, f, size))
                }
                Err(e) => {
                    eprintln!("[Metrics] {name}: {e}");
                    None
                }
            }
        });
        Metrics {
            now: Second::default(),
            since: Instant::now(),
            kept: VecDeque::new(),
            starts: VecDeque::with_capacity(KEEP_TICKS),
            before: None,
            cycle: Duration::ZERO,
            net: NET.totals(),
            threads: thread_times(),
            memory: memory(),
            slow_warned: None,
            slow_hidden: 0,
            file,
            minute: Second::default(),
        }
    }

    pub(crate) fn events(&mut self) -> &mut Events {
        &mut self.now.events
    }

    /// A packet of a player was handled.
    pub(crate) fn packet(&mut self, id: u32, bytes: usize, took: Duration) {
        let k = self.now.kinds.entry(id).or_default();
        k.count += 1;
        k.bytes = k.bytes.saturating_add(bytes as u32);
        k.took += took;
    }

    /// A batch reached the game loop after this long.
    pub(crate) fn input(&mut self, waited: Duration) {
        self.now.input_delay.add(waited.as_secs_f32() * 1000.0);
    }

    /// `tick()` ran: when it should have started, when it did and how long it took.
    pub(crate) fn tick(&mut self, due: Instant, start: Instant, ms: f32) {
        if self.starts.len() >= KEEP_TICKS {
            self.starts.pop_front();
        }
        self.starts.push_back(start);
        self.now.ticks += 1;
        self.now.tick.add(ms);
        self.now.late.add(start.saturating_duration_since(due).as_secs_f32() * 1000.0);
    }

    /// The game thread worked this long; `ticked`: a tick and what goes with it are over. Tells when
    /// that took too long.
    pub(crate) fn worked(&mut self, took: Duration, ticked: bool) {
        self.now.busy += took;
        self.cycle += took;
        if !ticked {
            return;
        }
        let ms = std::mem::take(&mut self.cycle).as_secs_f32() * 1000.0;
        self.now.work.add(ms);
        let why = crate::prof::cycle(ms >= SLOW_TICK_MS);
        if ms < SLOW_TICK_MS {
            return;
        }
        if self.slow_warned.is_some_and(|t| t.elapsed().as_secs() < 10) {
            self.slow_hidden += 1;
            return;
        }
        self.slow_warned = Some(Instant::now());
        let hidden = std::mem::take(&mut self.slow_hidden);
        let more = if hidden > 0 { format!("; mais {hidden} desde o último aviso") } else { String::new() };
        crate::logfile::log(&format!("[Server] tick lento: {ms:.0} ms (o normal é até 50 ms): {why}{more}"));
    }

    pub(crate) fn second_over(&self) -> bool {
        self.since.elapsed() >= Duration::from_secs(1)
    }

    /// Ticks per second actually run over the last `secs` seconds (at most 20).
    fn tps_over(&self, secs: f32, up: f32) -> f32 {
        let Some(last) = self.starts.back() else { return 20.0 };
        let Some(since) = last.checked_sub(Duration::from_secs_f32(secs.min(up).max(1.0))) else { return 20.0 };
        let n = self.starts.iter().filter(|t| **t > since).count();
        // a server that just started has not run `secs` seconds yet
        (n as f32 / secs.min(up).max(1.0)).min(20.0)
    }

    /// The last seconds, for `/timings`: how long they were, ticks, TPS, work of the middle tick and
    /// of the worst, and the parts of the server, the most expensive first.
    pub(crate) fn span(&self, seconds: usize) -> (Duration, u32, f32, f32, f32, Vec<(&'static str, Duration, u64)>) {
        let mut s = self.last(seconds);
        s.stages.sort_by_key(|(_, t, _)| std::cmp::Reverse(*t));
        (s.took, s.ticks, s.tps(), s.work.at(0.5), s.work.max, s.stages)
    }

    /// The numbers of the console: TPS, tick, the worst, each of the last seconds, CPU, memory and
    /// network (KB/s in and out).
    pub(crate) fn brief(&self, up: f32) -> (f32, f32, f32, Vec<f32>, f32, f32, (f32, f32)) {
        let s = self.last(5);
        let secs = s.took.as_secs_f32().max(0.001);
        let history: Vec<f32> = self.kept.iter().skip(self.kept.len().saturating_sub(60)).map(|s| s.work.at(0.5)).collect();
        let worst = self.kept.iter().rev().take(60).map(|s| s.work.max).fold(0.0, f32::max);
        let kb = |n: u64| n as f32 / 1000.0 / secs;
        let net = (kb(s.net.datagram_bytes_in), kb(s.net.datagram_bytes_out));
        (self.tps_over(5.0, up), s.work.at(0.5), worst, history, s.cpu_percent(), self.memory.total(), net)
    }

    /// The last `n` seconds added up.
    fn last(&self, n: usize) -> Second {
        let mut all = Second::default();
        for s in self.kept.iter().skip(self.kept.len().saturating_sub(n)) {
            all.join(s);
        }
        all
    }

    fn write(&mut self, line: &str) {
        let Some((path, file, size)) = self.file.as_mut() else { return };
        let done = writeln!(file, "{line}").and_then(|_| file.flush());
        *size += line.len() as u64 + 1;
        let done = done.and_then(|_| {
            if *size < FILE_LIMIT {
                return Ok(());
            }
            let mut old = path.clone().into_os_string();
            old.push(".1");
            std::fs::rename(&*path, old)?;
            (*file, *size) = open(path)?;
            Ok(())
        });
        if let Err(e) = done {
            eprintln!("[Metrics] {}: {e}; nothing more is written there", path.display());
            self.file = None;
        }
    }
}

fn open(path: &std::path::Path) -> std::io::Result<(std::io::BufWriter<std::fs::File>, u64)> {
    let f = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    let size = f.metadata()?.len();
    Ok((std::io::BufWriter::new(f), size))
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
    /// Closes the second that ended: looks at the threads, the memory and the connections.
    pub(crate) fn end_second(&mut self) {
        let mut links = Vec::new();
        for t in &self.transports {
            t.links(&mut links);
        }
        let m = &mut self.metrics;
        let mut s = std::mem::take(&mut m.now);
        let ended = Instant::now();
        s.took = ended.duration_since(m.since);
        m.since = ended;
        s.at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        if let Some(last) = m.starts.back().copied().filter(|_| s.ticks > 0) {
            // the first tick of all has none before it
            match m.before.replace(last) {
                Some(before) => s.ticks_span = last.duration_since(before),
                None => s.ticks_span = TICK * s.ticks,
            }
        }
        s.stages = crate::prof::take();
        let threads = thread_times();
        for (id, (name, t)) in &threads {
            let used = t.saturating_sub(m.threads.get(id).map_or(Duration::ZERO, |b| b.1));
            match s.cpu.iter_mut().find(|(n, _)| n == name) {
                Some(c) => c.1 += used,
                None => s.cpu.push((name.clone(), used)),
            }
        }
        s.cpu.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
        m.threads = threads;
        m.memory = memory();
        let net = NET.totals();
        s.net = net.since(&m.net);
        m.net = net;
        for (sid, l) in &links {
            s.waiting = (s.waiting.0 + l.waiting as u64, s.waiting.1.max(l.waiting));
            // behind a proxy, or without a measure of the transport, the game's own confirmations
            if l.ping_ms > 0.0 && self.players.get(sid).is_some_and(|p| p.state == State::Spawned) {
                s.pings.add(l.ping_ms);
            }
        }
        if links.is_empty() {
            for ms in self.players.values().filter_map(|p| p.ext.guard.ping) {
                s.pings.add(ms);
            }
        }
        s.backlog = self.transports.iter().map(|t| t.backlog()).sum();
        s.players = self.players.values().filter(|p| p.state == State::Spawned).count();
        s.joining = self.players.len() - s.players;
        s.chunks = self.worlds.worlds.iter().map(|w| w.loaded_chunk_count()).sum();
        s.entities = [self.mobs.len(), self.items.len(), self.puppets.len(), self.projectiles.len() + self.mob_projectiles.len()];

        if m.file.is_some() {
            let mut line = s.json(m.memory);
            if self.ticks % 200 < 20 {
                line["memory_mb"] = self.memory_parts().into_iter().map(|(n, mb)| (n.to_string(), json!(round(mb)))).collect::<serde_json::Map<_, _>>().into();
            }
            self.metrics.write(&line.to_string());
        }
        let m = &mut self.metrics;
        m.minute.join(&s);
        if m.minute.took >= Duration::from_secs(60) {
            let minute = std::mem::take(&mut m.minute);
            if minute.players > 0 {
                let (n, secs) = (&minute.net, minute.took.as_secs_f32());
                crate::logfile::quiet(&format!(
                    "[Metrics] {:.1} TPS, {:.1} ms a tick (p99 {:.0}, worst {:.0}), CPU {:.0}%, {:.0} MB, {} players, ping {:.0} (p95 {:.0}), \
                     input delay p95 {:.0} ms, {:.0} KB/s in, {:.0} KB/s out, {} resent, {} joins, {} leaves, {} kicks, {} cheats",
                    minute.tps(), minute.work.at(0.5), minute.work.at(0.99), minute.work.max, minute.cpu_percent(), m.memory.total(),
                    minute.players, minute.pings.at(0.5), minute.pings.at(0.95), minute.input_delay.at(0.95),
                    n.datagram_bytes_in as f32 / 1000.0 / secs, n.datagram_bytes_out as f32 / 1000.0 / secs, n.resent,
                    minute.events.joins, minute.events.leaves, minute.events.kicks, minute.events.cheats,
                ));
            }
        }
        if m.kept.len() >= KEEP_SECONDS {
            m.kept.pop_front();
        }
        m.kept.push_back(s);
        crate::prof::report(m.kept.iter().rev().take(10).map(|s| (s.took, &s.stages[..])));
        self.timings_second();
        self.world_arrivals();
        if crate::console::active() {
            self.show_status(&links);
        }
    }

    /// The large things in memory, in MB. Looks at every chunk: not for each second.
    fn memory_parts(&self) -> [(&'static str, f32); 3] {
        let mb = |bytes: usize| bytes as f32 / (1 << 20) as f32;
        let (blocks, sent) = self.worlds.worlds.iter().map(|w| w.memory()).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        let skins: usize = self.players.values().filter_map(|p| p.info.as_ref()).map(|i| i.skin.len()).sum();
        [("chunks", mb(blocks)), ("chunks_ready_to_send", mb(sent)), ("skins", mb(skins))]
    }

    pub(crate) fn status_line(&self) -> String {
        let m = &self.metrics;
        let up = self.started_at.elapsed().as_secs();
        let (t5, t60) = (m.tps_over(5.0, up as f32), m.tps_over(60.0, up as f32));
        let s = m.last(5);
        let chunks: usize = self.worlds.worlds.iter().map(|w| w.loaded_chunk_count()).sum();
        let online = self.players.values().filter(|p| p.state == State::Spawned).count();
        let mem = memory().total();
        let mem = if mem > 0.0 { format!("{mem:.0} MB") } else { "?".to_string() };
        format!(
            "§6TPS:§r {}{t5:.1}§7 (5s) {}{t60:.1}§7 (1min) §6| Tick:§f {:.1} ms§7 (pior {:.0} ms) §6| CPU:§f {:.0}% §6| Memória:§f {mem}\n\
             §6Online:§f {online}/{} §6| Mundos:§f {} §6| Chunks:§f {chunks} §6| Mobs:§f {} §6| Itens:§f {} §6| Ligado há:§f {}h{:02}m",
            colour_tps(t5),
            colour_tps(t60),
            s.work.at(0.5),
            s.work.max,
            s.cpu_percent(),
            self.cfg.max_players,
            self.worlds.worlds.len(),
            self.mobs.len(),
            self.items.len(),
            up / 3600,
            up / 60 % 60
        )
    }

    /// `/metrics [seconds]`
    pub(crate) fn cmd_metrics(&mut self, sender: Sender, args: &[&str]) {
        let secs = args.first().and_then(|a| a.parse::<usize>().ok()).unwrap_or(10).clamp(1, KEEP_SECONDS);
        let s = self.metrics.last(secs);
        if s.took.is_zero() {
            return self.reply(sender, "§cAinda não passou um segundo.");
        }
        let took = s.took.as_secs_f32();
        let rate = |n: u64| n as f32 / took;
        let mem = self.metrics.memory;
        let mut lines = vec![
            format!("§6Últimos {:.0} s§7 (meio / 95% / 99% / pior)", took),
            format!("§6TPS:§f {:.2} §6| Trabalho por tick:§f {} §6| Só o tick:§f {}", s.tps(), s.work.text(), s.tick.text()),
            format!(
                "§6Laço do jogo ocupado:§f {:.0}% §6| Atraso do tick:§f {} §6| Espera dos pacotes:§f {}",
                s.busy_percent(),
                s.late.text(),
                s.input_delay.text()
            ),
            format!(
                "§6CPU:§f {:.0}% de um núcleo§7 ({}) §6| Memória:§f {:.0} MB§7 ({:.0} MB no disco)",
                s.cpu_percent(),
                s.cpu.iter().filter(|c| c.1.as_secs_f32() / took >= 0.005).map(|(n, t)| format!("{n} {:.0}%", 100.0 * t.as_secs_f32() / took)).collect::<Vec<_>>().join(", "),
                mem.total(),
                mem.swapped
            ),
            format!("§6Na memória:§f {}", self.memory_parts().map(|(n, mb)| format!("{n} {mb:.0} MB")).join(", ")),
            format!("§6Ping:§f {} §6| Fila de envio:§f {} peças, pior {}", s.pings.text(), s.waiting.0, s.waiting.1),
            format!(
                "§6Rede:§f entra {:.0} KB/s em {:.0} datagramas, sai {:.0} KB/s em {:.0}; {:.1}/s repetidos, {:.1}/s perdidos",
                rate(s.net.datagram_bytes_in) / 1000.0,
                rate(s.net.datagrams_in),
                rate(s.net.datagram_bytes_out) / 1000.0,
                rate(s.net.datagrams_out),
                rate(s.net.resent),
                rate(s.net.missed)
            ),
            format!(
                "§6Jogadores:§f {} (+{} entrando) §6| Entradas:§f {} §6| Saídas:§f {} §6| Expulsos:§f {} §6| Pacotes ruins:§f {} §6| Anti-cheat:§f {} avisos, {} correções",
                s.players, s.joining, s.events.joins, s.events.leaves, s.events.kicks, s.events.bad_packets, s.events.cheats, s.events.corrections
            ),
        ];
        let mut kinds: Vec<_> = s.kinds.iter().collect();
        kinds.sort_by_key(|(_, k)| std::cmp::Reverse(k.took));
        let kinds: Vec<String> = kinds.iter().take(8).map(|(id, k)| {
            format!("0x{id:02x} {:.0}/s {:.1} ms/s", rate(k.count as u64), k.took.as_secs_f32() * 1000.0 / took)
        }).collect();
        lines.push(format!("§6Pacotes que mais custam:§f {}", kinds.join(" | ")));
        let mut stages = s.stages.clone();
        stages.sort_by_key(|(_, t, _)| std::cmp::Reverse(*t));
        let stages: Vec<String> = stages.iter().take(10).map(|(n, t, _)| format!("{n} {:.1} ms/s", t.as_secs_f32() * 1000.0 / took)).collect();
        lines.push(format!("§6Partes que mais custam:§f {}", stages.join(" | ")));
        self.reply(sender, &lines.join("\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_and_threads_are_read_on_linux() {
        if cfg!(target_os = "linux") {
            assert!(memory().resident > 0.0);
            let before = thread_times();
            let until = Instant::now() + Duration::from_millis(60);
            while Instant::now() < until {}
            let grew: Duration = thread_times().iter().map(|(id, (_, t))| t.saturating_sub(before.get(id).map_or(Duration::ZERO, |b| b.1))).sum();
            assert!(grew >= Duration::from_millis(30), "{grew:?}");
        }
    }

    #[test]
    fn percentiles_are_within_a_step() {
        let mut h = Histogram::default();
        (1..=1000).for_each(|ms| h.add(ms as f32));
        for (p, want) in [(0.5, 500.0), (0.95, 950.0), (0.99, 990.0), (1.0, 1000.0)] {
            let got = h.at(p);
            assert!((got / want - 1.0).abs() < 0.06, "{p}: {got}");
        }
        assert_eq!(h.max, 1000.0);
        assert_eq!(Histogram::default().at(0.5), 0.0);
        // two halves are the same as the whole
        let (mut a, mut b) = (Histogram::default(), Histogram::default());
        (1..=1000).for_each(|ms| if ms % 2 == 0 { a.add(ms as f32) } else { b.add(ms as f32) });
        a.merge(&b);
        assert_eq!((a.at(0.5), a.at(0.95), a.n), (h.at(0.5), h.at(0.95), h.n));
    }

    #[test]
    fn ticks_are_counted_over_the_time_they_took() {
        let mut m = Metrics::new(None);
        let start = Instant::now();
        // 10 ticks a second for 3 seconds
        for i in 0..30 {
            let at = start + Duration::from_millis(100 * i);
            m.tick(at, at, 1.0);
        }
        assert!((m.tps_over(5.0, 3.0) - 10.0).abs() < 0.5, "{}", m.tps_over(5.0, 3.0));
        let s = Second { ticks: 30, ticks_span: Duration::from_millis(3000), ..Second::default() };
        assert!((s.tps() - 10.0).abs() < 0.01);
    }
}
