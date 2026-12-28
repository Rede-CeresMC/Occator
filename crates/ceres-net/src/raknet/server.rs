//! The RakNet server. One thread reads the socket; others run the mail of the sessions (each session
//! belongs to one of them), send, confirm and repeat. The game loop only sees [`RakNetServer`].

use super::*;
use crate::transport::{self, EventsIn, EventsOut, Mail};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

pub struct RakNetServer {
    shared: Arc<Shared>,
    events: EventsOut,
    senders: Vec<Sender<Job>>,
    /// mail for each of them, handed over together: waking a thread costs more than the rest
    waiting: Vec<Vec<(SessionId, Mail)>>,
}

/// What every thread of the server looks at.
struct Shared {
    sock: UdpSocket,
    guid: u64,
    port: u16,
    pong: RwLock<Vec<u8>>,
    start: Instant,
    /// the server is gone: threads end
    stop: AtomicBool,
    /// how the connections are, written by each sending thread once a second
    links: Vec<Mutex<Vec<(SessionId, LinkStats)>>>,
}

impl Shared {
    fn send(&self, d: &[u8], to: SocketAddr) {
        counters::add(&NET.datagrams_out, 1);
        counters::add(&NET.datagram_bytes_out, d.len());
        let _ = self.sock.send_to(d, to);
    }
}

/// One session, shared by the thread that reads and the one that sends.
struct Link {
    id: SessionId,
    addr: SocketAddr,
    /// finished the handshake
    connected: AtomicBool,
    /// ended: whoever still has it forgets it
    over: AtomicBool,
    session: Mutex<Session>,
}

impl Link {
    fn session(&self) -> MutexGuard<'_, Session> {
        self.session.lock().unwrap_or_else(|e| e.into_inner())
    }
}

enum Job {
    New(Arc<Link>),
    Mail(Vec<(SessionId, Mail)>),
    Close(SessionId),
}

const SOCKET_BUFFER: usize = 8 << 20;

/// Threads that send: half of the processors, between 1 and 8.
fn sending_threads() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get() / 2).clamp(1, 8)
}

impl RakNetServer {
    pub fn bind(addr: SocketAddr, first_session_id: SessionId) -> std::io::Result<Self> {
        let sock = UdpSocket::bind(addr)?;
        // what arrives while the reader is busy waits here; the system's default (about 200 KB)
        // overflows when many players join together. The system may give less than asked.
        let options = socket2::SockRef::from(&sock);
        let _ = options.set_recv_buffer_size(SOCKET_BUFFER);
        let _ = options.set_send_buffer_size(SOCKET_BUFFER);
        sock.set_read_timeout(Some(Duration::from_millis(50)))?;
        let shared = Arc::new(Shared {
            guid: rand::random::<u64>(),
            port: sock.local_addr()?.port(),
            sock,
            pong: RwLock::new(Vec::new()),
            start: Instant::now(),
            stop: AtomicBool::new(false),
            links: (0..sending_threads()).map(|_| Mutex::default()).collect(),
        });
        let (events_in, events) = transport::events();
        let mut senders = Vec::new();
        for n in 0..sending_threads() {
            let (tx, rx) = mpsc::channel();
            let post = Post { n, shared: shared.clone(), events: events_in.clone(), links: HashMap::new(), out: Datagrams::default() };
            std::thread::Builder::new().name(format!("raknet-out-{n}")).spawn(move || post.run(rx))?;
            senders.push(tx);
        }
        let reader = Reader::new(shared.clone(), events_in, senders.clone(), first_session_id);
        std::thread::Builder::new().name("raknet-in".into()).spawn(move || reader.run())?;
        let waiting = senders.iter().map(|_| Vec::new()).collect();
        Ok(RakNetServer { shared, events, senders, waiting })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.shared.sock.local_addr()
    }

    fn thread_of(&self, id: SessionId) -> usize {
        id as usize % self.senders.len()
    }
}

impl Drop for RakNetServer {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
    }
}

impl Transport for RakNetServer {
    fn name(&self) -> &'static str {
        "RakNet"
    }

    fn wake(&mut self, who: std::thread::Thread) {
        self.events.wake(who);
    }

    fn poll(&mut self, out: &mut Vec<NetEvent>) {
        self.events.take(out);
    }

    fn send(&mut self, id: SessionId, mail: Mail) {
        let n = self.thread_of(id);
        self.waiting[n].push((id, mail));
    }

    fn flush(&mut self) {
        for (sender, mail) in self.senders.iter().zip(&mut self.waiting).filter(|(_, m)| !m.is_empty()) {
            let _ = sender.send(Job::Mail(std::mem::take(mail)));
        }
    }

    fn close(&mut self, id: SessionId) {
        self.flush();
        let _ = self.senders[self.thread_of(id)].send(Job::Close(id));
    }

    fn links(&self, out: &mut Vec<(SessionId, LinkStats)>) {
        for l in &self.shared.links {
            out.extend_from_slice(&l.lock().unwrap_or_else(|e| e.into_inner()));
        }
    }

    fn backlog(&self) -> usize {
        self.events.waiting()
    }

    fn set_status(&mut self, motd: &str, online: usize, max: usize) {
        let (guid, port) = (self.shared.guid, self.shared.port);
        let pong = format!(
            "MCPE;{motd};{};{};{online};{max};{guid};Ceres-RS;Creative;1;{port};{};0;",
            ceres_protocol::NEWEST_PROTOCOL,
            ceres_protocol::NEWEST_VERSION,
            port.wrapping_add(1)
        );
        *self.shared.pong.write().unwrap_or_else(|e| e.into_inner()) = pong.into_bytes();
    }
}

// ---------------------------------------------------------------- reading

/// The thread that reads the socket: handshakes, and what the sessions receive.
pub(crate) struct Reader {
    shared: Arc<Shared>,
    links: HashMap<SocketAddr, Arc<Link>>,
    events: EventsIn,
    senders: Vec<Sender<Job>>,
    next_id: SessionId,
    /// sessions that did not finish the handshake
    half_open: usize,
    secret: std::hash::RandomState,
}

impl Reader {
    fn new(shared: Arc<Shared>, events: EventsIn, senders: Vec<Sender<Job>>, next_id: SessionId) -> Reader {
        Reader { shared, links: HashMap::new(), events, senders, next_id, half_open: 0, secret: std::hash::RandomState::new() }
    }

    fn run(mut self) {
        let mut buf = vec![0u8; 2048];
        let mut swept = Instant::now();
        while !self.shared.stop.load(Relaxed) {
            // the game loop is far behind: the rest waits in the socket, and the players' games
            // send again what does not fit there
            if self.events.waiting() > MAX_BACKLOG {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            // an error is a timeout, or an ICMP "unreachable" about someone who left
            if let Ok((n, from)) = self.shared.sock.recv_from(&mut buf) {
                counters::add(&NET.datagrams_in, 1);
                counters::add(&NET.datagram_bytes_in, n);
                if n > 0 {
                    self.take(&buf[..n], from);
                }
            }
            if swept.elapsed() > Duration::from_millis(250) {
                swept = Instant::now();
                self.forget_ended();
            }
        }
    }

    fn take(&mut self, data: &[u8], from: SocketAddr) {
        if data[0] & 0x80 != 0 {
            if let Some(link) = self.links.get(&from).filter(|l| !l.over.load(Relaxed)).cloned() {
                let mut deliver = Vec::new();
                let now = Instant::now();
                let read = {
                    let mut s = link.session();
                    s.last_recv = now;
                    s.handle_datagram(data, now, &mut deliver)
                };
                if let Err(e) = read {
                    counters::add(&NET.bad_datagrams, 1);
                    eprintln!("[RakNet] bad datagram from {from}: {e}");
                    return;
                }
                for body in deliver {
                    if let Err(e) = self.connected(&link, body, now) {
                        eprintln!("[RakNet] bad packet from {from}: {e}");
                    }
                }
                return;
            }
        }
        if let Err(e) = self.offline(data, from) {
            eprintln!("[RakNet] bad offline message from {from}: {e}");
        }
    }

    /// Those the other threads ended.
    fn forget_ended(&mut self) {
        self.links.retain(|_, l| !l.over.load(Relaxed));
        self.half_open = self.links.values().filter(|l| !l.connected.load(Relaxed)).count();
    }

    /// Only who receives at `from` knows it: a forged address cannot answer with it.
    fn cookie(&self, from: SocketAddr) -> u32 {
        std::hash::BuildHasher::hash_one(&self.secret, from) as u32
    }

    fn connection_of(&self, from: &SocketAddr) -> Option<&Arc<Link>> {
        self.links.get(from).filter(|l| l.connected.load(Relaxed) && !l.over.load(Relaxed))
    }

    /// Whether a handshake from this address must bring its cookie: it would end someone's connection,
    /// or there is a flood of them.
    fn needs_cookie(&self, from: &SocketAddr) -> bool {
        self.half_open >= HALF_OPEN_CALM || self.connection_of(from).is_some()
    }

    fn offline(&mut self, data: &[u8], from: SocketAddr) -> Result<(), String> {
        let mut r = R::new(data);
        let id = r.u8()?;
        let guid = self.shared.guid;
        match id {
            ID_UNCONNECTED_PING | ID_UNCONNECTED_PING_OPEN => {
                let ping_time = r.u64_be()?;
                let pong = self.shared.pong.read().unwrap_or_else(|e| e.into_inner());
                let mut w = W::new();
                w.u8(ID_UNCONNECTED_PONG);
                w.u64_be(ping_time);
                w.u64_be(guid);
                w.bytes(&MAGIC);
                w.u16_be(pong.len() as u16);
                w.bytes(&pong);
                self.shared.send(&w.0, from);
            }
            ID_OPEN_CONNECTION_REQUEST_1 => {
                if r.take(16)? != MAGIC {
                    return Err("bad magic".into());
                }
                let protocol = r.u8()?;
                if crate::debug_enabled() {
                    println!(
                        "[RakNet] OpenConnectionRequest1 from {from} (raknet protocol {protocol}, {} bytes)",
                        data.len()
                    );
                }
                if protocol != RAKNET_PROTOCOL {
                    let mut w = W::new();
                    w.u8(ID_INCOMPATIBLE_PROTOCOL);
                    w.u8(RAKNET_PROTOCOL);
                    w.bytes(&MAGIC);
                    w.u64_be(guid);
                    self.shared.send(&w.0, from);
                    return Ok(());
                }
                let mtu = (data.len() + UDP_OVERHEAD).min(MAX_MTU);
                let mut w = W::new();
                w.u8(ID_OPEN_CONNECTION_REPLY_1);
                w.bytes(&MAGIC);
                w.u64_be(guid);
                if self.needs_cookie(&from) {
                    w.u8(1);
                    w.u32_be(self.cookie(from));
                } else {
                    w.u8(0);
                }
                w.u16_be(mtu as u16);
                self.shared.send(&w.0, from);
            }
            ID_OPEN_CONNECTION_REQUEST_2 => {
                if r.take(16)? != MAGIC {
                    return Err("bad magic".into());
                }
                // cookie (4) and "client supports security" (1) before the address, when we gave one
                let cookie = if matches!(data.len(), 39 | 61) {
                    let c = r.u32_be()?;
                    r.u8()?;
                    Some(c)
                } else {
                    None
                };
                skip_address(&mut r)?;
                let mtu = r.u16_be()? as usize;
                if crate::debug_enabled() {
                    println!("[RakNet] OpenConnectionRequest2 from {from} (mtu {mtu})");
                }
                if mtu < MIN_MTU {
                    return Ok(());
                }
                if self.half_open >= HALF_OPEN_MAX || (self.needs_cookie(&from) && cookie != Some(self.cookie(from))) {
                    return Ok(()); // a player who tries again gets one
                }
                if self.connection_of(&from).is_some_and(|l| l.session().since.elapsed() < RECONNECT_AFTER) {
                    return Ok(());
                }
                let mtu = mtu.min(MAX_MTU);
                let mut w = W::new();
                w.u8(ID_OPEN_CONNECTION_REPLY_2);
                w.bytes(&MAGIC);
                w.u64_be(guid);
                write_address(&mut w, &from);
                w.u16_be(mtu as u16);
                w.u8(0);
                self.shared.send(&w.0, from);
                self.open(from, mtu);
            }
            // the game of someone already disconnected goes on sending for a while
            0x80..=0xff => {}
            other => println!("[RakNet] unknown offline message 0x{other:02x} from {from} ({} bytes)", data.len()),
        }
        Ok(())
    }

    /// A session for this address, in place of the one it had.
    fn open(&mut self, from: SocketAddr, mtu: usize) {
        let id = self.next_id;
        self.next_id += 1;
        let link = Arc::new(Link {
            id,
            addr: from,
            connected: AtomicBool::new(false),
            over: AtomicBool::new(false),
            session: Mutex::new(Session::new(from, mtu)),
        });
        self.half_open += 1;
        if let Some(old) = self.links.insert(from, link.clone()) {
            let ended = old.over.swap(true, Relaxed);
            if !old.connected.load(Relaxed) {
                self.half_open -= 1;
            } else if !ended {
                // the same game came back before the old connection timed out
                self.events.send(NetEvent::Disconnected(old.id, "connected again".into()));
            }
        }
        let _ = self.senders[id as usize % self.senders.len()].send(Job::New(link));
    }

    fn connected(&mut self, link: &Arc<Link>, mut body: Vec<u8>, now: Instant) -> Result<(), String> {
        if link.over.load(Relaxed) {
            return Ok(());
        }
        // answered right here: the time it takes is the ping the player sees
        let answer = |w: W, reliability: u8| {
            let mut out = Datagrams::default();
            {
                let mut s = link.session();
                s.queue(&w.0, reliability);
                s.pack(Instant::now(), &mut out);
            }
            out.drain(|d| self.shared.send(d, link.addr));
        };
        match body.first() {
            Some(&ID_CONNECTED_PING) => {
                let t = R::new(&body[1..]).u64_be()?;
                let mut w = W::new();
                w.u8(ID_CONNECTED_PONG);
                w.u64_be(t);
                w.u64_be(self.shared.start.elapsed().as_millis() as u64);
                answer(w, UNRELIABLE);
            }
            Some(&ID_CONNECTION_REQUEST) => {
                if crate::debug_enabled() {
                    println!("[RakNet] ConnectionRequest from {}", link.addr);
                }
                let mut r = R::new(&body[1..]);
                let _client_guid = r.u64_be()?;
                let t = r.u64_be()?;
                let mut w = W::new();
                w.u8(ID_CONNECTION_REQUEST_ACCEPTED);
                write_address(&mut w, &link.addr);
                w.u16_be(0);
                let local: SocketAddr = "127.0.0.1:0".parse().unwrap();
                let dummy: SocketAddr = "0.0.0.0:0".parse().unwrap();
                for i in 0..20 {
                    write_address(&mut w, if i == 0 { &local } else { &dummy });
                }
                w.u64_be(t);
                w.u64_be(now_ms());
                answer(w, RELIABLE);
            }
            Some(&ID_NEW_INCOMING_CONNECTION) => {
                link.session().connected = true;
                if !link.connected.swap(true, Relaxed) {
                    self.half_open = self.half_open.saturating_sub(1);
                    self.events.send(NetEvent::Connected(link.id, link.addr, None));
                }
            }
            Some(&ID_DISCONNECTION_NOTIFICATION) => {
                if !link.over.swap(true, Relaxed) && link.connected.load(Relaxed) {
                    self.events.send(NetEvent::Disconnected(link.id, "client disconnect".into()));
                }
            }
            Some(&ID_GAME) if link.connected.load(Relaxed) => {
                body.drain(..1);
                counters::add(&NET.batches_in, 1);
                counters::add(&NET.batch_bytes_in, body.len());
                self.events.send(NetEvent::Packet(link.id, body, now));
            }
            _ => {}
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- sending

/// A thread that sends, with the sessions that belong to it.
struct Post {
    /// which of them
    n: usize,
    shared: Arc<Shared>,
    events: EventsIn,
    links: HashMap<SessionId, Mailbox>,
    out: Datagrams,
}

/// A session and the mail it has no room for yet. Mail is small until it is opened (the chunks in it
/// are shared by everyone who gets them), and it is opened in order, only when it can go.
struct Mailbox {
    link: Arc<Link>,
    mail: VecDeque<(Instant, Mail)>,
}

impl Mailbox {
    /// Opens what there is room for and leaves the datagrams that may go now in `out`.
    fn open(&mut self, now: Instant, out: &mut Datagrams) {
        let mut bodies = Vec::new();
        let mut room = self.link.session().room();
        while room {
            let Some((_, mail)) = self.mail.pop_front() else { break };
            mail(&mut |payload| {
                counters::add(&NET.batches_out, 1);
                counters::add(&NET.batch_bytes_out, payload.len());
                let mut body = Vec::with_capacity(payload.len() + 1);
                body.push(ID_GAME);
                body.extend_from_slice(payload);
                bodies.push(body);
            });
            let mut s = self.link.session();
            bodies.drain(..).for_each(|b| s.queue(&b, RELIABLE_ORDERED));
            s.pack(now, out);
            room = s.room();
        }
    }
}

impl Post {
    fn run(mut self, jobs: Receiver<Job>) {
        let mut pulse = Instant::now();
        let mut measured = pulse;
        while !self.shared.stop.load(Relaxed) {
            let wait = if self.links.is_empty() { Duration::from_millis(200) } else { pulse.saturating_duration_since(Instant::now()) };
            match jobs.recv_timeout(wait) {
                Ok(job) => self.work(job),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let now = Instant::now();
            if now >= pulse {
                pulse = now + PULSE;
                self.beat(now);
                if now >= measured {
                    measured = now + Duration::from_secs(1);
                    self.measure();
                }
            }
        }
    }

    fn work(&mut self, job: Job) {
        match job {
            Job::New(link) => {
                self.links.insert(link.id, Mailbox { link, mail: VecDeque::new() });
            }
            Job::Mail(all) => {
                for (id, mail) in all {
                    self.deliver(id, mail);
                }
            }
            Job::Close(id) => {
                let Some(Mailbox { link, mail }) = self.links.remove(&id) else { return };
                if link.over.swap(true, Relaxed) {
                    return;
                }
                {
                    let mut s = link.session();
                    // the last words (why they were kicked) are at the end of the mail; a map that did
                    // not go yet is of no use to who leaves, but its bytes count for the encryption
                    for (_, m) in mail {
                        m(&mut |payload| {
                            let mut body = vec![ID_GAME];
                            body.extend_from_slice(payload);
                            s.queue(&body, RELIABLE_ORDERED);
                        });
                    }
                    s.queue(&[ID_DISCONNECTION_NOTIFICATION], RELIABLE_ORDERED);
                    s.pace.window = f32::MAX; // the last chance to send anything
                    s.pack(Instant::now(), &mut self.out);
                }
                self.out.drain(|d| self.shared.send(d, link.addr));
            }
        }
    }

    fn deliver(&mut self, id: SessionId, mail: Mail) {
        let Some(b) = self.links.get_mut(&id).filter(|b| !b.link.over.load(Relaxed)) else { return };
        let now = Instant::now();
        b.mail.push_back((now, mail));
        b.open(now, &mut self.out);
        self.out.drain(|d| self.shared.send(d, b.link.addr));
    }

    fn measure(&self) {
        let stats = |b: &Mailbox| {
            let mut s = b.link.session().stats();
            s.waiting += b.mail.len() as u32;
            (b.link.id, s)
        };
        let all = self.links.values().map(stats).collect();
        *self.shared.links[self.n].lock().unwrap_or_else(|e| e.into_inner()) = all;
    }

    /// Confirmations, repetitions, what the window held back, and who stopped answering.
    fn beat(&mut self, now: Instant) {
        let Post { shared, events, links, out, .. } = self;
        links.retain(|_, b| {
            if b.link.over.load(Relaxed) {
                return false;
            }
            let mut why = {
                let mut s = b.link.session();
                let why = s.over(now);
                if why.is_none() && !s.idle() {
                    s.pack(now, out);
                }
                why
            };
            if let (None, Some((since, _))) = (why, b.mail.front()) {
                if now.duration_since(*since) > MAIL_TIMEOUT {
                    why = Some("not confirming what it gets");
                } else {
                    b.open(now, out);
                }
            }
            let link = &b.link;
            out.drain(|d| shared.send(d, link.addr));
            let Some(why) = why else { return true };
            if !link.over.swap(true, Relaxed) && link.connected.load(Relaxed) {
                events.send(NetEvent::Disconnected(link.id, why.into()));
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader() -> (Reader, EventsOut, Receiver<Job>) {
        let shared = Arc::new(Shared {
            sock: UdpSocket::bind("127.0.0.1:0").unwrap(),
            guid: 1,
            port: 0,
            pong: RwLock::default(),
            start: Instant::now(),
            stop: AtomicBool::new(false),
            links: (0..sending_threads()).map(|_| Mutex::default()).collect(),
        });
        let ((events_in, events), (jobs_in, jobs)) = (transport::events(), mpsc::channel());
        (Reader::new(shared, events_in, vec![jobs_in], 1), events, jobs)
    }

    fn handshake(cookie: Option<u32>) -> Vec<u8> {
        let mut w = W::new();
        w.u8(ID_OPEN_CONNECTION_REQUEST_2);
        w.bytes(&MAGIC);
        if let Some(c) = cookie {
            w.u32_be(c);
            w.u8(0);
        }
        w.bytes(&[4, 128, 255, 255, 254, 0, 9]);
        w.u16_be(1400);
        w.u64_be(7);
        w.0
    }

    #[test]
    fn a_forged_handshake_does_not_end_a_connection() {
        let (mut srv, events, _jobs) = reader();
        let from: SocketAddr = "127.0.0.1:9".parse().unwrap();
        srv.offline(&handshake(None), from).unwrap();
        assert_eq!(srv.links[&from].id, 1);
        srv.links[&from].connected.store(true, Relaxed);
        srv.links[&from].session().since -= RECONNECT_AFTER;
        srv.offline(&handshake(None), from).unwrap();
        srv.offline(&handshake(Some(srv.cookie(from) ^ 1)), from).unwrap();
        let mut out = Vec::new();
        events.take(&mut out);
        assert!(srv.links[&from].id == 1 && out.is_empty());
        // the owner of the address: the game hears that the old connection ended
        srv.offline(&handshake(Some(srv.cookie(from))), from).unwrap();
        events.take(&mut out);
        assert!(srv.links[&from].id == 2 && matches!(out[..], [NetEvent::Disconnected(1, _)]));
    }

    #[test]
    fn a_flood_of_handshakes_stops_at_the_cookie() {
        let (mut srv, _events, _jobs) = reader();
        for port in 1..5000u16 {
            srv.offline(&handshake(None), SocketAddr::new("127.0.0.1".parse().unwrap(), port)).unwrap();
        }
        assert_eq!(srv.links.len(), HALF_OPEN_CALM);
    }

    /// 40 players at once, each with 200 numbered messages both ways, some larger than a datagram.
    #[test]
    fn many_sessions_keep_their_order() {
        const PLAYERS: usize = 40;
        const MESSAGES: u32 = 200;
        let mut srv = RakNetServer::bind("127.0.0.1:0".parse().unwrap(), 1).unwrap();
        srv.wake(std::thread::current());
        let to = srv.local_addr().unwrap();
        let clients: Vec<_> = (0..PLAYERS)
            .map(|_| {
                std::thread::spawn(move || {
                    let mut c = RakNetClient::connect(to, Duration::from_secs(10)).unwrap();
                    for i in 0..MESSAGES {
                        let mut m = i.to_le_bytes().to_vec();
                        m.resize(4 + (i as usize % 7) * 500, 1);
                        c.send(&m);
                    }
                    let (mut got, until) = (Vec::new(), Instant::now() + Duration::from_secs(20));
                    while got.len() < MESSAGES as usize && Instant::now() < until {
                        c.poll(&mut got);
                        c.flush();
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    got.iter().map(|m| u32::from_le_bytes(m[..4].try_into().unwrap())).collect::<Vec<u32>>()
                })
            })
            .collect();
        let (mut out, until) = (Vec::new(), Instant::now() + Duration::from_secs(20));
        while !clients.iter().all(|c| c.is_finished()) && Instant::now() < until {
            srv.poll(&mut out);
            for e in out.drain(..) {
                if let NetEvent::Packet(id, p, _) = e {
                    // back as it came
                    srv.send(id, Box::new(move |give| give(&p)));
                }
            }
            srv.flush();
            std::thread::park_timeout(Duration::from_millis(5));
        }
        for c in clients {
            assert_eq!(c.join().unwrap(), (0..MESSAGES).collect::<Vec<u32>>());
        }
    }
}
