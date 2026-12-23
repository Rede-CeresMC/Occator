//! What a player sees and rides: cameras, fades, shakes, the parts of the screen, emotes, seats,
//! and pictures on maps.

use crate::skin::to_base64;
use crate::{Entity, Image, Item, Player, World, call, json, try_call};

/// Where a free camera looks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CameraLook {
    /// yaw and pitch, as in [`Player::teleport_to`]
    Turned(f32, f32),
    At([f64; 3]),
}

/// A part of the player's screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hud {
    PaperDoll,
    Armor,
    Tooltips,
    TouchControls,
    Crosshair,
    Hotbar,
    Health,
    Xp,
    Food,
    AirBubbles,
    HorseHealth,
    StatusEffects,
    ItemText,
}

impl Hud {
    pub const ALL: [Hud; 13] = [
        Hud::PaperDoll, Hud::Armor, Hud::Tooltips, Hud::TouchControls, Hud::Crosshair, Hud::Hotbar, Hud::Health, Hud::Xp, Hud::Food,
        Hud::AirBubbles, Hud::HorseHealth, Hud::StatusEffects, Hud::ItemText,
    ];

    fn name(self) -> &'static str {
        match self {
            Hud::PaperDoll => "paper_doll",
            Hud::Armor => "armor",
            Hud::Tooltips => "tooltips",
            Hud::TouchControls => "touch_controls",
            Hud::Crosshair => "crosshair",
            Hud::Hotbar => "hotbar",
            Hud::Health => "health",
            Hud::Xp => "xp",
            Hud::Food => "food",
            Hud::AirBubbles => "air_bubbles",
            Hud::HorseHealth => "horse_health",
            Hud::StatusEffects => "status_effects",
            Hud::ItemText => "item_text",
        }
    }
}

/// What the player in the front seat of an entity is pressing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drive {
    /// -1 (right) to 1 (left)
    pub side: f32,
    /// -1 (back) to 1 (front)
    pub forward: f32,
    pub jump: bool,
    pub sprint: bool,
    /// where the player looks
    pub yaw: f32,
    pub pitch: f32,
}

impl Player {
    /// The player sees from anywhere, still standing where they were. `seconds`: gliding there
    /// (0: at once). Call it again to move on; [`Player::camera_own`] ends it.
    pub fn camera_at(&self, pos: [f64; 3], look: CameraLook, seconds: f32) {
        let mut v = json!({"op": "player.camera", "player": self.name, "camera": "free", "pos": pos, "seconds": seconds});
        match look {
            CameraLook::At(at) => v["look_at"] = json!(at),
            CameraLook::Turned(yaw, pitch) => (v["yaw"], v["pitch"]) = (json!(yaw), json!(pitch)),
        }
        call(v);
    }

    /// From behind the player, or (`front`) facing them.
    pub fn camera_third_person(&self, front: bool) {
        call(json!({"op": "player.camera", "player": self.name, "camera": if front { "front" } else { "third_person" }}));
    }

    /// First person, this many blocks over (or under) the eyes: for players of another size.
    pub fn camera_raised(&self, blocks: f32) {
        call(json!({"op": "player.camera", "player": self.name, "camera": "raised", "raised": blocks}));
    }

    /// Back to the player's own view.
    pub fn camera_own(&self) {
        call(json!({"op": "player.camera", "player": self.name, "camera": "own"}));
    }

    /// The screen turns into a colour (0xRRGGBB), stays, and comes back; times in seconds.
    pub fn fade(&self, color: u32, fade_in: f32, stay: f32, fade_out: f32) {
        call(json!({"op": "player.fade", "player": self.name, "color": color, "fade_in": fade_in, "stay": stay, "fade_out": fade_out}));
    }

    /// Shakes the screen: 0.1 is a tremor, 1 an earthquake, 0 stops it.
    pub fn shake(&self, intensity: f32, seconds: f32) {
        call(json!({"op": "player.shake", "player": self.name, "intensity": intensity, "seconds": seconds}));
    }

    /// Hides parts of the screen, or shows them again. `Hud::ALL` is everything.
    pub fn show_hud(&self, parts: &[Hud], visible: bool) {
        let parts: Vec<&str> = parts.iter().map(|p| p.name()).collect();
        call(json!({"op": "player.hud", "player": self.name, "parts": parts, "visible": visible}));
    }

    /// Everyone sees the player do an emote (its UUID, the one [`crate::Plugin::on_emote`] gives).
    pub fn emote(&self, emote: &str) -> Result<(), String> {
        try_call(json!({"op": "player.emote", "player": self.name, "emote": emote})).map(|_| ())
    }

    /// Sits on an entity of this plugin and goes with it. `seat`: where they sit, in blocks to the
    /// left, up and to the front of the entity. The first one in is the one who drives.
    pub fn sit_on(&self, entity: Entity, seat: [f64; 3]) -> Result<(), String> {
        try_call(json!({"op": "entity.seat", "entity": entity.id(), "player": self.name, "seat": seat})).map(|_| ())
    }

    /// Gets off whatever they ride.
    pub fn stand_up(&self) {
        call(json!({"op": "player.stand_up", "player": self.name}));
    }

    /// The entity they ride.
    pub fn riding(&self) -> Option<Entity> {
        call(json!({"op": "player.get", "player": self.name}))["riding"].as_i64().map(Entity::from_id)
    }
}

impl Entity {
    /// An entity made with [`Entity::person`] does an emote (a UUID).
    pub fn emote(self, emote: &str) -> Result<(), String> {
        try_call(json!({"op": "entity.emote", "entity": self.id(), "emote": emote})).map(|_| ())
    }
}

/// Which way something on a wall looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facing {
    North,
    South,
    West,
    East,
    Up,
    Down,
}

impl Facing {
    fn name(self) -> &'static str {
        match self {
            Facing::North => "north",
            Facing::South => "south",
            Facing::West => "west",
            Facing::East => "east",
            Facing::Up => "up",
            Facing::Down => "down",
        }
    }

    /// One block to the right, for who stands in front of it.
    fn right(self) -> [i32; 3] {
        match self {
            Facing::North => [-1, 0, 0],
            Facing::West => [0, 0, 1],
            Facing::East => [0, 0, -1],
            _ => [1, 0, 0],
        }
    }
}

impl Item {
    /// A map with a picture on it (resized to 128x128). The same `name` again changes the picture
    /// of the maps already out there.
    pub fn picture(name: &str, image: &Image) -> Result<Item, String> {
        let pixels = to_base64(&image.resized(128, 128).pixels);
        let v = try_call(json!({"op": "map.picture", "name": name, "pixels": pixels}))?;
        Item::from_value(&v["item"]).ok_or_else(|| "no item".into())
    }
}

impl Player {
    /// This player sees another image in the picture `name` ([`Item::picture`]); `None`, the same as
    /// everybody again. It lasts until they leave. The pieces of [`World::hang_picture`] are called
    /// `"{name} {column} {row}"`, from 0.
    pub fn own_picture(&self, name: &str, image: Option<&Image>) -> Result<(), String> {
        let pixels = image.map(|i| to_base64(&i.resized(128, 128).pixels));
        try_call(json!({"op": "map.own_picture", "player": self.name, "name": name, "pixels": pixels})).map(|_| ())
    }
}

impl World {
    /// Puts an item frame with this item (or empty) here. `turn`: eighths of a turn.
    pub fn set_frame(&self, pos: [i32; 3], facing: Facing, item: Option<&Item>, turn: u8) -> Result<(), String> {
        let item = item.map(|i| i.to_value());
        try_call(json!({
            "op": "block.frame", "world": self.name, "x": pos[0], "y": pos[1], "z": pos[2], "face": facing.name(), "item": item, "turn": turn,
        }))
        .map(|_| ())
    }

    /// Hangs a picture `size[0]` by `size[1]` blocks. `corner` is the upper left one, seen from the
    /// front; the wall must be there already. Calling it again with the same `name` only repaints.
    pub fn hang_picture(&self, name: &str, image: &Image, corner: [i32; 3], facing: Facing, size: [u32; 2]) -> Result<(), String> {
        let whole = image.resized(size[0] * 128, size[1] * 128);
        let right = facing.right();
        for (row, column) in (0..size[1]).flat_map(|r| (0..size[0]).map(move |c| (r, c))) {
            let mut piece = Image::new(128, 128);
            piece.copy(&whole, [column * 128, row * 128], [128, 128], [0, 0]);
            let item = Item::picture(&format!("{name} {column} {row}"), &piece)?;
            let (c, r) = (column as i32, row as i32);
            // on a floor or a ceiling the rows go away from (or towards) the north
            let down = match facing {
                Facing::Up => [0, 0, r],
                Facing::Down => [0, 0, -r],
                _ => [0, -r, 0],
            };
            let pos = std::array::from_fn(|i| corner[i] + right[i] * c + down[i]);
            self.set_frame(pos, facing, Some(&item), 0)?;
        }
        Ok(())
    }
}
