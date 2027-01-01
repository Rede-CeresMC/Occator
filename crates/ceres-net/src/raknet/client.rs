//! A RakNet client, for tools: load tests, asking another server for its status.
//! It speaks the same subset as the server and shares its session code.

use super::*;
use std::io::{Error, ErrorKind};

/// How bad the way to the server is. Every tool here runs next to the server, where nothing takes any
/// time and nothing gets lost: no player is like that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Line {
    /// there and back, without the variation
    pub ping: Duration,
    /// each datagram takes up to this long more
    pub jitter: Duration,
    /// datagrams that never arrive, from 0 to 1
    pub loss: f32,
    /// chance of each datagram to find the line stopped for a while (Wi-Fi, a phone changing antenna)
    pub stall: f32,
}

/// Datagrams on their way, in one direction.
#[derive(Default)]
struct Way {
    waiting: VecDeque<(Instant, Vec<u8>)>,
    last: Option<Instant>,
}

impl Way {
    fn put(&mut self, line: &Line, d: &[u8]) {
        if rand::random::<f32>() < line.loss {
            return;
        }
        let now = Instant::now();
        let mut due = now + line.ping / 2 + line.jitter.mul_f32(rand::random());
        if rand::random::<f32>() < line.stall {
            due += Duration::from_millis(100 + rand::random::<u64>() % 300);
        }
        // the ones behind wait for it: they come out in the order they went in
        due = due.max(self.last.unwrap_or(now));
        self.last = Some(due);
        self.waiting.push_back((due, d.to_vec()));
    }

    fn next(&mut self, now: Instant) -> Option<Vec<u8>> {
        self.waiting.front().is_some_and(|(due, _)| *due <= now).then(|| self.waiting.pop_front().unwrap().1)
    }
}

pub struct RakNetClient {
    sock: UdpSocket,
    line: Option<Line>,
    up: Way,
    down: Way,
    session: Session,
    buf: Vec<u8>,
    /// game bytes received, before they are decompressed
    pub received: u64,
    /// and sent, after they are compressed
    pub sent: u64,
    /// answers to `ping`, in milliseconds: how long the server takes to look at its socket
    pub pongs: Vec<f32>,
    start: Instant,
    out: Datagrams,
}

impl RakNetClient {
    /// Connects to a server; blocks until the handshake is over.
    pub fn connect(to: SocketAddr, timeout: Duration) -> std::io::Result<RakNetClient> {
        let sock = UdpSocket::bind(if to.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
        let _ = socket2::SockRef::from(&sock).set_recv_buffer_size(4 << 20);
        sock.connect(to)?;
        let until = Instant::now() + timeout;
        let guid = rand::random::<u64>() >> 1;
        let mut buf = vec![0u8; 2048];
        // asks and waits for the answer with this id, again and again until the time is over
        let mut ask = |request: &[u8], id: u8| -> std::io::Result<Vec<u8>> {
            while Instant::now() < until {
                sock.send(request)?;
                sock.set_read_timeout(Some(Duration::from_millis(500)))?;
                let asked = Instant::now();
                while let Ok(n) = sock.recv(&mut buf) {
                    if n > 0 && buf[0] == id {
                        return Ok(buf[..n].to_vec());
                    }
                }
                // nobody there: the system says so at once, and asking again at once would only burn CPU
                std::thread::sleep(Duration::from_millis(100).saturating_sub(asked.elapsed()));
            }
            Err(Error::new(ErrorKind::TimedOut, format!("no answer 0x{id:02x} from {to}")))
        };
        let bad = |e: String| Error::new(ErrorKind::InvalidData, e);

        let mut first = vec![ID_OPEN_CONNECTION_REQUEST_1];
        first.extend_from_slice(&MAGIC);
        first.push(RAKNET_PROTOCOL);
        first.resize(1400 - UDP_OVERHEAD, 0);
        let answer = ask(&first, ID_OPEN_CONNECTION_REPLY_1)?;
        let mut r = R::new(&answer[25..]);
        let cookie = if r.bool().map_err(bad)? { Some(r.u32_be().map_err(bad)?) } else { None };
        let mtu = r.u16_be().map_err(bad)?;

        let mut w = W::new();
        w.u8(ID_OPEN_CONNECTION_REQUEST_2);
        w.bytes(&MAGIC);
        if let Some(c) = cookie {
            w.u32_be(c);
            w.u8(0);
        }
        write_address(&mut w, &to);
        w.u16_be(mtu);
        w.u64_be(guid);
        ask(&w.0, ID_OPEN_CONNECTION_REPLY_2)?;

        let mut c = RakNetClient {
            session: Session::new(to, mtu as usize),
            sock,
            line: None,
            up: Way::default(),
            down: Way::default(),
            buf: vec![0u8; 2048],
            received: 0,
            sent: 0,
            pongs: Vec::new(), start: Instant::now(), out: Datagrams::default() };
        let mut w = W::new();
        w.u8(ID_CONNECTION_REQUEST);
        w.u64_be(guid);
        w.u64_be(now_ms());
        w.u8(0);
        c.session.queue(&w.0, RELIABLE_ORDERED);
        c.sock.set_nonblocking(true)?;
        while !c.session.connected {
            if Instant::now() > until {
                return Err(Error::new(ErrorKind::TimedOut, "the server did not accept the connection"));
            }
            c.poll(&mut Vec::new());
            c.flush();
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(c)
    }

    /// From now on everything goes and comes through a line like this.
    pub fn set_line(&mut self, line: Line) {
        self.line = Some(line);
    }

    pub fn socket(&self) -> &UdpSocket {
        &self.sock
    }

    /// Takes what the system has into the line, so that its time counts from when it came.
    pub fn receive(&mut self) {
        let Some(line) = self.line else { return };
        while let Ok(n) = self.sock.recv(&mut self.buf) {
            self.down.put(&line, &self.buf[..n]);
        }
    }

    fn arrived(&mut self) -> Option<usize> {
        if self.line.is_none() {
            return self.sock.recv(&mut self.buf).ok();
        }
        let d = self.down.next(Instant::now())?;
        self.buf[..d.len()].copy_from_slice(&d);
        Some(d.len())
    }

    /// Takes what arrived; the game payloads (what comes after 0xFE) go to `out`. False when the
    /// server closed the connection.
    pub fn poll(&mut self, out: &mut Vec<Vec<u8>>) -> bool {
        let mut deliver = Vec::new();
        self.receive();
        while let Some(n) = self.arrived() {
            if n > 0 && self.buf[0] & 0x80 != 0 {
                self.session.last_recv = Instant::now();
                let _ = self.session.handle_datagram(&self.buf[..n], self.session.last_recv, &mut deliver);
            }
        }
        for mut body in deliver {
            match body.first() {
                Some(&ID_CONNECTION_REQUEST_ACCEPTED) => {
                    let mut w = W::new();
                    w.u8(ID_NEW_INCOMING_CONNECTION);
                    let to = self.session.addr;
                    write_address(&mut w, &to);
                    for _ in 0..20 {
                        write_address(&mut w, &"0.0.0.0:0".parse().unwrap());
                    }
                    w.u64_be(now_ms());
                    w.u64_be(now_ms());
                    self.session.queue(&w.0, RELIABLE_ORDERED);
                    self.session.connected = true;
                }
                Some(&ID_CONNECTED_PING) if body.len() >= 9 => {
                    let mut w = W::new();
                    w.u8(ID_CONNECTED_PONG);
                    w.bytes(&body[1..9]);
                    w.u64_be(now_ms());
                    self.session.queue(&w.0, UNRELIABLE);
                }
                Some(&ID_CONNECTED_PONG) if body.len() >= 9 => {
                    let sent = u64::from_be_bytes(body[1..9].try_into().unwrap());
                    self.pongs.push((self.start.elapsed().as_micros() as u64).saturating_sub(sent) as f32 / 1000.0);
                }
                Some(&ID_DISCONNECTION_NOTIFICATION) => return false,
                Some(&ID_GAME) => {
                    self.received += body.len() as u64;
                    body.remove(0);
                    out.push(body);
                }
                _ => {}
            }
        }
        true
    }

    pub fn send(&mut self, payload: &[u8]) {
        let mut body = Vec::with_capacity(payload.len() + 1);
        body.push(ID_GAME);
        body.extend_from_slice(payload);
        self.sent += body.len() as u64;
        self.session.queue(&body, RELIABLE_ORDERED);
    }

    /// Asks for a pong; its time goes to `pongs`.
    pub fn ping(&mut self) {
        let mut w = W::new();
        w.u8(ID_CONNECTED_PING);
        w.u64_be(self.start.elapsed().as_micros() as u64);
        self.session.queue(&w.0, UNRELIABLE);
    }

    /// Sends what is queued, confirms what arrived and repeats what the server did not confirm.
    pub fn flush(&mut self) {
        self.session.pack(Instant::now(), &mut self.out);
        // a connected socket does not take an address on every system
        let (sock, up) = (&self.sock, &mut self.up);
        match self.line {
            Some(line) => self.out.drain(|d| up.put(&line, d)),
            None => self.out.drain(|d| {
                let _ = sock.send(d);
            }),
        }
        self.carry();
    }

    /// Hands over what already went through the line. Cheap: call it often.
    pub fn carry(&mut self) {
        let now = Instant::now();
        while let Some(d) = self.up.next(now) {
            let _ = self.sock.send(&d);
        }
    }

    /// Whether something came out of the line towards us.
    pub fn due(&self, now: Instant) -> bool {
        self.down.waiting.front().is_some_and(|(due, _)| *due <= now)
    }

    /// Nothing to confirm, to repeat or to send.
    pub fn idle(&self) -> bool {
        self.session.idle()
    }

    pub fn close(mut self) {
        // what is still on its way arrives before the goodbye
        self.line = None;
        while let Some(d) = self.up.next(Instant::now() + Duration::from_secs(3600)) {
            let _ = self.sock.send(&d);
        }
        self.session.queue(&[ID_DISCONNECTION_NOTIFICATION], RELIABLE_ORDERED);
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_delays_and_keeps_the_order() {
        let line = Line { ping: Duration::from_millis(40), jitter: Duration::from_millis(5), loss: 0.0, stall: 0.1 };
        let (mut way, start) = (Way::default(), Instant::now());
        (0..50u8).for_each(|i| way.put(&line, &[i]));
        assert!(way.next(start + Duration::from_millis(19)).is_none());
        let got: Vec<u8> = std::iter::from_fn(|| way.next(start + Duration::from_secs(60))).flatten().collect();
        assert_eq!(got, (0..50).collect::<Vec<u8>>());
        let mut way = Way::default();
        let line = Line { loss: 0.3, ..Line::default() };
        (0..10_000).for_each(|_| way.put(&line, &[1]));
        assert!((6600..7400).contains(&way.waiting.len()), "{}", way.waiting.len());
    }

    #[test]
    fn talks_to_the_server() {
        let mut srv = RakNetServer::bind("127.0.0.1:0".parse().unwrap(), 1).unwrap();
        let to = srv.local_addr().unwrap();
        let client = std::thread::spawn(move || {
            let mut c = RakNetClient::connect(to, Duration::from_secs(5)).unwrap();
            // larger than a datagram: goes in parts
            c.send(&vec![7u8; 5000]);
            let (mut got, until) = (Vec::new(), Instant::now() + Duration::from_secs(5));
            while got.is_empty() && Instant::now() < until {
                c.poll(&mut got);
                c.flush();
                std::thread::sleep(Duration::from_millis(1));
            }
            got
        });
        let (mut out, mut got, until) = (Vec::new(), None, Instant::now() + Duration::from_secs(5));
        while !client.is_finished() && Instant::now() < until {
            srv.poll(&mut out);
            for e in out.drain(..) {
                if let NetEvent::Packet(id, p, _) = e {
                    srv.send(id, Box::new(|give| give(&[9u8; 4000])));
                    srv.flush();
                    got = Some(p);
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(got, Some(vec![7u8; 5000]));
        assert_eq!(client.join().unwrap(), vec![vec![9u8; 4000]]);
    }
}
