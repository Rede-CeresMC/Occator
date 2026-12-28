//! What the game layer sees of the network: it never knows whether a player came in over RakNet or
//! NetherNet. Transports run on threads of their own; the game loop only takes events and hands out mail.

use crate::counters::LinkStats;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, OnceLock};

pub type SessionId = u64;

pub enum NetEvent {
    /// A client finished the transport handshake and may now send game packets. The last field is
    /// the client key the transport proved the peer holds (NetherNet identity), if any.
    Connected(SessionId, SocketAddr, Option<String>),
    /// One game-layer payload (the bytes after RakNet's 0xFE / NetherNet's message framing) and when
    /// it came: the game loop may take it much later.
    Packet(SessionId, Vec<u8>, std::time::Instant),
    Disconnected(SessionId, String),
}

/// Makes the payloads of one session and gives them, in order, to the function it receives. The
/// transport runs it on one of its threads: compressing and encrypting do not cost the game loop
/// anything. The mail of a session is run in the order it was sent.
pub type Mail = Box<dyn FnOnce(&mut dyn FnMut(&[u8])) + Send>;

pub trait Transport {
    fn name(&self) -> &'static str;
    /// The thread to unpark when there are events to take.
    fn wake(&mut self, who: std::thread::Thread);
    /// Takes what happened since the last call; never waits.
    fn poll(&mut self, out: &mut Vec<NetEvent>);
    /// It may wait for the next `flush`.
    fn send(&mut self, id: SessionId, mail: Mail);
    /// Hands the mail over to the threads that send it.
    fn flush(&mut self);
    /// Ends a session, after the mail it already has.
    fn close(&mut self, id: SessionId);
    fn set_status(&mut self, motd: &str, online: usize, max: usize);
    /// How each connection was at most a second ago, for the transports that measure it.
    fn links(&self, _out: &mut Vec<(SessionId, LinkStats)>) {}
    /// Events the game loop did not take yet.
    fn backlog(&self) -> usize;
}

/// Where the threads of a transport put their events; it wakes the game loop.
#[derive(Clone)]
pub(crate) struct EventsIn {
    events: Sender<NetEvent>,
    shared: Arc<Waiting>,
}

/// The game loop's end of it.
pub(crate) struct EventsOut {
    events: Receiver<NetEvent>,
    shared: Arc<Waiting>,
}

#[derive(Default)]
struct Waiting {
    /// events the game loop did not take yet
    count: AtomicUsize,
    game: OnceLock<std::thread::Thread>,
}

pub(crate) fn events() -> (EventsIn, EventsOut) {
    let (tx, rx) = std::sync::mpsc::channel();
    let shared = Arc::new(Waiting::default());
    (EventsIn { events: tx, shared: shared.clone() }, EventsOut { events: rx, shared })
}

impl EventsIn {
    pub(crate) fn send(&self, e: NetEvent) {
        self.shared.count.fetch_add(1, Relaxed);
        let _ = self.events.send(e);
        if let Some(game) = self.shared.game.get() {
            game.unpark();
        }
    }

    /// How many the game loop still has to take.
    pub(crate) fn waiting(&self) -> usize {
        self.shared.count.load(Relaxed)
    }
}

impl EventsOut {
    pub(crate) fn waiting(&self) -> usize {
        self.shared.count.load(Relaxed)
    }

    pub(crate) fn wake(&self, game: std::thread::Thread) {
        let _ = self.shared.game.set(game);
    }

    pub(crate) fn take(&self, out: &mut Vec<NetEvent>) {
        let before = out.len();
        out.extend(self.events.try_iter());
        self.shared.count.fetch_sub(out.len() - before, Relaxed);
    }
}
