//! `map.*` and `block.frame`: pictures of plugins on maps, and what hangs in item frames.

use super::*;
use super::world::block_pos;
use crate::server::maps::PICTURE_SIDE;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

fn picture_name(a: &Value) -> Result<&str, String> {
    a["name"].as_str().filter(|n| !n.is_empty()).ok_or_else(|| "no name".into())
}

fn picture_pixels(a: &Value) -> Result<Vec<u8>, String> {
    let pixels = STANDARD.decode(a["pixels"].as_str().unwrap_or_default()).map_err(|e| e.to_string())?;
    if pixels.len() != PICTURE_SIDE * PICTURE_SIDE * 4 {
        return Err(format!("a map is {PICTURE_SIDE}x{PICTURE_SIDE}"));
    }
    Ok(pixels)
}

impl Server {
    pub(super) fn map_api(&mut self, plugin: &str, op: &str, a: &Value) -> Result<Value, String> {
        match op {
            // {"name", "pixels": 128x128 RGBA in base64}: a map with this picture; the same name
            // again changes the picture of the maps already given
            "map.picture" => {
                let item = self.picture_map(plugin, picture_name(a)?, &picture_pixels(a)?).ok_or("no maps on this server")?;
                Ok(json!({"item": self.item_view(&item)}))
            }
            // {"player", "name", "pixels": as above or null}: only this player sees these pixels
            // in the picture; null, the common ones again
            "map.own_picture" => {
                let sid = self.target_player(a)?;
                let pixels = if a["pixels"].is_null() { None } else { Some(picture_pixels(a)?) };
                self.own_picture(sid, plugin, picture_name(a)?, pixels.as_deref());
                Ok(json!({"ok": true}))
            }
            _ => Err(format!("unknown request {op}")),
        }
    }

    /// `{"face": "north" (where it looks), "item": item or null, "turn": 0-7, "glow": bool}`
    pub(super) fn frame_api(&mut self, world: usize, a: &Value) -> Result<Value, String> {
        let pos = block_pos(a)?;
        let face = a["face"].as_str().unwrap_or_default();
        let face = ["down", "up", "north", "south", "west", "east"].iter().position(|f| *f == face).ok_or("bad face (north, south, west, east, up, down)")?;
        let item = self.item_or_empty(&a["item"])?;
        let map = self.gd.items_by_id.get(&item.id).is_some_and(|i| i.name == "minecraft:filled_map");
        let block = if a["glow"] == true { "glow_frame" } else { "frame" };
        let id = self.block_from(&json!({"id": block, "states": {"facing_direction": face, "item_frame_map_bit": map}}))?;
        self.set_blocks(world, vec![(pos, id)]);
        let turn = a["turn"].as_u64().unwrap_or(0) % 8;
        self.hang_in_frame(world, pos, &item, turn as f32 * 45.0);
        Ok(json!({"ok": true}))
    }
}
