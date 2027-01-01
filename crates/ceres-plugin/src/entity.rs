//! Entities of the plugin: shopkeepers, floating text, items on show. They only do what the
//! plugin says (`walk_to`, `follow`...) and are not saved; clicks arrive in [`crate::Plugin::on_entity_click`].

use crate::{Item, Player, Value, World, call, json, try_call};

/// An entity, by its id. Only the plugin that made it can change it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Entity {
    id: i64,
}

/// Describes an entity before it is spawned.
#[derive(Debug, Clone)]
pub struct EntityBuilder(pub(crate) Value);

impl Entity {
    pub fn from_id(id: i64) -> Entity {
        Entity { id }
    }

    pub fn id(self) -> i64 {
        self.id
    }

    /// Floating text (lines split by \n).
    pub fn text(text: &str) -> EntityBuilder {
        EntityBuilder(json!({"look": "text", "name": text}))
    }

    /// Any entity of the game or of a pack: "minecraft:villager_v2".
    pub fn of_type(kind: &str) -> EntityBuilder {
        EntityBuilder(json!({"look": "entity", "type": kind}))
    }

    pub fn item(item: &Item) -> EntityBuilder {
        EntityBuilder(json!({"look": "item", "item": item.json()}))
    }

    /// A whole block, as in [`World::set_block`]: "furnace[minecraft:cardinal_direction=east]". The game always draws it full size and still: for a small one that turns,
    /// use a mod entity with the model "block" ([`Entity::of_type`]).
    pub fn block(block: &str) -> EntityBuilder {
        EntityBuilder(json!({"look": "block", "block": block}))
    }

    /// A person with the skin of someone online.
    pub fn person(skin_of: &Player) -> EntityBuilder {
        EntityBuilder(json!({"look": "person", "skin_of": skin_of.name}))
    }

    /// A person with a skin kept by [`Player::save_skin`]: works with the player away.
    pub fn person_saved(file: &str) -> EntityBuilder {
        EntityBuilder(json!({"look": "person", "skin": {"saved": file}}))
    }

    /// A person with a skin from a PNG in the plugin's folder (`plugin_data/<Plugin>/`).
    pub fn person_png(file: &str, slim: bool) -> EntityBuilder {
        EntityBuilder(json!({"look": "person", "skin": {"png": file, "slim": slim}}))
    }

    /// The same with a model of its own: a geometry file and the name of the geometry in it.
    pub fn person_model(png: &str, geometry: &str, name: &str) -> EntityBuilder {
        EntityBuilder(json!({"look": "person", "skin": {"png": png, "geometry": geometry, "geometry_name": name}}))
    }

    /// Plays an animation of the game or of a pack: "animation.player.sleeping".
    pub fn animate(self, animation: &str) {
        self.ask("entity.animate", json!({"animation": animation}));
    }

    /// The same over and over, until another animation or [`Entity::stop_animation`]. Whoever comes
    /// near later sees it too.
    pub fn animate_loop(self, animation: &str) {
        self.ask("entity.animate", json!({"animation": animation, "loop": true}));
    }

    pub fn stop_animation(self) {
        self.ask("entity.animate", json!({}));
    }

    /// Jumps as high as a player, if it is on the ground. It falls back by itself.
    pub fn jump(self) {
        self.ask("entity.jump", json!({}));
    }

    /// Swings the arm.
    pub fn swing(self) {
        self.ask("entity.gesture", json!({"gesture": "swing"}));
    }

    /// Flashes red, as if hit.
    pub fn hurt(self) {
        self.gesture("hurt");
    }

    /// "swing", "hurt", "critical" (the stars of a critical hit), "magic" (the sparks of an enchanted
    /// weapon) or "totem".
    pub fn gesture(self, gesture: &str) {
        self.ask("entity.gesture", json!({"gesture": gesture}));
    }

    /// How it holds its body: what the animations of the game and of packs look at. Costs nothing when it did not change.
    pub fn set_pose(self, pose: Pose) {
        self.ask("entity.pose", pose.json());
    }

    /// Helmet, chestplate, leggings and boots.
    pub fn set_armor(self, armor: [Option<&Item>; 4]) {
        self.ask("entity.armor", json!({"armor": armor.map(|i| i.map(|i| i.json()))}));
    }

    /// The item in the other hand.
    pub fn set_offhand(self, item: Option<&Item>) {
        self.ask("entity.item", json!({"item": item.map(|i| i.json()), "offhand": true}));
    }

    /// Shoots from its eyes ([`Shot`]). What it hits arrives in [`crate::Plugin::on_projectile_hit`],
    /// with this entity as the `shooter`, and in [`crate::Plugin::on_damage_event`].
    pub fn shoot(self, shot: &Shot) -> Option<Entity> {
        let v = self.ask("entity.shoot", json!({
            "projectile": shot.projectile, "dir": shot.direction, "speed": shot.speed, "gravity": shot.gravity, "power": shot.power, "critical": shot.critical,
        }));
        v["entity"].as_i64().map(|id| Entity { id })
    }

    fn ask(self, op: &str, mut fields: Value) -> Value {
        fields["op"] = json!(op);
        fields["entity"] = json!(self.id);
        call(fields)
    }

    pub fn remove(self) {
        self.ask("entity.remove", json!({}));
    }

    /// Text over it (or the floating text itself). Costs nothing when it did not change.
    pub fn set_name(self, text: &str) {
        self.ask("entity.name", json!({"name": text}));
    }

    /// `query.variant` in the pack of the entity (which model or texture to draw, say).
    pub fn set_variant(self, n: i32) {
        self.ask("entity.variant", json!({"variant": n}));
    }

    /// `query.mark_variant` in the pack of the entity. Costs nothing when it did not change.
    pub fn set_mark_variant(self, n: i32) {
        self.ask("entity.variant", json!({"mark_variant": n}));
    }

    /// The item on show, or the one in its hand.
    pub fn set_item(self, item: Option<&Item>) {
        self.ask("entity.item", json!({"item": item.map(|i| i.json())}));
    }

    pub fn move_to(self, pos: [f64; 3], yaw: f32, pitch: f32) {
        self.ask("entity.move", json!({"x": pos[0], "y": pos[1], "z": pos[2], "yaw": yaw, "pitch": pitch}));
    }

    /// Walks to a place by itself, around walls, up steps and down ledges, `speed` blocks a second (a
    /// player walks 4.3). `on_entity_arrive` says when it got there or gave up.
    pub fn walk_to(self, pos: [f64; 3], speed: f32) {
        self.ask("entity.walk", json!({"to": pos, "speed": speed}));
    }

    /// Goes after a player and stays `near` blocks from them. `on_entity_arrive` is called every time
    /// it catches up, and once with `false` if they die, leave or change worlds.
    pub fn follow(self, player: &Player, speed: f32, near: f32) {
        self.ask("entity.walk", json!({"player": player.name, "speed": speed, "near": near}));
    }

    /// Stops where it is (and falls to the ground, if it was in the air).
    pub fn stop(self) {
        self.ask("entity.walk", json!({}));
    }

    /// Only these players see it (None: everyone).
    pub fn set_viewers(self, players: Option<&[Player]>) {
        let names: Option<Vec<&str>> = players.map(|l| l.iter().map(|p| p.name.as_str()).collect());
        self.ask("entity.viewers", json!({"viewers": names}));
    }

    /// Where it is; None when it is gone. Works for projectiles too.
    pub fn position(self) -> Option<(World, [f64; 3])> {
        let v = self.ask("entity.get", json!({}));
        Some((World::new(v["world"].as_str()?), [v["x"].as_f64()?, v["y"].as_f64()?, v["z"].as_f64()?]))
    }
}

/// See [`Entity::set_pose`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub sneaking: bool,
    pub sprinting: bool,
    /// drawing a bow, eating, blocking
    pub using: bool,
    pub burning: bool,
    pub invisible: bool,
    /// for the walk of one you move with [`Entity::move_to`]: `walk_to` and `follow` do it by themselves
    pub moving: bool,
    pub swimming: bool,
    /// cats, foxes, wolves...
    pub sitting: bool,
    pub sleeping: bool,
    /// a sheep eating grass, an entity of a pack that looks at `query.is_eating`
    pub eating: bool,
    pub baby: bool,
    /// the hop of a rabbit, up to 18 ticks (the height comes from [`Entity::jump`])
    pub hopping: bool,
}

impl Pose {
    fn json(self) -> Value {
        json!({
            "sneaking": self.sneaking, "sprinting": self.sprinting, "using": self.using, "burning": self.burning, "invisible": self.invisible,
            "moving": self.moving, "swimming": self.swimming, "sitting": self.sitting, "sleeping": self.sleeping, "eating": self.eating,
            "baby": self.baby, "hopping": self.hopping,
        })
    }
}

/// What an entity shoots ([`Entity::shoot`]).
#[derive(Clone, Debug)]
pub struct Shot<'a> {
    /// "arrow", "snowball", "egg", "fireball"..., or "fishing_rod": the hook of a rod
    pub projectile: &'a str,
    /// any length
    pub direction: [f64; 3],
    /// blocks a tick (an arrow of a bow fully drawn: 3)
    pub speed: f32,
    /// None: the one of the game
    pub gravity: Option<f32>,
    /// arrows: level of Power of the bow
    pub power: u32,
    /// arrows: up to half more damage
    pub critical: bool,
}

impl Default for Shot<'_> {
    fn default() -> Self {
        Shot { projectile: "arrow", direction: [0.0, 0.0, 1.0], speed: 1.5, gravity: None, power: 0, critical: false }
    }
}

impl EntityBuilder {
    fn with(mut self, key: &str, v: Value) -> Self {
        self.0[key] = v;
        self
    }

    pub fn name(self, text: &str) -> Self {
        self.with("name", json!(text))
    }

    /// The name only shows to who aims at it.
    pub fn name_near(self, text: &str) -> Self {
        self.name(text).with("name_near", json!(true))
    }

    /// How it holds its body from the start ([`Entity::set_pose`]).
    pub fn pose(self, pose: Pose) -> Self {
        self.with("pose", pose.json())
    }

    /// Width and height of its body, before the scale: what is clicked, and what walks between blocks.
    /// The ones of mods bring their own; the others are as big as a player.
    pub fn size(self, width: f32, height: f32) -> Self {
        self.with("size", json!([width, height]))
    }

    pub fn scale(self, scale: f32) -> Self {
        self.with("scale", json!(scale))
    }

    pub fn facing(self, yaw: f32, pitch: f32) -> Self {
        self.with("yaw", json!(yaw)).with("pitch", json!(pitch))
    }

    /// Turns to each player closer than `range` blocks.
    pub fn watching(self, range: f32) -> Self {
        self.with("watches", json!(range))
    }

    pub fn holding(self, item: &Item) -> Self {
        self.with("hand", item.json())
    }

    /// Helmet, chestplate, leggings and boots.
    pub fn wearing(self, armor: [Option<&Item>; 4]) -> Self {
        self.with("armor", json!(armor.map(|i| i.map(|i| i.json()))))
    }

    pub fn offhand(self, item: &Item) -> Self {
        self.with("offhand", item.json())
    }

    /// A body in a fight: hits, arrows, snowballs and rods reach it as they reach a player, and each
    /// one arrives in [`crate::Plugin::on_entity_hit`] with the damage and the push it is worth. The
    /// health, moving away and dying are up to the plugin.
    pub fn hittable(self) -> Self {
        self.with("hittable", json!(true))
    }

    /// `query.variant` in the pack of the entity.
    pub fn variant(self, n: i32) -> Self {
        self.with("variant", json!(n))
    }

    /// `query.mark_variant` in the pack of the entity.
    pub fn mark_variant(self, n: i32) -> Self {
        self.with("mark_variant", json!(n))
    }

    /// Primed TNT: flashes for this many ticks (exploding is up to the plugin).
    pub fn fuse(self, ticks: u32) -> Self {
        self.with("fuse", json!(ticks))
    }

    /// Steered by who sits in front ([`Player::sit_on`]): the jump key reaches
    /// [`crate::Plugin::on_drive`] instead of throwing them off. For entities of a resource pack.
    pub fn vehicle(self) -> Self {
        self.with("vehicle", json!(true))
    }

    /// A person stretched out on the ground, as in a bed: a body, someone asleep.
    pub fn lying(self) -> Self {
        self.with("lying", json!(true))
    }

    /// Seen from this many blocks, by those who chose to see less too: a landmark of the place.
    pub fn seen_from(self, blocks: f32) -> Self {
        self.with("range", json!(blocks))
    }

    pub fn only_for(self, players: &[Player]) -> Self {
        let names: Vec<&str> = players.iter().map(|p| p.name.as_str()).collect();
        self.with("viewers", json!(names))
    }

    /// `pos` is the feet.
    pub fn spawn(mut self, world: &World, pos: [f64; 3]) -> Result<Entity, String> {
        self.0["op"] = json!("entity.spawn");
        self.0["world"] = json!(world.name);
        for (k, v) in ["x", "y", "z"].into_iter().zip(pos) {
            self.0[k] = json!(v);
        }
        try_call(self.0).map(|v| Entity { id: v["entity"].as_i64().unwrap_or(0) })
    }
}

impl Player {
    /// Shoots from the player's eyes: "snowball", "egg", "ender_pearl", "arrow", "fireball"...
    pub fn shoot(&self, projectile: &str, speed: f32) -> Option<Entity> {
        let v = call(json!({"op": "entity.shoot", "player": self.name, "projectile": projectile, "speed": speed}));
        v["entity"].as_i64().map(|id| Entity { id })
    }

    /// Like [`Player::shoot`], falling `gravity` more each tick (a snowball has 0.03, a fireball 0).
    /// Whoever hits a fireball sends it back.
    pub fn shoot_with_gravity(&self, projectile: &str, speed: f32, gravity: f32) -> Option<Entity> {
        let v = call(json!({"op": "entity.shoot", "player": self.name, "projectile": projectile, "speed": speed, "gravity": gravity}));
        v["entity"].as_i64().map(|id| Entity { id })
    }
}
