//! RakNet server (the subset Bedrock uses): offline handshake, reliability, ordering,
//! fragmentation, ACK/NACK and resend.
//!
//! Ported from altayofficial/Network (raknet), GPL-3.0.

mod client;
mod frame;
mod server;
mod session;

pub use client::{Line, RakNetClient};
pub use server::RakNetServer;

use frame::*;
use session::*;

use crate::counters::{self, LinkStats, NET};
use crate::transport::{NetEvent, SessionId, Transport};
use ceres_codec::binary::{R, W};
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const MAGIC: [u8; 16] =
    [0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe, 0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78];
const MAX_MTU: usize = 1492;
const MIN_MTU: usize = 400;
const UDP_OVERHEAD: usize = 28;
const SESSION_TIMEOUT: Duration = Duration::from_secs(15);
/// to finish the handshake
const HALF_OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// with this many handshakes unfinished, new ones must prove their address (a cookie)
const HALF_OPEN_CALM: usize = 256;
/// and with this many, new ones wait
const HALF_OPEN_MAX: usize = 4096;
/// a second handshake from the address of a player just connected is a late repetition
const RECONNECT_AFTER: Duration = Duration::from_secs(3);
/// datagrams kept for a peer that never confirms them (some 50 MB)
const MAX_UNCONFIRMED: usize = 40_000;
/// mail that waited this long for the peer to confirm what came before it
const MAIL_TIMEOUT: Duration = Duration::from_secs(60);
/// how long to wait for a confirmation before anything was measured, and the limits afterwards
const FIRST_RESEND: Duration = Duration::from_millis(500);
const MIN_RESEND: Duration = Duration::from_millis(150);
const MAX_RESEND: Duration = Duration::from_secs(3);
/// peers gather confirmations before sending them (the game: up to 10 ms)
const PEER_ACK_DELAY: Duration = Duration::from_millis(40);
/// and so do we, except with a player who came in this short ago
const ACK_DELAY: Duration = Duration::from_millis(30);
const EAGER: Duration = Duration::from_secs(20);
/// datagrams on their way to one player (RakNet's sliding window)
const FIRST_WINDOW: f32 = 256.0;
const MIN_WINDOW: f32 = 32.0;
const MAX_WINDOW: f32 = 4096.0;
/// how often confirmations, repetitions and dead connections are looked at
const PULSE: Duration = Duration::from_millis(10);
/// packets waiting for the game loop beyond which the socket is left alone for a while
const MAX_BACKLOG: usize = 200_000;
// limits from go-raknet / tokio-raknet (cinnabar-mc/axolotl-stack), which real clients stay within
const MAX_SPLIT_PARTS: u32 = 512;
const MAX_CONCURRENT_SPLITS: usize = 256;
/// and bytes kept of packets still missing a part
const MAX_SPLIT_BYTES: usize = 2 << 20;
/// a split packet whose parts stop coming is dropped after this
const SPLIT_TTL: Duration = Duration::from_secs(30);
/// datagrams / ordered packets further ahead than this are refused (and not ACKed)
const RECEIVE_WINDOW: u64 = 2048;

const ID_CONNECTED_PING: u8 = 0x00;
const ID_UNCONNECTED_PING: u8 = 0x01;
const ID_UNCONNECTED_PING_OPEN: u8 = 0x02;
const ID_CONNECTED_PONG: u8 = 0x03;
const ID_OPEN_CONNECTION_REQUEST_1: u8 = 0x05;
const ID_OPEN_CONNECTION_REPLY_1: u8 = 0x06;
const ID_OPEN_CONNECTION_REQUEST_2: u8 = 0x07;
const ID_OPEN_CONNECTION_REPLY_2: u8 = 0x08;
const ID_CONNECTION_REQUEST: u8 = 0x09;
const ID_CONNECTION_REQUEST_ACCEPTED: u8 = 0x10;
const ID_NEW_INCOMING_CONNECTION: u8 = 0x13;
const ID_DISCONNECTION_NOTIFICATION: u8 = 0x15;
const ID_INCOMPATIBLE_PROTOCOL: u8 = 0x19;
const ID_UNCONNECTED_PONG: u8 = 0x1c;
const ID_GAME: u8 = 0xfe;

const RAKNET_PROTOCOL: u8 = 11;

// reliability
const UNRELIABLE: u8 = 0;
const RELIABLE: u8 = 2;
const RELIABLE_ORDERED: u8 = 3;

const SEQ_MASK: u32 = 0xff_ffff;

/// Places a 24-bit wire counter (datagram, message or order index) on the 64-bit line next to
/// `near`, so comparisons keep working after the counter wraps past 16 777 215.
fn unwrap24(near: u64, v: u32) -> u64 {
    let d = (v.wrapping_sub(near as u32) & SEQ_MASK) as i64;
    let d = if d >= 1 << 23 { d - (1 << 24) } else { d };
    (near as i64 + d).max(0) as u64
}

fn is_reliable(r: u8) -> bool {
    matches!(r, 2 | 3 | 4 | 6 | 7)
}
fn is_sequenced(r: u8) -> bool {
    matches!(r, 1 | 4)
}
fn is_sequenced_or_ordered(r: u8) -> bool {
    matches!(r, 1 | 3 | 4 | 7)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwrap24_follows_the_counter_across_the_wrap() {
        assert_eq!(unwrap24(5, 7), 7);
        assert_eq!(unwrap24(7, 5), 5);
        // 16 777 215 -> 0 continues upwards
        assert_eq!(unwrap24(0xff_ffff, 0), 0x100_0000);
        assert_eq!(unwrap24(0x100_0005, 0xff_fffe), 0xff_fffe);
        assert_eq!(unwrap24(0, 0xff_ffff), 0, "never below zero");
    }

    fn ordered(index: u32, body: u8) -> Frame {
        Frame {
            reliability: RELIABLE_ORDERED,
            message_index: index,
            order_index: index,
            order_channel: 0,
            split: None,
            body: vec![body],
        }
    }

    #[test]
    fn ordering_survives_the_24_bit_wrap() {
        let mut s = Session::new("127.0.0.1:1".parse().unwrap(), 1400);
        s.order_expected[0] = 0xff_fffe;
        s.reliable_below = 0xff_fffe;
        let mut out = Vec::new();
        s.handle_frame(ordered(0, 3), Instant::now(), &mut out).unwrap(); // arrives early, waits
        s.handle_frame(ordered(0xff_ffff, 2), Instant::now(), &mut out).unwrap();
        s.handle_frame(ordered(0xff_fffe, 1), Instant::now(), &mut out).unwrap();
        assert_eq!(out, vec![vec![1], vec![2], vec![3]]);
        s.handle_frame(ordered(0, 3), Instant::now(), &mut out).unwrap(); // duplicate
        assert_eq!(out.len(), 3);
        assert!(s.reliable_seen.is_empty() && s.reliable_below == 0x100_0001, "what arrived in order is one number");
    }

    #[test]
    fn far_ahead_and_oversized_splits_are_refused() {
        let mut s = Session::new("127.0.0.1:1".parse().unwrap(), 1400);
        let mut out = Vec::new();
        assert!(s.handle_frame(ordered(5000, 1), Instant::now(), &mut out).is_err());
        let mut f = ordered(1, 1);
        f.split = Some((MAX_SPLIT_PARTS + 1, 0, 0));
        assert!(s.handle_frame(f, Instant::now(), &mut out).is_err());
    }

    #[test]
    fn unreadable_datagram_is_not_acked() {
        let mut s = Session::new("127.0.0.1:1".parse().unwrap(), 1400);
        // datagram 0 with a frame header that promises more bytes than it carries
        let bad = [0x84, 0, 0, 0, 0x00, 0x00, 0x80];
        assert!(s.handle_datagram(&bad, Instant::now(), &mut Vec::new()).is_err());
        assert!(s.ack_queue.is_empty());
    }

    /// What `a` sends reaches `b`, except the datagrams `lose` picks.
    fn carry(a: &mut Session, b: &mut Session, now: Instant, got: &mut Vec<Vec<u8>>, mut lose: impl FnMut() -> bool) {
        let mut out = Datagrams::default();
        a.pack(now, &mut out);
        out.drain(|d| {
            if !lose() {
                let _ = b.handle_datagram(d, now, got);
            }
        });
    }

    #[test]
    fn everything_arrives_in_order_over_a_bad_connection() {
        let addr: SocketAddr = "127.0.0.1:1".parse().unwrap();
        let (mut a, mut b) = (Session::new(addr, 1400), Session::new(addr, 1400));
        let mut body = vec![0u8; 3000];
        for i in 0..500u32 {
            body[..4].copy_from_slice(&i.to_le_bytes());
            a.queue(&body, RELIABLE_ORDERED);
        }
        // one in five is lost, both ways
        let (mut got, mut none, mut n) = (Vec::new(), Vec::new(), 0u32);
        let mut lose = || {
            n = n.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (n >> 16) % 5 == 0
        };
        let start = Instant::now();
        let mut now = start;
        for _ in 0..20_000 {
            carry(&mut a, &mut b, now, &mut got, &mut lose);
            carry(&mut b, &mut a, now, &mut none, &mut lose);
            now += Duration::from_millis(10);
            if got.len() == 500 && a.unconfirmed == 0 {
                break;
            }
        }
        let order: Vec<u32> = got.iter().map(|m| u32::from_le_bytes(m[..4].try_into().unwrap())).collect();
        assert_eq!(order, (0..500).collect::<Vec<u32>>());
        assert!(now - start < Duration::from_secs(20), "took {:?}", now - start);
        assert!(b.split_bytes == 0 && a.unconfirmed == 0 && a.in_flight.is_empty() && a.out_frames.is_empty());
        assert!(a.pace.window < FIRST_WINDOW, "so many losses must slow it down");
    }

    #[test]
    fn repetitions_follow_the_time_the_peer_takes() {
        let addr: SocketAddr = "127.0.0.1:1".parse().unwrap();
        let mut s = Session::new(addr, 1400);
        assert_eq!(s.pace.resend_after(), FIRST_RESEND);
        let mut now = Instant::now();
        let mut out = Datagrams::default();
        s.queue(b"lost", RELIABLE_ORDERED);
        s.pack(now, &mut out);
        assert_eq!((out.ends.len(), s.unconfirmed), (1, 1));
        out.drain(|_| {});
        now += FIRST_RESEND - Duration::from_millis(1);
        s.pack(now, &mut out);
        assert!(out.ends.is_empty(), "too early");
        now += Duration::from_millis(2);
        s.pack(now, &mut out);
        assert_eq!((out.ends.len(), s.unconfirmed), (1, 1), "again, once");
        // the second waits twice as long
        assert_eq!(s.pace.resend_after(), FIRST_RESEND * 2);
    }
}
