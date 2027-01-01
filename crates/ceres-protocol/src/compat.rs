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
//! - DimensionData: each dimension gained the cloud height (varint) and render clouds (bool) at the end.
//!   Missing from the list above at first: a 1.26.52 client read the second dimension out of step and
//!   disconnected ("String length value 768 is larger than available data bytes 21", packet 180);
//!   only this layout reproduces that exact error.
//! Packets 353..360 only exist in 2225; the server sends none of them.
//!
//! Bedrock 1.26.70 (protocol 2259) goes the other way: [`to_2259`] adds what 2259 appended to the 2225
//! packets the server builds (CloudburstMC codec v2259 / altayofficial bedrock-protocol 62.0.0):
//! - NetworkSettings: SCTP recovery profile byte appended;
//! - Transfer: optional transfer screen options appended;
//! - PlaySound: optional start delay and optional attached actor appended;
//! - Text (translation, popup, jukebox popup): queue bool after the parameters;
//! - ResourcePackStack: the "vanilla editor packs" bool became a byte of flags (same bytes for 0/1);
//! - StartGame, ResourcePackStack: the game version string becomes the client's own.
//! What a 2259 client sends reads like 2225 for everything the server parses (chat is type 1, which
//! has no queue flag; PlayerAuthInput flag 65 is now the off-hand swap key, which the server ignores).
//! Packets 361..367 only exist in 2259; the server sends none of them.

use crate::id;
use crate::mp;
use ceres_codec::binary::{R, W};
use ceres_codec::FastMap;
use std::collections::HashMap;

pub const PROTOCOL_2193: u32 = 2193;
pub const PROTOCOL_2259: u32 = 2259;

/// Oldest and newest protocol the server accepts.
pub const OLDEST: u32 = PROTOCOL_2193;
pub const NEWEST: u32 = PROTOCOL_2259;

/// Protocols the server accepts: 1.26.50/1.26.52, 1.26.60 and 1.26.70.
pub fn supported(protocol: u32) -> bool {
    protocol == PROTOCOL_2193 || protocol == crate::PROTOCOL || protocol == PROTOCOL_2259
}

/// Game versions the server accepts, newest first (for messages).
pub const VERSIONS: &str = "1.26.70, 1.26.60, 1.26.50";

/// A 2225 packet as a player on `protocol`, who knows some blocks by other ids, must get it.
/// `None` = unchanged.
pub fn rewrite(protocol: u32, pk: &[u8], ids: &BlockIds) -> Option<Vec<u8>> {
    let blocks = ids.rewrite(pk);
    layout(protocol, blocks.as_deref().unwrap_or(pk)).or(blocks)
}

/// Block ids that change from the server to a client of another version.
#[derive(Default)]
pub struct BlockIds(FastMap<i32, i32>);

impl BlockIds {
    pub fn new(ids: HashMap<i32, i32>) -> BlockIds {
        BlockIds(ids.into_iter().collect())
    }

    pub fn get(&self, id: i32) -> i32 {
        self.0.get(&id).copied().unwrap_or(id)
    }

    /// A packet with the block ids in it changed; `None` = there were none. Chunks are written with
    /// the right ids already.
    pub fn rewrite(&self, pk: &[u8]) -> Option<Vec<u8>> {
        if self.0.is_empty() {
            return None;
        }
        let mut r = R::new(pk);
        match r.uvarint().ok()? & 0x3ff {
            crate::UPDATE_BLOCK => {
                for _ in 0..3 {
                    r.varint().ok()?;
                }
                self.swap(pk, r.p, false)
            }
            crate::LEVEL_EVENT => {
                let event = r.varint().ok()?;
                r.take(12).ok()?;
                (event == crate::level_event::PARTICLE_DESTROY).then(|| self.swap(pk, r.p, true))?
            }
            crate::LEVEL_SOUND_EVENT => {
                r.string().ok()?;
                r.take(12).ok()?;
                self.swap(pk, r.p, true)
            }
            // a falling block: VARIANT (key 2, type int) holds the block
            ADD_ACTOR | crate::SET_ACTOR_DATA => {
                let at = (r.p..pk.len()).find(|i| pk[*i..].starts_with(&[2, 2, 2]) && self.swap(pk, i + 3, true).is_some())?;
                self.swap(pk, at + 3, true)
            }
            mp::ADD_PLAYER | mp::ADD_ITEM_ACTOR | crate::INVENTORY_CONTENT | crate::INVENTORY_SLOT | crate::MOB_EQUIPMENT | crate::MOB_ARMOR_EQUIPMENT | CREATIVE_CONTENT => self.swap_items(pk, r.p),
            _ => None,
        }
    }

    /// The packet with the id at `at` changed.
    fn swap(&self, pk: &[u8], at: usize, signed: bool) -> Option<Vec<u8>> {
        let mut r = R::new(pk);
        r.p = at;
        let id = if signed { r.varint() } else { r.uvarint().map(|v| v as i32) }.ok()?;
        let new = *self.0.get(&id)?;
        let mut w = W(pk[..at].to_vec());
        if signed { w.varint(new) } else { w.uvarint(new as u32) }
        w.bytes(&pk[r.p..]);
        Some(w.0)
    }

    /// Changes the ids of the items in a packet, wherever they are: an id is a hash, a number of 4
    /// or 5 bytes, so nothing else in these packets looks like one of the few in the table. What
    /// comes before it in an item always ends in a byte under 0x80.
    fn swap_items(&self, pk: &[u8], from: usize) -> Option<Vec<u8>> {
        let mut w = W(Vec::new());
        let mut copied = 0;
        let mut i = from;
        while i + 4 <= pk.len() {
            if pk[i..i + 3].iter().all(|b| *b >= 0x80) && pk[i - 1] < 0x80 {
                let mut r = R::new(pk);
                r.p = i;
                if let Some(new) = r.uvarint().ok().and_then(|v| self.0.get(&(v as i32))) {
                    w.bytes(&pk[copied..i]);
                    w.uvarint(*new as u32);
                    copied = r.p;
                    i = r.p;
                    continue;
                }
            }
            i += 1;
        }
        (copied > 0).then(|| {
            w.bytes(&pk[copied..]);
            w.0
        })
    }
}

/// A 2225 packet in the layout of `protocol`. `None` = send it unchanged.
pub fn layout(protocol: u32, pk: &[u8]) -> Option<Vec<u8>> {
    match protocol {
        PROTOCOL_2193 => to_2193(pk),
        PROTOCOL_2259 => to_2259(pk),
        _ => throw_before(pk, "minecraft:snowball", |thrown| thrown == "minecraft:wind_charge_projectile"),
    }
}

const ADD_ACTOR: u32 = 0x0d;
const CREATIVE_CONTENT: u32 = 0x91;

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
            own_version(&mut v, VERSION_2193);
            v
        }),
        id::RESOURCE_PACK_STACK => {
            let mut v = pk.to_vec();
            own_version(&mut v, VERSION_2193).then_some(v)
        }
        id::AVAILABLE_ACTOR_IDENTIFIERS => actor_identifiers(body, pk),
        mp::PLAYER_LIST => player_list(pk, body),
        mp::PLAYER_SKIN => player_skin(pk, body),
        id::DIMENSION_DATA => dimension_data_2193(pk, body),
        crate::LEVEL_SOUND_EVENT => throw_before(pk, "minecraft:player", |_| true),
        _ => None,
    }
}

/// The sound of throwing something, for a game that does not have it for what was thrown yet: up to
/// 1.26.50 only players had one, the wind charge got its own in 1.26.70.
fn throw_before(pk: &[u8], instead: &str, unknown: impl Fn(&str) -> bool) -> Option<Vec<u8>> {
    let mut r = R::new(pk);
    if r.uvarint().ok()? & 0x3ff != crate::LEVEL_SOUND_EVENT || r.string().ok()? != "throw" {
        return None;
    }
    r.take(12).ok()?;
    r.varint().ok()?;
    let start = r.p;
    if !unknown(&r.string().ok()?) {
        return None;
    }
    let mut w = W(pk[..start].to_vec());
    w.string(instead);
    w.bytes(&pk[r.p..]);
    Some(w.0)
}

/// DimensionData without the cloud height and render clouds that 2225 appended to each dimension.
fn dimension_data_2193(pk: &[u8], body: usize) -> Option<Vec<u8>> {
    let mut r = R::new(pk);
    r.p = body;
    let count = r.uvarint().ok()?;
    let mut out = pk[..r.p].to_vec();
    for _ in 0..count {
        let start = r.p;
        r.string().ok()?; // name
        r.varint().ok()?; // minimum y
        r.varint().ok()?; // height range
        r.varint().ok()?; // generator
        r.varint().ok()?; // dimension type
        r.take(16).ok()?; // pack id
        r.string().ok()?; // default biome
        out.extend_from_slice(&pk[start..r.p]);
        r.varint().ok()?; // cloud height (2225)
        r.bool().ok()?; // render clouds (2225)
    }
    r.eof().then_some(out)
}

const VERSION_2193: &[u8] = b"\x071.26.50";
const VERSION_2259: &[u8] = b"\x071.26.70";

/// The game version the server plays as ("1.26.60", base game version / vanilla version) becomes the
/// client's own: all these strings are 7 bytes, so it is replaced in place. True if it was found.
fn own_version(pk: &mut [u8], own: &[u8]) -> bool {
    const SERVER: &[u8] = b"\x071.26.60";
    match pk.windows(SERVER.len()).position(|w| w == SERVER) {
        Some(i) => {
            pk[i..i + SERVER.len()].copy_from_slice(own);
            true
        }
        None => false,
    }
}

const TRANSFER: u32 = 0x55;
use crate::PLAY_SOUND;

/// 2225 packet -> 2259 bytes. `None` = the packet is the same in both protocols (or could not be
/// read, in which case it goes unchanged).
pub fn to_2259(pk: &[u8]) -> Option<Vec<u8>> {
    let mut r = R::new(pk);
    let header = r.uvarint().ok()?;
    let body = r.p;
    match header & 0x3ff {
        // SCTP recovery profile: default
        id::NETWORK_SETTINGS => Some(append(pk, &[0])),
        // no transfer screen options
        TRANSFER => Some(append(pk, &[0])),
        // no start delay, not attached to an actor
        PLAY_SOUND => Some(append(pk, &[0, 0])),
        mp::TEXT => text_2259(pk, body),
        id::START_GAME | id::RESOURCE_PACK_STACK => {
            let mut v = pk.to_vec();
            own_version(&mut v, VERSION_2259).then_some(v)
        }
        _ => None,
    }
}

fn append(pk: &[u8], tail: &[u8]) -> Vec<u8> {
    let mut v = Vec::with_capacity(pk.len() + tail.len());
    v.extend_from_slice(pk);
    v.extend_from_slice(tail);
    v
}

/// Text: translations, popups and jukebox popups got a queue bool after their parameters (false: show
/// it right away, as before).
fn text_2259(pk: &[u8], body: usize) -> Option<Vec<u8>> {
    let mut r = R::new(pk);
    r.p = body;
    r.bool().ok()?; // needs translation
    r.u8().ok()?; // category
    let ty = r.u8().ok()?;
    if !matches!(ty, 2..=4) {
        return None;
    }
    let n = r.uvarint().ok()?;
    r.take(n as usize).ok()?; // message
    for _ in 0..r.uvarint().ok()? {
        let n = r.uvarint().ok()?;
        r.take(n as usize).ok()?;
    }
    let at = r.p;
    let mut v = Vec::with_capacity(pk.len() + 1);
    v.extend_from_slice(&pk[..at]);
    v.push(0);
    v.extend_from_slice(&pk[at..]);
    Some(v)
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
    fn appended_for_2259() {
        let ns = crate::network_settings();
        assert_eq!(to_2259(&ns).unwrap(), append(&ns, &[0]));
        let t = crate::transfer("a.b", 19132);
        assert_eq!(to_2259(&t).unwrap(), append(&t, &[0]));
        let s = crate::play_sound_with_handle("record.cat", [1.0, 2.0, 3.0], 7);
        assert_eq!(to_2259(&s).unwrap(), append(&s, &[0, 0]));
    }

    #[test]
    fn own_version_for_each_protocol() {
        let stack = crate::resource_pack_stack(&[], false, false);
        let new = to_2259(&stack).unwrap();
        assert!(new.windows(7).any(|w| w == b"1.26.70"));
        assert_eq!(new.len(), stack.len());
        let old = to_2193(&stack).unwrap();
        assert!(old.windows(7).any(|w| w == b"1.26.50"));
        assert!(layout(crate::PROTOCOL, &stack).is_none());
    }

    /// Without crawling the world is of an older version, the same one for every client.
    #[test]
    fn no_crawling_whatever_the_client() {
        let start = |crawling| {
            crate::start_game(&crate::StartGame {
                entity_id: 1, gamemode: 0, position: [0.0; 3], pitch: 0.0, yaw: 0.0, spawn: [0; 3], difficulty: 1, time: 0, daylight: true, world_name: "x", software: "y",
                block_definitions: &[], block_definition_count: 0, mods: false, pvp: true, dimension: 0, generator: 1, crawling,
            })
        };
        let has = |pk: &[u8], v: &[u8]| pk.windows(v.len()).any(|w| w == v);
        for (crawling, new, old) in [(true, b"\x071.26.70", b"\x071.26.50"), (false, b"\x071.20.10", b"\x071.20.10")] {
            let pk = start(crawling);
            assert!(has(&to_2259(&pk).unwrap_or_else(|| pk.clone()), new));
            assert!(has(&to_2193(&pk).unwrap(), old));
        }
    }

    #[test]
    fn text_queue_flag() {
        // chat (type 1) did not change
        assert!(to_2259(&crate::chat("Steve", "oi")).is_none());
        // translation (type 2): message, 1 parameter, then the queue flag, then the closing fields
        let mut w = W::new();
        w.uvarint(mp::TEXT);
        w.bool(true);
        w.u8(2);
        w.u8(2);
        w.string("chat.type.text");
        w.uvarint(1);
        w.string("x");
        let at = w.0.len();
        w.string("");
        w.string("");
        w.bool(false);
        let new = to_2259(&w.0).unwrap();
        assert_eq!(new.len(), w.0.len() + 1);
        assert_eq!(new[at], 0);
        assert_eq!(&new[..at], &w.0[..at]);
        assert_eq!(&new[at + 1..], &w.0[at..]);
    }

    #[test]
    fn supported_protocols() {
        assert!(supported(2193) && supported(2225) && supported(2259));
        assert!(!supported(2168) && !supported(2300));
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

#[cfg(test)]
mod dimension_data_tests {
    use super::*;

    #[test]
    fn drops_cloud_fields_for_2193() {
        let pk = crate::dimension_data(&[("minecraft:nether", 0, 256, 2), ("minecraft:the_end", 0, 384, 3)]);
        let v = to_2193(&pk).expect("rewritten");
        // 2 dimensions x (cloud height varint + render clouds bool) = 4 bytes less
        assert_eq!(v.len(), pk.len() - 4);
        // the second dimension's name now starts right after the first one's default biome
        assert!(v.windows(b"minecraft:the_end".len()).any(|w| w == b"minecraft:the_end"));
    }
}
