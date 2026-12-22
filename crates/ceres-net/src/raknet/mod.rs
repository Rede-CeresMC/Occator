//! RakNet server (the subset Bedrock uses): offline handshake, reliability, ordering,
//! fragmentation, ACK/NACK and resend.
//!
//! Ported from altayofficial/Network (raknet), GPL-3.0.

mod frame;
mod server;
mod session;

pub use server::RakNetServer;

use frame::*;
use session::*;

use crate::transport::{NetEvent, SessionId, Transport};
use ceres_codec::binary::{R, W};
use std::collections::{HashMap, HashSet, VecDeque};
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
const RESEND_AFTER: Duration = Duration::from_millis(500);
// limits from go-raknet / tokio-raknet (cinnabar-mc/axolotl-stack), which real clients stay within
const MAX_SPLIT_PARTS: u32 = 512;
const MAX_CONCURRENT_SPLITS: usize = 16;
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
        let mut s = Session::new(1, "127.0.0.1:1".parse().unwrap(), 1400);
        s.order_expected[0] = 0xff_fffe;
        s.reliable_highest = 0xff_fffe;
        let mut out = Vec::new();
        s.handle_frame(ordered(0, 3), &mut out).unwrap(); // arrives early, waits
        s.handle_frame(ordered(0xff_ffff, 2), &mut out).unwrap();
        s.handle_frame(ordered(0xff_fffe, 1), &mut out).unwrap();
        assert_eq!(out, vec![vec![1], vec![2], vec![3]]);
        s.handle_frame(ordered(0, 3), &mut out).unwrap(); // duplicate
        assert_eq!(out.len(), 3);
    }

    #[test]
    fn far_ahead_and_oversized_splits_are_refused() {
        let mut s = Session::new(1, "127.0.0.1:1".parse().unwrap(), 1400);
        let mut out = Vec::new();
        assert!(s.handle_frame(ordered(5000, 1), &mut out).is_err());
        let mut f = ordered(1, 1);
        f.split = Some((MAX_SPLIT_PARTS + 1, 0, 0));
        assert!(s.handle_frame(f, &mut out).is_err());
    }

    #[test]
    fn unreadable_datagram_is_not_acked() {
        let mut s = Session::new(1, "127.0.0.1:1".parse().unwrap(), 1400);
        // datagram 0 with a frame header that promises more bytes than it carries
        let bad = [0x84, 0, 0, 0, 0x00, 0x00, 0x80];
        assert!(s.handle_datagram(&bad, &mut Vec::new()).is_err());
        assert!(s.ack_queue.is_empty());
    }

    #[test]
    fn a_forged_handshake_does_not_end_a_connection() {
        let mut srv = RakNetServer::bind("127.0.0.1:0".parse().unwrap(), 1).unwrap();
        let from: SocketAddr = "127.0.0.1:9".parse().unwrap();
        let request = |cookie: Option<u32>| {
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
        };
        let mut out = Vec::new();
        srv.handle_offline(&request(None), from, &mut out).unwrap();
        assert_eq!(srv.sessions[&from].id, 1);
        let s = srv.sessions.get_mut(&from).unwrap();
        s.connected = true;
        s.since -= RECONNECT_AFTER;
        srv.handle_offline(&request(None), from, &mut out).unwrap();
        srv.handle_offline(&request(Some(srv.cookie(from) ^ 1)), from, &mut out).unwrap();
        assert!(srv.sessions[&from].id == 1 && out.is_empty());
        // the owner of the address: the game hears that the old connection ended
        srv.handle_offline(&request(Some(srv.cookie(from))), from, &mut out).unwrap();
        assert!(srv.sessions[&from].id == 2 && matches!(out[..], [NetEvent::Disconnected(1, _)]));
    }

    #[test]
    fn a_flood_of_handshakes_stops_at_the_cookie() {
        let mut srv = RakNetServer::bind("127.0.0.1:0".parse().unwrap(), 1).unwrap();
        let mut w = W::new();
        w.u8(ID_OPEN_CONNECTION_REQUEST_2);
        w.bytes(&MAGIC);
        w.bytes(&[4, 128, 255, 255, 254, 0, 9, 5, 120, 0, 0, 0, 0, 0, 0, 0, 7]);
        for port in 1..5000u16 {
            srv.handle_offline(&w.0, SocketAddr::new("127.0.0.1".parse().unwrap(), port), &mut Vec::new()).unwrap();
        }
        assert_eq!(srv.sessions.len(), HALF_OPEN_CALM);
    }
}
