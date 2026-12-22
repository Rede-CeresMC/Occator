//! Tiny built-in profiler: `CERES_PROFILE=1` adds up the wall time of the main loop's stages and
//! prints, every 10 s, how many milliseconds per second each one took (10 ms/s = 1% of a core).
//! Off (the default) it costs one bool check per stage.

use std::cell::RefCell;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub enum Stage {
    Tick,
    PluginWasm,
    Sidebar,
    Encode,
    Send,
    NetFlush,
    Events,
}

const NAMES: [&str; 7] = ["tick", "plugin wasm", "sidebar", "encode", "send", "net flush", "net events"];

struct State {
    total: [Duration; NAMES.len()],
    calls: [u64; NAMES.len()],
    since: Instant,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { total: [Duration::ZERO; NAMES.len()], calls: [0; NAMES.len()], since: Instant::now() });
}

pub fn enabled() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("CERES_PROFILE").is_some());
    *ON
}

pub fn time<R>(stage: Stage, f: impl FnOnce() -> R) -> R {
    if !enabled() {
        return f();
    }
    let start = Instant::now();
    let r = f();
    let took = start.elapsed();
    STATE.with_borrow_mut(|s| {
        s.total[stage as usize] += took;
        s.calls[stage as usize] += 1;
    });
    r
}

/// Prints and resets the totals every 10 s.
pub fn report() {
    if !enabled() {
        return;
    }
    STATE.with_borrow_mut(|s| {
        let secs = s.since.elapsed().as_secs_f64();
        if secs < 10.0 {
            return;
        }
        let parts: Vec<String> = (0..NAMES.len())
            .filter(|&i| s.calls[i] > 0)
            .map(|i| {
                let ms = s.total[i].as_secs_f64() * 1000.0 / secs;
                let per = s.total[i].as_secs_f64() * 1e6 / s.calls[i] as f64;
                format!("{} {ms:.2} ms/s ({:.0}/s, {per:.1} µs each)", NAMES[i], s.calls[i] as f64 / secs)
            })
            .collect();
        crate::logfile::log(&format!("[Prof] {}", parts.join(" | ")));
        println!("[Prof] {}", parts.join(" | "));
        *s = State { total: [Duration::ZERO; NAMES.len()], calls: [0; NAMES.len()], since: Instant::now() };
    });
}
