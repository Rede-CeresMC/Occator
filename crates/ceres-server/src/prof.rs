//! How long each stage of the main loop takes. It costs two looks at the clock per stage and is always
//! on: the metrics (`/metrics`), the warning about a slow tick and `CERES_PROFILE=1`, which prints every
//! 10 s how many milliseconds per second each one took (10 ms/s = 1% of a core), all read it.
//! The systems of the tick are stages too ("tick: mobs"), inside "tick".

use std::cell::RefCell;
use std::time::{Duration, Instant};

pub type Stage = (&'static str, Duration, u64);

#[derive(Default)]
struct State {
    /// few enough to look for one by one: time and calls since the last `take`, time since the last `cycle`
    stages: Vec<(Stage, Duration)>,
    printed: Option<Instant>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

fn enabled() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("CERES_PROFILE").is_some());
    *ON
}

pub fn time<R>(stage: &'static str, f: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let r = f();
    add(stage, start.elapsed());
    r
}

pub fn add(stage: &'static str, took: Duration) {
    STATE.with_borrow_mut(|s| match s.stages.iter_mut().find(|((name, ..), _)| std::ptr::eq(*name, stage) || *name == stage) {
        Some(((_, total, calls), cycle)) => {
            *total += took;
            *calls += 1;
            *cycle += took;
        }
        None => s.stages.push(((stage, took, 1), took)),
    });
}

/// A tick is over: what took the longest since the last one, when somebody wants to know.
pub fn cycle(tell: bool) -> String {
    STATE.with_borrow_mut(|s| {
        let mut worst: Vec<(&'static str, Duration)> = Vec::new();
        for ((name, ..), cycle) in &mut s.stages {
            let took = std::mem::take(cycle);
            // "tick" is the sum of its own
            if tell && *name != "tick" && took.as_millis() > 0 {
                worst.push((name, took));
            }
        }
        worst.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
        worst.iter().take(4).map(|(n, t)| format!("{n} {} ms", t.as_millis())).collect::<Vec<_>>().join(", ")
    })
}

/// The stages that ran since the last call.
pub fn take() -> Vec<Stage> {
    STATE.with_borrow_mut(|s| {
        let ran = s.stages.iter().filter(|(st, _)| st.2 > 0).map(|(st, _)| *st).collect();
        for (st, _) in &mut s.stages {
            (st.1, st.2) = (Duration::ZERO, 0);
        }
        ran
    })
}

/// With `CERES_PROFILE`, prints the last seconds, every 10 s.
pub fn report<'a>(seconds: impl Iterator<Item = (Duration, &'a [Stage])>) {
    if !enabled() {
        return;
    }
    let due = STATE.with_borrow_mut(|s| {
        let due = s.printed.is_some_and(|t| t.elapsed().as_secs_f32() >= 9.9);
        if due || s.printed.is_none() {
            s.printed = Some(Instant::now());
        }
        due
    });
    if !due {
        return;
    }
    let (mut secs, mut all): (f64, Vec<Stage>) = (0.0, Vec::new());
    for (took, stages) in seconds {
        secs += took.as_secs_f64();
        for (name, total, calls) in stages {
            match all.iter_mut().find(|(n, ..)| n == name) {
                Some(a) => (a.1, a.2) = (a.1 + *total, a.2 + calls),
                None => all.push((name, *total, *calls)),
            }
        }
    }
    all.sort_by_key(|(_, total, _)| std::cmp::Reverse(*total));
    let parts: Vec<String> = all
        .iter()
        .map(|(name, total, calls)| (name, total.as_secs_f64(), *calls as f64))
        // the ones under 0.5 ms/s are left out
        .filter(|(_, total, _)| total * 1000.0 / secs >= 0.5)
        .map(|(name, total, calls)| {
            format!("{name} {:.1} ms/s ({:.0}/s, {:.1} µs each)", total * 1000.0 / secs, calls / secs, total * 1e6 / calls)
        })
        .collect();
    crate::logfile::log(&format!("[Prof] {}", parts.join(" | ")));
}
