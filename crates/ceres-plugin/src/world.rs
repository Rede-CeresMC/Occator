//! Worlds: making, copying, resetting, their rules and their blocks.

use crate::{Entity, Item, Player, Value, call, json, try_call};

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

    /// A piece of an item, as when it is eaten or wears out.
    pub fn item(item: &str, pos: [f64; 3]) -> Particle {
        Particle(json!({"item": {"id": item}, "x": pos[0], "y": pos[1], "z": pos[2]}))
    }

    /// How big, for "smoke" and the like (0, 1, 2...).
    pub fn size(mut self, size: u32) -> Particle {
        self.0["size"] = json!(size);
        self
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
    /// at the next tick, so that `on_damage_event` and `on_explode` of this plugin are called too
    /// (for what a plugin does itself on the spot, only the other plugins are asked)
    pub later: bool,
}

impl Default for Explosion<'_> {
    fn default() -> Self {
        Explosion { power: 4.0, fire: false, breaks_blocks: true, player: None, damage: 1.0, knockback: 1.0, drops: None, later: false }
    }
}

/// What a line hits first: [`World::ray`] and [`crate::Player::target`].
#[derive(Clone, Debug)]
pub enum Target {
    /// `block` with its states (see [`World::block_state`]); `face`: the side that was hit, 0 down,
    /// 1 up, 2 north, 3 south, 4 west, 5 east
    Block { at: [i32; 3], face: u8, block: String },
    Player(Player),
    Entity(crate::Entity),
}

/// Where a line ended, and on what (`None`: nothing in reach).
#[derive(Clone, Debug)]
pub struct Ray {
    pub target: Option<Target>,
    pub pos: [f64; 3],
    pub distance: f64,
}

impl Ray {
    /// `answer`: what `block.ray` said.
    pub(crate) fn read(v: &Value) -> Ray {
        let target = if let Some(block) = v["block"].as_str() {
            let at = [0, 1, 2].map(|i| v["at"][i].as_i64().unwrap_or(0) as i32);
            Some(Target::Block { at, face: v["face"].as_u64().unwrap_or(1) as u8, block: block.into() })
        } else if let Some(name) = v["player"].as_str() {
            Some(Target::Player(Player::new(name)))
        } else {
            v["entity"].as_i64().map(|id| Target::Entity(crate::Entity::from_id(id)))
        };
        Ray { target, pos: [0, 1, 2].map(|i| v["pos"][i].as_f64().unwrap_or(0.0)), distance: v["distance"].as_f64().unwrap_or(0.0) }
    }
}

/// One of [`World::bodies`].
#[derive(Clone, Debug)]
pub struct Body {
    pub player: Player,
    /// feet
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// the feet rest on the top of a block (not a wall touched on the side, not a ceiling)
    pub on_ground: bool,
    /// times they came down on a block: it changes at each landing, even one too short to be seen
    pub landings: u32,
    pub sneaking: bool,
    /// drawing a bow or holding up a shield, a trident or a spear
    pub using: bool,
    pub health: f32,
    /// the block the feet are in ("air", "water", "stone_pressure_plate"...)
    pub inside: String,
    /// the block they stand on
    pub under: String,
    /// clicks in the last second
    pub cps: u32,
    pub ping: Option<u32>,
}

/// See [`World::block_effect`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockEffect {
    /// the sound of putting it
    Placed,
    /// the pieces and the sound of breaking it
    Broken,
    /// the dust and the sound of a pickaxe, every 5 ticks or so
    Hit,
    /// cracks that take this many ticks to cover it; 0 takes them away
    Cracks(u32),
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
    /// it has an owner
    pub tamed: bool,
    pub baby: bool,
}

/// The blocks of a box as they were when [`World::read_blocks`] was called.
#[derive(Clone, Debug, Default)]
pub struct Blocks {
    /// lowest corner
    pub from: [i32; 3],
    pub size: [i32; 3],
    /// each kind of block there: its text with the states, and whether it holds a player
    pub kinds: Vec<(String, bool)>,
    /// index in `kinds` of each block: up each column first, then z, then x
    cells: Vec<u16>,
}

impl Blocks {
    fn cell(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let p = [x - self.from[0], y - self.from[1], z - self.from[2]];
        if (0..3).any(|i| p[i] < 0 || p[i] >= self.size[i]) {
            return None;
        }
        Some(((p[0] * self.size[2] + p[2]) * self.size[1] + p[1]) as usize)
    }

    /// Index in `kinds` of a block; None outside the box.
    pub fn kind(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        self.cells.get(self.cell(x, y, z)?).map(|k| *k as usize)
    }

    /// The block with its states ("minecraft:bed[direction=1,...]"); None outside the box.
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<&str> {
        self.kind(x, y, z).map(|k| self.kinds[k].0.as_str())
    }

    /// Whether it holds a player (false outside the box).
    pub fn solid(&self, x: i32, y: i32, z: i32) -> bool {
        self.kind(x, y, z).is_some_and(|k| self.kinds[k].1)
    }
}

fn size_of(v: &Value) -> [i32; 3] {
    [0, 1, 2].map(|i| v["size"][i].as_i64().unwrap_or(0) as i32)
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

    /// Starts opening a world folder in the background. A big map takes a while to open: with this
    /// called some seconds before, [`World::load`] finds it ready and the game does not stop for it.
    pub fn prepare(name: &str) -> Result<(), String> {
        World::new(name).ask("world.prepare", json!({})).map(|_| ())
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

    /// Where players are born; `None` when the world is not loaded.
    pub fn spawn(&self) -> Option<[f64; 3]> {
        let v = self.ask("world.get", json!({})).ok()?;
        Some([v["spawn"][0].as_f64()?, v["spawn"][1].as_f64()?, v["spawn"][2].as_f64()?])
    }

    pub fn players(&self) -> Vec<Player> {
        let v = self.ask("world.get", json!({})).unwrap_or_default();
        v["players"].as_array().into_iter().flatten().filter_map(|p| p.as_str()).map(Player::new).collect()
    }

    /// Where everyone in it is, in a single request: for games that look at all the players many times
    /// a second ([`Player::info`] has more, one player at a time).
    pub fn bodies(&self) -> Vec<Body> {
        let v = self.ask("world.bodies", json!({})).unwrap_or_default();
        let read = |b: &Value| {
            let f = |k: &str| b[k].as_f64().unwrap_or(0.0);
            let text = |k: &str| b[k].as_str().unwrap_or("air").to_string();
            Body {
                player: Player::new(b["player"].as_str().unwrap_or_default()),
                pos: [f("x"), f("y"), f("z")],
                yaw: f("yaw") as f32,
                pitch: f("pitch") as f32,
                on_ground: b["on_ground"] == true,
                landings: b["landings"].as_u64().unwrap_or(0) as u32,
                sneaking: b["sneaking"] == true,
                using: b["using"] == true,
                health: f("health") as f32,
                inside: text("in"),
                under: text("under"),
                cps: b["cps"].as_u64().unwrap_or(0) as u32,
                ping: b["ping"].as_u64().map(|p| p as u32),
            }
        };
        v["bodies"].as_array().into_iter().flatten().map(read).collect()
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
            tamed: e["tamed"] == true,
            baby: e["baby"] == true,
        };
        v["entities"].as_array().into_iter().flatten().map(read).collect()
    }

    /// Changes rules of this world only: `world.set_rules(json!({"pvp": false, "void_y": 40}))`.
    pub fn set_rules(&self, rules: Value) -> Result<(), String> {
        self.ask("world.rules", json!({"rules": rules})).map(|_| ())
    }

    /// Fields: time, daylight (whether time passes), autosave, spawn ([x, y, z]), view_distance (chunks seen in
    /// this world, 2 to 32; null: as the server says).
    pub fn set(&self, fields: Value) -> Result<(), String> {
        self.ask("world.set", json!({"fields": fields})).map(|_| ())
    }

    /// Removes items, mobs, projectiles... but not players.
    pub fn clear_entities(&self) {
        let _ = self.ask("world.clear_entities", json!({}));
    }

    /// Removes what is loose in a box, both corners included: items, experience, arrows, pearls and falling
    /// blocks, and what its liquids were about to do. Mobs, players and the entities of plugins stay. For a
    /// world with many matches at once: one ends without touching the others. Returns how many went.
    pub fn clear_loose(&self, from: [i32; 3], to: [i32; 3]) -> u32 {
        let p = |p: [i32; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
        self.ask("world.clear_entities", json!({"from": p(from), "to": p(to)})).ok().and_then(|v| v["cleared"].as_u64()).unwrap_or(0) as u32
    }

    /// [`World::clear_loose`] for one kind of thing: "items", "xp", "projectiles" or "falling" (blocks).
    pub fn clear_loose_of(&self, from: [i32; 3], to: [i32; 3], kind: &str) -> u32 {
        let p = |p: [i32; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
        self.ask("world.clear_entities", json!({"from": p(from), "to": p(to), "only": kind})).ok().and_then(|v| v["cleared"].as_u64()).unwrap_or(0) as u32
    }

    /// Name of a block ("minecraft:stone"); None when the world is not loaded.
    pub fn block(&self, x: i32, y: i32, z: i32) -> Option<String> {
        self.ask("block.get", json!({"x": x, "y": y, "z": z})).ok()?["block"].as_str().map(String::from)
    }

    /// The block with its states: "minecraft:oak_stairs[weirdo_direction=2,upside_down_bit=false]".
    /// This text works wherever a block is asked for, and the states left out are the usual ones.
    pub fn block_state(&self, x: i32, y: i32, z: i32) -> Option<String> {
        self.ask("block.get", json!({"x": x, "y": y, "z": z})).ok()?["state"].as_str().map(String::from)
    }

    /// The first block, player or entity on a line of up to `max` blocks (256 at most). `solid`: only
    /// the blocks that hold a player count, not plants or water.
    pub fn ray(&self, from: [f64; 3], direction: [f64; 3], max: f64, solid: bool) -> Result<Ray, String> {
        self.ask("block.ray", json!({"x": from[0], "y": from[1], "z": from[2], "dir": direction, "max": max, "solid": solid})).map(|v| Ray::read(&v))
    }

    /// Brings a real animal or monster to life ("minecraft:zombie"), with everything it does in the
    /// game. [`Entity::remove`] takes it away without drops.
    pub fn summon(&self, kind: &str, pos: [f64; 3]) -> Result<Entity, String> {
        let v = self.ask("world.summon", json!({"type": kind, "x": pos[0], "y": pos[1], "z": pos[2]}))?;
        v["entity"].as_i64().map(Entity::from_id).ok_or_else(|| "no such mob".into())
    }

    /// [`World::ray`] through players and entities: only blocks stop it. For what moves around with
    /// people on it.
    pub fn ray_blocks(&self, from: [f64; 3], direction: [f64; 3], max: f64, solid: bool) -> Result<Ray, String> {
        self.ask("block.ray", json!({"x": from[0], "y": from[1], "z": from[2], "dir": direction, "max": max, "solid": solid, "blocks_only": true})).map(|v| Ray::read(&v))
    }

    /// Whether nothing solid is between two places (players and entities do not count).
    pub fn can_see(&self, from: [f64; 3], to: [f64; 3]) -> bool {
        let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
        let far = d.iter().map(|v| v * v).sum::<f64>().sqrt();
        if far < 0.1 {
            return true;
        }
        let v = self.ask("block.ray", json!({"x": from[0], "y": from[1], "z": from[2], "dir": d, "max": far, "solid": true, "blocks_only": true}));
        v.is_ok_and(|v| v["block"].is_null())
    }

    /// Keeps a box of blocks, both corners included, in a file of the plugin that ends in
    /// `.mcstructure` (the format of the structure block): states, water and what chests hold go along.
    pub fn save_area(&self, from: [i32; 3], to: [i32; 3], file: &str) -> Result<[i32; 3], String> {
        let p = |p: [i32; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
        self.ask("block.save_area", json!({"from": p(from), "to": p(to), "file": file})).map(|v| size_of(&v))
    }

    /// Puts a `.mcstructure` file in the world with its lowest corner at `at`, turned `turn` quarter
    /// turns clockwise; with `air`, the air of the structure replaces what is there. Returns the size
    /// it took.
    pub fn place_area(&self, file: &str, at: [i32; 3], turn: u8, air: bool) -> Result<[i32; 3], String> {
        self.ask("block.place_area", json!({"file": file, "x": at[0], "y": at[1], "z": at[2], "turn": turn, "air": air})).map(|v| size_of(&v))
    }

    /// The highest block of a column that is not air, and its name; with `solid`, the highest that
    /// holds a player (no plants, no water).
    pub fn top_block(&self, x: i32, z: i32, solid: bool) -> Option<(i32, String)> {
        let v = self.ask("block.top", json!({"x": x, "z": z, "solid": solid})).ok()?;
        Some((v["y"].as_i64()? as i32, v["block"].as_str()?.to_string()))
    }

    /// Seconds a player on the ground takes to break the block with this in hand (None: by hand).
    /// `f64::INFINITY` when it does not break.
    pub fn break_seconds(&self, at: [i32; 3], held: Option<&Item>) -> f64 {
        let v = self.ask("block.break_time", json!({"x": at[0], "y": at[1], "z": at[2], "item": held.map(|i| i.json())}));
        v.ok().and_then(|v| v["seconds"].as_f64()).unwrap_or(f64::INFINITY)
    }

    /// What players see and hear when somebody works on a block, for entities that build and dig.
    /// Changes nothing in the world: `Broken` goes before the block is taken away, `Placed` after it is
    /// there.
    pub fn block_effect(&self, at: [i32; 3], effect: BlockEffect) {
        let (name, ticks) = match effect {
            BlockEffect::Placed => ("placed", 0),
            BlockEffect::Broken => ("broken", 0),
            BlockEffect::Hit => ("hit", 0),
            BlockEffect::Cracks(ticks) => ("cracks", ticks),
        };
        let _ = self.ask("block.effect", json!({"x": at[0], "y": at[1], "z": at[2], "effect": name, "ticks": ticks}));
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

    /// Every block of a box in one request, both corners included (up to two million): for what looks at
    /// the ground many times a second, like the brain of a bot. It is a picture: it does not follow
    /// what changes later.
    pub fn read_blocks(&self, a: [i32; 3], b: [i32; 3]) -> Result<Blocks, String> {
        let p = |p: [i32; 3]| json!({"x": p[0], "y": p[1], "z": p[2]});
        let v = self.ask("block.read", json!({"from": p(a), "to": p(b)}))?;
        let size = size_of(&v);
        let mut cells = Vec::with_capacity(size.iter().map(|s| *s as usize).product());
        let runs: Vec<u32> = v["runs"].as_array().into_iter().flatten().map(|n| n.as_u64().unwrap_or(0) as u32).collect();
        for run in runs.chunks_exact(2) {
            cells.extend(std::iter::repeat_n(run[0] as u16, run[1] as usize));
        }
        let kinds = v["kinds"].as_array().into_iter().flatten().map(|k| (k[0].as_str().unwrap_or("minecraft:air").to_string(), k[1] == true)).collect();
        Ok(Blocks { from: std::array::from_fn(|i| a[i].min(b[i])), size, kinds, cells })
    }

    /// Many blocks at once, with no liquids or redstone set off. Returns how many changed.
    pub fn set_blocks(&self, blocks: &[([i32; 3], &str)]) -> Result<u32, String> {
        let list: Vec<Value> = blocks.iter().map(|([x, y, z], b)| json!([x, y, z, b])).collect();
        Ok(self.ask("block.set_many", json!({"blocks": list}))?["changed"].as_u64().unwrap_or(0) as u32)
    }

    pub fn explode(&self, pos: [f64; 3], e: &Explosion) {
        let v = json!({
            "power": e.power, "fire": e.fire, "breaks": e.breaks_blocks, "player": e.player.map(|p| &p.name),
            "damage": e.damage, "knockback": e.knockback, "drops": e.drops, "later": e.later,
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

    /// A sound event of the game ("levelup", "note", "launch", "burp"): the game chooses the file, the
    /// volume and the pitch, as when it happens by itself. `data`: -1 for most, the volume of a
    /// "levelup", the instrument and note of a "note".
    pub fn sound_event(&self, pos: [f64; 3], event: &str, data: i32) {
        let _ = self.at("world.sound", pos, json!({"event": event, "data": data}));
    }

    /// The event of a kind of entity: "attack.strong" of a "player", "throw" of a "snowball".
    pub fn sound_of(&self, pos: [f64; 3], entity: &str, event: &str) {
        let _ = self.at("world.sound", pos, json!({"event": event, "entity": entity}));
    }

    /// The event of a block: its "place", "hit", "item.use.on".
    pub fn block_sound(&self, pos: [f64; 3], block: &str, event: &str) {
        let _ = self.at("world.sound", pos, json!({"event": event, "block": block}));
    }

    /// One of the sounds the game keeps under a number: "click", "fuse", "blaze_shoot", "ghast_warning",
    /// "enderman_teleport", "anvil_land", "anvil_break", "totem", "orb", "pop", "door"...
    pub fn sound_effect(&self, pos: [f64; 3], effect: &str) {
        let _ = self.at("world.sound", pos, json!({"effect": effect}));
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

    /// A firework rocket, only to be seen: it goes up for `life` ticks and bursts into the stars, hurting
    /// no one.
    pub fn firework(&self, pos: [f64; 3], life: u32, stars: &[Star]) -> Option<crate::Entity> {
        let stars: Vec<Value> = stars.iter().map(Star::json).collect();
        let v = self.at("world.firework", pos, json!({"life": life, "stars": stars})).ok()?;
        v["entity"].as_i64().map(crate::Entity::from_id)
    }

    pub fn lightning(&self, pos: [f64; 3]) {
        let _ = self.at("world.lightning", pos, json!({}));
    }
}

/// One burst of a rocket ([`World::firework`]).
#[derive(Clone, Debug)]
pub struct Star<'a> {
    /// "ball", "large_ball", "star", "creeper" or "burst"
    pub shape: &'a str,
    /// dyes: "red", "light_blue"...
    pub colors: &'a [&'a str],
    /// the ones it turns into
    pub fade: &'a [&'a str],
    pub flicker: bool,
    pub trail: bool,
}

impl Default for Star<'_> {
    fn default() -> Self {
        Star { shape: "ball", colors: &["white"], fade: &[], flicker: false, trail: false }
    }
}

impl Star<'_> {
    fn json(&self) -> Value {
        json!({"shape": self.shape, "colors": self.colors, "fade": self.fade, "flicker": self.flicker, "trail": self.trail})
    }
}
