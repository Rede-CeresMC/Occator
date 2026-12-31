//! Events a plugin can change. Fields marked "changeable" are sent back to the server when they
//! differ from what came in.

use crate::{Block, Entity, Item, Player, Value, call, json};

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

fn number(v: &Value) -> f32 {
    v.as_f64().unwrap_or(0.0) as f32
}

fn player(v: &Value) -> Option<Player> {
    v.as_str().map(Player::new)
}

fn place(e: &Value) -> [f64; 3] {
    ["x", "y", "z"].map(|k| e[k].as_f64().unwrap_or(0.0))
}

/// Sends back what changed and whether it was cancelled.
fn answer(cancelled: bool, changes: Vec<(&str, Value)>) {
    if cancelled {
        call(json!({"op": "cancel"}));
    } else if !changes.is_empty() {
        let fields: serde_json::Map<String, Value> = changes.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
        call(json!({"op": "event.set", "fields": fields}));
    }
}

macro_rules! cancellable {
    ($($t:ty),*) => {$(
        impl $t {
            pub fn cancel(&mut self) {
                self.cancelled = true;
            }
            pub fn is_cancelled(&self) -> bool {
                self.cancelled
            }
        }
    )*};
}
cancellable!(BreakEvent, CraftEvent, DamageEvent, AttackEvent, DeathEvent, ExplodeEvent, ProjectileHitEvent, SignEvent, HealEvent, TitleEvent, TipEvent, MobHurtEvent, XpEvent);

/// Someone is logging in: not in the game yet, so nothing can be sent to them.
#[derive(Debug, Clone)]
pub struct LoginEvent {
    pub name: String,
    /// Xbox account number (empty when the account was not verified)
    pub xuid: String,
    pub verified: bool,
    pub address: String,
    pub op: bool,
    /// {"os", "memory", "max_view", "graphics"}: see the page about the player
    pub device: Value,
    refused: Option<String>,
    sight: Value,
}

impl LoginEvent {
    pub(crate) fn read(e: &Value) -> Self {
        LoginEvent {
            name: text(&e["player"]),
            xuid: text(&e["xuid"]),
            verified: e["verified"] == true,
            address: text(&e["address"]),
            op: e["op"] == true,
            device: e["device"].clone(),
            refused: None,
            sight: Value::Null,
        }
    }

    /// How much of the world they get, before the first chunk is sent: view_distance,
    /// plant_distance, entity_distance, entity_limit, player_distance and particle_distance, as in
    /// [`Player::set`](crate::Player::set).
    pub fn set_sight(&mut self, fields: Value) {
        self.sight = fields;
    }

    /// Does not let them in; `reason` is what they see.
    pub fn refuse(&mut self, reason: &str) {
        self.refused = Some(reason.to_string());
    }

    pub(crate) fn finish(self) {
        if let Some(r) = self.refused {
            answer(false, vec![("reason", json!(r))]);
        } else if !self.sight.is_null() {
            answer(false, vec![("sight", self.sight)]);
        }
    }
}

/// A player is about to get health back.
#[derive(Debug, Clone)]
pub struct HealEvent {
    pub player: Player,
    /// half hearts (changeable)
    pub amount: f32,
    /// "food", "regeneration" or "potion"
    pub cause: String,
    before: f32,
    cancelled: bool,
}

impl HealEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let amount = number(&e["amount"]);
        HealEvent { player: Player::new(text(&e["player"])), amount, cause: text(&e["cause"]), before: amount, cancelled: false }
    }

    pub(crate) fn finish(self) {
        let changes = if self.amount != self.before { vec![("amount", json!(self.amount))] } else { vec![] };
        answer(self.cancelled, changes);
    }
}

/// A plugin is about to show a line above the hotbar.
#[derive(Debug, Clone)]
pub struct TipEvent {
    pub player: Player,
    /// "tip", "popup" or "actionbar"
    pub kind: String,
    /// changeable
    pub text: String,
    before: String,
    cancelled: bool,
}

impl TipEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let line = text(&e["text"]);
        TipEvent { player: Player::new(text(&e["player"])), kind: text(&e["kind"]), before: line.clone(), text: line, cancelled: false }
    }

    pub(crate) fn finish(self) {
        let changes = if self.text != self.before { vec![("text", json!(self.text))] } else { Vec::new() };
        answer(self.cancelled, changes);
    }
}

/// A plugin or a command is about to show a title.
#[derive(Debug, Clone)]
pub struct TitleEvent {
    pub player: Player,
    /// changeable
    pub title: String,
    /// the smaller line below it, often empty (changeable)
    pub subtitle: String,
    /// fade in, stay and fade out, in ticks (changeable)
    pub times: [u32; 3],
    before: (String, String, [u32; 3]),
    cancelled: bool,
}

impl TitleEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let (title, subtitle) = (text(&e["title"]), text(&e["subtitle"]));
        let times = std::array::from_fn(|i| e["times"][i].as_u64().unwrap_or(0) as u32);
        TitleEvent { player: Player::new(text(&e["player"])), before: (title.clone(), subtitle.clone(), times), title, subtitle, times, cancelled: false }
    }

    pub(crate) fn finish(self) {
        let mut changes = Vec::new();
        if self.title != self.before.0 { changes.push(("title", json!(self.title))) }
        if self.subtitle != self.before.1 { changes.push(("subtitle", json!(self.subtitle))) }
        if self.times != self.before.2 { changes.push(("times", json!(self.times))) }
        answer(self.cancelled, changes);
    }
}

/// An animal or a monster: what [`crate::Plugin::on_mob_spawn`] and the events below are about.
/// (The entities a plugin makes with [`Entity::of_type`] are not mobs: nothing hurts them.)
#[derive(Debug, Clone, PartialEq)]
pub struct Mob {
    pub entity: Entity,
    /// "minecraft:zombie"
    pub kind: String,
    pub world: String,
    pub pos: [f64; 3],
}

impl Mob {
    pub(crate) fn read(e: &Value) -> Self {
        Mob { entity: Entity::from_id(e["entity"].as_i64().unwrap_or(0)), kind: text(&e["type"]), world: text(&e["world"]), pos: place(e) }
    }
}

/// Something is about to hurt a mob.
#[derive(Debug, Clone)]
pub struct MobHurtEvent {
    pub mob: Mob,
    /// after armor (changeable)
    pub amount: f32,
    /// what it has now
    pub health: f32,
    /// "entity_attack", "projectile", "fall", "fire", "lava", "drowning", "entity_explosion"...
    pub cause: String,
    pub attacker: Option<Player>,
    before: f32,
    cancelled: bool,
}

impl MobHurtEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let amount = number(&e["amount"]);
        MobHurtEvent { mob: Mob::read(e), amount, health: number(&e["health"]), cause: text(&e["cause"]), attacker: player(&e["player"]), before: amount, cancelled: false }
    }

    pub(crate) fn finish(self) {
        let changes = if self.amount != self.before { vec![("amount", json!(self.amount))] } else { vec![] };
        answer(self.cancelled, changes);
    }
}

/// A mob died.
#[derive(Debug, Clone)]
pub struct MobDeathEvent {
    pub mob: Mob,
    pub cause: String,
    pub killer: Option<Player>,
    /// what falls on the ground (changeable)
    pub drops: Vec<Item>,
    /// (changeable)
    pub xp: u32,
    before: (Value, u32),
}

impl MobDeathEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let drops: Vec<Item> = e["drops"].as_array().into_iter().flatten().filter_map(Item::read).collect();
        let xp = e["xp"].as_u64().unwrap_or(0) as u32;
        let before = (drops.iter().map(Item::to_value).collect(), xp);
        MobDeathEvent { mob: Mob::read(e), cause: text(&e["cause"]), killer: player(&e["player"]), drops, xp, before }
    }

    pub(crate) fn finish(self) {
        let drops: Value = self.drops.iter().map(Item::to_value).collect();
        let mut changes = Vec::new();
        if drops != self.before.0 {
            changes.push(("drops", drops));
        }
        if self.xp != self.before.1 {
            changes.push(("xp", json!(self.xp)));
        }
        answer(false, changes);
    }
}

/// A player is about to gain experience points.
#[derive(Debug, Clone)]
pub struct XpEvent {
    pub player: Player,
    /// (changeable)
    pub amount: u32,
    before: u32,
    cancelled: bool,
}

impl XpEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let amount = e["amount"].as_u64().unwrap_or(0) as u32;
        XpEvent { player: Player::new(text(&e["player"])), amount, before: amount, cancelled: false }
    }

    pub(crate) fn finish(self) {
        let changes = if self.amount != self.before { vec![("amount", json!(self.amount))] } else { vec![] };
        answer(self.cancelled, changes);
    }
}

/// A player is about to be moved.
#[derive(Debug, Clone, PartialEq)]
pub struct TeleportEvent {
    pub player: Player,
    pub from_world: String,
    /// feet
    pub from: [f64; 3],
    pub to_world: String,
    pub to: [f64; 3],
    /// "pearl", "chorus", "command" or "plugin" (another one)
    pub cause: String,
}

impl TeleportEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let place = |v: &Value| std::array::from_fn(|i| v[i].as_f64().unwrap_or(0.0));
        TeleportEvent {
            player: Player::new(text(&e["player"])),
            from_world: text(&e["from_world"]),
            from: place(&e["from"]),
            to_world: text(&e["to_world"]),
            to: place(&e["to"]),
            cause: text(&e["cause"]),
        }
    }
}

/// A sign is about to change.
#[derive(Debug, Clone)]
pub struct SignEvent {
    pub player: Player,
    pub block: crate::Block,
    /// the back side is being written, not the front
    pub back: bool,
    /// lines separated by `\n` (changeable)
    pub text: String,
    before: String,
    cancelled: bool,
}

impl SignEvent {
    pub(crate) fn read(e: &Value, block: crate::Block) -> Self {
        let t = text(&e["text"]);
        SignEvent {
            player: Player::new(text(&e["player"])),
            block,
            back: e["side"] == "back",
            before: t.clone(),
            text: t,
            cancelled: false,
        }
    }

    pub(crate) fn finish(self) {
        let changes = if self.text != self.before { vec![("text", json!(self.text))] } else { vec![] };
        answer(self.cancelled, changes);
    }
}

/// Where a slot is, in [`InventoryMove`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// 0-8 hotbar, 9-35 the rest
    Main,
    /// 0 helmet to 3 boots
    Armor,
    Offhand,
    /// held by the mouse
    Cursor,
    /// the chest, barrel, furnace... that is open
    Container,
    CraftGrid,
    /// slots of an anvil, enchanting table, grindstone...
    Station,
    /// just crafted, or taken from the creative menu
    Created,
    /// thrown on the ground
    Ground,
}

impl Place {
    fn read(v: &Value) -> Place {
        match v.as_str().unwrap_or_default() {
            "main" => Place::Main,
            "armor" => Place::Armor,
            "offhand" => Place::Offhand,
            "cursor" => Place::Cursor,
            "container" => Place::Container,
            "craft" => Place::CraftGrid,
            "station" => Place::Station,
            "created" => Place::Created,
            _ => Place::Ground,
        }
    }
}

/// A player moves an item inside the inventory or an open container.
#[derive(Debug, Clone)]
pub struct InventoryMove {
    pub player: Player,
    /// what moves (None: it was just made in the same click)
    pub item: Option<Item>,
    pub count: u32,
    pub from: (Place, u32),
    pub to: (Place, u32),
    /// what is already there (it comes back to `from` when it is another item)
    pub replaced: Option<Item>,
    /// the open block and where it is
    pub container: Option<(String, [i32; 3])>,
    /// the open menu, when it is one with free slots
    pub menu: Option<String>,
}

impl InventoryMove {
    pub(crate) fn read(e: &Value) -> Self {
        let slot = |k: &str| e[k].as_u64().unwrap_or(0) as u32;
        let at = &e["container_pos"];
        InventoryMove {
            player: Player::new(text(&e["player"])),
            item: Item::read(&e["item"]),
            count: slot("count"),
            from: (Place::read(&e["from"]), slot("from_slot")),
            to: (Place::read(&e["to"]), slot("to_slot")),
            replaced: Item::read(&e["to_item"]),
            container: e["container"].as_str().map(|b| (b.to_string(), std::array::from_fn(|i| at[i].as_i64().unwrap_or(0) as i32))),
            menu: e["menu"].as_str().map(String::from),
        }
    }
}

/// A player is about to craft something.
#[derive(Debug, Clone)]
pub struct CraftEvent {
    pub player: Player,
    pub item: Item,
    /// what lies in the crafting grid, empty cells left out (empty for a stonecutter)
    pub grid: Vec<Item>,
    cancelled: bool,
}

impl CraftEvent {
    pub(crate) fn read(e: &Value) -> Option<Self> {
        let grid = e["grid"].as_array().into_iter().flatten().filter_map(Item::read).collect();
        Some(CraftEvent { player: Player::new(text(&e["player"])), item: Item::read(&e["item"])?, grid, cancelled: false })
    }

    pub(crate) fn finish(self) {
        answer(self.cancelled, Vec::new());
    }
}

/// A player breaks a block.
#[derive(Debug, Clone)]
pub struct BreakEvent {
    pub player: Player,
    pub block: Block,
    /// what will fall on the ground (changeable: other items, none, straight to the inventory...)
    pub drops: Vec<Item>,
    /// experience (changeable)
    pub xp: u32,
    before: (Value, u32),
    cancelled: bool,
}

impl BreakEvent {
    /// one that drops nothing and is not answered to the server
    pub(crate) fn bare(player: Player, block: Block) -> Self {
        BreakEvent { player, block, drops: Vec::new(), xp: 0, before: (json!([]), 0), cancelled: false }
    }

    pub(crate) fn read(e: &Value, block: Block) -> Self {
        let drops: Vec<Item> = e["drops"].as_array().into_iter().flatten().filter_map(Item::read).collect();
        let xp = e["xp"].as_u64().unwrap_or(0) as u32;
        let before = (drops.iter().map(Item::to_value).collect(), xp);
        BreakEvent { player: Player::new(text(&e["player"])), block, drops, xp, before, cancelled: false }
    }

    pub(crate) fn finish(self) {
        let drops: Value = self.drops.iter().map(Item::to_value).collect();
        let mut changes = Vec::new();
        if drops != self.before.0 {
            changes.push(("drops", drops));
        }
        if self.xp != self.before.1 {
            changes.push(("xp", json!(self.xp)));
        }
        answer(self.cancelled, changes);
    }
}

#[derive(Debug, Clone)]
pub struct DamageEvent {
    pub player: Player,
    /// before armor (changeable)
    pub amount: f32,
    /// after armor and effects
    pub final_amount: f32,
    /// "attack", "projectile", "explosion", "fall", "void", "fire", "lava", "drowning", "magic",
    /// "mob", "plugin"...
    pub cause: String,
    pub attacker: Option<Player>,
    /// "arrow", "snowball"... when the cause is a projectile
    pub projectile: Option<String>,
    /// the mob, or the entity of a plugin, behind it
    pub entity: Option<Entity>,
    /// with absorption
    pub health: f32,
    /// push, in blocks per tick (changeable)
    pub knockback: Option<[f32; 3]>,
    /// hits as always (push, red flash, sound) but takes no health (changeable)
    pub harmless: bool,
    before: (f32, Option<[f32; 3]>),
    cancelled: bool,
}

impl DamageEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let amount = number(&e["amount"]);
        let knockback = e["knockback"].as_array().map(|a| std::array::from_fn(|i| a.get(i).map_or(0.0, number)));
        DamageEvent {
            player: Player::new(text(&e["player"])),
            amount,
            final_amount: number(&e["final"]),
            cause: text(&e["cause"]),
            attacker: player(&e["attacker"]),
            projectile: e["projectile"].as_str().map(String::from),
            entity: e["entity"].as_i64().map(Entity::from_id),
            health: number(&e["health"]),
            knockback,
            harmless: false,
            before: (amount, knockback),
            cancelled: false,
        }
    }

    /// Whether this damage, as it came in, kills the player.
    pub fn is_lethal(&self) -> bool {
        self.final_amount >= self.health
    }

    pub(crate) fn finish(self) {
        let mut changes = Vec::new();
        if self.amount != self.before.0 {
            changes.push(("amount", json!(self.amount)));
        }
        if self.harmless {
            changes.push(("harmless", json!(true)));
        }
        if self.knockback != self.before.1 {
            changes.push(("knockback", json!(self.knockback)));
        }
        answer(self.cancelled, changes);
    }
}

#[derive(Debug, Clone)]
pub struct AttackEvent {
    pub player: Player,
    pub target: Player,
    /// eyes to eyes, in blocks
    pub distance: f32,
    cancelled: bool,
}

impl AttackEvent {
    pub(crate) fn read(e: &Value) -> Self {
        AttackEvent {
            player: Player::new(text(&e["player"])),
            target: Player::new(text(&e["target"])),
            distance: number(&e["distance"]),
            cancelled: false,
        }
    }

    pub(crate) fn finish(self) {
        answer(self.cancelled, Vec::new());
    }
}

#[derive(Debug, Clone)]
pub struct DeathEvent {
    pub player: Player,
    /// who gets the kill, also when the player was pushed into the void
    pub killer: Option<Player>,
    pub cause: String,
    pub projectile: Option<String>,
    /// said to everyone (changeable; None: nothing)
    pub message: Option<String>,
    /// (changeable)
    pub keep_inventory: bool,
    /// no death screen (changeable)
    pub instant_respawn: bool,
    before: (Option<String>, bool, bool),
    cancelled: bool,
}

impl DeathEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let message = e["message"].as_str().map(String::from);
        let (keep, instant) = (e["keep_inventory"] == true, e["instant_respawn"] == true);
        DeathEvent {
            player: Player::new(text(&e["player"])),
            killer: player(&e["killer"]),
            cause: text(&e["cause"]),
            projectile: e["projectile"].as_str().map(String::from),
            message: message.clone(),
            keep_inventory: keep,
            instant_respawn: instant,
            before: (message, keep, instant),
            cancelled: false,
        }
    }

    pub(crate) fn finish(self) {
        let mut changes = Vec::new();
        if self.message != self.before.0 {
            changes.push(("message", json!(self.message)));
        }
        if self.keep_inventory != self.before.1 {
            changes.push(("keep_inventory", json!(self.keep_inventory)));
        }
        if self.instant_respawn != self.before.2 {
            changes.push(("instant_respawn", json!(self.instant_respawn)));
        }
        answer(self.cancelled, changes);
    }
}

#[derive(Debug, Clone)]
pub struct RespawnEvent {
    pub player: Player,
    /// (changeable)
    pub world: String,
    /// feet (changeable)
    pub pos: [f64; 3],
    /// (changeable; None: as it was)
    pub yaw: Option<f32>,
}

impl RespawnEvent {
    pub(crate) fn read(e: &Value) -> Self {
        RespawnEvent { player: Player::new(text(&e["player"])), world: text(&e["world"]), pos: place(e), yaw: None }
    }

    pub(crate) fn finish(self) {
        let [x, y, z] = self.pos;
        let mut changes = vec![("world", json!(self.world)), ("x", json!(x)), ("y", json!(y)), ("z", json!(z))];
        if let Some(yaw) = self.yaw {
            changes.push(("yaw", json!(yaw)));
        }
        answer(false, changes);
    }
}

#[derive(Debug, Clone)]
pub struct ExplodeEvent {
    pub world: String,
    pub pos: [f64; 3],
    pub power: f32,
    pub player: Option<Player>,
    /// the blocks that break: position and name (changeable: take out the ones to keep)
    pub blocks: Vec<([i32; 3], String)>,
    before: usize,
    cancelled: bool,
}

impl ExplodeEvent {
    pub(crate) fn read(e: &Value) -> Self {
        let blocks: Vec<_> = e["blocks"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|b| (std::array::from_fn(|i| b[i].as_i64().unwrap_or(0) as i32), text(&b[3])))
            .collect();
        ExplodeEvent {
            world: text(&e["world"]),
            pos: place(e),
            power: number(&e["power"]),
            player: player(&e["player"]),
            before: blocks.len(),
            blocks,
            cancelled: false,
        }
    }

    pub(crate) fn finish(self) {
        let mut changes = Vec::new();
        if self.blocks.len() != self.before {
            changes.push(("blocks", self.blocks.iter().map(|(p, _)| json!(p)).collect()));
        }
        answer(self.cancelled, changes);
    }
}

#[derive(Debug, Clone)]
pub struct ProjectileHitEvent {
    /// who shot it
    pub player: Player,
    pub projectile: String,
    /// the same one [`Player::shoot`] returned
    pub entity: Entity,
    pub world: String,
    pub pos: [f64; 3],
    /// how it was moving (blocks per tick)
    pub motion: [f64; 3],
    /// the player it hit, if any
    pub target: Option<Player>,
    /// the entity of a plugin it hit, if any (one made with `hittable`)
    pub target_entity: Option<Entity>,
    /// the entity of a plugin that shot it ([`Entity::shoot`]): then `player` has no name
    pub shooter: Option<Entity>,
    cancelled: bool,
}

impl ProjectileHitEvent {
    pub(crate) fn read(e: &Value) -> Self {
        ProjectileHitEvent {
            player: Player::new(text(&e["player"])),
            projectile: text(&e["projectile"]),
            entity: Entity::from_id(e["entity"].as_i64().unwrap_or(0)),
            world: text(&e["world"]),
            pos: place(e),
            motion: std::array::from_fn(|i| e["motion"][i].as_f64().unwrap_or(0.0)),
            target: player(&e["target"]),
            target_entity: e["target_entity"].as_i64().map(Entity::from_id),
            shooter: e["shooter"].as_i64().map(Entity::from_id),
            cancelled: false,
        }
    }

    pub(crate) fn finish(self) {
        answer(self.cancelled, Vec::new());
    }
}

/// Something reached a `hittable` entity of this plugin. Nothing happened to it yet: that is up to
/// the plugin.
#[derive(Debug, Clone)]
pub struct EntityHit {
    pub entity: Entity,
    /// who hit it or shot at it
    pub player: Option<Player>,
    /// the entity of a plugin that shot at it
    pub by: Option<Entity>,
    /// "attack" or "projectile"
    pub cause: String,
    /// "arrow", "snowball", "fishing_rod"...
    pub projectile: Option<String>,
    /// before its armor
    pub damage: f32,
    /// after its armor
    pub final_damage: f32,
    /// the push it is worth, in blocks a tick, with the rules of the world
    pub knockback: [f64; 3],
    pub critical: bool,
    /// the weapon has Sharpness
    pub magic: bool,
    /// blocks the player had fallen
    pub fall: f32,
    /// level of Fire Aspect (1 for an arrow of a bow with Flame)
    pub fire: u32,
}

impl EntityHit {
    pub(crate) fn read(e: &Value) -> Self {
        EntityHit {
            entity: Entity::from_id(e["entity"].as_i64().unwrap_or(0)),
            player: player(&e["player"]),
            by: e["by"].as_i64().map(Entity::from_id),
            cause: text(&e["cause"]),
            projectile: e["projectile"].as_str().map(String::from),
            damage: number(&e["damage"]),
            final_damage: number(&e["final"]),
            knockback: std::array::from_fn(|i| e["knockback"][i].as_f64().unwrap_or(0.0)),
            critical: e["critical"] == true,
            magic: e["magic"] == true,
            fall: number(&e["fall"]),
            fire: e["fire"].as_u64().unwrap_or(0) as u32,
        }
    }
}
