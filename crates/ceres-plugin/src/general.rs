//! The clock, chance, and other plugins.

use crate::*;
use std::cell::Cell;

/// Milliseconds since 1970 (UTC). For how long something takes in the game, prefer ticks.
pub fn now() -> u64 {
    call(json!({"op": "time"}))["ms"].as_u64().unwrap_or(0)
}

thread_local!(static SEED: Cell<Option<u64>> = const { Cell::new(None) });

/// splitmix64, started with a number from the server
fn next() -> u64 {
    SEED.with(|seed| {
        let old = seed.get().unwrap_or_else(|| call(json!({"op": "random"}))["value"].as_u64().unwrap_or(1));
        let state = old.wrapping_add(0x9e37_79b9_7f4a_7c15);
        seed.set(Some(state));
        let z = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    })
}

/// A random whole number from 0 to `below - 1` (0 when `below` is 0).
pub fn random(below: u32) -> u32 {
    ((next() >> 32) * below as u64 >> 32) as u32
}

/// A random number from 0.0 up to (not including) 1.0.
pub fn random_f64() -> f64 {
    (next() >> 11) as f64 / (1u64 << 53) as f64
}

/// True this many times in a hundred.
pub fn chance(percent: f64) -> bool {
    random_f64() * 100.0 < percent
}

/// Puts a list in random order.
pub fn shuffle<T>(list: &mut [T]) {
    for i in (1..list.len()).rev() {
        list.swap(i, random(i as u32 + 1) as usize);
    }
}

/// Asks another plugin something: its [`Plugin::on_request`] runs now and the answer comes back.
/// Err: no such plugin (put it in `depend:` of plugin.yml), or it refused. A plugin that is waiting
/// for your answer cannot be asked back: send it what it needs in `data`.
pub fn call_plugin(plugin: &str, name: &str, data: Value) -> Result<Value, String> {
    try_call(json!({"op": "plugin.call", "plugin": plugin, "name": name, "data": data})).map(|v| v["answer"].clone())
}

/// Tells every other plugin something ([`Plugin::on_plugin_event`]), after the current event.
pub fn emit(name: &str, data: Value) {
    call(json!({"op": "plugin.emit", "name": name, "data": data}));
}
