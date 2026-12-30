//! What the person running the server sees: a panel with tabs, a plain coloured console with one line
//! of numbers under it, or (output to a file, a hosting page, a test) just the lines, as always.
//!
//! The panel and the simple console run on a thread of their own. The game only hands over lines
//! (`push`) and, once a second, a `Snapshot`; it never waits for the terminal.

mod complete;
mod entry;
mod input;
mod panel;
mod simple;
mod style;

use entry::Entry;

use crate::lang::tr;
use std::collections::VecDeque;
use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

/// lines one can go back to
const KEEP: usize = 5000;
const SMALLEST: (u16, u16) = (60, 12);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Look {
    Panel,
    Simple,
    Lines,
}

impl Look {
    /// As written in server.properties; None: whatever fits the terminal.
    pub fn named(name: &str) -> Option<Look> {
        match name.trim().to_ascii_lowercase().as_str() {
            "painel" | "panel" => Some(Look::Panel),
            "simples" | "simple" => Some(Look::Simple),
            "linhas" | "lines" => Some(Look::Lines),
            _ => None,
        }
    }
}

#[derive(Clone, Default)]
pub struct PlayerRow {
    pub name: String,
    pub ping: Option<f32>,
    pub device: &'static str,
    pub world: String,
    pub mode: String,
    pub op: bool,
    pub minutes: u64,
}

#[derive(Clone, Default)]
pub struct WorldRow {
    pub folder: String,
    pub open: bool,
    pub default: bool,
    pub players: usize,
    pub chunks: usize,
    pub mb: f32,
}

#[derive(Clone, Default)]
pub struct EventRow {
    pub name: String,
    /// of each tick, in milliseconds
    pub each: f32,
    pub worst: f32,
    pub per_second: f32,
}

#[derive(Clone, Default)]
pub struct PluginRow {
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub all: EventRow,
    pub events: Vec<EventRow>,
}

/// How the server is, once a second.
#[derive(Clone, Default)]
pub struct Snapshot {
    pub name: String,
    pub port: u16,
    pub max: usize,
    pub up: u64,
    pub tps: f32,
    /// milliseconds of work a tick, the middle one and the worst of the last seconds
    pub tick: f32,
    pub worst: f32,
    /// work of a tick in each of the last seconds, oldest first
    pub history: Vec<f32>,
    pub cpu: f32,
    pub memory: f32,
    pub kb_in: f32,
    pub kb_out: f32,
    pub players: Vec<PlayerRow>,
    pub worlds: Vec<WorldRow>,
    pub plugins: Vec<PluginRow>,
    pub commands: Arc<Commands>,
}

/// To complete what is typed.
#[derive(Default)]
pub struct Commands {
    pub list: Vec<ceres_protocol::CommandSpec>,
    pub enums: Vec<(String, Vec<String>)>,
}

struct Shared {
    lines: VecDeque<Entry>,
    /// how many there have been
    total: u64,
    snapshot: Option<Arc<Snapshot>>,
    /// goes up with each snapshot
    version: u64,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { lines: VecDeque::new(), total: 0, snapshot: None, version: 0 });
static ACTIVE: AtomicBool = AtomicBool::new(false);
static DREW: AtomicBool = AtomicBool::new(false);
static CLOSING: AtomicBool = AtomicBool::new(false);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether something is drawn on the terminal: lines must not be written over it.
pub fn active() -> bool {
    ACTIVE.load(SeqCst)
}

/// Whether something was ever drawn there: from then on server.log keeps every line, also after the
/// terminal is gone.
pub fn drew() -> bool {
    DREW.load(SeqCst)
}

/// A line for whoever is looking. The game hands them over from any thread.
pub fn push(text: &str, error: bool) {
    let at = crate::clock::time();
    let mut s = shared();
    // the time is only told once in a message of several lines
    for (i, line) in text.split('\n').filter(|l| !l.trim().is_empty()).enumerate() {
        if s.lines.len() >= KEEP {
            s.lines.pop_front();
        }
        s.lines.push_back(Entry::new(if i == 0 { at.clone() } else { " ".repeat(at.len()) }, line, error));
        s.total += 1;
    }
}

pub fn publish(snapshot: Snapshot) {
    let mut s = shared();
    s.snapshot = Some(Arc::new(snapshot));
    s.version += 1;
}

/// What this terminal can show, or less when asked for. Hosting pages (Pterodactyl and others) read
/// the lines as they come.
pub fn look(asked: Option<Look>) -> Look {
    match (best_look(), asked) {
        (Look::Panel, Some(l)) => l,
        (Look::Simple, Some(Look::Lines)) => Look::Lines,
        (best, _) => best,
    }
}

fn best_look() -> Look {
    let (input, output) = (std::io::stdin().is_terminal(), std::io::stdout().is_terminal());
    let hosted = ["P_SERVER_UUID", "PTERODACTYL"].iter().any(|k| std::env::var_os(k).is_some());
    let dumb = cfg!(unix) && std::env::var("TERM").is_ok_and(|t| t == "dumb" || t.is_empty());
    if !input || !output || hosted || dumb {
        return Look::Lines;
    }
    match crossterm::terminal::size() {
        Ok((w, h)) if w >= SMALLEST.0 && h >= SMALLEST.1 => Look::Panel,
        Ok(_) => Look::Simple,
        Err(_) => Look::Lines,
    }
}

/// Starts it and gives where the typed commands come from.
pub fn start(look: Look) -> Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    let named = std::thread::Builder::new().name("console".into());
    if look == Look::Lines {
        named.spawn(move || read_lines(tx)).ok();
        return rx;
    }
    // what breaks on any thread is a line like the others; on the one of the game, the end
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !active() {
            return before(info);
        }
        let text = format!("[Server] panicked: {}", info.to_string().replace('\n', " "));
        crate::logfile::log(&text);
        if std::thread::current().name() == Some("main") {
            stop();
        }
    }));
    ACTIVE.store(true, SeqCst);
    DREW.store(true, SeqCst);
    let ui = tx.clone();
    let run = move || {
        let done = match look {
            Look::Panel => panel::run(&ui),
            _ => simple::run(&ui),
        };
        ACTIVE.store(false, SeqCst);
        if let Err(e) = done {
            crate::colors::print(&tr!("[Server] painel desligado: {e}", "[Server] panel off: {e}"), true);
            read_lines(ui);
        }
    };
    match named.spawn(run) {
        Ok(t) => *THREAD.lock().unwrap_or_else(|e| e.into_inner()) = Some(t),
        Err(_) => ACTIVE.store(false, SeqCst),
    }
    rx
}

/// Lines typed (or sent by another program), as they come.
fn read_lines(tx: Sender<String>) {
    let stdin = std::io::stdin();
    let mut line = String::new();
    while stdin.read_line(&mut line).map(|n| n > 0).unwrap_or(false) {
        if tx.send(line.trim().to_string()).is_err() {
            break;
        }
        line.clear();
    }
}

fn closing() -> bool {
    CLOSING.load(SeqCst)
}

/// Gives the terminal back as it was. The panel had a screen of its own: its last lines stay on the
/// normal one, so that what went wrong can be read after it closes.
pub fn stop() {
    if !active() {
        return;
    }
    CLOSING.store(true, SeqCst);
    let thread = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(t) = thread.filter(|t| t.thread().id() != std::thread::current().id()) {
        // the window was closed: reading a terminal that is gone never ends, and there is nothing to put back
        let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
        while !t.is_finished() && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    ACTIVE.store(false, SeqCst);
}
