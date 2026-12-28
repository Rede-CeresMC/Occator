//! The packets the game sends (protocol 2259, 1.26.70), field by field.

use ceres_codec::binary::W;
use ceres_protocol::{self as protocol, ItemDesc, id, packet};

pub mod flag {
    pub const JUMP_DOWN: i32 = 3;
    pub const SPRINT_DOWN: i32 = 4;
    pub const JUMPING: i32 = 6;
    pub const SNEAKING: i32 = 8;
    pub const SNEAK_DOWN: i32 = 9;
    pub const UP: i32 = 10;
    pub const DOWN: i32 = 11;
    pub const LEFT: i32 = 12;
    pub const RIGHT: i32 = 13;
    pub const WANT_UP: i32 = 16;
    pub const SPRINTING: i32 = 20;
    pub const START_SPRINTING: i32 = 25;
    pub const STOP_SPRINTING: i32 = 26;
    pub const START_SNEAKING: i32 = 27;
    pub const STOP_SNEAKING: i32 = 28;
    pub const START_JUMPING: i32 = 31;
    pub const PERFORM_BLOCK_ACTIONS: i32 = 35;
    pub const PERFORM_STACK_REQUEST: i32 = 36;
    pub const HANDLED_TELEPORT: i32 = 37;
    pub const EMOTING: i32 = 38;
    pub const MISSED_SWING: i32 = 39;
    pub const START_FLYING: i32 = 42;
    pub const BREAKING_DELAY: i32 = 48;
    pub const VERTICAL_COLLISION: i32 = 50;
    pub const START_USING_ITEM: i32 = 53;
}

fn vec3(w: &mut W, v: [f32; 3]) {
    v.into_iter().for_each(|v| w.f32_le(v));
}

fn block(w: &mut W, p: [i32; 3]) {
    p.into_iter().for_each(|v| w.varint(v));
}

pub struct Input<'a> {
    pub pitch: f32,
    pub yaw: f32,
    pub eyes: [f32; 3],
    /// keys: to the left, forward
    pub keys: [f32; 2],
    pub flags: &'a [i32],
    pub mode: u32,
    pub tick: u64,
    pub delta: [f32; 3],
    /// (action, block, face)
    pub blocks: &'a [(i32, [i32; 3], i32)],
    /// a stack request sent inside the input
    pub request: Option<&'a [u8]>,
}

pub fn input(i: &Input) -> Vec<u8> {
    packet(id::PLAYER_AUTH_INPUT, |w| {
        w.f32_le(i.pitch);
        w.f32_le(i.yaw);
        vec3(w, i.eyes);
        i.keys.into_iter().for_each(|v| w.f32_le(v));
        w.f32_le(i.yaw);
        w.uvarint(i.flags.len() as u32);
        i.flags.iter().for_each(|f| w.varint(*f));
        w.uvarint(i.mode);
        w.uvarint(0); // normal play
        w.varint(if i.mode == 2 { 0 } else { 1 }); // touch or crosshair
        w.f32_le(i.pitch);
        w.f32_le(i.yaw);
        w.uvarlong(i.tick);
        vec3(w, i.delta);
        w.bool(false); // item use
        w.bool(i.request.is_some());
        if let Some(r) = i.request {
            w.bytes(r);
        }
        w.bool(!i.blocks.is_empty());
        if !i.blocks.is_empty() {
            w.uvarint(i.blocks.len() as u32);
            for (action, pos, face) in i.blocks {
                w.varint(*action);
                block(w, *pos);
                w.varint(*face);
            }
        }
        w.bool(false); // vehicle rotation
        w.bool(false); // predicted vehicle
        i.keys.into_iter().for_each(|v| w.f32_le(v)); // analog
        let (p, y) = (i.pitch.to_radians(), i.yaw.to_radians());
        vec3(w, [-y.sin() * p.cos(), -p.sin(), y.cos() * p.cos()]); // where the camera looks
        i.keys.into_iter().for_each(|v| w.f32_le(v)); // raw
    })
}

/// InventoryTransaction: a hit on (`attack`) or a click at an entity.
pub fn use_on_entity(eid: i64, attack: bool, slot: u8, item: &ItemDesc, eyes: [f32; 3], at: [f32; 3]) -> Vec<u8> {
    packet(protocol::INVENTORY_TRANSACTION, |w| {
        w.varint(0);
        w.bool(false);
        w.uvarint(3);
        w.uvarint(0); // inventory actions
        w.uvarlong(eid as u64);
        w.varint(i32::from(attack));
        w.varint(slot as i32);
        w.u8(0); // main hand
        protocol::write_item(w, item);
        vec3(w, eyes);
        vec3(w, at);
    })
}

pub struct Use<'a> {
    /// 0 on a block, 1 in the air
    pub action: i32,
    pub block: [i32; 3],
    pub face: u8,
    pub slot: u8,
    pub item: &'a ItemDesc,
    pub eyes: [f32; 3],
    pub at: [f32; 3],
}

pub fn use_item(u: &Use) -> Vec<u8> {
    packet(protocol::INVENTORY_TRANSACTION, |w| {
        w.varint(0);
        w.bool(false);
        w.uvarint(2);
        w.uvarint(0); // inventory actions
        w.varint(u.action);
        w.u8(1); // the player's click
        block(w, u.block);
        w.u8(u.face);
        w.varint(u.slot as i32);
        w.u8(0);
        protocol::write_item(w, u.item);
        vec3(w, u.eyes);
        vec3(w, u.at);
        w.uvarint(0); // the block clicked
        w.u8(1); // the client expects it to work
        w.u8(0);
    })
}

/// Lets go of what was being used (a bow).
pub fn release(slot: u8, item: &ItemDesc, eyes: [f32; 3]) -> Vec<u8> {
    packet(protocol::INVENTORY_TRANSACTION, |w| {
        w.varint(0);
        w.bool(false);
        w.uvarint(4);
        w.uvarint(0);
        w.uvarint(0); // release
        w.varint(slot as i32);
        w.u8(0);
        protocol::write_item(w, item);
        vec3(w, eyes);
    })
}

/// Q: one of the item in the hand goes to the ground.
pub fn drop_one(slot: u8, item: &ItemDesc) -> Vec<u8> {
    let with = |count: u16| ItemDesc { count, ..item.clone() };
    packet(protocol::INVENTORY_TRANSACTION, |w| {
        w.varint(0);
        w.bool(false);
        w.uvarint(0);
        w.uvarint(2);
        // it appears in the world
        w.uvarint(2);
        w.bool(false);
        w.bool(true);
        w.uvarint(0);
        w.uvarint(0);
        protocol::write_item(w, &ItemDesc::default());
        protocol::write_item(w, &with(1));
        // and leaves the slot
        w.uvarint(0);
        w.bool(true);
        w.u8(0);
        w.bool(false);
        w.uvarint(slot as u32);
        protocol::write_item(w, item);
        protocol::write_item(w, &with(item.count - 1));
    })
}

pub fn swing(eid: i64, source: &str) -> Vec<u8> {
    packet(protocol::mp::ANIMATE, |w| {
        w.u8(1);
        w.uvarlong(eid as u64);
        w.f32_le(0.0);
        w.bool(true);
        w.string(source);
        w.u8(0);
    })
}

pub fn sound(name: &str, at: [f32; 3], data: i32) -> Vec<u8> {
    packet(protocol::LEVEL_SOUND_EVENT, |w| {
        w.string(name);
        vec3(w, at);
        w.varint(data);
        w.string("minecraft:player");
        w.bool(false);
        w.bool(false);
        w.i64_le(-1);
        w.bool(false);
    })
}

pub fn hold(eid: i64, slot: u8, item: &ItemDesc) -> Vec<u8> {
    packet(protocol::MOB_EQUIPMENT, |w| {
        w.uvarlong(eid as u64);
        protocol::write_item(w, item);
        w.u8(slot);
        w.u8(slot);
        w.u8(0);
    })
}

/// 4: the crosshair is over it now; 6: opens the inventory.
pub fn interact(action: u8, eid: i64, at: Option<[f32; 3]>) -> Vec<u8> {
    packet(protocol::INTERACT, |w| {
        w.u8(action);
        w.uvarlong(eid as u64);
        w.bool(at.is_some());
        if let Some(at) = at {
            vec3(w, at);
        }
    })
}

pub fn action(eid: i64, action: i32, pos: [i32; 3], face: i32) -> Vec<u8> {
    packet(0x24, |w| {
        w.uvarlong(eid as u64);
        w.varint(action);
        block(w, pos);
        block(w, [0; 3]);
        w.varint(face);
    })
}

pub fn container_close(window: u8, kind: u8) -> Vec<u8> {
    packet(protocol::CONTAINER_CLOSE, |w| {
        w.u8(window);
        w.u8(kind);
        w.bool(false);
    })
}

#[derive(Clone, Copy)]
pub struct Place {
    pub container: u8,
    pub slot: u8,
    pub stack: i32,
}

/// One request that moves items: 0 takes to the cursor, 1 puts down.
pub fn stack_request(request: i32, kind: u32, count: u8, from: Place, to: Place) -> Vec<u8> {
    let mut w = W::new();
    w.varint(request);
    w.uvarint(1);
    w.uvarint(kind);
    w.u8(kind as u8);
    w.u8(count);
    for p in [from, to] {
        w.u8(p.container);
        w.bool(false);
        w.u8(p.slot);
        w.i32_le(p.stack);
    }
    w.uvarint(0); // names to filter
    w.i32_le(-1);
    w.0
}

/// The wear of a tool, that goes with the block it broke.
pub fn wear(request: i32, slot: u8, damage: u32, stack: i32) -> Vec<u8> {
    let mut w = W::new();
    w.varint(request);
    w.uvarint(1);
    w.uvarint(9);
    w.u8(9);
    w.varint(slot as i32);
    w.varint(damage as i32);
    w.i32_le(stack);
    w.uvarint(0);
    w.i32_le(-1);
    w.0
}

pub fn stack_requests(one: &[u8]) -> Vec<u8> {
    packet(protocol::ITEM_STACK_REQUEST, |w| {
        w.uvarint(1);
        w.bytes(one);
    })
}

pub fn command(line: &str) -> Vec<u8> {
    packet(protocol::COMMAND_REQUEST, |w| {
        w.string(line);
        w.string("player");
        w.bytes(&[7; 16]);
        w.string("");
        w.i64_le(0);
        w.bool(false);
        w.string("latest");
    })
}

pub fn emote(eid: i64, which: &str) -> Vec<u8> {
    packet(protocol::mp::EMOTE, |w| {
        w.uvarlong(eid as u64);
        w.string(which);
        w.uvarint(60);
        w.string("");
        w.string("");
        w.u8(0);
    })
}

pub fn emote_list(eid: i64) -> Vec<u8> {
    packet(0x98, |w| {
        w.uvarlong(eid as u64);
        w.uvarint(6);
        (0..6u8).for_each(|i| w.bytes(&[i + 1; 16]));
    })
}

pub fn respawn(eid: i64) -> Vec<u8> {
    protocol::respawn([0.0; 3], 2, eid)
}

pub fn loading_screen(kind: i32) -> Vec<u8> {
    packet(0x138, |w| {
        w.varint(kind);
        w.bool(false);
    })
}

/// How the game runs, that 1.26 tells every so often.
pub fn diagnostics(fps: f32) -> Vec<u8> {
    packet(0x13b, |w| {
        w.f32_le(fps);
        for v in [2.0, 6.0, 0.3, 0.4, 5.0, 0.6, 20.0, 5.0] {
            w.f32_le(v);
        }
        w.uvarint(12);
        for i in 0..12u8 {
            w.u8(i);
            w.u64_le(20_000_000);
        }
        w.uvarint(0); // entities
        w.uvarint(0); // systems
        w.bool(false);
        w.uvarint(0); // scopes
    })
}

/// The answer to NetworkStackLatency: the number the server sent, times a million.
pub fn latency(number: u64) -> Vec<u8> {
    packet(0x73, |w| {
        w.u64_le(number * 1_000_000);
        w.bool(false);
    })
}

/// NetworkStackLatency, PlayerSkin and the rest of what the game says now and then.
pub fn chunk_radius(radius: i32) -> Vec<u8> {
    packet(id::REQUEST_CHUNK_RADIUS, |w| {
        w.varint(radius);
        w.u8(radius as u8);
    })
}

pub fn packs(answer: u32) -> Vec<u8> {
    packet(id::RESOURCE_PACK_CLIENT_RESPONSE, |w| {
        w.uvarint(answer);
        w.string(["Cancel", "Downloading", "DownloadingFinished", "ResourcePackStackFinished"][answer as usize]);
    })
}

pub fn form_answer(form: u32, data: Option<&str>) -> Vec<u8> {
    packet(0x65, |w| {
        w.uvarint(form);
        w.bool(data.is_some());
        if let Some(d) = data {
            w.string(d);
        }
        w.bool(data.is_none());
        if data.is_none() {
            w.u8(0); // closed
        }
    })
}

pub fn pick_block(pos: [i32; 3]) -> Vec<u8> {
    packet(protocol::BLOCK_PICK_REQUEST, |w| {
        block(w, pos);
        w.bool(false);
        w.u8(9);
    })
}

/// RequestAbility: fly (9) on or off.
pub fn ask_to_fly(on: bool) -> Vec<u8> {
    packet(0xb8, |w| {
        w.varint(9);
        w.u8(1);
        w.bool(on);
        w.f32_le(0.0);
    })
}

/// The tabs of the inventory, that the game sends when it is opened.
pub fn inventory_options() -> Vec<u8> {
    packet(0x133, |w| {
        w.varint(3);
        w.varint(2);
        w.bool(false);
        w.varint(2);
        w.varint(2);
    })
}

/// Bytes a sign or a book holds go as NBT.
pub fn sign_text(pos: [i32; 3], text: &str) -> Vec<u8> {
    fn name(w: &mut W, tag: u8, n: &str) {
        w.u8(tag);
        w.string(n);
    }
    fn side(w: &mut W, which: &str, text: &str) {
        name(w, 10, which);
        name(w, 1, "HideGlowOutline");
        w.u8(0);
        name(w, 1, "IgnoreLighting");
        w.u8(0);
        name(w, 1, "PersistFormatting");
        w.u8(1);
        name(w, 3, "SignTextColor");
        w.varint(-16777216);
        name(w, 8, "Text");
        w.string(text);
        name(w, 8, "TextOwner");
        w.string("");
        w.u8(0);
    }
    packet(protocol::BLOCK_ACTOR_DATA, |w| {
        block(w, pos);
        w.u8(10);
        w.string("");
        side(w, "BackText", "");
        side(w, "FrontText", text);
        name(w, 8, "id");
        w.string("Sign");
        name(w, 1, "isMovable");
        w.u8(1);
        for (n, v) in [("x", pos[0]), ("y", pos[1]), ("z", pos[2])] {
            name(w, 3, n);
            w.varint(v);
        }
        w.u8(0);
    })
}
