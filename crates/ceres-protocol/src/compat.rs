//! Bedrock 1.26.50 / 1.26.52 (protocol 2193) on top of the 1.26.60 (2225) packets the server builds.
//!
//! The server writes every packet in the 2225 layout. Right before a batch goes to a 2193 player,
//! [`to_2193`] rewrites the few packets whose layout differs; packets from a 2193 player that differ
//! are read with the 2193 layout where they are parsed (InventoryTransaction, PlayerSkin).
//!
//! What 2225 changed, from CloudburstMC Protocol's codec v2225 (all other packets are identical):
//! - AddActor, LevelChunk: one bool appended (passenger of block / client biome update);
//! - Animate: hand slot byte appended;
//! - AddPlayer: optional passenger-of-block inserted after the entity links;
//! - StartGame: editor level migration version byte after "exported from editor";
//! - skins (PlayerList, PlayerSkin): 2225 moved the PlayFab id out of the skin into the PlayerList
//!   entry; in 2193 it is the skin's second string, right after the skin id;
//! - InventoryTransaction: hand slot byte in UseItemOnEntity (after the hotbar slot) and ReleaseItem.
//! Packets 353..360 only exist in 2225; the server sends none of them.

use crate::id;
use crate::mp;
use ceres_codec::binary::{R, W};

pub const PROTOCOL_2193: u32 = 2193;

/// Protocols the server accepts: 1.26.50/1.26.52 and 1.26.60.
pub fn supported(protocol: u32) -> bool {
    protocol == PROTOCOL_2193 || protocol == crate::PROTOCOL
}

const ADD_ACTOR: u32 = 0x0d;

/// 2225 packet -> 2193 bytes. `None` = the packet is the same in both protocols (or could not be
/// read, in which case it goes unchanged).
pub fn to_2193(pk: &[u8]) -> Option<Vec<u8>> {
    let mut r = R::new(pk);
    let header = r.uvarint().ok()?;
    let body = r.p;
    match header & 0x3ff {
        ADD_ACTOR | id::LEVEL_CHUNK | mp::ANIMATE => drop_last(pk, body),
        mp::ADD_PLAYER => add_player(pk, body),
        id::START_GAME => start_game(pk, body).map(|mut v| {
            own_version(&mut v);
            v
        }),
        id::RESOURCE_PACK_STACK => {
            let mut v = pk.to_vec();
            own_version(&mut v).then_some(v)
        }
        id::AVAILABLE_ACTOR_IDENTIFIERS => actor_identifiers(body, pk),
        mp::PLAYER_LIST => player_list(pk, body),
        mp::PLAYER_SKIN => player_skin(pk, body),
        _ => None,
    }
}

/// The game version the server plays as ("1.26.60", base game version / vanilla version) becomes the
/// client's own: both strings are 7 bytes, so it is replaced in place. True if it was found.
fn own_version(pk: &mut [u8]) -> bool {
    const NEW: &[u8] = b"\x071.26.60";
    const OLD: &[u8] = b"\x071.26.50";
    match pk.windows(NEW.len()).position(|w| w == NEW) {
        Some(i) => {
            pk[i..i + NEW.len()].copy_from_slice(OLD);
            true
        }
        None => false,
    }
}

/// Entities 1.26.60 added: left out of AvailableActorIdentifiers for 1.26.50.
const NEW_ENTITIES: [&str; 3] = ["minecraft:ice_ball", "minecraft:cushion", "minecraft:frostbite"];

fn actor_identifiers(body: usize, pk: &[u8]) -> Option<Vec<u8>> {
    use ceres_codec::nbt::{self, Flavor, Tag};
    let mut r = R::new(pk);
    r.p = body;
    let (name, mut root) = nbt::read_root(&mut r, Flavor::Network).ok()?;
    let Tag::Compound(fields) = &mut root else { return None };
    let (_, Tag::List(kind, list)) = fields.iter_mut().find(|(k, _)| k == "idlist")? else { return None };
    let before = list.len();
    list.retain(|e| !e.get("id").and_then(|t| t.as_str()).is_some_and(|id| NEW_ENTITIES.contains(&id)));
    if list.len() == before {
        return None;
    }
    let _ = kind;
    let mut w = W::with_capacity(pk.len());
    w.bytes(&pk[..body]);
    nbt::write_root(&mut w, &name, &root, Flavor::Network);
    Some(w.0)
}

fn drop_last(pk: &[u8], body: usize) -> Option<Vec<u8>> {
    (pk.len() > body).then(|| pk[..pk.len() - 1].to_vec())
}

/// AddPlayer ends with: links, passenger-of-block (bool false), device id (string), build platform (i32).
/// The device id is found from the end: the string whose length prefix makes it end 4 bytes before the
/// end, preceded by the 0 of the empty passenger option.
fn add_player(pk: &[u8], body: usize) -> Option<Vec<u8>> {
    let end = pk.len().checked_sub(4)?;
    let lowest = end.saturating_sub(300).max(body + 1);
    for s in (lowest..end).rev() {
        let mut r = R::new(&pk[s..end]);
        let Ok(len) = r.uvarint() else { continue };
        if r.p + len as usize == end - s && pk[s - 1] == 0 {
            let mut out = Vec::with_capacity(pk.len() - 1);
            out.extend_from_slice(&pk[..s - 1]);
            out.extend_from_slice(&pk[s..]);
            return Some(out);
        }
    }
    None
}

/// StartGame: walks the fixed start of the packet to the editor fields and drops the byte after them.
fn start_game(pk: &[u8], body: usize) -> Option<Vec<u8>> {
    let mut r = R::new(pk);
    r.p = body;
    r.varlong().ok()?; // entity id
    r.uvarlong().ok()?; // runtime id
    r.varint().ok()?; // gamemode
    r.take(5 * 4).ok()?; // position, pitch, yaw
    r.take(8 + 2).ok()?; // seed, spawn biome type
    r.string().ok()?; // custom biome name
    for _ in 0..3 {
        r.varint().ok()?; // dimension, generator, world gamemode
    }
    r.bool().ok()?; // hardcore
    r.varint().ok()?; // difficulty
    r.varint().ok()?; // spawn x
    r.uvarint().ok()?; // spawn y (also written as a varint; same bytes for any value read back)
    r.varint().ok()?; // spawn z
    r.bool().ok()?; // achievements disabled
    r.varint().ok()?; // editor world type
    r.bool().ok()?; // created in editor
    r.bool().ok()?; // exported from editor
    let migration = r.p; // editor level migration version: not in 2193
    pk.get(migration)?;
    let mut out = Vec::with_capacity(pk.len() - 1);
    out.extend_from_slice(&pk[..migration]);
    out.extend_from_slice(&pk[migration + 1..]);
    Some(out)
}

/// Copies one string (uvarint length + bytes) from `r` to `w`.
fn copy_string(r: &mut R, w: &mut W) -> Option<()> {
    let n = r.uvarint().ok()?;
    let s = r.take(n as usize).ok()?;
    w.uvarint(n);
    w.bytes(s);
    Some(())
}

/// A 2225 skin from `r` written as a 2193 skin (the PlayFab id goes back in after the skin id).
fn copy_skin(r: &mut R, w: &mut W, playfab: &[u8]) -> Option<()> {
    copy_string(r, w)?; // skin id
    w.uvarint(playfab.len() as u32);
    w.bytes(playfab);
    let rest = crate::read_skin_rest(r).ok()?;
    w.bytes(rest);
    Some(())
}

fn player_list(pk: &[u8], body: usize) -> Option<Vec<u8>> {
    let mut r = R::new(pk);
    r.p = body;
    let mut w = W::with_capacity(pk.len() + 8);
    w.bytes(&pk[..body]);
    let count = r.uvarint().ok()?;
    w.uvarint(count);
    for _ in 0..count {
        let action = r.uvarint().ok()?;
        w.uvarint(action);
        w.u8(r.u8().ok()?); // legacy add/remove
        w.bytes(r.take(16).ok()?); // uuid
        if action != 1 {
            continue; // remove: only the uuid
        }
        let eid = r.varlong().ok()?;
        w.varlong(eid);
        copy_string(&mut r, &mut w)?; // name
        copy_string(&mut r, &mut w)?; // xuid
        let n = r.uvarint().ok()?; // playfab id: moves into the skin
        let playfab = r.take(n as usize).ok()?;
        copy_string(&mut r, &mut w)?; // platform chat id
        w.i32_le(r.i32_le().ok()?); // build platform
        copy_skin(&mut r, &mut w, playfab)?;
        w.bytes(r.take(3 + 4).ok()?); // teacher, host, sub client, color
    }
    w.bytes(&pk[r.p..]);
    Some(w.0)
}

fn player_skin(pk: &[u8], body: usize) -> Option<Vec<u8>> {
    let mut r = R::new(pk);
    r.p = body;
    let mut w = W::with_capacity(pk.len() + 1);
    w.bytes(&pk[..body]);
    w.bytes(r.take(16).ok()?); // uuid
    copy_skin(&mut r, &mut w, b"")?;
    w.bytes(&pk[r.p..]);
    Some(w.0)
}

/// 2193 PlayerSkin from the client -> 2225 layout (drops the PlayFab id from inside the skin).
pub fn player_skin_from_2193(pk: &[u8]) -> Option<Vec<u8>> {
    let mut r = R::new(pk);
    r.uvarint().ok()?;
    let body = r.p;
    r.take(16).ok()?;
    let n = r.uvarint().ok()?;
    r.take(n as usize).ok()?; // skin id
    let playfab_start = r.p;
    let m = r.uvarint().ok()?;
    r.take(m as usize).ok()?;
    let mut out = Vec::with_capacity(pk.len());
    out.extend_from_slice(&pk[..playfab_start]);
    out.extend_from_slice(&pk[r.p..]);
    let _ = body;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_bool_dropped() {
        let pk = crate::level_chunk(1, 2, 0, 3, &[9, 9]);
        let old = to_2193(&pk).unwrap();
        assert_eq!(old.len(), pk.len() - 1);
        assert_eq!(&old[..], &pk[..pk.len() - 1]);
    }

    #[test]
    fn add_player_passenger_removed() {
        // ... links (0), passenger (0), device id "abc", build platform
        let mut w = W::new();
        w.uvarint(mp::ADD_PLAYER);
        w.bytes(&[7, 7, 7]);
        w.uvarint(0);
        w.bool(false);
        w.string("abc");
        w.i32_le(7);
        let old = to_2193(&w.0).unwrap();
        let mut e = W::new();
        e.uvarint(mp::ADD_PLAYER);
        e.bytes(&[7, 7, 7]);
        e.uvarint(0);
        e.string("abc");
        e.i32_le(7);
        assert_eq!(old, e.0);
    }
}
