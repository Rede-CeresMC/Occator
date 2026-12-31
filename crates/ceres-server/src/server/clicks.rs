//! Which of the blocks a player puts are on a face they look at. Bedrock also puts a block against
//! the far side of the one under the feet, a face that nobody who looks forward sees; Java does not,
//! and neither do some games of plugins (`player.aimed`).

use super::*;
use anticheat::looks_between;
use projectiles::look_vector;

/// blocks remembered of each player
const KEPT: usize = 8;

/// A block a player put.
pub(crate) struct Put {
    at: [i32; 3],
    /// the face they clicked
    face: u8,
    /// None until the input after the click tells where they looked meanwhile
    aimed: Option<bool>,
}

/// Whether who looks this way (pitch, yaw) can see this face of a block.
fn sees(look: [f32; 2], face: u8) -> bool {
    let look = look_vector(look[0], look[1]);
    let Some(out) = blocks::side([0; 3], face) else { return true };
    (0..3).map(|i| look[i] * out[i] as f32).sum::<f32>() < -1e-4
}

impl Server {
    pub(crate) fn remember_put(&mut self, sid: SessionId, at: [i32; 3], face: u8) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let look = [p.rot[0], p.rot[1]];
        let puts = &mut p.ext.puts;
        if puts.len() >= KEPT {
            puts.pop_front();
        }
        puts.push_back(Put { at, face, aimed: sees(look, face).then_some(true) });
    }

    /// An input came, and with it where the player looked since the one before (`was`: pitch and yaw
    /// of that one; `finger`: where a touch screen was touched).
    pub(crate) fn judge_puts(&mut self, sid: SessionId, was: [f32; 2], finger: Option<[f32; 2]>) {
        let Some(p) = self.players.get_mut(&sid).filter(|p| p.ext.puts.iter().any(|c| c.aimed.is_none())) else { return };
        let mut looks = looks_between(&[(p.pos, was), (p.pos, [p.rot[0], p.rot[1]])]);
        looks.extend(finger);
        for put in p.ext.puts.iter_mut().filter(|c| c.aimed.is_none()) {
            put.aimed = Some(looks.iter().any(|l| sees(*l, put.face)));
        }
    }

    /// Whether the last block this player put at `at` was on a face they looked at. None: not known
    /// (yet), or they put none there.
    pub(crate) fn aimed_put(&self, sid: SessionId, at: [i32; 3]) -> Option<bool> {
        self.players.get(&sid)?.ext.puts.iter().rev().find(|c| c.at == at)?.aimed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bridge_backwards_is_seen_and_one_forwards_is_not() {
        // walking to +z: looking back (yaw 180) and down at the side of the last block, whose face is
        // turned to +z (3)
        assert!(sees([78.0, 180.0], 3) && sees([78.0, 135.0], 3) && sees([78.0, 225.0], 3));
        // looking forwards, the same face is on the other side of the block
        assert!(!sees([60.0, 0.0], 3) && !sees([60.0, 45.0], 3));
        // the top of a block, from above; not its bottom
        assert!(sees([60.0, 0.0], 1) && !sees([60.0, 0.0], 0));
        assert!(sees([-60.0, 0.0], 0));
        // a turn between two inputs goes through the look of the click
        let turn = looks_between(&[([0.0; 3], [70.0, 60.0]), ([0.0; 3], [70.0, 120.0])]);
        assert!(turn.iter().any(|l| sees(*l, 3)));
    }
}
