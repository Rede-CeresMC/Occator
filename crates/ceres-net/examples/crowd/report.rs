//! What came out of it: what the players felt, what the server cost, and whether the server's own
//! numbers say the same as what is seen from outside.

use crate::Options;
use crate::bot::Stats;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub struct Usage {
    cpu: f32,
    memory: f32,
}

/// Processor time of a process so far, in seconds, and its memory in MB (what went to the disk included).
pub fn usage(pid: &str) -> Option<Usage> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let f: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let cpu = (f[11].parse::<f32>().ok()? + f[12].parse::<f32>().ok()?) / 100.0;
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let mb = |key: &str| status.lines().find(|l| l.starts_with(key))?.split_whitespace().nth(1)?.parse::<f32>().ok();
    Some(Usage { cpu, memory: (mb("VmRSS:")? + mb("VmSwap:").unwrap_or(0.0)) / 1024.0 })
}

pub fn clock() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64
}

pub struct Run {
    pub bots: usize,
    pub playing: usize,
    pub lost_joining: usize,
    pub lost: usize,
    pub joined: f32,
    pub took: f32,
    pub from: u64,
    pub until: u64,
    pub outside: Option<(Usage, Usage)>,
    /// ping and loss of each simulated line
    pub lines: Vec<(f32, f32)>,
}

fn round(v: f32) -> f64 {
    (v as f64 * 100.0).round() / 100.0
}

struct Spread([f32; 4], usize);

fn spread(mut v: Vec<f32>) -> Spread {
    v.sort_by(f32::total_cmp);
    let at = |q: f64| v.get(((v.len() as f64 - 1.0) * q).max(0.0) as usize).copied().unwrap_or(0.0);
    Spread([at(0.5), at(0.95), at(0.99), at(1.0)], v.len())
}

impl Spread {
    fn json(&self) -> Value {
        json!({"p50": round(self.0[0]), "p95": round(self.0[1]), "p99": round(self.0[2]), "max": round(self.0[3]), "n": self.1})
    }
}

impl std::fmt::Display for Spread {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [a, b, c, d] = self.0;
        write!(f, "{a:7.1} {b:7.1} {c:7.1} {d:8.1}   ({} times)", self.1)
    }
}

/// The seconds of the server's metrics file inside the run, added up.
fn server_side(path: &str, run: &Run) -> Option<Vec<Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    let inside = |v: &Value| v["at"].as_u64().is_some_and(|at| at > run.from + 500 && at <= run.until + 500);
    let all: Vec<Value> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).filter(inside).collect();
    (!all.is_empty()).then_some(all)
}

fn mean(all: &[Value], get: impl Fn(&Value) -> &Value) -> f32 {
    all.iter().filter_map(|v| get(v).as_f64()).sum::<f64>() as f32 / all.len() as f32
}

fn most(all: &[Value], get: impl Fn(&Value) -> &Value) -> f32 {
    all.iter().filter_map(|v| get(v).as_f64()).fold(0.0, f64::max) as f32
}

fn least(all: &[Value], get: impl Fn(&Value) -> &Value) -> f32 {
    all.iter().filter_map(|v| get(v).as_f64()).fold(f64::MAX, f64::min) as f32
}

/// False: somebody was lost.
pub fn print(run: &Run, mut s: Stats, o: &Options) -> bool {
    let rate = |n: u64| n as f32 / run.took;
    let per_bot = |n: u64| rate(n) / run.playing.max(1) as f32;
    let take = |v: &mut Vec<f32>| spread(std::mem::take(v));
    let (late, ping, seen) = (take(&mut s.late), take(&mut s.ping), take(&mut s.ping_seen));
    let (hit, block, item, chat) = (take(&mut s.hit), take(&mut s.block), take(&mut s.item), take(&mut s.chat));
    let line = spread(run.lines.iter().map(|l| l.0).collect());
    let loss = 100.0 * run.lines.iter().map(|l| l.1).sum::<f32>() / run.lines.len().max(1) as f32;
    let packets = |m: &std::collections::HashMap<u32, (u64, u64)>| m.values().map(|v| v.0).sum::<u64>();

    println!("\n{} of {} bots playing for {:.0} s; {} lost while coming in, {} later", run.playing, run.bots, run.took, run.lost_joining, run.lost);
    for (why, n) in &s.why_left {
        println!("   {n} x {why:?}");
    }
    println!("\nwhat the players feel (ms)              middle     95%     99%    worst");
    println!("  ping of the simulated lines           {line}   {loss:.2}% lost");
    println!("  ping they see                         {seen}");
    println!("  added by the server: ping             {ping}");
    println!("                       hit -> hurt      {hit}");
    println!("                       block -> placed  {block}");
    println!("                       item -> moved    {item}");
    println!("                       chat -> on screen{chat}");
    println!("  the bots' own delay                   {late}");
    println!(
        "  {:.1} hits/s ({:.1} hurt/s), {:.1} deaths/s, {:.1} blocks placed/s, {:.1} broken/s, {:.1} meals/s, {} moved back, {} item moves refused",
        rate(s.hits_sent), rate(s.hurt), rate(s.deaths), rate(s.blocks_placed), rate(s.blocks_broken), rate(s.meals), s.moved_back, s.refused_requests
    );
    println!(
        "  each one sends {:.1} packets/s ({:.2} KB/s) and gets {:.1} ({:.1} KB/s)",
        per_bot(packets(&s.sent)),
        per_bot(s.bytes_out + s.sent.values().map(|v| v.1).sum::<u64>()) / 1024.0,
        per_bot(packets(&s.received)),
        per_bot(s.bytes_in) / 1024.0
    );
    println!("  {} kinds of packets sent, {} received", s.sent.len(), s.received.len());
    if late.0[1] > 15.0 {
        println!("  !! the bots are late themselves: this computer does not have processor for both");
    }

    let mut out = json!({
        "bots": run.bots, "playing": run.playing, "lost_joining": run.lost_joining, "lost": run.lost, "joined_s": round(run.joined), "seconds": round(run.took),
        "why_left": s.why_left, "line_ms": line.json(), "line_loss_percent": round(loss), "ping_seen_ms": seen.json(), "ping_added_ms": ping.json(),
        "hit_ms": hit.json(), "block_ms": block.json(), "item_ms": item.json(), "chat_ms": chat.json(), "bots_late_ms": late.json(),
        "hits": s.hits_sent, "hurt": s.hurt, "deaths": s.deaths, "blocks_placed": s.blocks_placed, "blocks_broken": s.blocks_broken,
        "meals": s.meals, "moved_back": s.moved_back, "requests_refused": s.refused_requests,
    });
    let kinds = |m: &std::collections::HashMap<u32, (u64, u64)>| -> BTreeMap<String, Value> {
        m.iter().map(|(id, (n, b))| (format!("0x{id:02x}"), json!([round(rate(*n)), round(rate(*b))]))).collect()
    };
    out["sent"] = json!(kinds(&s.sent));
    out["received"] = json!(kinds(&s.received));

    if let Some((a, b)) = &run.outside {
        println!("\nthe server from outside: {:.0}% of a core, {:.0} MB", (b.cpu - a.cpu) / run.took * 100.0, b.memory);
        out["outside"] = json!({"cpu": round((b.cpu - a.cpu) / run.took * 100.0), "memory_mb": round(b.memory)});
    }
    if let Some(all) = o.text("metrics").and_then(|p| server_side(p, run)) {
        let g = |v: &'static [&'static str]| move |s: &Value| v.iter().fold(s, |s, k| &s[*k]).clone();
        let avg = |v: &'static [&'static str]| { let g = g(v); mean(&all.iter().map(&g).collect::<Vec<_>>(), |v| v) };
        let max = |v: &'static [&'static str]| { let g = g(v); most(&all.iter().map(&g).collect::<Vec<_>>(), |v| v) };
        println!("the server's own numbers ({} seconds of them):", all.len());
        println!("  TPS {:.2} (worst second {:.2})", avg(&["tps"]), least(&all, |s| &s["tps"]));
        println!(
            "  work per tick {:.1} ms in the middle, {:.1} at 95%, {:.1} at worst; the game thread is busy {:.0}% of the time",
            avg(&["work_ms", "p50"]), avg(&["work_ms", "p95"]), max(&["work_ms", "max"]), avg(&["game_busy"])
        );
        println!("  a packet waits {:.1} ms for the game (95%: {:.1}, worst {:.1})", avg(&["input_delay_ms", "p50"]), avg(&["input_delay_ms", "p95"]), max(&["input_delay_ms", "max"]));
        println!("  CPU {:.0}% of a core, {:.0} MB; ping {:.0} ms (95%: {:.0})", avg(&["cpu"]), avg(&["rss_mb"]) + avg(&["swap_mb"]), avg(&["ping_ms", "p50"]), avg(&["ping_ms", "p95"]));
        let mut threads: BTreeMap<String, f32> = BTreeMap::new();
        for (name, v) in all.iter().flat_map(|s| s["cpu_threads"].as_object().into_iter().flatten()) {
            *threads.entry(name.clone()).or_default() += v.as_f64().unwrap_or(0.0) as f32 / all.len() as f32;
        }
        let threads: Vec<String> = threads.iter().filter(|t| *t.1 >= 0.5).map(|(n, v)| format!("{n} {v:.0}%")).collect();
        println!("  by thread: {}", threads.join(", "));
        println!(
            "  {:.1} MB/s out, {:.2} MB/s in; {:.0} datagrams/s out, {:.0} in, {:.0} sent again",
            avg(&["net", "bytes_out"]) / 1e6, avg(&["net", "bytes_in"]) / 1e6, avg(&["net", "datagrams_out"]), avg(&["net", "datagrams_in"]), avg(&["net", "resent"])
        );
        // both sides of the same thing
        let seconds = |id: &str, i: usize| all.iter().filter_map(|s| s["packets"][id][i].as_f64()).sum::<f64>() as f32 / all.len() as f32;
        let mut costs: Vec<(String, f32, f32, f32)> = s.sent.iter().map(|(id, (n, _))| {
            let id = format!("0x{id:02x}");
            let (count, ms) = (seconds(&id, 0), seconds(&id, 2));
            (id, rate(*n), count, ms)
        }).collect();
        costs.sort_by(|a, b| b.3.total_cmp(&a.3));
        println!("  packet    sent/s  arrived/s   ms of the game thread per second");
        for (id, sent, count, ms) in &costs {
            println!("  {id:<6} {sent:9.1} {count:10.1} {ms:12.2}");
        }
        let (sent, count) = costs.iter().fold((0.0, 0.0), |a, c| (a.0 + c.1, a.1 + c.2));
        println!("  total  {sent:9.1} {count:10.1}   ({:+.1}% between what they sent and what the server counted)", (count / sent - 1.0) * 100.0);
        out["server"] = json!({
            "tps": round(avg(&["tps"])), "tps_worst": round(least(&all, |s| &s["tps"])), "work_ms_p50": round(avg(&["work_ms", "p50"])),
            "work_ms_p95": round(avg(&["work_ms", "p95"])), "work_ms_max": round(max(&["work_ms", "max"])), "busy": round(avg(&["game_busy"])),
            "cpu": round(avg(&["cpu"])), "memory_mb": round(avg(&["rss_mb"]) + avg(&["swap_mb"])), "input_delay_ms_p95": round(avg(&["input_delay_ms", "p95"])),
            "input_delay_ms_max": round(max(&["input_delay_ms", "max"])), "packets_sent": round(sent), "packets_counted": round(count),
        });
    }
    if let Some(path) = o.text("out") {
        if let Err(e) = std::fs::write(path, serde_json::to_string_pretty(&out).unwrap()) {
            eprintln!("{path}: {e}");
        }
    }
    run.lost + run.lost_joining == 0
}
