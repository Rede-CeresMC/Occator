//! Beacon: a pyramid of iron, gold, diamond, emerald or netherite blocks under it (1 to 4 layers)
//! and open sky above. The player pays one ingot, diamond or emerald (`BeaconPayment` request
//! action) to choose a primary power and, with a full pyramid, a secondary one. The choice lives in
//! the block entity (`primary`/`secondary`, as vanilla). Every 4 seconds the players in range get
//! the powers: range 10 + 10 per layer, duration 9 + 2 per layer seconds; with 4 layers the
//! secondary is regeneration I, or the primary at level II when both are the same.

use super::*;
use ceres_codec::nbt::Tag;
use effects::effect;

pub(crate) const BEACON_UI: u8 = 0xf7;
/// payment slot in item stack requests
pub(crate) const UI_BEACON_PAYMENT: u8 = 8;
pub(crate) const SLOT_BEACON_PAYMENT: u8 = 27;
const JUMP_BOOST: u8 = 8;
const PULSE_TICKS: u64 = 80;

pub(crate) fn is_payment(name: &str) -> bool {
    matches!(
        name,
        "minecraft:iron_ingot" | "minecraft:gold_ingot" | "minecraft:diamond" | "minecraft:emerald" | "minecraft:netherite_ingot"
    )
}

fn is_base_block(name: &str) -> bool {
    matches!(
        name,
        "minecraft:iron_block" | "minecraft:gold_block" | "minecraft:diamond_block" | "minecraft:emerald_block" | "minecraft:netherite_block"
    )
}

/// The pyramid layer that first allows each power.
fn power_layer(id: i32) -> Option<u8> {
    Some(match u8::try_from(id).ok()? {
        effect::SPEED | effect::HASTE => 1,
        effect::RESISTANCE | JUMP_BOOST => 2,
        effect::STRENGTH => 3,
        _ => return None,
    })
}

/// Whether a primary/secondary pair may be chosen with this many layers (0 = none).
pub(crate) fn valid_choice(levels: u8, primary: i32, secondary: i32) -> bool {
    let Some(need) = power_layer(primary) else { return false };
    if need > levels {
        return false;
    }
    match secondary {
        0 => true,
        _ if levels < 4 => false,
        s if s == effect::REGENERATION as i32 => true,
        s => s == primary,
    }
}

impl Server {
    /// Layers of the pyramid under the beacon (0 to 4), and 0 without open sky above it.
    pub(crate) fn beacon_levels(&mut self, world: usize, pos: [i32; 3]) -> u8 {
        let w = &mut self.worlds.worlds[world];
        for y in pos[1] + 1..=ceres_world::MAX_Y {
            if self.gd.is_opaque_cube(w.get_block([pos[0], y, pos[2]], &self.gd)) {
                return 0;
            }
        }
        let mut levels = 0;
        for layer in 1..=4i32 {
            let y = pos[1] - layer;
            for x in pos[0] - layer..=pos[0] + layer {
                for z in pos[2] - layer..=pos[2] + layer {
                    if !is_base_block(self.gd.block_name(w.get_block([x, y, z], &self.gd))) {
                        return levels;
                    }
                }
            }
            levels = layer as u8;
        }
        levels
    }

    /// A placed beacon gets its (empty) block entity, so the client shows its screen and beam.
    pub(crate) fn place_beacon(&mut self, world: usize, pos: [i32; 3]) {
        let tile = Tag::Compound(vec![
            ("id".into(), Tag::String("Beacon".into())),
            ("isMovable".into(), Tag::Byte(1)),
            ("primary".into(), Tag::Int(0)),
            ("secondary".into(), Tag::Int(0)),
        ]);
        self.worlds.worlds[world].set_block_entity(pos, tile.clone(), &self.gd);
        self.broadcast(&protocol::block_actor_data(pos, &tile), |_, q| q.world == world);
    }

    /// After a payment was accepted: store the powers in the beacon and play its sound.
    pub(crate) fn finish_beacon(&mut self, sid: SessionId) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let Some((primary, secondary)) = p.inventory.beacon_paid.take() else { return };
        let Some(c) = p.inventory.container.as_ref() else { return };
        let (world, pos) = (c.world, c.pos);
        let mut tile = self.worlds.worlds[world].get_block_entity(pos, &self.gd).unwrap_or_else(|| {
            Tag::Compound(vec![("id".into(), Tag::String("Beacon".into())), ("isMovable".into(), Tag::Byte(1))])
        });
        tile.set("primary", Tag::Int(primary));
        tile.set("secondary", Tag::Int(secondary));
        self.worlds.worlds[world].set_block_entity(pos, tile.clone(), &self.gd);
        self.broadcast(&protocol::block_actor_data(pos, &tile), |_, q| q.world == world);
        let center = [pos[0] as f32 + 0.5, pos[1] as f32 + 0.5, pos[2] as f32 + 0.5];
        self.broadcast(&protocol::level_sound_event("beacon.power", center, -1), |_, q| q.world == world);
        self.pulse_beacon(world, pos);
    }

    /// Every 4 seconds each beacon with a power gives it to the players in its range.
    pub(crate) fn tick_beacons(&mut self) {
        if self.ticks % PULSE_TICKS != 0 {
            return;
        }
        for world in 0..self.worlds.worlds.len() {
            let beacons = self.worlds.worlds[world].find_block_entities(|t| {
                t.get("id").and_then(|v| v.as_str()) == Some("Beacon") && t.get("primary").and_then(|v| v.as_i64()).unwrap_or(0) != 0
            });
            for pos in beacons {
                self.pulse_beacon(world, pos);
            }
        }
    }

    fn pulse_beacon(&mut self, world: usize, pos: [i32; 3]) {
        if self.gd.block_name(self.worlds.worlds[world].get_block(pos, &self.gd)) != "minecraft:beacon" {
            return;
        }
        let Some(tile) = self.worlds.worlds[world].get_block_entity(pos, &self.gd) else { return };
        let primary = tile.get("primary").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let secondary = tile.get("secondary").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
        let levels = self.beacon_levels(world, pos);
        if levels == 0 || primary == 0 {
            return;
        }
        // a pyramid made smaller keeps only what it still allows
        let primary_ok = power_layer(primary).is_some_and(|l| l <= levels);
        let secondary_ok = secondary != 0 && levels >= 4 && valid_choice(levels, primary, secondary);
        let range = 10.0 + 10.0 * levels as f32;
        let seconds = 9 + 2 * levels as u32;
        let in_range: Vec<SessionId> = self
            .players
            .iter()
            .filter(|(_, q)| {
                q.world == world
                    && !q.dead
                    && (q.pos[0] - (pos[0] as f32 + 0.5)).abs() <= range
                    && (q.pos[2] - (pos[2] as f32 + 0.5)).abs() <= range
                    && q.pos[1] >= pos[1] as f32 - range
            })
            .map(|(s, _)| *s)
            .collect();
        for sid in in_range {
            let doubled = secondary_ok && secondary == primary;
            if primary_ok {
                self.add_effect(sid, primary as u8, if doubled { 1 } else { 0 }, Some(seconds), true);
            }
            if secondary_ok && !doubled {
                self.add_effect(sid, secondary as u8, 0, Some(seconds), true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_follow_the_pyramid() {
        assert!(valid_choice(1, effect::SPEED as i32, 0));
        assert!(!valid_choice(1, effect::STRENGTH as i32, 0));
        assert!(valid_choice(3, effect::STRENGTH as i32, 0));
        assert!(!valid_choice(3, effect::SPEED as i32, effect::REGENERATION as i32));
        assert!(valid_choice(4, effect::SPEED as i32, effect::REGENERATION as i32));
        assert!(valid_choice(4, effect::HASTE as i32, effect::HASTE as i32));
        assert!(!valid_choice(4, effect::HASTE as i32, effect::SPEED as i32));
        assert!(!valid_choice(4, effect::REGENERATION as i32, 0));
    }
}
