//! Chunk radius, chunk publisher, LevelChunk, UpdateBlock, LevelEvent, sounds and signs.

#![allow(unused_imports)]

use crate::packets::inventory::{read_block_pos, write_block_pos};
use crate::packets::player::mp;
use crate::{COMPRESSION_ZLIB, VERSION, id, packet};
use ceres_codec::binary::{R, Res, W};
use ceres_codec::nbt::{self, Flavor, Tag};

pub const LEVEL_EVENT: u32 = 0x19;
pub const UPDATE_BLOCK: u32 = 0x15;
pub const BLOCK_ACTOR_DATA: u32 = 0x38;
pub const LEVEL_SOUND_EVENT: u32 = 0x7b;
pub const PLAY_SOUND: u32 = 0x56;
pub const SPAWN_PARTICLE: u32 = 0x76;
pub const OPEN_SIGN: u32 = 0x12f;

pub mod level_event {
    pub const SOUND_CLICK: i32 = 1000;
    pub const SOUND_DOOR: i32 = 1003;
    /// the fuse of a TNT
    pub const SOUND_IGNITE: i32 = 1005;
    pub const SOUND_BLAZE_SHOOT: i32 = 1009;
    pub const SOUND_POP: i32 = 1030;
    pub const PARTICLE_DESTROY: i32 = 2001;
    pub const START_RAIN: i32 = 3001;
    pub const START_THUNDER: i32 = 3002;
    pub const STOP_RAIN: i32 = 3003;
    pub const STOP_THUNDER: i32 = 3004;
    pub const BLOCK_START_BREAK: i32 = 3600;
    pub const BLOCK_STOP_BREAK: i32 = 3601;
    /// hit particles on one face of a block (+ face 0..5: down, up, north, south, west, east)
    pub const PARTICLE_PUNCH_BLOCK_DOWN: i32 = 3603;
}

pub fn chunk_radius_updated(radius: i32) -> Vec<u8> {
    packet(id::CHUNK_RADIUS_UPDATED, |w| w.varint(radius))
}

pub fn network_chunk_publisher_update(pos: [i32; 3], radius_blocks: u32) -> Vec<u8> {
    packet(id::NETWORK_CHUNK_PUBLISHER_UPDATE, |w| {
        w.varint(pos[0]);
        w.varint(pos[1]);
        w.varint(pos[2]);
        w.uvarint(radius_blocks);
        w.u32_le(0); // saved chunks
    })
}

pub fn level_chunk(x: i32, z: i32, dimension: i32, sub_chunk_count: u32, payload: &[u8]) -> Vec<u8> {
    let mut w = W::with_capacity(payload.len() + 24);
    w.uvarint(id::LEVEL_CHUNK);
    w.varint(x);
    w.varint(z);
    w.varint(dimension);
    w.uvarint(sub_chunk_count);
    w.bool(false); // client request sub chunk limit: none
    w.bool(false); // cache enabled
    w.uvarint(0); // blob hashes
    w.uvarint(payload.len() as u32);
    w.bytes(payload);
    w.bool(false); // client biome update
    w.0
}

/// Moves the player to another dimension (0 overworld, 1 nether, 2 the end): the client shows the
/// loading screen until it has chunks around `pos`.
pub fn change_dimension(dimension: i32, pos: [f32; 3], respawn: bool) -> Vec<u8> {
    packet(id::CHANGE_DIMENSION, |w| {
        w.varint(dimension);
        for v in pos {
            w.f32_le(v);
        }
        w.bool(respawn);
        w.bool(false); // no loading screen id
    })
}

/// Height range of dimensions: (name such as "minecraft:nether", min y, height, generator type).
pub fn dimension_data(defs: &[(&str, i32, i32, i32)]) -> Vec<u8> {
    packet(id::DIMENSION_DATA, |w| {
        w.uvarint(defs.len() as u32);
        for (name, min_y, height, generator) in defs {
            w.string(name);
            w.varint(*min_y);
            w.varint(*height);
            w.varint(*generator);
            w.varint(0); // dimension type
            w.bytes(&[0u8; 16]); // pack id
            w.string(""); // default biome
            w.varint(0); // cloud height
            w.bool(false); // render clouds
        }
    })
}

/// Changes one block on the client (FLAG_NETWORK, normal data layer).
pub fn update_block(pos: [i32; 3], block_id: i32) -> Vec<u8> {
    packet(UPDATE_BLOCK, |w| {
        write_block_pos(w, pos);
        w.uvarint(block_id as u32);
        w.uvarint(0b0010); // flags: network
        w.uvarint(0); // data layer: normal
    })
}

/// UpdateBlock on a given storage layer (1 = the water of waterlogged blocks).
pub fn update_block_layer(pos: [i32; 3], block_id: i32, layer: u32) -> Vec<u8> {
    packet(UPDATE_BLOCK, |w| {
        write_block_pos(w, pos);
        w.uvarint(block_id as u32);
        w.uvarint(0b0010);
        w.uvarint(layer);
    })
}

/// LevelEventPacket (0x19): particles, break cracks, weather and block sounds.
pub fn level_event(event_id: i32, pos: [f32; 3], data: i32) -> Vec<u8> {
    packet(LEVEL_EVENT, |w| {
        w.varint(event_id);
        for v in pos {
            w.f32_le(v);
        }
        w.varint(data);
    })
}

/// PlaySound (0x56) with a server sound handle, so the sound can be stopped later (records).
pub fn play_sound_with_handle(name: &str, pos: [f32; 3], handle: u64) -> Vec<u8> {
    packet(0x56, |w| {
        w.string(name);
        for v in pos {
            w.varint((v * 8.0) as i32);
        }
        w.f32_le(1.0); // volume
        w.f32_le(1.0); // pitch
        w.varint(0); // loop count
        w.bool(true); // heard from any distance the sound itself allows
        w.bool(true);
        w.u64_le(handle);
        w.bool(false); // no playback position
    })
}

/// RecordStarted (0x160): a jukebox at `pos` plays the sound with this handle.
pub fn record_started(pos: [i32; 3], handle: u64) -> Vec<u8> {
    packet(0x160, |w| {
        w.varint(pos[0]);
        w.varint(pos[1]);
        w.varint(pos[2]);
        w.u64_le(handle);
    })
}

/// ClientboundUpdateSoundData (0x15c) with the STOP event: stops the sound with this handle.
pub fn stop_sound_handle(handle: u64) -> Vec<u8> {
    packet(0x15c, |w| {
        w.u64_le(handle);
        w.uvarint(0); // STOP
        w.u8(0);
    })
}

/// LevelSoundEventPacket (0x7b, protocol 2225).
///
/// Only for the events the game knows by themselves (`individual_event_sounds` of its sounds.json) or
/// by the block in `extra_data`. Those of a kind of entity ("throw", "attack.strong", "thunder"...)
/// stay silent without its type: they go through [`actor_sound`].
pub fn level_sound_event(sound: &str, pos: [f32; 3], extra_data: i32) -> Vec<u8> {
    sound_of(sound, pos, extra_data, ":", false)
}

/// LevelSoundEvent that the game looks up by who makes it: "throw" of a snowball, "attack.strong" of
/// a player. `data`: the block of a "land", -1 for most.
pub fn actor_sound(sound: &str, pos: [f32; 3], entity_type: &str, data: i32) -> Vec<u8> {
    sound_of(sound, pos, data, entity_type, false)
}

/// LevelSoundEvent of a mob ("ambient", "hurt", "death"...): the client picks the sound of that
/// entity type.
pub fn mob_sound(sound: &str, pos: [f32; 3], entity_type: &str, baby: bool) -> Vec<u8> {
    sound_of(sound, pos, -1, entity_type, baby)
}

fn sound_of(sound: &str, pos: [f32; 3], data: i32, entity_type: &str, baby: bool) -> Vec<u8> {
    packet(LEVEL_SOUND_EVENT, |w| {
        w.string(sound);
        for v in pos {
            w.f32_le(v);
        }
        w.varint(data);
        w.string(entity_type);
        w.bool(baby);
        w.bool(false); // disable relative volume
        w.i64_le(-1); // actor unique id
        w.bool(false); // optional fire position
    })
}

/// BlockActorDataPacket (0x38): sends or reads block entity NBT (signs, chests, etc.).
pub fn block_actor_data(pos: [i32; 3], tag: &Tag) -> Vec<u8> {
    let encoded = nbt::to_network(tag);
    packet(BLOCK_ACTOR_DATA, |w| {
        write_block_pos(w, pos);
        w.bytes(&encoded);
    })
}

pub fn read_block_actor_data(r: &mut R) -> Res<([i32; 3], Tag)> {
    let pos = read_block_pos(r)?;
    let (_, tag) = nbt::read_root(r, Flavor::Network)?;
    Ok((pos, tag))
}

/// OpenSignPacket (0x12f): opens the sign editor UI on the client after placing a sign.
pub fn open_sign(pos: [i32; 3], front: bool) -> Vec<u8> {
    packet(OPEN_SIGN, |w| {
        write_block_pos(w, pos);
        w.bool(front);
    })
}

/// PlaySound (0x56): `position` is where it comes from; bypassing the listener range check.
pub fn play_sound(name: &str, pos: [f32; 3], volume: f32, pitch: f32) -> Vec<u8> {
    packet(0x56, |w| {
        w.string(name);
        for v in pos {
            w.varint((v * 8.0) as i32);
        }
        w.f32_le(volume);
        w.f32_le(pitch);
        w.varint(0); // loop count
        w.bool(false); // checked against the distance the sound allows
        w.bool(false); // no server sound handle
        w.bool(false); // no playback position
    })
}

/// StopSound (0x57); an empty name stops every sound.
pub fn stop_sound(name: &str) -> Vec<u8> {
    packet(0x57, |w| {
        w.string(name);
        w.bool(name.is_empty());
        w.bool(false);
    })
}

/// SpawnParticleEffect (0x76): a particle by name ("minecraft:villager_happy", or one from a pack),
/// optionally stuck to an entity and with MoLang variables (JSON).
pub fn spawn_particle(name: &str, pos: [f32; 3], entity: Option<i64>, molang: Option<&str>) -> Vec<u8> {
    packet(0x76, |w| {
        w.u8(0); // overworld
        w.varlong(entity.unwrap_or(-1));
        for v in pos {
            w.f32_le(v);
        }
        w.string(name);
        w.bool(molang.is_some());
        if let Some(m) = molang {
            w.string(m);
        }
    })
}

/// AnimateEntity (0x9e): plays an animation of the resource pack on some entities, until the MoLang
/// `stop` is true ("0": it stays).
pub fn animate_entity(animation: &str, next: &str, stop: &str, controller: &str, blend_out: f32, entities: &[i64]) -> Vec<u8> {
    packet(0x9e, |w| {
        w.string(animation);
        w.string(next);
        w.string(stop);
        w.i32_le(0);
        w.string(controller);
        w.f32_le(blend_out);
        w.uvarint(entities.len() as u32);
        for e in entities {
            w.uvarlong(*e as u64);
        }
    })
}
