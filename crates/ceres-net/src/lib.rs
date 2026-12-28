//! Network transports. Every transport implements [`transport::Transport`] so the game layer
//! never knows whether a player came in over RakNet or NetherNet.

// println!/eprintln! of this crate go through the shared console (colours, log file)
#[allow(unused_macros)]
macro_rules! println {
    () => { crate::say("", false) };
    ($($t:tt)*) => { crate::say(&format!($($t)*), false) };
}
#[allow(unused_macros)]
macro_rules! eprintln {
    () => { crate::say("", true) };
    ($($t:tt)*) => { crate::say(&format!($($t)*), true) };
}

pub mod counters;
pub mod nethernet;
pub mod raknet;
pub mod transport;

pub use counters::{LinkStats, NET, Totals};
pub use nethernet::NetherNetServer;
pub use raknet::{Line, RakNetClient, RakNetServer};
pub use transport::{Mail, NetEvent, SessionId, Transport};

/// Lines a second this crate may write: anybody can make it speak, by sending rubbish to the port.
const LINES_PER_SECOND: u32 = 40;

/// Counts lines in the current second.
struct Quota {
    since: std::time::Instant,
    lines: u32,
}

impl Quota {
    /// Whether one more line may be written, and how many were left out of the second that ended.
    fn take(&mut self, now: std::time::Instant) -> (bool, u32) {
        let mut hidden = 0;
        if now.duration_since(self.since).as_secs() >= 1 {
            hidden = self.lines.saturating_sub(LINES_PER_SECOND);
            *self = Quota { since: now, lines: 0 };
        }
        self.lines = self.lines.saturating_add(1);
        (self.lines <= LINES_PER_SECOND, hidden)
    }
}

fn may_write() -> bool {
    static QUOTA: std::sync::LazyLock<std::sync::Mutex<Quota>> =
        std::sync::LazyLock::new(|| std::sync::Mutex::new(Quota { since: std::time::Instant::now(), lines: 0 }));
    let (allowed, hidden) = QUOTA.lock().unwrap_or_else(|e| e.into_inner()).take(std::time::Instant::now());
    if hidden > 0 {
        ceres_codec::console::line(&format!("[Net] {hidden} more lines like these were left out"), true);
    }
    allowed
}

pub(crate) fn say(line: &str, error: bool) {
    if may_write() {
        ceres_codec::console::line(line, error);
    }
}

/// Where the transports send their important lines (the server's log file); stderr by default.
static LOG_SINK: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

pub fn set_log_sink(sink: fn(&str)) {
    let _ = LOG_SINK.set(sink);
}

pub(crate) fn log(line: &str) {
    match LOG_SINK.get() {
        Some(sink) if may_write() => sink(line),
        Some(_) => {}
        None => eprintln!("{line}"),
    }
}

/// `CERES_DEBUG=1` turns on verbose transport logs (handshakes, SDP dumps).
pub fn debug_enabled() -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var_os("CERES_DEBUG").is_some());
    *ON
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flood_does_not_fill_the_log() {
        let start = std::time::Instant::now();
        let mut q = Quota { since: start, lines: 0 };
        let written = (0..1000).filter(|_| q.take(start).0).count();
        assert_eq!(written, LINES_PER_SECOND as usize);
        assert_eq!(q.take(start + std::time::Duration::from_secs(1)), (true, 1000 - LINES_PER_SECOND));
        assert_eq!(q.take(start + std::time::Duration::from_secs(1)), (true, 0));
    }
}
