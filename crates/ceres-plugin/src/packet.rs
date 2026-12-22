//! Raw packets, for what the API does not cover. What is here depends on the protocol of the game,
//! so a plugin that uses it may need changes when Minecraft updates; everything else does not.
//!
//! Packets to players are written as Minecraft 1.26.60 (protocol 2225) reads them: the server
//! converts the ones that differ for players on other versions. Packets from players come as each
//! one sent them ([`Player::protocol`]).

use crate::{Player, call, json};

/// Builds the body of a packet, field by field.
#[derive(Debug, Clone, Default)]
pub struct PacketWriter(pub Vec<u8>);

macro_rules! write_le {
    ($($name:ident $ty:ty),*) => {$(
        pub fn $name(mut self, v: $ty) -> Self {
            self.0.extend(v.to_le_bytes());
            self
        }
    )*};
}

impl PacketWriter {
    pub fn new() -> Self {
        Self::default()
    }

    write_le!(u8 u8, i16 i16, u16 u16, i32 i32, u32 u32, i64 i64, u64 u64, f32 f32, f64 f64);

    pub fn bool(self, v: bool) -> Self {
        self.u8(v as u8)
    }

    /// Unsigned variable-length number, up to 64 bits.
    pub fn uvarint(mut self, mut v: u64) -> Self {
        while v >= 0x80 {
            self.0.push(v as u8 | 0x80);
            v >>= 7;
        }
        self.0.push(v as u8);
        self
    }

    /// Signed (zigzag) variable-length number.
    pub fn varint(self, v: i64) -> Self {
        self.uvarint(((v << 1) ^ (v >> 63)) as u64)
    }

    pub fn string(self, v: &str) -> Self {
        self.uvarint(v.len() as u64).bytes(v.as_bytes())
    }

    pub fn bytes(mut self, v: &[u8]) -> Self {
        self.0.extend(v);
        self
    }
}

/// Reads the body of a packet, field by field: None when it ended before.
#[derive(Debug, Clone)]
pub struct PacketReader<'a>(pub &'a [u8]);

macro_rules! read_le {
    ($($name:ident $ty:ty),*) => {$(
        pub fn $name(&mut self) -> Option<$ty> {
            Some(<$ty>::from_le_bytes(self.bytes(size_of::<$ty>())?.try_into().ok()?))
        }
    )*};
}

impl<'a> PacketReader<'a> {
    read_le!(u8 u8, i16 i16, u16 u16, i32 i32, u32 u32, i64 i64, u64 u64, f32 f32, f64 f64);

    pub fn bool(&mut self) -> Option<bool> {
        self.u8().map(|b| b != 0)
    }

    pub fn uvarint(&mut self) -> Option<u64> {
        let mut v = 0;
        for shift in (0..64).step_by(7) {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u64) << shift;
            if b < 0x80 {
                return Some(v);
            }
        }
        None
    }

    pub fn varint(&mut self) -> Option<i64> {
        self.uvarint().map(|v| (v >> 1) as i64 ^ -((v & 1) as i64))
    }

    pub fn string(&mut self) -> Option<String> {
        let len = self.uvarint()?;
        Some(String::from_utf8_lossy(self.bytes(usize::try_from(len).ok()?)?).into_owned())
    }

    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(taken)
    }
}

/// A packet a player sent, before the server does anything with it.
#[derive(Debug, Clone)]
pub struct PacketEvent {
    pub player: Player,
    pub id: u32,
    /// what comes after the id
    pub data: Vec<u8>,
}

impl PacketEvent {
    pub fn reader(&self) -> PacketReader<'_> {
        PacketReader(&self.data)
    }
}

/// Asks for the packets with these ids: they come to [`crate::Plugin::on_packet`]. Each call
/// replaces the list; an empty one stops them.
pub fn listen_packets(ids: &[u32]) {
    call(json!({"op": "listen_packets", "ids": ids}));
}

pub(crate) fn from_hex(text: &str) -> Vec<u8> {
    let digit = |c: u8| (c as char).to_digit(16).unwrap_or(0) as u8;
    text.as_bytes().chunks_exact(2).map(|p| digit(p[0]) << 4 | digit(p[1])).collect()
}

impl Player {
    /// Sends a packet as it is. A wrong one can close the player's game: test each.
    pub fn send_packet(&self, id: u32, body: &PacketWriter) {
        let hex: String = body.0.iter().map(|b| format!("{b:02x}")).collect();
        call(json!({"op": "player.packet", "player": self.name, "id": id, "data": hex}));
    }
}
