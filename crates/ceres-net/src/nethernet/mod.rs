//! NetherNet transport: WebRTC data channels negotiated over HTTP or HTTPS on the server port (TCP).
//!
//! Flow (same as altay/network's EndpointHandler):
//!   GET  /v1/join            -> JSON server status (server list)
//!   POST /v1/join/{networkId} with an SDP offer -> SDP answer (candidates included, no trickle)
//! Then ICE + DTLS + SCTP. The client opens "ReliableDataChannel" (ordered) and
//! "UnreliableDataChannel". Every message carries one leading byte = number of segments still to
//! come; the reassembled payload is a game batch exactly like RakNet's, minus the 0xFE byte.
//!
//! WebRTC runs on its own tokio runtime thread and talks to the game loop through channels.
//!
//! Ported from altayofficial/Network (nethernet), GPL-3.0.

use crate::counters::{self, NET};
use crate::transport::{self, EventsIn, EventsOut, Mail, NetEvent, SessionId, Transport};
use bytes::BytesMut;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::peer_connection::{
    PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder, RTCIceGatheringState,
    RTCPeerConnectionState, RTCSessionDescription, SettingEngineBuilder,
};

mod assembler;
mod http;
mod identity;
mod peer;
mod sdp;
mod tls;

use assembler::*;
use http::*;
use peer::*;
use sdp::*;
use tls::Tls;

static IDENTITY: std::sync::LazyLock<identity::ServerIdentity> = std::sync::LazyLock::new(|| {
    identity::ServerIdentity::load_or_generate(std::path::Path::new("nethernet.key"), "self")
});

/// Certificate chain and private key (PEM) of the signalling port; None: plain HTTP only.
static TLS: Mutex<Option<Arc<Tls>>> = Mutex::new(None);

/// Refuse offers that carry no client identity (see identity.rs). Set from the server's config.
static REQUIRE_IDENTITY: AtomicBool = AtomicBool::new(false);

/// UDP ports the WebRTC media of each player may use (one per player). Fixed, so they can be
/// forwarded on a router for players joining from outside the local network.
static UDP_PORTS: Mutex<(u16, u16)> = Mutex::new((19300, 19399));
static NEXT_PORT: AtomicU64 = AtomicU64::new(0);
/// Public address to offer besides the local ones (empty: the address the player typed, when public).
static PUBLIC_IP: Mutex<String> = Mutex::new(String::new());

pub fn set_udp_ports(first: u16, last: u16) {
    *UDP_PORTS.lock().unwrap() = (first.min(last), first.max(last));
}

pub fn set_public_ip(ip: &str) {
    *PUBLIC_IP.lock().unwrap() = ip.trim().to_string();
}

/// Answer HTTPS as well as HTTP on the signalling port.
pub fn set_certificate(cert: &std::path::Path, key: &std::path::Path) -> Result<(), String> {
    *TLS.lock().unwrap() = Some(Arc::new(Tls::load(cert, key)?));
    Ok(())
}

pub fn set_require_identity(on: bool) {
    REQUIRE_IDENTITY.store(on, Ordering::Relaxed);
}

/// How long a player who was told to leave has to read why: closing at once loses what was just sent, and the game
/// shows a connection error instead of the message. The client closes by itself as soon as it reads it.
const GOODBYE: Duration = Duration::from_millis(1500);

const RELIABLE_CHANNEL: &str = "ReliableDataChannel";
const MAX_MESSAGE_SIZE: usize = 262144;
const MAX_PACKET_SIZE: usize = 4 * 1024 * 1024;
const MAX_HTTP_BODY: usize = 1024 * 1024;
const GATHERING_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct Status {
    motd: String,
    online: usize,
    max: usize,
    level: String,
    game_type: i32,
    nonce: String,
}

enum Cmd {
    Mail(Mail),
    Close,
}

struct Session {
    pc: Arc<dyn PeerConnection>,
    /// what the task that sends to this player has to do; None until the channel opens
    mail: Option<mpsc::UnboundedSender<Cmd>>,
    max_payload: usize,
}

type Sessions = Arc<Mutex<HashMap<SessionId, Session>>>;

pub struct NetherNetServer {
    events: EventsOut,
    sessions: Sessions,
    status: Arc<Mutex<Status>>,
}

impl NetherNetServer {
    pub fn start(bind: SocketAddr, first_session_id: SessionId, level: &str, game_type: i32) -> std::io::Result<Self> {
        let (ev_tx, events) = transport::events();
        let sessions: Sessions = Arc::new(Mutex::new(HashMap::new()));
        let nonce: String = (0..16).map(|_| format!("{:02x}", rand::random::<u8>())).collect();
        let status = Arc::new(Mutex::new(Status {
            motd: String::new(),
            online: 0,
            max: 0,
            level: level.to_string(),
            game_type,
            nonce,
        }));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(2, 8))
            .enable_all()
            .thread_name("nethernet")
            .build()?;
        let listener = rt.block_on(TcpListener::bind(bind))?;
        let (st, all) = (status.clone(), sessions.clone());
        let tls = TLS.lock().unwrap().clone();
        std::thread::Builder::new().name("nethernet".into()).spawn(move || {
            rt.block_on(async move {
                let next_id = Arc::new(AtomicU64::new(first_session_id));
                loop {
                    let Ok((stream, peer)) = listener.accept().await else {
                        // out of file descriptors: trying again at once would only burn the processor
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    };
                    let (tls, sessions, ev_tx, st, next_id) = (tls.clone(), all.clone(), ev_tx.clone(), st.clone(), next_id.clone());
                    tokio::spawn(async move {
                        if let Err(e) = serve(stream, peer, tls, sessions, ev_tx, st, next_id).await
                            && crate::debug_enabled()
                        {
                            eprintln!("[NetherNet] {peer}: {e}");
                        }
                    });
                }
            });
        })?;
        Ok(NetherNetServer { events, sessions, status })
    }
}

impl NetherNetServer {
    fn tell(&self, id: SessionId, cmd: Cmd) {
        if let Some(mail) = self.sessions.lock().unwrap().get(&id).and_then(|s| s.mail.as_ref()) {
            let _ = mail.send(cmd);
        }
    }
}

impl Transport for NetherNetServer {
    fn name(&self) -> &'static str {
        "NetherNet"
    }

    fn wake(&mut self, who: std::thread::Thread) {
        self.events.wake(who);
    }

    fn poll(&mut self, out: &mut Vec<NetEvent>) {
        self.events.take(out);
    }

    fn send(&mut self, id: SessionId, mail: Mail) {
        self.tell(id, Cmd::Mail(mail));
    }

    fn flush(&mut self) {}

    fn close(&mut self, id: SessionId) {
        self.tell(id, Cmd::Close);
    }

    fn backlog(&self) -> usize {
        self.events.waiting()
    }

    fn set_status(&mut self, motd: &str, online: usize, max: usize) {
        let mut s = self.status.lock().unwrap();
        s.motd = motd.to_string();
        s.online = online;
        s.max = max;
    }
}

/// The task that sends to one player, in order. `max`: what fits in a message besides its first byte.
async fn send_mail(id: SessionId, dc: Arc<dyn DataChannel>, max: usize, mut mail: mpsc::UnboundedReceiver<Cmd>, sessions: Sessions) {
    let mut told = false;
    while let Some(cmd) = mail.recv().await {
        let Cmd::Mail(m) = cmd else {
            told = true;
            break;
        };
        let mut messages = Vec::new();
        m(&mut |payload| {
            counters::add(&NET.batches_out, 1);
            counters::add(&NET.batch_bytes_out, payload.len());
            let segments = payload.len().div_ceil(max).max(1);
            if segments > 256 {
                eprintln!("[NetherNet] session {id}: packet of {} bytes is too large", payload.len());
                return;
            }
            let mut left = (segments - 1) as u8;
            let mut parts = payload.chunks(max);
            loop {
                let part = parts.next().unwrap_or_default();
                let mut m = BytesMut::with_capacity(part.len() + 1);
                m.extend_from_slice(&[left]);
                m.extend_from_slice(part);
                messages.push(m);
                if left == 0 {
                    break;
                }
                left -= 1;
            }
        });
        for m in messages {
            counters::add(&NET.datagram_bytes_out, m.len());
            if let Err(e) = dc.send(m).await {
                eprintln!("[NetherNet] session {id}: send failed: {e}");
                break;
            }
        }
    }
    // told to close, or the session is already gone
    let s = sessions.lock().unwrap().remove(&id);
    if let Some(s) = s {
        if told {
            tokio::time::sleep(GOODBYE).await;
        }
        let _ = s.pc.close().await;
    }
}
