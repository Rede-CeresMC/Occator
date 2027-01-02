//! Reading and changing players.

use crate::{Item, Player, Value, World, call, json, log};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameMode {
    Survival = 0,
    Creative = 1,
    Adventure = 2,
    Spectator = 6,
}

/// A slot of the player's inventory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// 0-8 is the hotbar, 9-35 the rest
    Main(u32),
    Helmet,
    Chestplate,
    Leggings,
    Boots,
    Offhand,
    /// 0-26 of the ender chest
    Ender(u32),
}

impl GameMode {
    pub(crate) fn read(v: &Value) -> GameMode {
        match v.as_i64() {
            Some(1) => GameMode::Creative,
            Some(2) => GameMode::Adventure,
            Some(6) => GameMode::Spectator,
            _ => GameMode::Survival,
        }
    }
}

impl Slot {
    fn place(self) -> (&'static str, u32) {
        match self {
            Slot::Main(i) => ("main", i),
            Slot::Helmet => ("armor", 0),
            Slot::Chestplate => ("armor", 1),
            Slot::Leggings => ("armor", 2),
            Slot::Boots => ("armor", 3),
            Slot::Offhand => ("offhand", 0),
            Slot::Ender(i) => ("ender", i),
        }
    }
}

/// A picture of the player when it was taken ([`Player::info`]).
#[derive(Debug, Clone)]
pub struct PlayerInfo {
    pub world: String,
    /// feet
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub velocity: [f64; 3],
    /// the feet rest on the top of a block (not a wall touched on the side, not a ceiling)
    pub on_ground: bool,
    /// times they came down on a block: it changes at each landing, even one too short to be seen
    pub landings: u32,
    /// seconds since they last walked, turned the camera, jumped or used something
    pub idle: f32,
    pub health: f32,
    pub max_health: f32,
    pub absorption: f32,
    pub hunger: f32,
    pub dead: bool,
    pub gamemode: GameMode,
    pub op: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub flying: bool,
    pub xp_level: u32,
    /// clicks in the last second
    pub cps: u32,
    /// milliseconds there and back; None in the first seconds
    pub ping: Option<u32>,
    /// the last player who hurt this one
    pub attacker: Option<Player>,
    /// everything the server answered
    pub raw: Value,
}

fn vec3(v: &Value) -> [f64; 3] {
    std::array::from_fn(|i| v[i].as_f64().unwrap_or(0.0))
}

/// What came of a hit ([`Player::struck_by`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Struck {
    /// still hurt by the last one, or something forbids it
    Missed,
    Hurt,
    /// it would have killed: nothing was taken
    Lethal,
}

impl Player {
    fn ask(&self, op: &str, mut fields: Value) -> Value {
        fields["op"] = json!(op);
        fields["player"] = json!(self.name);
        let answer = call(fields);
        // asking about someone who is offline is normal; anything else is a mistake worth seeing
        if let Some(e) = answer["error"].as_str().filter(|e| !e.ends_with("is not online")) {
            log(&format!("{op}: {e}"));
        }
        answer
    }

    /// What the player looks at, up to `max` blocks away: a block, another player or an entity.
    pub fn target(&self, max: f64, solid: bool) -> Option<crate::Ray> {
        let i = self.info()?;
        let (yaw, pitch) = ((i.yaw as f64).to_radians(), (i.pitch as f64).to_radians());
        let dir = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
        let eyes = i.pos[1] + if i.sneaking { 1.27 } else { 1.62 };
        let v = call(json!({"op": "block.ray", "world": i.world, "x": i.pos[0], "y": eyes, "z": i.pos[2], "dir": dir, "max": max, "solid": solid, "skip": self.name}));
        v["error"].is_null().then(|| crate::Ray::read(&v))
    }

    /// Whether the last block this player put at `pos` was on a face they were looking at. False:
    /// Bedrock put it by itself against the far side of the block under their feet, which Java does
    /// not do. None: not known yet (the next movement of the player tells; ask again a tick later).
    pub fn aimed_at(&self, pos: [i32; 3]) -> Option<bool> {
        self.ask("player.aimed", json!({"x": pos[0], "y": pos[1], "z": pos[2]}))["aimed"].as_bool()
    }

    /// None when the player is not online.
    pub fn info(&self) -> Option<PlayerInfo> {
        let v = self.ask("player.get", json!({}));
        let f = |k: &str| v[k].as_f64().unwrap_or(0.0);
        let b = |k: &str| v[k] == true;
        Some(PlayerInfo {
            world: v["world"].as_str()?.to_string(),
            pos: [f("x"), f("y"), f("z")],
            yaw: f("yaw") as f32,
            pitch: f("pitch") as f32,
            velocity: vec3(&v["velocity"]),
            on_ground: b("on_ground"),
            landings: v["landings"].as_u64().unwrap_or(0) as u32,
            idle: f("idle") as f32,
            health: f("health") as f32,
            max_health: f("max_health") as f32,
            absorption: f("absorption") as f32,
            hunger: f("hunger") as f32,
            dead: b("dead"),
            gamemode: match v["gamemode"].as_i64() {
                Some(1) => GameMode::Creative,
                Some(2) => GameMode::Adventure,
                Some(6) => GameMode::Spectator,
                _ => GameMode::Survival,
            },
            op: b("op"),
            sneaking: b("sneaking"),
            sprinting: b("sprinting"),
            flying: b("flying"),
            xp_level: f("xp_level") as u32,
            cps: f("cps") as u32,
            ping: v["ping"].as_u64().map(|p| p as u32),
            attacker: v["attacker"].as_str().map(Player::new),
            raw: v,
        })
    }

    /// The language of their game, like "pt_BR" ("" when it did not say).
    pub fn language(&self) -> String {
        self.ask("player.get", json!({}))["device"]["language"].as_str().unwrap_or_default().to_string()
    }

    pub fn is_online(&self) -> bool {
        self.info().is_some()
    }

    /// Changes several fields at once: `player.set(json!({"max_health": 40, "health": 40}))`.
    /// Fields: health, max_health, absorption, hunger, saturation, xp_level, xp_points, walk_speed,
    /// fly_speed, may_fly, flying, noclip, gamemode, fire_ticks, invisible, immobile, hide_nametag,
    /// scale, nametag, score_tag, mark_variant (`query.mark_variant` in the packs), held_slot, spawn, ghost (no one can touch them nor be touched:
    /// blocks go where they stand and move them out; walls still stop them), hide_items (others do
    /// not see what is in their hands nor the armor; an invisible player never shows them), locks
    /// (controls that stop working: any of "camera", "move", "sneak", "jump", "dismount"; [] gives
    /// them back).
    ///
    /// For weak phones, null to go back to what the server says: view_distance (chunks),
    /// plant_distance (chunks; further ones come without grass and flowers), entity_distance,
    /// player_distance and particle_distance (blocks), entity_limit (the closest mobs, at most). `info().raw["device"]` has the os, memory, graphics and gui_scale of theirs.
    pub fn set(&self, fields: Value) {
        self.ask("player.set", json!({"fields": fields}));
    }

    pub fn set_health(&self, health: f32) {
        self.set(json!({"health": health}));
    }

    pub fn set_gamemode(&self, mode: GameMode) {
        self.set(json!({"gamemode": mode as i32}));
    }

    /// Name over the head (None: the player's own name).
    pub fn set_nametag(&self, text: Option<&str>) {
        self.set(json!({"nametag": text}));
    }

    /// Where the player reappears (None: the world's spawn).
    pub fn set_spawn(&self, place: Option<(&World, [f64; 3])>) {
        let spawn = place.map(|(w, p)| json!({"world": w.name, "x": p[0], "y": p[1], "z": p[2]}));
        self.set(json!({"spawn": spawn}));
    }

    /// Moves the player to a place in any loaded world, looking at `yaw` and `pitch`.
    pub fn teleport_to(&self, world: &World, pos: [f64; 3], yaw: f32, pitch: f32) -> bool {
        let at = json!({"world": world.name, "x": pos[0], "y": pos[1], "z": pos[2], "yaw": yaw, "pitch": pitch});
        self.ask("player.teleport", at)["ok"] == true
    }

    /// Sends the player to the spawn of the server's main world.
    pub fn teleport_to_spawn(&self) {
        self.ask("player.teleport", json!({"spawn": true}));
    }

    /// Throws the player (blocks per tick). Falls do no damage for `no_fall_ticks`.
    pub fn launch(&self, velocity: [f64; 3], no_fall_ticks: u32) {
        let [x, y, z] = velocity;
        self.ask("player.velocity", json!({"x": x, "y": y, "z": z, "no_fall_ticks": no_fall_ticks}));
    }

    /// Like [`Player::launch`], on top of the movement they already have (an explosion while running).
    pub fn push(&self, velocity: [f64; 3], no_fall_ticks: u32) {
        let [x, y, z] = velocity;
        self.ask("player.velocity", json!({"x": x, "y": y, "z": z, "no_fall_ticks": no_fall_ticks, "add": true}));
    }

    /// Hurts the player (armor counts); true when it landed.
    pub fn damage(&self, amount: f32, attacker: Option<&Player>) -> bool {
        self.ask("player.damage", json!({"amount": amount, "attacker": attacker.map(|a| &a.name)}))["hurt"] == true
    }

    /// A hit of an entity of the plugin: the red flash, the sound and this push (blocks a tick). As
    /// with a hit of a player, armor counts and the world says how often it can happen (`hit_delay`):
    /// true when it landed.
    pub fn hit_by(&self, entity: crate::Entity, amount: f32, push: [f64; 3]) -> bool {
        self.ask("player.damage", json!({"amount": amount, "entity": entity.id(), "knockback": push}))["hurt"] == true
    }

    /// Like [`Player::hit_by`], but a hit that would kill takes nothing and says so: for games in which
    /// the plugin decides what dying is.
    pub fn struck_by(&self, entity: crate::Entity, amount: f32, push: [f64; 3]) -> Struck {
        let v = self.ask("player.damage", json!({"amount": amount, "entity": entity.id(), "knockback": push, "spare": true}));
        if v["lethal"] == true { Struck::Lethal } else if v["hurt"] == true { Struck::Hurt } else { Struck::Missed }
    }

    /// The same at the next tick, so that `on_damage_event` of this plugin is called too.
    pub fn damage_later(&self, amount: f32, attacker: Option<&Player>) {
        self.ask("player.damage", json!({"amount": amount, "attacker": attacker.map(|a| &a.name), "later": true}));
    }

    pub fn kill(&self, attacker: Option<&Player>) {
        self.ask("player.kill", json!({"attacker": attacker.map(|a| &a.name)}));
    }

    /// Skips the death screen.
    pub fn respawn(&self) {
        self.ask("player.respawn", json!({}));
    }

    /// `level` 1 is I. `seconds` None never ends.
    pub fn add_effect(&self, effect: &str, level: u32, seconds: Option<u32>, particles: bool) {
        self.ask("player.effect", json!({"effect": effect, "level": level, "seconds": seconds, "particles": particles}));
    }

    pub fn remove_effect(&self, effect: &str) {
        self.ask("player.effect", json!({"effect": effect, "remove": true}));
    }

    pub fn clear_effects(&self) {
        self.ask("player.clear_effects", json!({}));
    }

    /// Whether this player sees `target`.
    pub fn show(&self, target: &Player, visible: bool) {
        self.ask("player.visible", json!({"target": target.name, "visible": visible}));
    }

    /// Adds this player to those who see these entities (made with `only_for`), or takes them out. For who
    /// has just come: [`crate::Entity::set_viewers`] sends the whole list again.
    pub fn show_entities(&self, entities: &[crate::Entity], visible: bool) {
        let ids: Vec<i64> = entities.iter().map(|e| e.id()).collect();
        self.ask("player.entities", json!({"entities": ids, "visible": visible}));
    }

    /// The same gestures as [`crate::Entity::gesture`], seen by the player and by whoever is around.
    pub fn gesture(&self, gesture: &str) {
        self.ask("player.gesture", json!({"gesture": gesture}));
    }

    /// Plays an animation of the game or of a pack on the player, seen by everyone and by them (F5).
    pub fn animate(&self, animation: &str) {
        self.ask("player.animate", json!({"animation": animation}));
    }

    /// The same over and over, until another animation or [`Player::stop_animation`].
    pub fn animate_loop(&self, animation: &str) {
        self.ask("player.animate", json!({"animation": animation, "loop": true}));
    }

    pub fn stop_animation(&self) {
        self.ask("player.animate", json!({}));
    }

    pub fn play_sound(&self, sound: &str, volume: f32, pitch: f32) {
        self.ask("player.sound", json!({"sound": sound, "volume": volume, "pitch": pitch}));
    }

    /// The same, coming from a place of their world.
    pub fn play_sound_at(&self, pos: [f64; 3], sound: &str, volume: f32, pitch: f32) {
        self.ask("player.sound", json!({"sound": sound, "volume": volume, "pitch": pitch, "x": pos[0], "y": pos[1], "z": pos[2]}));
    }

    /// A sound event of the game, only for this player: see [`crate::World::sound_event`].
    pub fn sound_event(&self, event: &str, data: i32) {
        self.ask("player.sound", json!({"event": event, "data": data}));
    }

    /// The event of a kind of entity, only for this player: see [`crate::World::sound_of`].
    pub fn sound_of(&self, entity: &str, event: &str) {
        self.ask("player.sound", json!({"event": event, "entity": entity}));
    }

    /// Only for this player: see [`crate::World::sound_effect`].
    pub fn sound_effect(&self, effect: &str) {
        self.ask("player.sound", json!({"effect": effect}));
    }

    /// Stops a sound started with [`Player::play_sound`]; "" stops all of them.
    pub fn stop_sound(&self, sound: &str) {
        self.ask("player.stop_sound", json!({"sound": sound}));
    }

    pub fn particle(&self, particle: &str, pos: [f64; 3]) {
        self.ask("player.particle", json!({"particle": particle, "x": pos[0], "y": pos[1], "z": pos[2]}));
    }

    /// Blocks only this player sees (None = the real one again), in the world they are in. Nothing
    /// changes in the world; the client forgets them when it loads the area again or when the real
    /// block changes.
    pub fn show_blocks(&self, blocks: &[([i32; 3], Option<&str>)]) {
        let list: Vec<Value> = blocks.iter().map(|([x, y, z], b)| json!([x, y, z, b])).collect();
        self.ask("player.show_blocks", json!({"blocks": list}));
    }

    /// Title with its times, in ticks.
    pub fn send_title_timed(&self, title: &str, subtitle: &str, fade_in: u32, stay: u32, fade_out: u32) {
        let t = json!({"title": title, "subtitle": subtitle, "fade_in": fade_in, "stay": stay, "fade_out": fade_out});
        self.ask("player.title", t);
    }

    pub fn send_tip(&self, text: &str) {
        self.ask("player.tip", json!({"text": text}));
    }

    pub fn send_popup(&self, text: &str) {
        self.ask("player.popup", json!({"text": text}));
    }

    pub fn send_toast(&self, title: &str, text: &str) {
        self.ask("player.toast", json!({"title": title, "text": text}));
    }

    pub fn kick(&self, reason: &str) {
        self.ask("player.kick", json!({"reason": reason}));
    }

    /// Runs a command as this player.
    pub fn run_command(&self, line: &str) {
        self.ask("player.command", json!({"line": line}));
    }

    /// The item cannot be used for this long. The hotbar shows it on items that have a cooldown in
    /// the game (ender pearl, wind charge, goat horn, shield...).
    pub fn set_cooldown(&self, item: &str, ticks: u32) {
        self.ask("player.cooldown", json!({"item": item, "ticks": ticks}));
    }

    /// Where the player's compasses point (None: the spawn of the world, as always).
    pub fn set_compass(&self, target: Option<[f64; 3]>) {
        let at = target.map_or(json!({}), |[x, y, z]| json!({"x": x, "y": y, "z": z}));
        self.ask("player.compass", at);
    }

    /// Another name in the player list, such as a disguise (None: their own). Commands and plugins
    /// keep using the real one. The game completes commands with this name, so it is only a name:
    /// colors, icons and line breaks are left out, and a rank or clan around the real name too. For
    /// those see [`Player::set_nametag`].
    pub fn set_list_name(&self, name: Option<&str>) {
        self.ask("player.list_name", json!({"name": name}));
    }

    /// Permissions this plugin gives the player, instead of the ones it gave before (`-node` takes
    /// one away; `kits.*` gives all under it). They add to `permissions.json`, are never written to
    /// it, and end when the plugin stops. It works with players who are not online.
    pub fn set_permissions(&self, nodes: &[String]) {
        self.ask("plugin.grant", json!({"permissions": nodes}));
    }

    /// Keeps the player's skin in a file of the plugin, for [`crate::Entity::person_saved`].
    pub fn save_skin(&self, file: &str) {
        self.ask("player.save_skin", json!({"file": file}));
    }

    // ---- inventory

    pub fn held_item(&self) -> Option<Item> {
        Item::read(&self.ask("inv.held", json!({}))["item"])
    }

    pub fn item(&self, slot: Slot) -> Option<Item> {
        let inv = self.ask("inv.get", json!({}));
        match slot.place() {
            ("offhand", _) => Item::read(&inv["offhand"]),
            (part, i) => Item::read(&inv[part][i as usize]),
        }
    }

    /// The 36 slots, empty ones as None.
    pub fn items(&self) -> Vec<Option<Item>> {
        self.ask("inv.get", json!({}))["main"].as_array().into_iter().flatten().map(Item::read).collect()
    }

    pub fn set_item(&self, slot: Slot, item: Option<&Item>) {
        self.set_items(&[(slot, item)]);
    }

    /// Several slots in one go (a kit): the client gets them together.
    pub fn set_items(&self, items: &[(Slot, Option<&Item>)]) {
        let slots: Vec<Value> = items
            .iter()
            .map(|(slot, item)| {
                let (part, i) = slot.place();
                json!({"part": part, "slot": i, "item": item.map(|i| i.json())})
            })
            .collect();
        self.ask("inv.set", json!({"slots": slots}));
    }

    /// Adds an item and returns how many did not fit (nothing is dropped, unlike [`Player::give`]).
    pub fn add_item(&self, item: &Item) -> u32 {
        self.ask("inv.add", json!({"item": item.json()}))["left"].as_u64().unwrap_or(item.count as u64) as u32
    }

    /// The same, into the player's ender chest.
    pub fn add_ender_item(&self, item: &Item) -> u32 {
        self.ask("inv.add", json!({"item": item.json(), "ender": true}))["left"].as_u64().unwrap_or(item.count as u64) as u32
    }

    pub fn count_item(&self, id: &str) -> u32 {
        self.ask("inv.count", json!({"id": id}))["count"].as_u64().unwrap_or(0) as u32
    }

    /// Takes `count` of an item, all or nothing: false when the player has fewer.
    pub fn take_item(&self, id: &str, count: u32) -> bool {
        self.ask("inv.remove", json!({"id": id, "count": count}))["removed"] == true
    }
}
