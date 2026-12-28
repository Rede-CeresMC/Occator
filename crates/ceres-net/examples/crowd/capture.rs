//! `capture=<file>`: one of each kind of packet the bots send, as `PROTOCOL < id hex`, for
//! tools/protocol_check.py to compare with what Mojang documents.

use ceres_codec::binary::R;
use std::collections::HashMap;
use std::io::Write;
use std::sync::{Mutex, OnceLock};

/// Of each kind, and of each length of it.
const EACH: u32 = 12;

struct Capture {
    file: std::fs::File,
    kinds: HashMap<u32, u32>,
}

static CAPTURE: OnceLock<Mutex<Capture>> = OnceLock::new();

pub fn start(path: &str) {
    let file = std::fs::File::create(path).expect("capture file");
    let _ = CAPTURE.set(Mutex::new(Capture { file, kinds: HashMap::new() }));
}

pub fn sent(pk: &[u8]) {
    let Some(c) = CAPTURE.get() else { return };
    let mut r = R::new(pk);
    let id = r.uvarint().unwrap_or(0) & 0x3ff;
    if id == 1 {
        return; // the login is a token, not fields
    }
    let mut c = c.lock().unwrap();
    // now and then one more, for they change along the way
    let n = c.kinds.entry(id).or_default();
    *n += 1;
    if *n <= EACH || *n % 1000 == 0 {
        let hex: String = r.rest().iter().map(|b| format!("{b:02x}")).collect();
        let _ = writeln!(c.file, "{} < {id} {hex}", ceres_protocol::NEWEST_PROTOCOL);
    }
}
