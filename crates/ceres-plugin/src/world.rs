//! Worlds: making, copying, resetting, their rules and their blocks.

use crate::{Item, Player, Value, call, json, try_call};

/// A world, by folder name. Making one of these does not load it: see [`World::load`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct World {
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Generator {
    /// nothing but a small platform
    Void,
    Flat,
    /// terrain, from a seed
    Normal(i64),
}

/// A particle for [`World::particles`].
#[derive(Debug, Clone)]
pub struct Particle(Value);

impl Particle {
    /// One of the game or of a pack ("minecraft:totem_particle"), or a simple one: "flame", "smoke",
    /// "critical", "heart", "note", "portal", "snowball", "huge_explosion", "sonic_explosion"...
    pub fn new(name: &str, pos: [f64; 3]) -> Particle {
        Particle(json!({"name": name, "x": pos[0], "y": pos[1], "z": pos[2]}))
    }

    /// Colored dust, 0xRRGGBB.
    pub fn dust(color: u32, pos: [f64; 3]) -> Particle {
        Particle::new("dust", pos).color(color)
    }

    /// The pieces of a block being broken.
    pub fn block(block: &str, pos: [f64; 3]) -> Particle {
        Particle(json!({"block": block, "x": pos[0], "y": pos[1], "z": pos[2]}))
    }

    /// 0xRRGGBB, for "dust" and "spell".
    pub fn color(mut self, color: u32) -> Particle {
        self.0["color"] = json!(color);
        self
    }
}

/// An explosion; start from `Explosion::default()`.
#[derive(Debug, Clone)]
pub struct Explosion<'a> {
    /// TNT is 4
    pub power: f32,
    pub fire: bool,
    pub breaks_blocks: bool,
    /// whose kill it is
    pub player: Option<&'a Player>,
    /// multiplies the damage
    pub damage: f32,
    /// multiplies the push
    pub knockback: f32,
    /// chance of each broken block to drop, 0.0 to 1.0 (None: the vanilla chance)
    pub drops: Option<f32>,
}

impl Default for Explosion<'_> {
    fn default() -> Self {
        Explosion { power: 4.0, fire: false, breaks_blocks: true, player: None, damage: 1.0, knockback: 1.0, drops: None }
    }
}

/// One of [`World::entities`].
#[derive(Clone, Debug)]
pub struct Found {
    pub entity: crate::Entity,
    /// "minecraft:pig"; "text", "item", "block" or "person" for what is made by a plugin
    pub kind: String,
    pub name: String,
    /// the plugin that put it there; None: an animal or a monster
    pub plugin: Option<String>,
    pub pos: [f64; 3],
}

impl World {
    pub fn new(name: impl Into<String>) -> World {
        World { name: name.into() }
    }

    /// Names of the loaded worlds.
    pub fn loaded() -> Vec<World> {
        let v = call(json!({"op": "world.list"}));
        v["worlds"].as_array().into_iter().flatten().filter_map(|w| w.as_str()).map(World::new).collect()
    }

    fn ask(&self, op: &str, mut fields: Value) -> Result<Value, String> {
        fields["op"] = json!(op);
        fields["world"] = json!(self.name);
        try_call(fields)
    }

    fn at(&self, op: &str, pos: [f64; 3], mut fields: Value) -> Result<Value, String> {
        for (k, v) in ["x", "y", "z"].into_iter().zip(pos) {
            fields[k] = json!(v);
        }
        self.ask(op, fields)
    }

    pub fn create(name: &str, generator: Generator) -> Result<World, String> {
        let w = World::new(name);
        let (kind, seed) = match generator {
            Generator::Void => ("void", None),
            Generator::Flat => ("flat", None),
            Generator::Normal(seed) => ("normal", Some(seed)),
        };
        w.ask("world.create", json!({"generator": kind, "seed": seed})).map(|_| w)
    }

    /// Opens a world folder. With `autosave` off, changes stay in memory and [`World::reset`]
    /// undoes them: what a match map needs.
    pub fn load(name: &str, autosave: bool) -> Result<World, String> {
        let w = World::new(name);
        w.ask("world.load", json!({"autosave": autosave})).map(|_| w)
    }

    /// Copies a world that is not loaded to a new folder.
    pub fn copy_to(&self, name: &str) -> Result<World, String> {
        self.ask("world.copy", json!({"to": name})).map(|_| World::new(name))
    }

    /// Closes the world; its players go to the default one.
    pub fn unload(&self) -> Result<(), String> {
        self.ask("world.unload", json!({})).map(|_| ())
    }

    /// Deletes the folder of an unloaded world that a plugin created or copied.
    pub fn delete(&self) -> Result<(), String> {
        self.ask("world.delete", json!({})).map(|_| ())
    }

    /// Back to what is on disk, with the players still inside.
    pub fn reset(&self) -> Result<(), String> {
        self.ask("world.reset", json!({})).map(|_| ())
    }

    pub fn is_loaded(&self) -> bool {
        self.ask("world.get", json!({})).is_ok()
    }

    pub fn players(&self) -> Vec<Player> {
        let v = self.ask("world.get", json!({})).unwrap_or_default();
        v["players"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(Player::new).collect()
    }

    /// Everything in it that is not a player: what plugins put there and the animals and monsters.
    pub fn entities(&self) -> Vec<Found> {
        let v = self.ask("world.entities", json!({})).unwrap_or_default();
        let read = |e: &Value| Found {
            entity: crate::Entity::from_id(e["entity"].as_i64().unwrap_or(0)),
            kind: e["type"].as_str().unwrap_or_default().to_string(),
            name: e["name"].as_str().unwrap_or_default().to_string(),
            plugin: e["plugin"].as_str().map(String::from),
            pos: ["x", "y", "z"].map(|k| e[k].as_f64().unwrap_or(0.0)),
        };
        v["entities"].as_array().into_iter().flatten().map(read).collect()
    }

    /// Changes rules of this world only: `world.set_rules(json!({"pvp": false, "void_y": 40}))`.
    pub fn set_rules(&self, rules: Value) -> Result<(), String> {
        self.ask("world.rules", json!({"rules": rules})).map(|_| ())
    }

    /// Fields: time, daylight (whether time passes), autosave, spawn ([x, y, z]).
    pub fn set(&self, fields: Value) -> Result<(), String> {
        self.ask("world.set", json!({"fields": fields})).map(|_| ())
    }

    /// Removes items, mobs, projectiles... but not players.
    pub fn clear_entities(&self) {
        let _ = self.ask("world.clear_entities", json!({}));
    }

    /// Name of a block ("minecraft:stone"); None when the world is not loaded.
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<String> {
        self.ask("block.get", json!({"x": x, "y": y, "z": z})).ok()?["block"].as_str().map(String::from)
    }

    /// The highest block of a column that is not air, and its name; with `solid`, the highest that
    /// holds a player (no plants, no water).
    pub fn top_block(&self, x: i32, z: i32, solid: bool) -> Option<(i32, String)> {
        let v = self.ask("block.top", json!({"x": x, "z": z, "solid": solid})).ok()?;
        Some((v["y"].as_i64()? as i32, v["block"].as_str()?.to_string()))
    }

    pub fn set_block(&self, x: i32, y: i32, z: i32, block: &str) -> Result<(), String> {
        self.ask("block.set", json!({"x": x, "y": y, "z": z, "block": block})).map(|_| ())
    }

    /// What a chest, barrel, shulker box, furnace... holds; None when the block holds nothing. A
    /// double chest is two blocks, 27 slots each.
    pub fn container(&self, x: i32, y: i32, z: i32) -> Option<Vec<Option<Item>>> {
        let v = self.ask("block.items", json!({"x": x, "y": y, "z": z})).ok()?;
        Some(v["items"].as_array()?.iter().map(Item::read).collect())
    }

    /// Puts these items in a container, from the first slot; the slots after them are emptied.
    pub fn set_container(&self, x: i32, y: i32, z: i32, items: &[Option<Item>]) -> Result<(), String> {
        let items: Vec<Value> = items.iter().map(|i| i.as_ref().map_or(Value::Null, Item::json)).collect();
        self.ask("block.set_items", json!({"x": x, "y": y, "z": z, "items": items})).map(|_| ())
    }

    /// Adds an item to a container, joining stacks (a double chest is one), and returns how many
    /// did not fit.
    pub fn add_to_container(&self, x: i32, y: i32, z: i32, item: &Item) -> u32 {
        let v = self.ask("block.add_item", json!({"x": x, "y": y, "z": z, "item": item.json()})).unwrap_or_default();
        v["left"].as_u64().unwrap_or(item.count as u64) as u32
    }

    /// Changes one slot of a container.
    pub fn set_container_slot(&self, x: i32, y: i32, z: i32, slot: u32, item: Option<&Item>) -> Result<(), String> {
        let slots = json!({slot.to_string(): item.map(|i| i.json())});
        self.ask("block.set_items", json!({"x": x, "y": y, "z": z, "slots": slots})).map(|_| ())
    }

    /// The text on the front of a sign (lines split by \n).
    pub fn sign(&self, x: i32, y: i32, z: i32) -> Option<String> {
        self.ask("block.sign", json!({"x": x, "y": y, "z": z})).ok()?["text"].as_str().map(String::from)
    }

    /// Writes the front of a sign; `locked`: players cannot edit it.
    pub fn set_sign(&self, x: i32, y: i32, z: i32, text: &str, locked: bool) -> Result<(), String> {
        self.ask("block.sign", json!({"x": x, "y": y, "z": z, "text": text, "waxed": locked})).map(|_| ())
    }

    /// Fills a box, both corners included; with `only`, just the blocks of that name.
    /// Returns how many changed.
    pub fn fill(&self, from: [i32; 3], to: [i32; 3], block: &str, only: Option<&str>) -> Result<u32, String> {
        let p = |p: [i32; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
        let v = self.ask("block.fill", json!({"from": p(from), "to": p(to), "block": block, "only": only}))?;
        Ok(v["changed"].as_u64().unwrap_or(0) as u32)
    }

    /// Fills a box drawing each block by weight: `&[("stone", 80.0), ("coal_ore", 20.0)]`.
    pub fn fill_mix(&self, from: [i32; 3], to: [i32; 3], mix: &[(&str, f64)]) -> Result<u32, String> {
        let p = |p: [i32; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
        let v = self.ask("block.fill", json!({"from": p(from), "to": p(to), "mix": mix}))?;
        Ok(v["changed"].as_u64().unwrap_or(0) as u32)
    }

    /// Many blocks at once, with no liquids or redstone set off. Returns how many changed.
    pub fn set_blocks(&self, blocks: &[([i32; 3], &str)]) -> Result<u32, String> {
        let list: Vec<Value> = blocks.iter().map(|([x, y, z], b)| json!([x, y, z, b])).collect();
        Ok(self.ask("block.set_many", json!({"blocks": list}))?["changed"].as_u64().unwrap_or(0) as u32)
    }

    pub fn explode(&self, pos: [f64; 3], e: &Explosion) {
        let v = json!({
            "power": e.power, "fire": e.fire, "breaks": e.breaks_blocks, "player": e.player.map(|p| &p.name),
            "damage": e.damage, "knockback": e.knockback, "drops": e.drops,
        });
        let _ = self.at("world.explode", pos, v);
    }

    /// Leaves an item on the ground, still or with a push.
    pub fn drop_item(&self, pos: [f64; 3], item: &Item, motion: [f64; 3]) {
        let _ = self.at("world.drop_item", pos, json!({"item": item.json(), "motion": motion}));
    }

    pub fn play_sound(&self, pos: [f64; 3], sound: &str, volume: f32, pitch: f32) {
        let _ = self.at("world.sound", pos, json!({"sound": sound, "volume": volume, "pitch": pitch}));
    }

    pub fn particle(&self, pos: [f64; 3], particle: &str) {
        let _ = self.at("world.particle", pos, json!({"particle": particle}));
    }

    /// Many particles in one go, for whoever is up to 48 blocks from each.
    pub fn particles(&self, list: &[Particle]) {
        self.particles_for(list, None);
    }

    /// The same, seen only by these players (None: everyone).
    pub fn particles_for(&self, list: &[Particle], players: Option<&[Player]>) {
        if list.is_empty() {
            return;
        }
        let list: Vec<&Value> = list.iter().map(|p| &p.0).collect();
        let mut ask = json!({"op": "world.particles", "world": self.name, "particles": list});
        if let Some(p) = players {
            ask["players"] = p.iter().map(|p| p.name.as_str()).collect();
        }
        if let Err(e) = try_call(ask) {
            crate::log(&format!("particles: {e}"));
        }
    }

    pub fn lightning(&self, pos: [f64; 3]) {
        let _ = self.at("world.lightning", pos, json!({}));
    }
}
