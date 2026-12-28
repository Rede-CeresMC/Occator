//! `CERES_RECORD=<folder>`: keeps what each player's game sends, to study what a client does. Off by
//! default.
//!
//! One file per connection, without the player's name: a first line with the protocol, then
//! `milliseconds packet-number hex` per packet. What people write or say (login, chat, commands, forms,
//! signs, books, names of items) and skins are never kept.

use super::*;
use std::io::Write;

/// Login, Text, CommandRequest, ModalFormResponse, BlockActorData, BookEdit, PlayerSkin, FilterText,
/// ScriptMessage
const PRIVATE: [u32; 9] = [0x01, 0x09, 0x4d, 0x65, 0x38, 0x61, 0x5d, 0xa3, 0xb1];
const FILE_LIMIT: u64 = 256 << 20;

pub(crate) struct Recorder {
    folder: std::path::PathBuf,
    files: HashMap<SessionId, File>,
}

struct File {
    out: std::io::BufWriter<std::fs::File>,
    since: Instant,
    size: u64,
}

impl Recorder {
    pub(crate) fn from_env() -> Option<Recorder> {
        let folder = std::path::PathBuf::from(std::env::var_os("CERES_RECORD")?);
        if let Err(e) = std::fs::create_dir_all(&folder) {
            eprintln!("[Record] {}: {e}", folder.display());
            return None;
        }
        println!("[Record] WARNING: what the players' games send is being kept in {} (not chat, commands or logins)", folder.display());
        Some(Recorder { folder, files: HashMap::new() })
    }

    /// `protocol`: of a player who is in the game.
    pub(crate) fn packet(&mut self, sid: SessionId, protocol: Option<u32>, id: u32, bytes: &[u8]) {
        let Some(protocol) = protocol.filter(|_| !PRIVATE.contains(&id)) else { return };
        if let std::collections::hash_map::Entry::Vacant(place) = self.files.entry(sid) {
            let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let Ok(f) = std::fs::File::create(self.folder.join(format!("{secs}-{sid}.rec"))) else { return };
            let mut out = std::io::BufWriter::new(f);
            let _ = writeln!(out, "occator-record 1 {protocol}");
            place.insert(File { out, since: Instant::now(), size: 0 });
        }
        let f = self.files.get_mut(&sid).unwrap();
        if f.size > FILE_LIMIT {
            return;
        }
        let mut line = format!("{} {id:02x} ", f.since.elapsed().as_millis());
        for b in bytes {
            line.push(char::from_digit((b >> 4) as u32, 16).unwrap());
            line.push(char::from_digit((b & 15) as u32, 16).unwrap());
        }
        f.size += line.len() as u64;
        let _ = writeln!(f.out, "{line}");
    }

    pub(crate) fn over(&mut self, sid: SessionId) {
        self.files.remove(&sid);
    }
}
