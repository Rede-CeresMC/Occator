//! One connected peer: reliability, ordering, split reassembly and resend.

use super::*;

pub(crate) struct SplitAssembly {
    pub(crate) parts: Vec<Option<Vec<u8>>>,
    pub(crate) received: u32,
    pub(crate) last_part: Instant,
}

/// A datagram sent and not confirmed yet.
pub(crate) struct InFlight {
    pub(crate) sent_at: Instant,
    pub(crate) frames: Vec<Vec<u8>>,
}

/// How long the peer takes to confirm (RFC 6298) and how much may be on its way at once.
pub(crate) struct Pace {
    /// smoothed round trip and how much it varies; None: nothing measured yet
    trip: Option<(Duration, Duration)>,
    /// doubles with every wait that ended in nothing, until something is confirmed
    patience: u32,
    /// datagrams that may be unconfirmed
    pub(crate) window: f32,
    /// the window grows fast below this
    calm: f32,
    last_loss: Option<Instant>,
    /// the quickest round trip: what the line takes when nothing waits in it
    quick: Duration,
}

impl Pace {
    fn new() -> Pace {
        Pace { trip: None, patience: 1, window: FIRST_WINDOW, calm: MAX_WINDOW, last_loss: None, quick: Duration::MAX }
    }

    fn confirmed(&mut self, took: Duration) {
        self.patience = 1;
        self.quick = self.quick.min(took);
        self.trip = Some(match self.trip {
            None => (took, took / 2),
            Some((mean, varies)) => ((mean * 7 + took) / 8, (varies * 3 + mean.abs_diff(took)) / 4),
        });
        // one more for each confirmation, then 5% (at least one) each round trip
        self.window += if self.window < self.calm { 1.0 } else { (1.0 / self.window).max(0.05) };
        self.window = self.window.min(MAX_WINDOW);
    }

    /// `many` datagrams got lost: less from now on. When the line is full (what arrives takes longer
    /// than it can, or a good part is lost) half as much; a radio that loses one here and there gets
    /// nothing better from a server that slows down. The losses of one round trip count as one.
    fn lost(&mut self, now: Instant, many: usize) {
        let trip = self.trip.map_or(FIRST_RESEND, |(mean, _)| mean);
        if self.last_loss.is_some_and(|t| now.duration_since(t) < trip) {
            return;
        }
        self.last_loss = Some(now);
        let full = self.trip.is_none_or(|(mean, _)| mean > self.quick * 3 / 2 + Duration::from_millis(20)) || many as f32 > 2.0 + self.window * 0.1;
        self.calm = (self.window * if full { 0.5 } else { 0.85 }).max(MIN_WINDOW);
        self.window = self.calm;
    }

    /// A datagram without an answer for this long is sent again.
    pub(crate) fn resend_after(&self) -> Duration {
        let wait = self.trip.map_or(FIRST_RESEND, |(mean, varies)| mean + varies * 4 + PEER_ACK_DELAY);
        (wait * self.patience).clamp(MIN_RESEND, MAX_RESEND)
    }
}

/// Datagrams ready to go to one peer, one after the other.
#[derive(Default)]
pub(crate) struct Datagrams {
    pub(crate) bytes: Vec<u8>,
    pub(crate) ends: Vec<usize>,
}

impl Datagrams {
    fn push(&mut self, d: &[u8]) {
        self.bytes.extend_from_slice(d);
        self.ends.push(self.bytes.len());
    }

    pub(crate) fn drain(&mut self, mut send: impl FnMut(&[u8])) {
        let mut start = 0;
        for end in self.ends.drain(..) {
            send(&self.bytes[start..end]);
            start = end;
        }
        self.bytes.clear();
    }
}

pub(crate) struct Session {
    pub(crate) addr: SocketAddr,
    pub(crate) mtu: usize,
    pub(crate) connected: bool,
    pub(crate) since: Instant,
    pub(crate) last_recv: Instant,
    // receive side
    pub(crate) ack_queue: Vec<u32>,
    /// when the oldest of them arrived
    pub(crate) ack_since: Instant,
    pub(crate) nack_queue: Vec<u32>,
    // counters unwrapped to 64 bits (see unwrap24)
    pub(crate) highest_seq: Option<u64>,
    /// every reliable message below this one arrived; the ones after it that did
    pub(crate) reliable_below: u64,
    pub(crate) reliable_seen: BTreeSet<u64>,
    pub(crate) order_expected: [u64; 32],
    pub(crate) order_buffer: Vec<HashMap<u64, Vec<u8>>>,
    pub(crate) splits: HashMap<u16, SplitAssembly>,
    pub(crate) split_bytes: usize,
    // send side
    pub(crate) send_seq: u32,
    pub(crate) message_index: u32,
    pub(crate) order_index: u32,
    pub(crate) split_id: u16,
    pub(crate) out_frames: VecDeque<Vec<u8>>,
    /// by datagram number from `first_in_flight` on; None: confirmed (or sent again under another number)
    pub(crate) in_flight: VecDeque<Option<InFlight>>,
    pub(crate) first_in_flight: u32,
    pub(crate) unconfirmed: usize,
    pub(crate) pace: Pace,
}

impl Session {
    pub(crate) fn new(addr: SocketAddr, mtu: usize) -> Self {
        Session {
            addr,
            mtu,
            connected: false,
            since: Instant::now(),
            last_recv: Instant::now(),
            ack_queue: Vec::new(),
            ack_since: Instant::now(),
            nack_queue: Vec::new(),
            highest_seq: None,
            reliable_below: 0,
            reliable_seen: BTreeSet::new(),
            order_expected: [0; 32],
            order_buffer: (0..32).map(|_| HashMap::new()).collect(),
            splits: HashMap::new(),
            split_bytes: 0,
            send_seq: 0,
            message_index: 0,
            order_index: 0,
            split_id: 0,
            out_frames: VecDeque::new(),
            in_flight: VecDeque::new(),
            first_in_flight: 0,
            unconfirmed: 0,
            pace: Pace::new(),
        }
    }

    /// Why this session must end now, if it must.
    pub(crate) fn over(&self, now: Instant) -> Option<&'static str> {
        if now.duration_since(self.last_recv) > SESSION_TIMEOUT {
            Some("timeout")
        } else if !self.connected && now.duration_since(self.since) > HALF_OPEN_TIMEOUT {
            Some("unfinished handshake")
        } else if self.unconfirmed + self.out_frames.len() > MAX_UNCONFIRMED {
            Some("not confirming what it gets")
        } else {
            None
        }
    }

    pub(crate) fn stats(&self) -> LinkStats {
        LinkStats {
            ping_ms: self.pace.trip.map_or(0.0, |(mean, _)| mean.as_secs_f32() * 1000.0),
            waiting: (self.unconfirmed + self.out_frames.len()) as u32,
        }
    }

    pub(crate) fn max_frame_body(&self) -> usize {
        // datagram header (4) + frame header for reliable ordered (10)
        self.mtu - UDP_OVERHEAD - 4 - 10
    }

    pub(crate) fn queue(&mut self, body: &[u8], reliability: u8) {
        if body.len() <= self.max_frame_body() {
            let mut w = W::with_capacity(body.len() + 12);
            let mi = self.message_index;
            if is_reliable(reliability) {
                self.message_index += 1;
            }
            let order = if reliability == RELIABLE_ORDERED {
                let o = self.order_index;
                self.order_index += 1;
                Some((o, 0))
            } else {
                None
            };
            write_frame(&mut w, reliability, mi, order, None, body);
            self.out_frames.push_back(w.0);
            return;
        }
        // fragment: every part is reliable ordered and shares one order index
        let part_size = self.mtu - UDP_OVERHEAD - 4 - 20;
        let count = body.len().div_ceil(part_size) as u32;
        let split_id = self.split_id;
        self.split_id = self.split_id.wrapping_add(1);
        let order = self.order_index;
        self.order_index += 1;
        for (i, chunk) in body.chunks(part_size).enumerate() {
            let mut w = W::with_capacity(chunk.len() + 24);
            let mi = self.message_index;
            self.message_index += 1;
            write_frame(&mut w, RELIABLE_ORDERED, mi, Some((order, 0)), Some((count, split_id, i as u32)), chunk);
            self.out_frames.push_back(w.0);
        }
    }

    /// Whether there is anything for `pack` to do.
    pub(crate) fn idle(&self) -> bool {
        self.ack_queue.is_empty() && self.nack_queue.is_empty() && self.out_frames.is_empty() && self.unconfirmed == 0 && self.splits.is_empty()
    }

    /// Takes the datagram with this number out of the unconfirmed ones.
    fn take_in_flight(&mut self, seq: u32) -> Option<InFlight> {
        let at = (seq.wrapping_sub(self.first_in_flight) & SEQ_MASK) as usize;
        let found = self.in_flight.get_mut(at)?.take()?;
        self.unconfirmed -= 1;
        while let Some(None) = self.in_flight.front() {
            self.in_flight.pop_front();
            self.first_in_flight = (self.first_in_flight + 1) & SEQ_MASK;
        }
        Some(found)
    }

    /// Its frames go out again, before everything else.
    fn send_again(&mut self, seq: u32) {
        if let Some(f) = self.take_in_flight(seq) {
            counters::add(&NET.resent, 1);
            for fr in f.frames.into_iter().rev() {
                self.out_frames.push_front(fr);
            }
        }
    }

    /// Puts what may go out now (confirmations, repetitions and new frames) in `out`, as datagrams.
    pub(crate) fn pack(&mut self, now: Instant, out: &mut Datagrams) {
        // split packets whose parts stopped coming
        if !self.splits.is_empty() {
            self.splits.retain(|_, a| now.duration_since(a.last_part) < SPLIT_TTL);
            self.split_bytes = self.splits.values().flat_map(|a| a.parts.iter().flatten()).map(Vec::len).sum();
        }
        // confirmations wait a little to go together, but not while the player is still coming in:
        // the client only speeds up as they arrive
        let waited = now.duration_since(self.ack_since) >= ACK_DELAY || self.ack_queue.len() >= 16;
        if !self.ack_queue.is_empty() && (waited || now.duration_since(self.since) < EAGER) {
            out.push(&encode_ack(0xc0, &mut self.ack_queue));
        }
        if !self.nack_queue.is_empty() {
            out.push(&encode_ack(0xa0, &mut self.nack_queue));
        }
        // the oldest are at the front
        let late = self.pace.resend_after();
        let stale: Vec<u32> = self
            .in_flight
            .iter()
            .zip(0u32..)
            .take_while(|(f, _)| f.as_ref().is_none_or(|f| now.duration_since(f.sent_at) > late))
            .filter(|(f, _)| f.is_some())
            .map(|(_, i)| (self.first_in_flight + i) & SEQ_MASK)
            .collect();
        if !stale.is_empty() {
            self.pace.lost(now, usize::MAX);
            self.pace.patience = (self.pace.patience * 2).min(16);
            for seq in stale.into_iter().rev() {
                self.send_again(seq);
            }
        }
        // pack frames into datagrams
        let max = self.mtu - UDP_OVERHEAD;
        while !self.out_frames.is_empty() && self.unconfirmed < self.pace.window as usize {
            let start = out.bytes.len();
            out.bytes.push(0x84);
            out.bytes.extend_from_slice(&self.send_seq.to_le_bytes()[..3]);
            let mut frames = Vec::new();
            while let Some(f) = self.out_frames.front() {
                if !frames.is_empty() && out.bytes.len() - start + f.len() > max {
                    break;
                }
                let f = self.out_frames.pop_front().unwrap();
                out.bytes.extend_from_slice(&f);
                frames.push(f);
            }
            out.ends.push(out.bytes.len());
            if self.in_flight.is_empty() {
                self.first_in_flight = self.send_seq;
            }
            self.in_flight.push_back(Some(InFlight { sent_at: now, frames }));
            self.unconfirmed += 1;
            self.send_seq = (self.send_seq + 1) & SEQ_MASK;
        }
    }

    /// Handles one incoming datagram; fully reassembled, in-order bodies are pushed to `deliver`.
    pub(crate) fn handle_datagram(&mut self, buf: &[u8], now: Instant, deliver: &mut Vec<Vec<u8>>) -> Result<(), String> {
        let flags = buf[0];
        let mut r = R::new(&buf[1..]);
        if flags & 0x40 != 0 {
            for seq in decode_ack(&mut r)? {
                if let Some(f) = self.take_in_flight(seq) {
                    self.pace.confirmed(now.duration_since(f.sent_at));
                }
            }
            return Ok(());
        }
        if flags & 0x20 != 0 {
            let missing = decode_ack(&mut r)?;
            if !missing.is_empty() {
                self.pace.lost(now, missing.len());
            }
            for seq in missing.into_iter().rev() {
                self.send_again(seq);
            }
            return Ok(());
        }
        let wire_seq = r.triad_le()?;
        let seq = self.highest_seq.map_or(wire_seq as u64, |h| unwrap24(h, wire_seq));
        if let Some(h) = self.highest_seq {
            if seq > h + RECEIVE_WINDOW {
                return Err(format!("datagram {wire_seq} too far ahead"));
            }
        }
        // read and take every frame before ACKing: what we could not must be sent again
        let mut frames = Vec::new();
        while !r.eof() {
            frames.push(read_frame(&mut r)?);
        }
        match self.highest_seq {
            Some(h) if seq > h + 1 => {
                counters::add(&NET.missed, (seq - h - 1).min(512) as usize);
                for missing in (h + 1..seq).take(512) {
                    self.nack_queue.push(missing as u32 & SEQ_MASK);
                }
                self.highest_seq = Some(seq);
            }
            Some(h) if seq <= h => {
                self.nack_queue.retain(|s| *s != wire_seq);
            }
            _ => self.highest_seq = Some(seq),
        }
        for f in frames {
            self.handle_frame(f, now, deliver)?;
        }
        if self.ack_queue.is_empty() {
            self.ack_since = now;
        }
        self.ack_queue.push(wire_seq);
        Ok(())
    }

    fn reliable_index(&self, wire: u32) -> u64 {
        unwrap24(self.reliable_seen.last().copied().unwrap_or(self.reliable_below.saturating_sub(1)), wire)
    }

    fn settle_reliable(&mut self) {
        while self.reliable_seen.remove(&self.reliable_below) {
            self.reliable_below += 1;
        }
    }

    /// Whether more may be queued: what is there already goes out at once.
    pub(crate) fn room(&self) -> bool {
        self.unconfirmed + self.out_frames.len() < self.pace.window as usize
    }

    pub(crate) fn handle_frame(&mut self, mut f: Frame, now: Instant, deliver: &mut Vec<Vec<u8>>) -> Result<(), String> {
        if is_reliable(f.reliability) {
            let index = self.reliable_index(f.message_index);
            if index < self.reliable_below || !self.reliable_seen.insert(index) {
                return Ok(()); // duplicate
            }
            // one that never comes does not make the list grow for ever
            if self.reliable_seen.len() > 8192 {
                self.reliable_below = *self.reliable_seen.first().unwrap_or(&0);
            }
            // a part there is no room for is forgotten below, so it does not count yet
            if f.split.is_none() {
                self.settle_reliable();
            }
        }
        if let Some((count, id, index)) = f.split {
            if count == 0 || count > MAX_SPLIT_PARTS || index >= count {
                return Err(format!("bad split {index}/{count}"));
            }
            if f.body.len() > MAX_MTU - UDP_OVERHEAD {
                return Err("split part larger than the MTU".into());
            }
            let full = self.splits.len() >= MAX_CONCURRENT_SPLITS || self.split_bytes + f.body.len() > MAX_SPLIT_BYTES;
            if (full && !self.splits.contains_key(&id)) || self.split_bytes > 4 * MAX_SPLIT_BYTES {
                // no room now; when it comes again, it is not a repetition
                let index = self.reliable_index(f.message_index);
                self.reliable_seen.remove(&index);
                return Err("too many concurrent splits".into());
            }
            self.settle_reliable();
            let a = self
                .splits
                .entry(id)
                .or_insert_with(|| SplitAssembly { parts: vec![None; count as usize], received: 0, last_part: now });
            if a.parts.len() != count as usize {
                return Err("split count changed".into());
            }
            a.last_part = now;
            if a.parts[index as usize].is_none() {
                self.split_bytes += f.body.len();
                a.parts[index as usize] = Some(std::mem::take(&mut f.body));
                a.received += 1;
            }
            if a.received < count {
                return Ok(());
            }
            let a = self.splits.remove(&id).unwrap();
            f.body = a.parts.into_iter().flatten().flatten().collect();
            self.split_bytes = self.split_bytes.saturating_sub(f.body.len());
        }
        if matches!(f.reliability, 3 | 7) {
            let ch = (f.order_channel as usize).min(31);
            let expected = self.order_expected[ch];
            let order_index = unwrap24(expected, f.order_index);
            if order_index == expected {
                deliver.push(f.body);
                let mut next = expected + 1;
                while let Some(b) = self.order_buffer[ch].remove(&next) {
                    deliver.push(b);
                    next += 1;
                }
                self.order_expected[ch] = next;
            } else if order_index > expected {
                if order_index - expected >= RECEIVE_WINDOW {
                    return Err(format!("ordered packet {} too far ahead", f.order_index));
                }
                self.order_buffer[ch].entry(order_index).or_insert(f.body);
            }
        } else {
            deliver.push(f.body);
        }
        Ok(())
    }
}
