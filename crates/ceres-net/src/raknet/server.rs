//! The UDP socket, the offline handshake and the Transport implementation.

use super::*;

pub struct RakNetServer {
    pub(crate) sock: UdpSocket,
    pub(crate) guid: u64,
    pub(crate) port: u16,
    pub(crate) sessions: HashMap<SocketAddr, Session>,
    pub(crate) by_id: HashMap<SessionId, SocketAddr>,
    pub(crate) next_id: SessionId,
    pub(crate) pong: Vec<u8>,
    pub(crate) buf: Vec<u8>,
    pub(crate) start: Instant,
    /// sessions that did not finish the handshake
    pub(crate) half_open: usize,
    secret: std::hash::RandomState,
}

const SOCKET_BUFFER: usize = 8 << 20;

impl RakNetServer {
    pub fn bind(addr: SocketAddr, first_session_id: SessionId) -> std::io::Result<Self> {
        let sock = UdpSocket::bind(addr)?;
        // what arrives while a tick is being worked on waits here; the system's default (about 200 KB)
        // overflows when many players join together. The system may give less than asked.
        let options = socket2::SockRef::from(&sock);
        let _ = options.set_recv_buffer_size(SOCKET_BUFFER);
        let _ = options.set_send_buffer_size(SOCKET_BUFFER);
        sock.set_read_timeout(Some(Duration::from_millis(2)))?;
        Ok(RakNetServer {
            sock,
            guid: rand::random::<u64>(),
            port: addr.port(),
            sessions: HashMap::new(),
            by_id: HashMap::new(),
            next_id: first_session_id,
            pong: Vec::new(),
            buf: vec![0u8; 2048],
            start: Instant::now(),
            half_open: 0,
            secret: std::hash::RandomState::new(),
        })
    }

    /// Only who receives at `from` knows it: a forged address cannot answer with it.
    pub(crate) fn cookie(&self, from: SocketAddr) -> u32 {
        std::hash::BuildHasher::hash_one(&self.secret, from) as u32
    }

    /// Whether a handshake from this address must bring its cookie: it would end someone's connection,
    /// or there is a flood of them.
    fn needs_cookie(&self, from: &SocketAddr) -> bool {
        self.half_open >= HALF_OPEN_CALM || self.sessions.get(from).is_some_and(|s| s.connected)
    }

    pub(crate) fn handle_offline(&mut self, data: &[u8], from: SocketAddr, out: &mut Vec<NetEvent>) -> Result<(), String> {
        let mut r = R::new(data);
        let id = r.u8()?;
        match id {
            ID_UNCONNECTED_PING | ID_UNCONNECTED_PING_OPEN => {
                let ping_time = r.u64_be()?;
                let mut w = W::new();
                w.u8(ID_UNCONNECTED_PONG);
                w.u64_be(ping_time);
                w.u64_be(self.guid);
                w.bytes(&MAGIC);
                w.u16_be(self.pong.len() as u16);
                w.bytes(&self.pong);
                let _ = self.sock.send_to(&w.0, from);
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
                    w.u64_be(self.guid);
                    let _ = self.sock.send_to(&w.0, from);
                    return Ok(());
                }
                let mtu = (data.len() + UDP_OVERHEAD).min(MAX_MTU);
                let mut w = W::new();
                w.u8(ID_OPEN_CONNECTION_REPLY_1);
                w.bytes(&MAGIC);
                w.u64_be(self.guid);
                if self.needs_cookie(&from) {
                    w.u8(1);
                    w.u32_be(self.cookie(from));
                } else {
                    w.u8(0);
                }
                w.u16_be(mtu as u16);
                let _ = self.sock.send_to(&w.0, from);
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
                if self.sessions.get(&from).is_some_and(|s| s.connected && s.since.elapsed() < RECONNECT_AFTER) {
                    return Ok(());
                }
                let mtu = mtu.min(MAX_MTU);
                let mut w = W::new();
                w.u8(ID_OPEN_CONNECTION_REPLY_2);
                w.bytes(&MAGIC);
                w.u64_be(self.guid);
                write_address(&mut w, &from);
                w.u16_be(mtu as u16);
                w.u8(0);
                let _ = self.sock.send_to(&w.0, from);
                if let Some(old) = self.sessions.remove(&from) {
                    self.by_id.remove(&old.id);
                    if old.connected {
                        // the same game came back before the old connection timed out
                        out.push(NetEvent::Disconnected(old.id, "connected again".into()));
                    }
                }
                self.half_open += 1;
                let id = self.next_id;
                self.next_id += 1;
                self.sessions.insert(from, Session::new(id, from, mtu));
                self.by_id.insert(id, from);
            }
            // the game of someone already disconnected goes on sending for a while
            0x80..=0xff => {}
            other => println!("[RakNet] unknown offline message 0x{other:02x} from {from} ({} bytes)", data.len()),
        }
        Ok(())
    }

    pub(crate) fn handle_connected(
        &mut self,
        body: Vec<u8>,
        from: SocketAddr,
        out: &mut Vec<NetEvent>,
    ) -> Result<(), String> {
        let Some(s) = self.sessions.get_mut(&from) else { return Ok(()) };
        if body.is_empty() {
            return Ok(());
        }
        match body[0] {
            ID_CONNECTED_PING => {
                let mut r = R::new(&body[1..]);
                let t = r.u64_be()?;
                let mut w = W::new();
                w.u8(ID_CONNECTED_PONG);
                w.u64_be(t);
                w.u64_be(self.start.elapsed().as_millis() as u64);
                s.queue(&w.0, UNRELIABLE);
            }
            ID_CONNECTION_REQUEST => {
                if crate::debug_enabled() {
                    println!("[RakNet] ConnectionRequest from {from}");
                }
                let mut r = R::new(&body[1..]);
                let _client_guid = r.u64_be()?;
                let t = r.u64_be()?;
                let mut w = W::new();
                w.u8(ID_CONNECTION_REQUEST_ACCEPTED);
                write_address(&mut w, &from);
                w.u16_be(0);
                let local: SocketAddr = "127.0.0.1:0".parse().unwrap();
                let dummy: SocketAddr = "0.0.0.0:0".parse().unwrap();
                for i in 0..20 {
                    write_address(&mut w, if i == 0 { &local } else { &dummy });
                }
                w.u64_be(t);
                w.u64_be(now_ms());
                s.queue(&w.0, RELIABLE);
            }
            ID_NEW_INCOMING_CONNECTION => {
                if !s.connected {
                    s.connected = true;
                    out.push(NetEvent::Connected(s.id, from, None));
                }
            }
            ID_DISCONNECTION_NOTIFICATION => {
                let id = s.id;
                self.sessions.remove(&from);
                self.by_id.remove(&id);
                out.push(NetEvent::Disconnected(id, "client disconnect".into()));
            }
            ID_GAME => {
                if s.connected {
                    out.push(NetEvent::Packet(s.id, body[1..].to_vec()));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Transport for RakNetServer {
    fn name(&self) -> &'static str {
        "RakNet"
    }

    fn poll(&mut self, out: &mut Vec<NetEvent>) {
        // drain everything that is ready; the first recv may block for the read timeout
        for _ in 0..512 {
            let (n, from) = match self.sock.recv_from(&mut self.buf) {
                Ok(v) => v,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                    break;
                }
                Err(_) => continue, // e.g. WSAECONNRESET on Windows after an ICMP unreachable
            };
            if n == 0 {
                continue;
            }
            let data = self.buf[..n].to_vec();
            if let Some(s) = self.sessions.get_mut(&from) {
                if data[0] & 0x80 != 0 {
                    s.last_recv = Instant::now();
                    let mut deliver = Vec::new();
                    if let Err(e) = s.handle_datagram(&data, &mut deliver) {
                        eprintln!("[RakNet] bad datagram from {from}: {e}");
                        continue;
                    }
                    for body in deliver {
                        if let Err(e) = self.handle_connected(body, from, out) {
                            eprintln!("[RakNet] bad packet from {from}: {e}");
                        }
                    }
                    continue;
                }
            }
            if let Err(e) = self.handle_offline(&data, from, out) {
                eprintln!("[RakNet] bad offline message from {from}: {e}");
            }
        }
    }

    fn send(&mut self, id: SessionId, payload: &[u8]) {
        let Some(addr) = self.by_id.get(&id) else { return };
        let Some(s) = self.sessions.get_mut(addr) else { return };
        let mut body = Vec::with_capacity(payload.len() + 1);
        body.push(ID_GAME);
        body.extend_from_slice(payload);
        s.queue(&body, RELIABLE_ORDERED);
    }

    fn flush(&mut self, out: &mut Vec<NetEvent>) {
        let now = Instant::now();
        let mut dead = Vec::new();
        for (addr, s) in self.sessions.iter_mut() {
            if let Some(why) = s.over(now) {
                dead.push((*addr, why));
                continue;
            }
            s.flush(&self.sock);
        }
        for (addr, why) in dead {
            if let Some(s) = self.sessions.remove(&addr) {
                self.by_id.remove(&s.id);
                out.push(NetEvent::Disconnected(s.id, why.into()));
            }
        }
        self.half_open = self.sessions.values().filter(|s| !s.connected).count();
    }

    fn close(&mut self, id: SessionId) {
        if let Some(addr) = self.by_id.remove(&id) {
            if let Some(mut s) = self.sessions.remove(&addr) {
                s.queue(&[ID_DISCONNECTION_NOTIFICATION], RELIABLE_ORDERED);
                s.flush(&self.sock);
            }
        }
    }

    fn set_status(&mut self, motd: &str, online: usize, max: usize) {
        self.pong = format!(
            "MCPE;{motd};{};{};{online};{max};{};Ceres-RS;Creative;1;{};{};0;",
            ceres_protocol::NEWEST_PROTOCOL,
            ceres_protocol::NEWEST_VERSION,
            self.guid,
            self.port,
            self.port + 1
        )
        .into_bytes();
    }
}
