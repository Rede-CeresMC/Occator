//! API for Occator plugins.
//!
//! A plugin is a Rust library compiled to WebAssembly (`wasm32-unknown-unknown`). The server runs
//! it isolated: a bug in a plugin cannot crash the server, and `/reload` loads a new version
//! without restarting.
//!
//! ```ignore
//! use ceres_plugin::*;
//!
//! #[derive(Default)]
//! struct Hello;
//!
//! impl Plugin for Hello {
//!     fn on_enable(&mut self) {
//!         register_command("oi", "Diz oi");
//!     }
//!     fn on_command(&mut self, player: &Player, command: &str, _args: &[String]) {
//!         if command == "oi" {
//!             player.send_message("§aOi!");
//!         }
//!     }
//! }
//!
//! ceres_plugin::plugin!(Hello);
//! ```
//!
//! Everything a plugin asks for (messages, menus, teleports...) is done on the spot: what it reads
//! right after a change is already the new value.

pub use serde_json::{self, Value, json};

mod bulk;
mod command;
mod entity;
mod event;
mod general;
mod item;
mod outside;
mod packet;
mod player;
mod skin;
mod storage;
mod view;
mod world;

pub use bulk::{Cells, Planted, SectionExtras, Shape, Tile, blocks, cell_index};
pub use command::{Command, Param};
pub use entity::{Entity, EntityBuilder, Pose, Shot};
pub use event::{
    AttackEvent, BreakEvent, CraftEvent, DamageEvent, DeathEvent, EntityHit, ExplodeEvent, HealEvent, InventoryMove, LoginEvent, Mob, MobDeathEvent, MobHurtEvent, Place, ProjectileHitEvent, RespawnEvent, SignEvent, XpEvent,
    TeleportEvent, TipEvent, TitleEvent,
};
pub use general::{call_plugin, chance, emit, now, random, random_f64, shuffle};
pub use item::{Item, ItemLock};
pub use outside::{HttpRequest, HttpResponse, SqlResult, http_get, sql};
pub use packet::{PacketEvent, PacketReader, PacketWriter, listen_packets};
pub use player::{GameMode, PlayerInfo, Slot, Struck};
pub use skin::{Image, Skin, WearModel};
pub use storage::{Came, Reading, Storage};
pub use view::{CameraLook, Drive, Facing, Hud};
pub use world::{BlockEffect, Blocks, Body, Explosion, Found, Generator, Particle, Ray, Star, Target, World};

/// A player online (identified by name).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    pub name: String,
}

impl Player {
    pub fn new(name: impl Into<String>) -> Self {
        Player { name: name.into() }
    }

    /// Network protocol of the player's game: 2259 = 1.26.70, 2225 = 1.26.60, 2193 = 1.26.50/1.26.52 (0 if offline).
    pub fn protocol(&self) -> u32 {
        call(json!({"op": "protocol", "player": self.name}))["protocol"].as_u64().unwrap_or(0) as u32
    }

    /// Latest value the proxy sent on a "ceres:*" channel through THIS player's connection
    /// (WaterdogPE with the CeresTroca plugin), e.g. `player.proxy_value("ceres:beta")` = "1" when the
    /// player bought the Semi-Anarquia beta. None while the proxy has not sent it.
    pub fn proxy_value(&self, channel: &str) -> Option<String> {
        call(json!({"op": "player_proxy_value", "player": self.name, "key": channel}))["value"].as_str().map(String::from)
    }

    /// Whether the player has a permission node (groups in the server's permissions.json, `/perm`;
    /// operators have all), e.g. `player.has_permission("kits.vip")`.
    pub fn has_permission(&self, permission: &str) -> bool {
        call(json!({"op": "has_permission", "player": self.name, "permission": permission}))["value"].as_bool().unwrap_or(false)
    }

    /// All the permissions of the player at once. With many to look at (a menu with a hundred things
    /// for sale) this is one request to the server, where [`Player::has_permission`] makes one each.
    /// It is a picture of now: do not keep it for later.
    pub fn permissions(&self) -> Permissions {
        let v = call(json!({"op": "permissions", "player": self.name}));
        let nodes = v["nodes"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v == true)).collect();
        Permissions { op: v["op"] == true, nodes }
    }

    /// Chat message to this player (§ colour codes work).
    pub fn send_message(&self, text: &str) {
        call(json!({"op": "message", "player": self.name, "text": text}));
    }

    /// Shows a title (and subtitle) on the screen.
    pub fn send_title(&self, title: &str, subtitle: &str) {
        call(json!({"op": "title", "player": self.name, "title": title, "subtitle": subtitle}));
    }

    /// Moves the player in its world (feet position). An open menu goes along.
    pub fn teleport(&self, x: f64, y: f64, z: f64) {
        call(json!({"op": "teleport", "player": self.name, "x": x, "y": y, "z": z}));
    }

    /// Sends the player to another server (`address` can be a server name of the proxy).
    pub fn transfer(&self, address: &str, port: u16) {
        call(json!({"op": "transfer", "player": self.name, "address": address, "port": port}));
    }

    /// Empties the whole inventory (main, armour and offhand).
    pub fn clear_inventory(&self) {
        call(json!({"op": "clear_inventory", "player": self.name}));
    }

    /// Empties the player's ender chest.
    pub fn clear_ender_chest(&self) {
        call(json!({"op": "clear_inventory", "player": self.name, "ender": true}));
    }

    /// Text above the hotbar.
    pub fn send_actionbar(&self, text: &str) {
        call(json!({"op": "actionbar", "player": self.name, "text": text}));
    }

    /// Sidebar scoreboard: a title and lines from top to bottom (up to 15). Call again to change it.
    pub fn set_scoreboard(&self, title: &str, lines: &[&str]) {
        call(json!({"op": "scoreboard", "player": self.name, "title": title, "lines": lines}));
    }

    pub fn clear_scoreboard(&self) {
        call(json!({"op": "scoreboard", "player": self.name, "clear": true}));
    }

    /// Bar at the top of the screen: `progress` from 0.0 to 1.0. Call again to change it.
    pub fn set_bossbar(&self, title: &str, progress: f32, color: BossBarColor) {
        call(json!({"op": "bossbar", "player": self.name, "title": title, "progress": progress, "color": color as u8}));
    }

    pub fn clear_bossbar(&self) {
        call(json!({"op": "bossbar", "player": self.name, "clear": true}));
    }

    /// Moves the player by an offset from where it is now.
    pub fn teleport_by(&self, dx: f64, dy: f64, dz: f64) {
        call(json!({"op": "teleport", "player": self.name, "x": dx, "y": dy, "z": dz, "relative": true}));
    }

    /// Puts an item in the player's inventory (what does not fit drops at their feet).
    pub fn give(&self, item: &Item) {
        call(json!({"op": "give", "player": self.name, "item": item.to_json(0)}));
    }

    /// Opens a menu for this player (replacing any open one).
    pub fn open_menu(&self, menu: &Menu) {
        call(json!({
            "op": "menu_open",
            "player": self.name,
            "id": menu.id,
            "title": menu.title,
            "size": menu.size.slots(),
            "free": menu.free,
            "items": menu.items.iter().map(|(slot, item)| item.to_json(*slot)).collect::<Vec<_>>(),
        }));
    }

    /// This player is about to open a menu of 54 slots: the server gets it ready, and it opens with
    /// no wait. Only needed the first time, and not for the ones opened by clicking an entity.
    pub fn expect_menu(&self) {
        call(json!({"op": "menu_soon", "player": self.name}));
    }

    /// Changes one slot of the menu this player has open.
    pub fn set_menu_item(&self, slot: u32, item: Option<&Item>) {
        let item = item.map(|i| i.to_json(slot)).unwrap_or(Value::Null);
        call(json!({"op": "menu_set", "player": self.name, "slot": slot, "item": item}));
    }

    /// Shows a form (window with buttons or fields). The answer comes in [`Plugin::on_form`].
    pub fn send_form(&self, id: &str, form: &Form) {
        call(json!({"op": "form", "player": self.name, "id": id, "form": form.0, "data": form.1}));
    }

    /// Closes this player's menu, if it has one.
    pub fn close_menu(&self) {
        call(json!({"op": "menu_close", "player": self.name}));
    }

    /// Clears the screen: menu, chest, crafting table and forms. When a match starts, for example.
    pub fn close_windows(&self) {
        call(json!({"op": "player.close_window", "player": self.name}));
    }
}

/// Bossbar colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BossBarColor {
    Pink = 0,
    Blue = 1,
    Red = 2,
    Green = 3,
    Yellow = 4,
    Purple = 5,
    White = 6,
}

/// Chest menu size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuSize {
    /// 27 slots (3 rows), with no chest anywhere: the window follows the player.
    Chest,
    /// 54 slots (6 rows). The client only shows them for a real double chest: this player is sent one
    /// hidden under the floor (behind them if it is thin), and a long teleport closes the menu.
    DoubleChest,
}

impl MenuSize {
    pub fn slots(self) -> u32 {
        match self {
            MenuSize::Chest => 27,
            MenuSize::DoubleChest => 54,
        }
    }
}

/// A chest-looking menu ([`MenuSize`]). Nobody can take its items: each click
/// becomes [`Plugin::on_menu_click`]. Slots made free with [`Menu::free`] are the exception: there the
/// player puts and takes items as in a chest, and [`Plugin::on_menu_items`] tells what they hold.
#[derive(Debug, Clone)]
pub struct Menu {
    pub id: String,
    pub title: String,
    pub size: MenuSize,
    pub items: Vec<(u32, Item)>,
    /// slots that are the player's to use
    pub free: Vec<u32>,
}

impl Menu {
    /// `id` is how the plugin recognises the menu in clicks.
    pub fn new(id: &str, title: &str, size: MenuSize) -> Self {
        Menu { id: id.into(), title: title.into(), size, items: Vec::new(), free: Vec::new() }
    }

    pub fn set(&mut self, slot: u32, item: Item) -> &mut Self {
        self.items.retain(|(s, _)| *s != slot);
        if slot < self.size.slots() {
            self.items.push((slot, item));
        }
        self
    }

    /// Leaves these slots to the player: a vault, a place to sell, a trade...
    pub fn free(&mut self, slots: impl IntoIterator<Item = u32>) -> &mut Self {
        let size = self.size.slots();
        self.free.extend(slots.into_iter().filter(|s| *s < size));
        self
    }

    /// Fills every empty slot that is not free (glass panes as a border, for example).
    pub fn fill(&mut self, item: Item) -> &mut Self {
        for slot in 0..self.size.slots() {
            if !self.free.contains(&slot) && !self.items.iter().any(|(s, _)| *s == slot) {
                self.items.push((slot, item.clone()));
            }
        }
        self
    }
}

/// A form: a window with buttons ([`Form::simple`]), yes/no ([`Form::modal`]) or fields
/// ([`Form::custom`]).
#[derive(Debug, Clone)]
pub struct Form(Value, Value);

/// What a player may do, from [`Player::permissions`].
#[derive(Clone, Debug, Default)]
pub struct Permissions {
    op: bool,
    nodes: std::collections::HashMap<String, bool>,
}

impl Permissions {
    /// The same answer as [`Player::has_permission`]: the node itself, then `a.b.*`, `a.*` and `*`.
    pub fn has(&self, permission: &str) -> bool {
        if self.op {
            return true;
        }
        let node = permission.to_ascii_lowercase();
        if let Some(v) = self.nodes.get(&node) {
            return *v;
        }
        let mut rest = node.as_str();
        while let Some(i) = rest.rfind('.') {
            rest = &rest[..i];
            if let Some(v) = self.nodes.get(&format!("{rest}.*")) {
                return *v;
            }
        }
        self.nodes.get("*").copied().unwrap_or(false)
    }
}

thread_local! {
    static FORM_DATA: std::cell::RefCell<Value> = const { std::cell::RefCell::new(Value::Null) };
}

/// What the form being answered was sent with ([`Form::data`]). Only inside [`Plugin::on_form`].
pub fn form_data() -> Value {
    FORM_DATA.with(|d| d.borrow().clone())
}

impl Form {
    /// Text and a list of buttons; the answer is [`FormResponse::Button`].
    pub fn simple(title: &str, content: &str) -> Self {
        Form(json!({"type": "form", "title": title, "content": content, "buttons": []}), Value::Null)
    }

    /// Text and two buttons; the answer is [`FormResponse::Modal`] (true = first button).
    pub fn modal(title: &str, content: &str, yes: &str, no: &str) -> Self {
        Form(json!({"type": "modal", "title": title, "content": content, "button1": yes, "button2": no}), Value::Null)
    }

    /// Fields (text boxes, switches, sliders, lists); the answer is [`FormResponse::Custom`],
    /// one value per field in order.
    pub fn custom(title: &str) -> Self {
        Form(json!({"type": "custom_form", "title": title, "content": []}), Value::Null)
    }

    /// Something to have back with the answer, through [`form_data`]: what each button means, the
    /// player it is about. It stays on the server. Keep it here and not in the plugin: with two forms
    /// open, each answer comes with its own.
    pub fn data(mut self, data: Value) -> Self {
        self.1 = data;
        self
    }

    pub fn button(mut self, text: &str) -> Self {
        self.push("buttons", json!({"text": text}));
        self
    }

    /// Button with an image: a texture path ("textures/items/diamond") or an https URL.
    pub fn button_image(mut self, text: &str, image: &str) -> Self {
        let kind = if image.starts_with("http") { "url" } else { "path" };
        self.push("buttons", json!({"text": text, "image": {"type": kind, "data": image}}));
        self
    }

    pub fn label(mut self, text: &str) -> Self {
        self.push("content", json!({"type": "label", "text": text}));
        self
    }

    pub fn input(mut self, text: &str, placeholder: &str, default: &str) -> Self {
        self.push("content", json!({"type": "input", "text": text, "placeholder": placeholder, "default": default}));
        self
    }

    pub fn toggle(mut self, text: &str, default: bool) -> Self {
        self.push("content", json!({"type": "toggle", "text": text, "default": default}));
        self
    }

    pub fn slider(mut self, text: &str, min: f64, max: f64, step: f64, default: f64) -> Self {
        self.push("content", json!({"type": "slider", "text": text, "min": min, "max": max, "step": step, "default": default}));
        self
    }

    pub fn dropdown(mut self, text: &str, options: &[&str], default: usize) -> Self {
        self.push("content", json!({"type": "dropdown", "text": text, "options": options, "default": default}));
        self
    }

    fn push(&mut self, key: &str, v: Value) {
        if let Some(a) = self.0[key].as_array_mut() {
            a.push(v);
        }
    }
}

/// The player's answer to a form.
#[derive(Debug, Clone, PartialEq)]
pub enum FormResponse {
    /// closed without answering
    Closed,
    /// simple form: index of the button
    Button(u32),
    /// modal form: true = first button
    Modal(bool),
    /// custom form: one value per field (input: string, toggle: bool, slider: number,
    /// dropdown: index, label: null)
    Custom(Vec<Value>),
}

/// A block in a world.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// e.g. "minecraft:stone"
    pub name: String,
    pub world: String,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

/// What a plugin reacts to. Every method has an empty default.
#[allow(unused_variables)]
pub trait Plugin {
    /// The plugin was loaded (register commands here).
    fn on_enable(&mut self) {}
    /// The plugin is being unloaded (`/reload`, `/plugin disable`, server stop).
    fn on_disable(&mut self) {}
    /// A player joined the game.
    fn on_join(&mut self, player: &Player) {
        unused()
    }
    /// A player left.
    fn on_quit(&mut self, player: &Player) {
        unused()
    }
    /// A player ran one of the commands this plugin registered.
    fn on_command(&mut self, player: &Player, command: &str, args: &[String]) {}
    /// The console ran one of the commands this plugin registered.
    fn on_console_command(&mut self, command: &str, args: &[String]) {
        log("this command is only for players");
    }
    /// Another plugin asks something with [`call_plugin`]. The answer goes straight to it; an error
    /// too.
    fn on_request(&mut self, from: &str, name: &str, data: &Value) -> Result<Value, String> {
        Err(format!("unknown request {name}"))
    }
    /// Another plugin told everyone something with [`emit`].
    fn on_plugin_event(&mut self, from: &str, name: &str, data: &Value) {
        unused()
    }
    /// The answer to a web request ([`HttpRequest`], [`http_get`]).
    fn on_http(&mut self, request: u32, response: &HttpResponse) {}
    /// The answer to a query ([`sql`]).
    fn on_sql(&mut self, request: u32, result: &SqlResult) {}
    /// A player clicked a slot of a menu this plugin opened.
    fn on_menu_click(&mut self, player: &Player, menu: &str, slot: u32) {}
    /// A menu of this plugin was closed (by the player or by the server).
    /// The free slots of a menu ([`Menu::free`]) changed, or the menu is closing (`closed`): then
    /// what is in `items` is the plugin's to keep or give back. Also when the player leaves or the
    /// server stops with the menu open. `items` has every slot of the menu; the others are None.
    fn on_menu_items(&mut self, player: &Player, menu: &str, items: &[Option<Item>], closed: bool) {}
    fn on_menu_close(&mut self, player: &Player, menu: &str) {}
    /// A player sends a chat message. Return false to cancel it.
    fn on_chat(&mut self, player: &Player, message: &str) -> bool {
        unused();
        true
    }
    /// A player breaks a block. Return false to cancel it (the block stays).
    fn on_block_break(&mut self, player: &Player, block: &Block) -> bool {
        unused();
        true
    }
    /// The same, with what the block will drop (changeable). Uses [`Plugin::on_block_break`] when not
    /// written.
    fn on_break_event(&mut self, event: &mut BreakEvent) {
        if !self.on_block_break(&event.player, &event.block) {
            event.cancel();
        }
    }
    /// A player places a block. Return false to cancel it.
    fn on_block_place(&mut self, player: &Player, block: &Block) -> bool {
        unused();
        true
    }
    /// A bucket takes (`fill`) or pours the water, lava or powder snow of `block`. Return false to
    /// refuse. When not written, it counts as breaking or placing that block, so what protects a
    /// place from builders protects it from buckets.
    fn on_bucket(&mut self, player: &Player, block: &Block, fill: bool) -> bool {
        if !fill {
            return self.on_block_place(player, block);
        }
        let mut event = BreakEvent::bare(player.clone(), block.clone());
        self.on_break_event(&mut event);
        !event.is_cancelled()
    }
    /// A block is about to change by itself: `cause` is "liquid" (flowing, drying, hardening), "growth"
    /// (plants, leaves, fire going out, copper) or "fall" (sand). `block` is what is there, `to` what
    /// comes. Return false and it stays. Only after `listen(&["block_change"])`.
    fn on_block_change(&mut self, block: &Block, to: &str, cause: &str) -> bool {
        unused();
        true
    }
    /// A player wrote in a book; `title` when signing it. Return false to keep the book as it was.
    fn on_book(&mut self, player: &Player, pages: &[String], title: Option<&str>) -> bool {
        unused();
        true
    }
    /// A player is about to get an effect ("speed", level 1...; no `seconds`: it does not end). Return
    /// false to refuse. Only after `listen(&["effect"])`.
    fn on_effect(&mut self, player: &Player, effect: &str, level: u32, seconds: Option<u32>) -> bool {
        true
    }
    /// An effect ended or was taken away. Only after `listen(&["effect"])`.
    fn on_effect_end(&mut self, player: &Player, effect: &str) {}
    /// A world was loaded (or made) while the server runs.
    fn on_world_load(&mut self, world: &str) {}
    /// A world was unloaded.
    fn on_world_unload(&mut self, world: &str) {}
    /// A player uses an item or their hand on a block in a way that changes it or the world
    /// around it (lighting candles, eating cake, brushing, tying a lead to a fence, placing a
    /// boat...). Return false to cancel it.
    fn on_block_interact(&mut self, player: &Player, block: &Block) -> bool {
        unused();
        true
    }
    /// A player hits a block, before mining it; only after `listen(&["block_punch"])`. Return false
    /// and that hit does not mine it.
    fn on_block_punch(&mut self, player: &Player, block: &Block) -> bool {
        unused();
        true
    }
    /// A player uses the item in hand (in the air or on a block), e.g. a compass that opens a
    /// menu. `item` is its identifier (`minecraft:compass`). Return false to cancel the use.
    fn on_item_use(&mut self, player: &Player, item: &str) -> bool {
        unused();
        true
    }
    /// The same when it is used on a block: `face` is the side that was clicked (0 down, 1 up, 2 north, 3
    /// south, 4 west, 5 east). Asks [`Plugin::on_item_use`] when not written.
    fn on_item_use_on(&mut self, player: &Player, item: &str, block: &Block, face: u8) -> bool {
        self.on_item_use(player, item)
    }
    /// A player throws an item on the ground (the drop key, or dragging it out of the inventory).
    /// `item` is its identifier. Return false to keep it in the inventory.
    fn on_item_drop(&mut self, player: &Player, item: &str) -> bool {
        unused();
        true
    }
    /// A player is about to take damage. Return false to cancel it.
    fn on_damage(&mut self, player: &Player, amount: f32) -> bool {
        unused();
        true
    }
    /// A player hits another player. Return false to cancel the hit.
    fn on_attack(&mut self, attacker: &Player, target: &Player) -> bool {
        unused();
        true
    }
    /// A player is about to take damage, with everything about it. The amount and the knockback can
    /// be changed, and the damage cancelled. By default it asks [`Plugin::on_damage`].
    fn on_damage_event(&mut self, event: &mut DamageEvent) {
        let (player, amount) = (event.player.clone(), event.amount);
        if !self.on_damage(&player, amount) {
            event.cancel();
        }
    }
    /// A player is about to hit another. By default it asks [`Plugin::on_attack`].
    fn on_attack_event(&mut self, event: &mut AttackEvent) {
        let (player, target) = (event.player.clone(), event.target.clone());
        if !self.on_attack(&player, &target) {
            event.cancel();
        }
    }
    /// A player is about to die: the message, the items and the death screen can be changed;
    /// cancelling keeps them alive.
    fn on_death(&mut self, event: &mut DeathEvent) {
        unused()
    }
    /// A dead player is coming back: the place can be changed.
    fn on_respawn(&mut self, event: &mut RespawnEvent) {
        unused()
    }
    /// A player came back and may be given items.
    fn on_respawned(&mut self, player: &Player) {
        unused()
    }
    /// An explosion is about to break blocks.
    fn on_explode(&mut self, event: &mut ExplodeEvent) {
        unused()
    }
    /// A player's projectile hit something. Cancelling removes it with no effect.
    fn on_projectile_hit(&mut self, event: &mut ProjectileHitEvent) {
        unused()
    }
    /// A mob is about to appear: by itself, from an egg, a spawner or a command (its entity does not
    /// exist yet); only after `listen(&["mob_spawn"])`. Return false to refuse it.
    fn on_mob_spawn(&mut self, mob: &Mob) -> bool {
        unused();
        true
    }
    /// Only after `listen(&["mob_hurt"])`.
    fn on_mob_hurt(&mut self, event: &mut MobHurtEvent) {
        unused()
    }
    /// Only after `listen(&["mob_death"])`.
    fn on_mob_death(&mut self, event: &mut MobDeathEvent) {
        unused()
    }
    /// A player is about to gain experience; only after `listen(&["xp"])`.
    fn on_xp(&mut self, event: &mut XpEvent) {
        unused()
    }
    /// A player picked an option of the enchanting table; `item` is how it will come out. Return
    /// false to refuse it.
    fn on_enchant(&mut self, player: &Player, item: &Item, level: u32) -> bool {
        unused();
        true
    }
    /// A player is about to lie down. Return false to keep them up.
    fn on_bed(&mut self, player: &Player, block: &Block) -> bool {
        unused();
        true
    }
    /// A furnace is about to finish an item; only after `listen(&["smelt"])`. Return false and it
    /// starts over.
    fn on_smelt(&mut self, block: &Block, item: &Item, result: &Item) -> bool {
        unused();
        true
    }
    /// A brewing stand is about to finish its bottles; only after `listen(&["brew"])`. Return false
    /// and it starts over.
    fn on_brew(&mut self, block: &Block, ingredient: &Item, bottles: &[Item]) -> bool {
        unused();
        true
    }
    /// An entity of this plugin sent with `walk_to` or `follow` got there (`reached`), or gave up.
    fn on_entity_arrive(&mut self, entity: Entity, reached: bool) {}
    /// A player pulls their fishing rod in. `target` is the player on the hook, `fish` when something
    /// bit. Return false and the hook just comes back: no pull, no catch.
    fn on_reel(&mut self, player: &Player, target: Option<&Player>, fish: bool) -> bool {
        unused();
        true
    }
    /// The anti-cheat saw something no client does (`fly`, `speed`, `reach`, `timer`...). `score`
    /// grows with every time and is forgiven slowly: a good reason to act is a high score, not one
    /// event. Return false when your plugin knows why (a jump pad of yours...): it does not count.
    fn on_cheat(&mut self, player: &Player, check: &str, detail: &str, score: f32) -> bool {
        unused();
        true
    }
    /// A player clicked an entity of this plugin (`attack`: hit it).
    fn on_entity_click(&mut self, player: &Player, entity: Entity, attack: bool) {}
    /// A hit or a projectile reached an entity of this plugin made with `hittable` (its hits come
    /// here and not to `on_entity_click`). Whatever it does to the entity is up to you.
    fn on_entity_hit(&mut self, hit: &EntityHit) {}
    /// A player is about to pick an item up; only after `listen(&["pickup"])`. Return false to
    /// leave it on the ground.
    fn on_pickup(&mut self, player: &Player, item: &Item) -> bool {
        unused();
        true
    }
    /// A player finished eating or drinking the item in hand. Return false to undo it: the item
    /// stays and has no effect.
    fn on_consume(&mut self, player: &Player, item: &Item) -> bool {
        unused();
        true
    }
    /// Someone is logging in, before anything is loaded: the place for bans, queues, allow lists.
    fn on_login(&mut self, event: &mut LoginEvent) {
        unused()
    }
    /// A player walked into another block; only after `listen(&["move"])`, and with [`MoveWatch`] only
    /// where it matters. Feet positions. Return
    /// false to keep them where they were.
    fn on_move(&mut self, player: &Player, from: [f64; 3], to: [f64; 3]) -> bool {
        unused();
        true
    }
    /// A player started or stopped something: "sneak", "sprint", "swim", "glide", "crawl", "fly" or
    /// "jump"; only after `listen(&["toggle"])`. Only "fly" can be refused (return false): with
    /// `may_fly` set, that is how a double jump is made.
    fn on_toggle(&mut self, player: &Player, action: &str, on: bool) -> bool {
        unused();
        true
    }
    /// A player chose another slot of the hotbar; only after `listen(&["held_item"])`. Return false
    /// to go back to the slot they had.
    fn on_held_item(&mut self, player: &Player, slot: u32, item: Option<&Item>) -> bool {
        unused();
        true
    }
    /// A player swung their arm (hit the air, a block or someone); only after `listen(&["swing"])`.
    fn on_swing(&mut self, player: &Player) {
        unused()
    }
    /// A player moves an item in the inventory or in an open container; only after
    /// `listen(&["inventory"])`. Return false to refuse it.
    fn on_inventory_move(&mut self, event: &InventoryMove) -> bool {
        unused();
        true
    }
    /// A player is about to craft (table, 2x2 grid, stonecutter, smithing table). Return false to refuse.
    fn on_craft(&mut self, player: &Player, item: &Item) -> bool {
        unused();
        true
    }
    /// The same, with what lies in the crafting grid. Uses [`Plugin::on_craft`] when not written.
    fn on_craft_event(&mut self, event: &mut CraftEvent) {
        if !self.on_craft(&event.player, &event.item) {
            event.cancel();
        }
    }
    /// A player finished writing a sign: the text can be changed, or the whole change cancelled.
    fn on_sign(&mut self, event: &mut SignEvent) {
        unused()
    }
    /// A player is about to be teleported by a pearl, a chorus fruit, a command or another plugin.
    /// Return false to refuse.
    fn on_teleport(&mut self, event: &TeleportEvent) -> bool {
        unused();
        true
    }
    /// A player is now in another world.
    fn on_world_change(&mut self, player: &Player, from: &str, to: &str) {
        unused()
    }
    /// A player is about to run any command, of the server or of a plugin (`line` without the `/`).
    /// Return false to refuse; say why yourself.
    fn on_any_command(&mut self, player: &Player, line: &str) -> bool {
        unused();
        true
    }
    /// The player's game mode is about to change. Return false to refuse.
    fn on_gamemode(&mut self, player: &Player, from: GameMode, to: GameMode) -> bool {
        unused();
        true
    }
    /// A player is about to open a chest, furnace, crafting table... Return false to refuse.
    fn on_container_open(&mut self, player: &Player, block: &Block) -> bool {
        unused();
        true
    }
    /// A player closed it.
    fn on_container_close(&mut self, player: &Player, block: &Block) {
        unused()
    }
    /// A player is about to shoot or throw ("arrow", "snowball", "ender_pearl"...). Return false to
    /// refuse: the item is not spent.
    fn on_launch(&mut self, player: &Player, projectile: &str) -> bool {
        unused();
        true
    }
    /// A player is about to get health back; only after `listen(&["heal"])`.
    fn on_heal(&mut self, event: &mut HealEvent) {
        unused()
    }
    /// Another plugin or a command is about to show a title; only after `listen(&["title"])`. A plugin
    /// is not asked about its own.
    fn on_title(&mut self, event: &mut TitleEvent) {
        unused()
    }

    /// Another plugin is about to show a tip, a popup or an action bar; only after `listen(&["tip"])`. A
    /// plugin is not asked about its own.
    fn on_tip(&mut self, event: &mut TipEvent) {
        unused()
    }
    /// A player changed skin in the game. Return false to keep the one they had.
    fn on_skin_change(&mut self, player: &Player) -> bool {
        unused();
        true
    }
    /// A player does an emote (its UUID). Return false and nobody else sees it.
    fn on_emote(&mut self, player: &Player, emote: &str) -> bool {
        unused();
        true
    }
    /// What the player in the front seat of an entity of this plugin presses, 20 times a second;
    /// only after `listen(&["drive"])`. Move the entity with [`Entity::move_to`].
    fn on_drive(&mut self, player: &Player, entity: Entity, keys: &Drive) {}
    /// A player got off an entity of this plugin, or was taken off it.
    fn on_stand_up(&mut self, player: &Player, entity: Entity) {}
    /// A packet asked for with [`listen_packets`]. Return false and the server ignores it.
    fn on_packet(&mut self, event: &PacketEvent) -> bool {
        true
    }
    /// A player answered (or closed) a form this plugin sent.
    fn on_form(&mut self, player: &Player, form: &str, response: FormResponse) {}
    /// A task from [`schedule`] / [`schedule_repeating`] is due.
    fn on_task(&mut self, task: u32) {}
}

/// Runs [`Plugin::on_task`] once after `delay_ticks` (20 ticks = 1 second). Returns the task id.
pub fn schedule(delay_ticks: u32) -> u32 {
    call(json!({"op": "schedule", "delay": delay_ticks}))["task"].as_u64().unwrap_or(0) as u32
}

/// Runs [`Plugin::on_task`] every `period_ticks`, the first time after `delay_ticks`.
pub fn schedule_repeating(delay_ticks: u32, period_ticks: u32) -> u32 {
    call(json!({"op": "schedule", "delay": delay_ticks, "period": period_ticks.max(1)}))["task"].as_u64().unwrap_or(0) as u32
}

/// Stops a scheduled task.
pub fn cancel_task(task: u32) {
    call(json!({"op": "cancel_task", "task": task}));
}

/// A command players can use (shown in the command list with autocompletion). For typed
/// parameters, aliases or a permission, see [`Command`].
pub fn register_command(name: &str, description: &str) {
    call(json!({"op": "register_command", "name": name, "description": description}));
}

/// Writes to the server console.
pub fn log(text: &str) {
    call(json!({"op": "log", "text": text}));
}

/// Message to everyone.
pub fn broadcast(text: &str) {
    call(json!({"op": "broadcast", "text": text}));
}

/// Runs a command as the console (e.g. "give Steve diamond 1").
pub fn run_console_command(line: &str) {
    call(json!({"op": "console_command", "line": line}));
}

/// Players online when the current event started.
pub fn online_players() -> Vec<Player> {
    call(json!({"op": "players"}))["players"]
        .as_array()
        .map(|a| a.iter().filter_map(|p| p.as_str()).map(Player::new).collect())
        .unwrap_or_default()
}

/// Latest value the proxy sent on a "ceres:*" channel (WaterdogPE with the CeresTroca plugin), e.g.
/// `proxy_value("ceres:online")` = players per server as JSON (`{"minigames":12,"lobby":3}`).
/// None while the proxy has not sent it (or the server is not behind the proxy).
pub fn proxy_value(channel: &str) -> Option<String> {
    call(json!({"op": "proxy_value", "key": channel}))["value"].as_str().map(String::from)
}

/// The text under the server's name in the server list, until the server restarts.
pub fn set_motd(text: &str) {
    call(json!({"op": "motd", "text": text}));
}

/// What everybody reads when someone joins, until the server restarts; `{player}` is the name and an empty
/// text tells nothing. Without this it is `join-message` of `server.properties`. Who is vanished is never told.
pub fn set_join_message(text: &str) {
    call(json!({"op": "join_message", "text": text}));
}

/// The same for who leaves (`quit-message`).
pub fn set_quit_message(text: &str) {
    call(json!({"op": "quit_message", "text": text}));
}

/// Asks for the frequent events of these names, which are not sent otherwise.
pub fn listen(events: &[&str]) {
    call(json!({"op": "listen", "events": events}));
}

/// Events of players who are in these worlds are not sent to this plugin: what people do in the lobby is
/// no business of a mode, and with hundreds of them there it is most of what the mode would spend.
///
/// ```ignore
/// ignore_in(&["Lobby"], &["toggle", "swing", "inventory", "damage"]);
/// ```
pub fn ignore_in(worlds: &[&str], events: &[&str]) {
    call(json!({"op": "ignore_in", "worlds": worlds, "events": events}));
}

/// Which steps come to [`Plugin::on_move`] (after `listen(&["move"])`): without it, every one of everybody
/// does, and with hundreds of players that is most of what the plugin spends. Each `set` replaces the one
/// before.
///
/// ```ignore
/// MoveWatch::new().area("Lobby", [-3, 60, 10], [3, 64, 12]).below("Lobby", 20).set();
/// ```
#[derive(Default, Clone)]
pub struct MoveWatch {
    players: Vec<String>,
    areas: Vec<Value>,
    blocks: Vec<Value>,
}

impl MoveWatch {
    pub fn new() -> MoveWatch {
        MoveWatch::default()
    }
    /// Every step of this player.
    pub fn player(mut self, player: &Player) -> Self {
        self.players.push(player.name.clone());
        self
    }
    /// Steps that begin or end in this box of blocks (both corners are in it).
    pub fn area(mut self, world: &str, from: [i32; 3], to: [i32; 3]) -> Self {
        let (a, b): ([i32; 3], [i32; 3]) = (std::array::from_fn(|i| from[i].min(to[i])), std::array::from_fn(|i| from[i].max(to[i])));
        self.areas.push(json!([world, a, b]));
        self
    }
    /// Steps below this height.
    pub fn below(self, world: &str, y: i32) -> Self {
        self.area(world, [i32::MIN; 3], [i32::MAX, y - 1, i32::MAX])
    }
    /// Steps onto, or off, one of these blocks (the one where the feet are): pressure plates, water...
    pub fn blocks(mut self, world: &str, names: &[&str]) -> Self {
        self.blocks.push(json!([world, names]));
        self
    }
    pub fn set(&self) {
        call(json!({"op": "watch_moves", "players": self.players, "areas": self.areas, "blocks": self.blocks}));
    }
}

/// A request whose failure matters: the reason, when the server refused it.
pub fn try_call(request: Value) -> Result<Value, String> {
    let answer = call(request);
    match answer["error"].as_str() {
        Some(e) => Err(e.to_string()),
        None => Ok(answer),
    }
}

/// Sends a request to the server and returns its answer.
pub fn call(request: Value) -> Value {
    let bytes = request.to_string().into_bytes();
    let answer = host::call(&bytes);
    serde_json::from_slice(&answer).unwrap_or(Value::Null)
}

#[cfg(target_arch = "wasm32")]
mod host {
    #[link(wasm_import_module = "ceres")]
    unsafe extern "C" {
        /// handles a JSON request; returns the length of the JSON answer
        #[link_name = "call"]
        fn host_call(ptr: *const u8, len: usize) -> usize;
        /// copies the last answer to `ptr`
        fn take_answer(ptr: *mut u8);
        /// 4096 numbers of a section of a world, both ways (bulk.rs)
        #[link_name = "section"]
        fn host_section(what: u32, world: *const u8, len: usize, x: i32, y: i32, z: i32, cells: *mut i32) -> i32;
    }

    pub fn section(what: u32, world: &str, at: [i32; 3], cells: &mut [i32; 4096]) -> i32 {
        unsafe { host_section(what, world.as_ptr(), world.len(), at[0], at[1], at[2], cells.as_mut_ptr()) }
    }

    pub fn call(request: &[u8]) -> Vec<u8> {
        unsafe {
            let len = host_call(request.as_ptr(), request.len());
            let mut out = vec![0u8; len];
            take_answer(out.as_mut_ptr());
            out
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod host {
    /// outside the server (unit tests of a plugin) requests go nowhere
    pub fn call(_request: &[u8]) -> Vec<u8> {
        b"null".to_vec()
    }

    pub fn section(_what: u32, _world: &str, _at: [i32; 3], _cells: &mut [i32; 4096]) -> i32 {
        -1
    }
}

fn block_of(e: &Value) -> Block {
    let n = |k: &str| e[k].as_i64().unwrap_or(0) as i32;
    let t = |k: &str| e[k].as_str().unwrap_or_default().to_string();
    Block { name: t("block"), world: t("world"), x: n("x"), y: n("y"), z: n("z") }
}

thread_local! {
    static UNUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What the methods a plugin did not write do.
fn unused() {
    UNUSED.set(true);
}

/// Events with a method of their own: when the plugin did not write it, the server may stop sending
/// them.
const SKIPPABLE: [&str; 45] = [
    "join", "quit", "plugin_event", "block_break", "block_place", "block_interact", "block_punch", "item_use", "item_drop", "chat", "damage", "attack",
    "death", "respawn", "respawned", "cheat", "consume", "login", "sign", "swing", "craft", "move", "toggle", "held_item", "inventory", "explode",
    "projectile_hit", "world_change", "container_open", "container_close", "heal", "tip", "title", "reel", "teleport", "any_command", "gamemode", "launch",
    "book", "mob_hurt", "mob_death", "xp", "mob_spawn", "emote", "skin",
];

/// Used by [`plugin!`]: routes one event from the server to the plugin.
#[doc(hidden)]
pub fn dispatch(plugin: &mut dyn Plugin, event: &[u8]) {
    let Ok(e) = serde_json::from_slice::<Value>(event) else { return };
    UNUSED.set(false);
    route(plugin, &e);
    let kind = e["event"].as_str().unwrap_or_default();
    if UNUSED.get() && SKIPPABLE.contains(&kind) {
        call(json!({"op": "unused", "event": kind}));
    }
}

fn route(plugin: &mut dyn Plugin, e: &Value) {
    let player = || Player::new(e["player"].as_str().unwrap_or_default());
    match e["event"].as_str().unwrap_or_default() {
        "enable" => plugin.on_enable(),
        "disable" => plugin.on_disable(),
        "join" => plugin.on_join(&player()),
        "quit" => plugin.on_quit(&player()),
        "command" => {
            let args: Vec<String> =
                e["args"].as_array().map(|a| a.iter().filter_map(|s| s.as_str().map(String::from)).collect()).unwrap_or_default();
            let command = e["command"].as_str().unwrap_or_default();
            if e["player"].is_string() {
                plugin.on_command(&player(), command, &args)
            } else {
                plugin.on_console_command(command, &args)
            }
        }
        "request" => {
            let text = |k: &str| e[k].as_str().unwrap_or_default();
            let fields = match plugin.on_request(text("from"), text("name"), &e["data"]) {
                Ok(v) => json!({"answer": v}),
                Err(why) => json!({"error": why}),
            };
            call(json!({"op": "event.set", "fields": fields}));
        }
        "plugin_event" => {
            plugin.on_plugin_event(e["from"].as_str().unwrap_or_default(), e["name"].as_str().unwrap_or_default(), &e["data"])
        }
        "http" => plugin.on_http(e["request"].as_u64().unwrap_or(0) as u32, &HttpResponse::read(e)),
        "sql" => plugin.on_sql(e["request"].as_u64().unwrap_or(0) as u32, &SqlResult::read(e)),
        "menu_click" => plugin.on_menu_click(&player(), e["menu"].as_str().unwrap_or_default(), e["slot"].as_u64().unwrap_or(0) as u32),
        "menu_items" => {
            let items: Vec<Option<Item>> = e["items"].as_array().into_iter().flatten().map(Item::read).collect();
            plugin.on_menu_items(&player(), e["menu"].as_str().unwrap_or_default(), &items, e["closed"] == true)
        }
        "block_break" => {
            let mut ev = BreakEvent::read(e, block_of(e));
            plugin.on_break_event(&mut ev);
            ev.finish();
        }
        "menu_close" => plugin.on_menu_close(&player(), e["menu"].as_str().unwrap_or_default()),
        "damage" => {
            let mut ev = DamageEvent::read(e);
            plugin.on_damage_event(&mut ev);
            ev.finish();
        }
        "attack" => {
            let mut ev = AttackEvent::read(e);
            plugin.on_attack_event(&mut ev);
            ev.finish();
        }
        "death" => {
            let mut ev = DeathEvent::read(e);
            plugin.on_death(&mut ev);
            ev.finish();
        }
        "respawn" => {
            let mut ev = RespawnEvent::read(e);
            plugin.on_respawn(&mut ev);
            ev.finish();
        }
        "cheat" => {
            let (check, detail) = (e["check"].as_str().unwrap_or_default(), e["detail"].as_str().unwrap_or_default());
            if !plugin.on_cheat(&player(), check, detail, e["score"].as_f64().unwrap_or(0.0) as f32) {
                call(json!({"op": "cancel"}));
            }
        }
        "entity_arrive" => plugin.on_entity_arrive(Entity::from_id(e["entity"].as_i64().unwrap_or(0)), e["reached"] == true),
        "entity_click" => plugin.on_entity_click(&player(), Entity::from_id(e["entity"].as_i64().unwrap_or(0)), e["attack"] == true),
        "entity_hit" => plugin.on_entity_hit(&EntityHit::read(e)),
        "pickup" => {
            if Item::read(&e["item"]).is_some_and(|item| !plugin.on_pickup(&player(), &item)) {
                call(json!({"op": "cancel"}));
            }
        }
        "consume" => {
            if Item::read(&e["item"]).is_some_and(|item| !plugin.on_consume(&player(), &item)) {
                call(json!({"op": "cancel"}));
            }
        }
        "login" => {
            let mut ev = LoginEvent::read(e);
            plugin.on_login(&mut ev);
            ev.finish();
        }
        "sign" => {
            let mut ev = SignEvent::read(e, block_of(e));
            plugin.on_sign(&mut ev);
            ev.finish();
        }
        "swing" => plugin.on_swing(&player()),
        "craft" => {
            if let Some(mut ev) = CraftEvent::read(e) {
                plugin.on_craft_event(&mut ev);
                ev.finish();
            }
        }
        "move" | "toggle" | "held_item" | "inventory" => {
            let place = |v: &Value| -> [f64; 3] { std::array::from_fn(|i| v[i].as_f64().unwrap_or(0.0)) };
            let item = || Item::read(&e["item"]);
            let allowed = match e["event"].as_str().unwrap_or_default() {
                "move" => plugin.on_move(&player(), place(&e["from"]), place(&e["to"])),
                "toggle" => plugin.on_toggle(&player(), e["action"].as_str().unwrap_or_default(), e["on"] == true),
                "held_item" => plugin.on_held_item(&player(), e["slot"].as_u64().unwrap_or(0) as u32, item().as_ref()),
                _ => plugin.on_inventory_move(&InventoryMove::read(e)),
            };
            if !allowed {
                call(json!({"op": "cancel"}));
            }
        }
        "respawned" => plugin.on_respawned(&player()),
        "explode" => {
            let mut ev = ExplodeEvent::read(e);
            plugin.on_explode(&mut ev);
            ev.finish();
        }
        "projectile_hit" => {
            let mut ev = ProjectileHitEvent::read(e);
            plugin.on_projectile_hit(&mut ev);
            ev.finish();
        }
        "world_change" => plugin.on_world_change(&player(), e["from"].as_str().unwrap_or_default(), e["to"].as_str().unwrap_or_default()),
        "container_close" => plugin.on_container_close(&player(), &block_of(e)),
        "heal" => {
            let mut ev = HealEvent::read(e);
            plugin.on_heal(&mut ev);
            ev.finish();
        }
        "tip" => {
            let mut ev = TipEvent::read(e);
            plugin.on_tip(&mut ev);
            ev.finish();
        }
        "title" => {
            let mut ev = TitleEvent::read(e);
            plugin.on_title(&mut ev);
            ev.finish();
        }
        "reel" => {
            let target = e["target"].as_str().map(Player::new);
            if !plugin.on_reel(&player(), target.as_ref(), e["fish"] == true) {
                call(json!({"op": "cancel"}));
            }
        }
        "teleport" | "any_command" | "gamemode" | "container_open" | "launch" => {
            let allowed = match e["event"].as_str().unwrap_or_default() {
                "teleport" => plugin.on_teleport(&TeleportEvent::read(e)),
                "any_command" => plugin.on_any_command(&player(), e["line"].as_str().unwrap_or_default()),
                "gamemode" => plugin.on_gamemode(&player(), GameMode::read(&e["from"]), GameMode::read(&e["to"])),
                "container_open" => plugin.on_container_open(&player(), &block_of(e)),
                _ => plugin.on_launch(&player(), e["projectile"].as_str().unwrap_or_default()),
            };
            if !allowed {
                call(json!({"op": "cancel"}));
            }
        }
        "effect" if e["level"] == 0 => plugin.on_effect_end(&player(), e["effect"].as_str().unwrap_or_default()),
        "bucket" | "block_change" | "book" | "effect" => {
            let text = |k: &str| e[k].as_str().unwrap_or_default();
            let allowed = match text("event") {
                "bucket" => plugin.on_bucket(&player(), &block_of(e), e["fill"] == true),
                "block_change" => plugin.on_block_change(&block_of(e), text("to"), text("cause")),
                "book" => {
                    let pages: Vec<String> = e["pages"].as_array().into_iter().flatten().map(|p| p.as_str().unwrap_or_default().into()).collect();
                    plugin.on_book(&player(), &pages, e["title"].as_str())
                }
                _ => plugin.on_effect(&player(), text("effect"), e["level"].as_u64().unwrap_or(1) as u32, e["seconds"].as_u64().map(|s| s as u32)),
            };
            if !allowed {
                call(json!({"op": "cancel"}));
            }
        }
        "mob_hurt" => {
            let mut ev = MobHurtEvent::read(e);
            plugin.on_mob_hurt(&mut ev);
            ev.finish();
        }
        "mob_death" => {
            let mut ev = MobDeathEvent::read(e);
            plugin.on_mob_death(&mut ev);
            ev.finish();
        }
        "xp" => {
            let mut ev = XpEvent::read(e);
            plugin.on_xp(&mut ev);
            ev.finish();
        }
        "mob_spawn" | "enchant" | "bed" | "smelt" | "brew" => {
            let item = |k: &str| Item::read(&e[k]);
            let allowed = match e["event"].as_str().unwrap_or_default() {
                "mob_spawn" => plugin.on_mob_spawn(&Mob::read(e)),
                "bed" => plugin.on_bed(&player(), &block_of(e)),
                "enchant" => item("item").is_none_or(|i| plugin.on_enchant(&player(), &i, e["level"].as_u64().unwrap_or(0) as u32)),
                "smelt" => item("item").zip(item("result")).is_none_or(|(i, r)| plugin.on_smelt(&block_of(e), &i, &r)),
                _ => {
                    let bottles: Vec<Item> = e["bottles"].as_array().into_iter().flatten().filter_map(Item::read).collect();
                    item("item").is_none_or(|i| plugin.on_brew(&block_of(e), &i, &bottles))
                }
            };
            if !allowed {
                call(json!({"op": "cancel"}));
            }
        }
        "stand_up" => plugin.on_stand_up(&player(), Entity::from_id(e["entity"].as_i64().unwrap_or(0))),
        "drive" => {
            let f = |k: &str| e[k].as_f64().unwrap_or(0.0) as f32;
            let keys =
                Drive { side: f("side"), forward: f("forward"), jump: e["jump"] == true, sprint: e["sprint"] == true, yaw: f("yaw"), pitch: f("pitch") };
            plugin.on_drive(&player(), Entity::from_id(e["entity"].as_i64().unwrap_or(0)), &keys)
        }
        "emote" => {
            if !plugin.on_emote(&player(), e["emote"].as_str().unwrap_or_default()) {
                call(json!({"op": "cancel"}));
            }
        }
        "world" if e["loaded"] == true => plugin.on_world_load(e["world"].as_str().unwrap_or_default()),
        "world" => plugin.on_world_unload(e["world"].as_str().unwrap_or_default()),
        "skin" => {
            if !plugin.on_skin_change(&player()) {
                call(json!({"op": "cancel"}));
            }
        }
        "packet" => {
            let data = packet::from_hex(e["data"].as_str().unwrap_or_default());
            if !plugin.on_packet(&PacketEvent { player: player(), id: e["id"].as_u64().unwrap_or(0) as u32, data }) {
                call(json!({"op": "cancel"}));
            }
        }
        "task" => plugin.on_task(e["task"].as_u64().unwrap_or(0) as u32),
        "chat" | "block_place" | "block_interact" | "block_punch" | "item_use" | "item_drop" => {
            let block = || block_of(e);
            let allowed = match e["event"].as_str().unwrap_or_default() {
                "chat" => plugin.on_chat(&player(), e["message"].as_str().unwrap_or_default()),
                "block_place" => plugin.on_block_place(&player(), &block()),
                "block_interact" => plugin.on_block_interact(&player(), &block()),
                "block_punch" => plugin.on_block_punch(&player(), &block()),
                "item_use" if e["world"].is_string() => {
                    plugin.on_item_use_on(&player(), e["item"].as_str().unwrap_or_default(), &block(), e["face"].as_u64().unwrap_or(1).min(5) as u8)
                }
                "item_use" => plugin.on_item_use(&player(), e["item"].as_str().unwrap_or_default()),
                _ => plugin.on_item_drop(&player(), e["item"].as_str().unwrap_or_default()),
            };
            if !allowed {
                call(json!({"op": "cancel"}));
            }
        }
        "form" => {
            let r = &e["response"];
            let response = match (e["kind"].as_str().unwrap_or_default(), r) {
                (_, Value::Null) => FormResponse::Closed,
                ("form", Value::Number(n)) => FormResponse::Button(n.as_u64().unwrap_or(0) as u32),
                ("modal", Value::Bool(b)) => FormResponse::Modal(*b),
                ("custom_form", Value::Array(a)) => FormResponse::Custom(a.clone()),
                _ => FormResponse::Closed,
            };
            FORM_DATA.with(|d| *d.borrow_mut() = e["data"].clone());
            plugin.on_form(&player(), e["form"].as_str().unwrap_or_default(), response);
            FORM_DATA.with(|d| *d.borrow_mut() = Value::Null);
        }
        _ => {}
    }
}

/// Declares the plugin type (it must implement [`Plugin`] and [`Default`]).
#[macro_export]
macro_rules! plugin {
    ($ty:ty) => {
        static mut CERES_PLUGIN: Option<$ty> = None;

        /// memory for the server to write events into
        #[unsafe(no_mangle)]
        pub extern "C" fn ceres_alloc(len: usize) -> *mut u8 {
            let mut buf = Vec::<u8>::with_capacity(len.max(1));
            let ptr = buf.as_mut_ptr();
            std::mem::forget(buf);
            ptr
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn ceres_event(ptr: *mut u8, len: usize) {
            let event = unsafe { Vec::from_raw_parts(ptr, len, len.max(1)) };
            #[allow(static_mut_refs)]
            let plugin = unsafe { CERES_PLUGIN.get_or_insert_with(<$ty as Default>::default) };
            $crate::dispatch(plugin, &event);
        }
    };
}
