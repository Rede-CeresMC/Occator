//! Fences, walls, stairs... that change with their neighbours (`GameData::shaped`): whenever a block
//! changes, the block itself and the ones next to it are worked out again. Redstone dust has its own
//! update, with the power (redstone.rs).

use super::*;

impl Server {
    /// Works out the look of the block at `pos` and of its neighbours.
    pub(crate) fn update_connections(&mut self, world: usize, pos: [i32; 3]) {
        // below: a block put on (or taken from) a wall changes its height
        for d in [[0, 0, 0], [0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0], [0, -1, 0], [0, 1, 0]] {
            self.connect_one(world, [pos[0] + d[0], pos[1] + d[1], pos[2] + d[2]]);
        }
    }

    fn connect_one(&mut self, world: usize, pos: [i32; 3]) {
        let (w, gd) = (&mut self.worlds.worlds[world], &self.gd);
        if !w.is_loaded(pos) {
            return;
        }
        let id = w.get_block(pos, gd);
        if gd.block_name(id) == "minecraft:redstone_wire" {
            return;
        }
        let new = gd.shaped(id, &mut |d| w.get_block([pos[0] + d[0], pos[1] + d[1], pos[2] + d[2]], gd));
        if new != id && w.set_block(pos, new, gd) {
            self.broadcast(&protocol::update_block(pos, new), |_, p| p.world == world);
        }
    }
}
