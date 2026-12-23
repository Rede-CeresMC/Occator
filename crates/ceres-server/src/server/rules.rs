//! Rules of each world: what hurts, what is lost on death, how hits push. A lobby, an FFA arena and
//! a survival world can run side by side in one server with different rules.

use super::*;
use crate::config::Config;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct WorldRules {
    pub pvp: bool,
    pub hunger: bool,
    pub natural_regen: bool,
    pub fall_damage: bool,
    pub fire_damage: bool,
    pub drowning: bool,
    pub keep_inventory: bool,
    /// blocks broken in survival drop their items
    pub block_drops: bool,
    /// explosions break blocks
    pub explosions: bool,
    /// running, jumping and fighting make hungry (without it only the Hunger effect does)
    pub exhaustion: bool,
    /// plants grow, leaves fall, ice melts, fire spreads
    pub random_ticks: bool,
    /// water and lava flow
    pub liquids: bool,
    pub mob_spawning: bool,
    /// no death screen: the player reappears at once
    pub instant_respawn: bool,
    /// players may take items from the ground / throw them
    pub item_pickup: bool,
    /// recipes, and the blocks that make things (crafting table, furnace, anvil...)
    pub crafting: bool,
    /// feet below this height count as the void
    pub void_y: f32,
    /// damage per hit in the void (every half second)
    pub void_damage: f32,
    // ---- combat
    /// push of a hit, sideways and up (blocks per tick)
    pub kb_horizontal: f32,
    pub kb_vertical: f32,
    /// extra sideways push per Knockback level
    pub kb_enchant: f32,
    /// ticks a player cannot be hurt again after a hit (vanilla 10)
    pub hit_delay: u8,
    /// how far a hit reaches (eyes to the body)
    pub reach: f32,
    pub criticals: bool,
    /// a cast fishing bobber: speed (blocks per tick), fall per tick and what is left of the speed each tick
    pub rod_speed: f32,
    pub rod_gravity: f32,
    pub rod_drag: f32,
    /// everything a player deals is multiplied by this
    pub damage_factor: f32,
    /// the anti-cheat watches this world (when it is on at all)
    pub anticheat: bool,
}

impl WorldRules {
    pub(crate) fn from_config(cfg: &Config) -> WorldRules {
        WorldRules {
            pvp: cfg.pvp,
            hunger: cfg.survival,
            natural_regen: true,
            exhaustion: true,
            fall_damage: true,
            fire_damage: true,
            drowning: true,
            keep_inventory: cfg.keep_inventory,
            block_drops: true,
            explosions: true,
            random_ticks: cfg.survival,
            liquids: true,
            mob_spawning: cfg.survival,
            instant_respawn: false,
            item_pickup: true,
            crafting: true,
            void_y: (ceres_world::MIN_Y - 16) as f32,
            void_damage: 4.0,
            kb_horizontal: 0.4,
            kb_vertical: 0.4,
            kb_enchant: 0.5,
            hit_delay: 10,
            reach: 6.0,
            criticals: true,
            rod_speed: 1.1,
            rod_gravity: 0.03,
            rod_drag: 0.92,
            damage_factor: 1.0,
            anticheat: true,
        }
    }

    /// Changes the rules named in a JSON object; returns the names it did not know.
    pub(crate) fn apply(&mut self, v: &serde_json::Value) -> Vec<String> {
        let mut unknown = Vec::new();
        for (k, v) in v.as_object().into_iter().flatten() {
            let b = v.as_bool();
            let f = v.as_f64().filter(|f| f.is_finite()).map(|f| f as f32);
            macro_rules! set {
                ($field:ident, $value:expr) => {
                    if let Some(x) = $value {
                        self.$field = x;
                    }
                };
            }
            match k.as_str() {
                "pvp" => set!(pvp, b),
                "hunger" => set!(hunger, b),
                "natural_regen" => set!(natural_regen, b),
                "exhaustion" => set!(exhaustion, b),
                "fall_damage" => set!(fall_damage, b),
                "fire_damage" => set!(fire_damage, b),
                "drowning" => set!(drowning, b),
                "keep_inventory" => set!(keep_inventory, b),
                "block_drops" => set!(block_drops, b),
                "explosions" => set!(explosions, b),
                "random_ticks" => set!(random_ticks, b),
                "liquids" => set!(liquids, b),
                "mob_spawning" => set!(mob_spawning, b),
                "instant_respawn" => set!(instant_respawn, b),
                "item_pickup" => set!(item_pickup, b),
                "crafting" => set!(crafting, b),
                "void_y" => set!(void_y, f),
                "void_damage" => set!(void_damage, f.map(|f| f.max(0.0))),
                "kb_horizontal" => set!(kb_horizontal, f),
                "kb_vertical" => set!(kb_vertical, f),
                "kb_enchant" => set!(kb_enchant, f),
                "hit_delay" => set!(hit_delay, f.map(|f| f.clamp(0.0, 200.0) as u8)),
                "reach" => set!(reach, f.map(|f| f.clamp(0.0, 32.0))),
                "criticals" => set!(criticals, b),
                "rod_speed" => set!(rod_speed, f.map(|f| f.clamp(0.0, 10.0))),
                "rod_gravity" => set!(rod_gravity, f.map(|f| f.clamp(0.0, 2.0))),
                "rod_drag" => set!(rod_drag, f.map(|f| f.clamp(0.0, 1.0))),
                "damage_factor" => set!(damage_factor, f.map(|f| f.max(0.0))),
                "anticheat" => set!(anticheat, b),
                _ => unknown.push(k.clone()),
            }
        }
        unknown
    }

    pub(crate) fn to_json(self) -> serde_json::Value {
        serde_json::json!({
            "pvp": self.pvp, "hunger": self.hunger, "natural_regen": self.natural_regen, "exhaustion": self.exhaustion,
            "fall_damage": self.fall_damage, "fire_damage": self.fire_damage, "drowning": self.drowning,
            "keep_inventory": self.keep_inventory, "block_drops": self.block_drops, "explosions": self.explosions,
            "random_ticks": self.random_ticks, "liquids": self.liquids, "mob_spawning": self.mob_spawning,
            "instant_respawn": self.instant_respawn, "item_pickup": self.item_pickup, "crafting": self.crafting,
            "void_y": self.void_y, "void_damage": self.void_damage,
            "kb_horizontal": self.kb_horizontal, "kb_vertical": self.kb_vertical, "kb_enchant": self.kb_enchant,
            "hit_delay": self.hit_delay, "reach": self.reach, "criticals": self.criticals,
            "rod_speed": self.rod_speed, "rod_gravity": self.rod_gravity, "rod_drag": self.rod_drag,
            "damage_factor": self.damage_factor, "anticheat": self.anticheat,
        })
    }
}

impl Server {
    /// Index of a loaded world by folder name.
    pub(crate) fn world_index(&self, name: &str) -> Option<usize> {
        self.worlds.index_of(name)
    }

    pub(crate) fn rules(&self, world: usize) -> &WorldRules {
        self.world_rules.get(&world).unwrap_or(&self.default_rules)
    }

    /// Gives the client the recipes, or none where the world has no crafting: the recipe book is
    /// empty and the grid makes nothing. Only sent when it changes.
    pub(crate) fn sync_recipes(&mut self, sid: SessionId) {
        let on = self.rules_of(sid).crafting;
        let Some(p) = self.players.get_mut(&sid) else { return };
        if p.ext.recipes != Some(on) {
            p.ext.recipes = Some(on);
            p.out.push(if on { self.gd.crafting_data.clone() } else { ceres_world::no_recipes() });
        }
    }

    pub(crate) fn rules_of(&self, sid: SessionId) -> WorldRules {
        self.players.get(&sid).map_or(self.default_rules, |p| *self.rules(p.world))
    }
}
