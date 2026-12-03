//! Pistons and sticky pistons (logic of PowerNukkitX's BlockPistonBase, LGPL-3.0).
//!
//! - Powered from any side but its front, a piston pushes up to 12 blocks one block forward and
//!   puts its head (`piston_arm_collision`) in front of itself; unpowered, it pulls the head back
//!   and a sticky piston brings the block in front of the head with it.
//! - Blocks that cannot be moved stop it: obsidian, bedrock, barriers, portals, blocks with a block
//!   entity (chests, furnaces...), extended pistons and piston heads. Blocks with no collision
//!   (torches, flowers, grass...) and liquids in the way are destroyed.
//! - Players and mobs where a block or the head arrives are pushed along.
//! - The base keeps a `PistonArm` block entity (State 0 retracted, 2 extended, Progress) the client
//!   draws the arm from. Facing: `facing_direction` is stored reversed for horizontal pistons
//!   (vanilla Bedrock), so the push direction is the opposite of the stored one; the head stores
//!   the same value as its base.

use super::*;
use ceres_codec::nbt::Tag;

const MAX_PUSH: usize = 12;
/// down, up, north, south, west, east (BlockFace order)
const DIRS: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];

fn add(p: [i32; 3], d: usize) -> [i32; 3] {
    [p[0] + DIRS[d][0], p[1] + DIRS[d][1], p[2] + DIRS[d][2]]
}

pub(crate) fn is_piston(name: &str) -> bool {
    matches!(name, "minecraft:piston" | "minecraft:sticky_piston")
}

fn is_head(name: &str) -> bool {
    matches!(name, "minecraft:piston_arm_collision" | "minecraft:sticky_piston_arm_collision")
}

/// The way a piston with this `facing_direction` pushes.
pub(crate) fn push_dir(facing: i64) -> usize {
    let f = facing.clamp(0, 5) as usize;
    if f <= 1 { f } else { f ^ 1 }
}

fn immovable(name: &str) -> bool {
    let n = name.strip_prefix("minecraft:").unwrap_or(name);
    matches!(
        n,
        "obsidian" | "crying_obsidian" | "bedrock" | "barrier" | "portal" | "end_portal" | "end_portal_frame" | "end_gateway"
            | "command_block" | "chain_command_block" | "repeating_command_block" | "structure_block" | "jigsaw"
            | "reinforced_deepslate" | "respawn_anchor" | "enchanting_table" | "ender_chest" | "beacon" | "moving_block"
            | "piston_arm_collision" | "sticky_piston_arm_collision" | "light_block" | "border_block" | "allow" | "deny"
    )
}

impl Server {
    fn piston_block(&mut self, world: usize, pos: [i32; 3]) -> (i32, String) {
        if pos[1] < ceres_world::MIN_Y || pos[1] > ceres_world::MAX_Y || !self.worlds.worlds[world].is_loaded(pos) {
            return (self.gd.air_id, String::new());
        }
        let id = self.worlds.worlds[world].get_block(pos, &self.gd);
        (id, self.gd.block_name(id).to_string())
    }

    fn piston_facing(&self, id: i32) -> i64 {
        self.gd.block_states.get(&id).and_then(|i| i.states.get("facing_direction")).and_then(|v| v.as_i64()).unwrap_or(0)
    }

    /// Whether the block at `pos` (with this id) can be pushed; Some(false) = it is destroyed.
    fn pushable(&mut self, world: usize, pos: [i32; 3], id: i32, name: &str) -> Option<bool> {
        if name.is_empty() || immovable(name) {
            return None;
        }
        if is_piston(name) {
            // an extended piston cannot be moved
            let front = add(pos, push_dir(self.piston_facing(id)));
            return (!is_head(&self.piston_block(world, front).1)).then_some(true);
        }
        if self.worlds.worlds[world].get_block_entity(pos, &self.gd).is_some() {
            return None;
        }
        if !self.gd.is_solid(id) {
            return Some(false);
        }
        Some(true)
    }

    /// A piston looks at its power and extends or retracts.
    pub(crate) fn piston_update(&mut self, world: usize, pos: [i32; 3]) {
        let (id, name) = self.piston_block(world, pos);
        if !is_piston(&name) {
            return;
        }
        let dir = push_dir(self.piston_facing(id));
        let powered = (0..6).filter(|d| *d != dir).any(|d| self.piston_power_from(world, pos, d) > 0);
        let front = add(pos, dir);
        let extended = is_head(&self.piston_block(world, front).1);
        if powered && !extended {
            self.piston_extend(world, pos, id, &name, dir);
        } else if !powered && extended {
            self.piston_retract(world, pos, id, &name, dir);
        }
    }

    fn piston_power_from(&mut self, world: usize, pos: [i32; 3], d: usize) -> i32 {
        self.redstone_power_from(world, pos, d)
    }

    fn piston_extend(&mut self, world: usize, pos: [i32; 3], id: i32, name: &str, dir: usize) {
        // the blocks in the way, nearest first, and the ones it breaks
        let mut push = Vec::new();
        let mut cur = add(pos, dir);
        let mut destroy = None;
        loop {
            let (bid, bname) = self.piston_block(world, cur);
            if bname.is_empty() {
                return; // the line runs into an unloaded chunk
            }
            if bid == self.gd.air_id {
                break;
            }
            match self.pushable(world, cur, bid, &bname) {
                None => return,
                Some(false) => {
                    destroy = Some(cur);
                    break;
                }
                Some(true) => {
                    if push.len() == MAX_PUSH {
                        return;
                    }
                    push.push((cur, bid));
                }
            }
            cur = add(cur, dir);
        }
        let air = self.gd.air_id;
        if let Some(d) = destroy {
            self.piston_set(world, d, air);
        }
        // farthest first, so nothing is overwritten
        let mut arrived = Vec::new();
        for (from, bid) in push.iter().rev() {
            let to = add(*from, dir);
            self.piston_set(world, to, *bid);
            self.piston_set(world, *from, air);
            arrived.push(to);
        }
        let head_name = if name == "minecraft:sticky_piston" { "minecraft:sticky_piston_arm_collision" } else { "minecraft:piston_arm_collision" };
        let facing = self.piston_facing(id);
        let head = self.gd.default_block(head_name).and_then(|h| self.gd.with_states(h, &[("facing_direction", Tag::Int(facing as i32))]));
        let front = add(pos, dir);
        if let Some(h) = head {
            self.piston_set(world, front, h);
        }
        arrived.push(front);
        self.push_entities(world, &arrived, dir);
        self.piston_arm_state(world, pos, name == "minecraft:sticky_piston", true);
        self.piston_sound(world, pos, "piston.out");
        for p in std::iter::once(pos).chain(arrived).chain(push.iter().map(|(p, _)| *p)) {
            self.redstone_update(world, p);
        }
    }

    fn piston_retract(&mut self, world: usize, pos: [i32; 3], _id: i32, name: &str, dir: usize) {
        let air = self.gd.air_id;
        let front = add(pos, dir);
        self.piston_set(world, front, air);
        let mut moved = Vec::new();
        if name == "minecraft:sticky_piston" {
            let far = add(front, dir);
            let (bid, bname) = self.piston_block(world, far);
            if !bname.is_empty() && bid != air && self.pushable(world, far, bid, &bname) == Some(true) {
                self.piston_set(world, front, bid);
                self.piston_set(world, far, air);
                moved.push(far);
            }
        }
        self.piston_arm_state(world, pos, name == "minecraft:sticky_piston", false);
        self.piston_sound(world, pos, "piston.in");
        for p in std::iter::once(pos).chain(std::iter::once(front)).chain(moved) {
            self.redstone_update(world, p);
        }
    }

    fn piston_set(&mut self, world: usize, pos: [i32; 3], id: i32) {
        if self.worlds.worlds[world].set_block(pos, id, &self.gd) {
            self.broadcast(&protocol::update_block(pos, id), |_, q| q.world == world);
        }
    }

    /// A broken piston takes its head with it; a broken head takes its piston (which drops).
    pub(crate) fn piston_part_broken(&mut self, world: usize, pos: [i32; 3], old: i32) {
        let name = self.gd.block_name(old).to_string();
        let air = self.gd.air_id;
        if is_piston(&name) {
            let front = add(pos, push_dir(self.piston_facing(old)));
            let (hid, hname) = self.piston_block(world, front);
            if is_head(&hname) && self.piston_facing(hid) == self.piston_facing(old) {
                self.piston_set(world, front, air);
            }
        } else if is_head(&name) {
            let base = add(pos, push_dir(self.piston_facing(old)) ^ 1);
            let (bid, bname) = self.piston_block(world, base);
            if is_piston(&bname) && self.piston_facing(bid) == self.piston_facing(old) {
                self.piston_set(world, base, air);
                if let Some(ce) = self.gd.block_to_item.get(&self.gd.default_block(&bname).unwrap_or(bid)).cloned() {
                    let item = ceres_protocol::ItemDesc {
                        id: ce.id,
                        count: 1,
                        meta: ce.meta,
                        stack_id: 0,
                        block_runtime_id: ce.block_runtime_id,
                        extra: ce.extra,
                    };
                    let center = [base[0] as f32 + 0.5, base[1] as f32 + 0.5, base[2] as f32 + 0.5];
                    self.spawn_item(world, center, [0.0, 0.2, 0.0], item, 10);
                }
            }
        }
    }

    /// The arm the client draws: the base's PistonArm block entity.
    fn piston_arm_state(&mut self, world: usize, pos: [i32; 3], sticky: bool, extended: bool) {
        let (state, progress) = if extended { (2i8, 1.0f32) } else { (0i8, 0.0f32) };
        let tile = Tag::Compound(vec![
            ("id".into(), Tag::String("PistonArm".into())),
            ("isMovable".into(), Tag::Byte(0)),
            ("Progress".into(), Tag::Float(progress)),
            ("LastProgress".into(), Tag::Float(progress)),
            ("State".into(), Tag::Byte(state)),
            ("NewState".into(), Tag::Byte(state)),
            ("Sticky".into(), Tag::Byte(sticky as i8)),
            ("AttachedBlocks".into(), Tag::List(3, Vec::new())),
            ("BreakBlocks".into(), Tag::List(3, Vec::new())),
        ]);
        self.worlds.worlds[world].set_block_entity(pos, tile.clone(), &self.gd);
        self.broadcast(&protocol::block_actor_data(pos, &tile), |_, q| q.world == world);
    }

    fn piston_sound(&mut self, world: usize, pos: [i32; 3], sound: &str) {
        let center = [pos[0] as f32 + 0.5, pos[1] as f32 + 0.5, pos[2] as f32 + 0.5];
        self.broadcast(&protocol::level_sound_event(sound, center, -1), |_, q| q.world == world);
    }

    /// Players and mobs standing where a block arrived move one block along.
    fn push_entities(&mut self, world: usize, cells: &[[i32; 3]], dir: usize) {
        let inside = |p: [f32; 3]| {
            let cell = [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32];
            let above = [cell[0], cell[1] + 1, cell[2]];
            cells.iter().any(|c| *c == cell || *c == above)
        };
        let d = [DIRS[dir][0] as f32, DIRS[dir][1] as f32, DIRS[dir][2] as f32];
        let players: Vec<(SessionId, [f32; 3])> = self
            .players
            .iter()
            .filter(|(_, q)| q.world == world && !q.dead)
            .map(|(s, q)| (*s, [q.pos[0], q.pos[1] - mobs::EYE_HEIGHT, q.pos[2]]))
            .filter(|(_, feet)| inside(*feet))
            .collect();
        for (sid, feet) in players {
            self.teleport(sid, [feet[0] + d[0], feet[1] + d[1].max(0.0) + if dir == 1 { 0.01 } else { 0.0 }, feet[2] + d[2]]);
        }
        for m in self.mobs.iter_mut().filter(|m| m.world == world && m.alive()) {
            if inside(m.pos) {
                m.pos = [m.pos[0] + d[0], m.pos[1] + d[1].max(0.0), m.pos[2] + d[2]];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizontal_facing_is_reversed() {
        assert_eq!(push_dir(0), 0);
        assert_eq!(push_dir(1), 1);
        assert_eq!(push_dir(2), 3);
        assert_eq!(push_dir(3), 2);
        assert_eq!(push_dir(4), 5);
        assert_eq!(push_dir(5), 4);
    }
}
