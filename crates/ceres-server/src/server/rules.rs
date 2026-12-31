//! Rules of each world: what hurts, what is lost on death, how hits push. A lobby, an FFA arena and
//! a survival world can run side by side in one server with different rules.

use super::*;
use crate::config::Config;

/// What pushes a player besides the hit of a weapon (the rule `knockback`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pusher {
    Arrow,
    Snowball,
    Egg,
    /// a pearl that hits someone (nothing without the rule)
    EnderPearl,
    Trident,
    FishingRod,
    Spear,
    /// who stands around the smash of a mace
    Mace,
    /// the bounce of the enchantment Wind Burst
    WindBurst,
    /// up for everyone within reach of the burst; sideways, more at the edge of it
    WindCharge,
    /// in the middle of it: the push gets weaker further away
    Explosion,
    Mob,
}

impl Pusher {
    const ALL: [(Pusher, &str); 12] = [
        (Pusher::Arrow, "arrow"),
        (Pusher::Snowball, "snowball"),
        (Pusher::Egg, "egg"),
        (Pusher::EnderPearl, "ender_pearl"),
        (Pusher::Trident, "trident"),
        (Pusher::FishingRod, "fishing_rod"),
        (Pusher::Spear, "spear"),
        (Pusher::Mace, "mace"),
        (Pusher::WindBurst, "wind_burst"),
        (Pusher::WindCharge, "wind_charge"),
        (Pusher::Explosion, "explosion"),
        (Pusher::Mob, "mob"),
    ];
}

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
    /// ticks until an item on the ground vanishes
    pub item_ticks: u32,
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
    /// [sideways, up] of each [`Pusher`]; None: as in the game
    pushes: [Option<[f32; 2]>; Pusher::ALL.len()],
    /// ticks a player cannot be hurt again after a hit (vanilla 10)
    pub hit_delay: u8,
    /// how far a hit reaches (eyes to the body)
    pub reach: f32,
    pub criticals: bool,
    /// hits as in Java 1.8 and PocketMine: one that hurts nothing (a snowball) counts for the delay
    /// too, a stronger one inside the delay takes the difference without pushing, Sharpness and
    /// Protection are the ones of then, and who runs deals no critical hits
    pub classic_combat: bool,
    /// with `classic_combat`: inside the delay a projectile pushes all the same, and so does the
    /// enchantment Knockback, by itself (without damage)
    pub loose_hits: bool,
    /// a cast fishing bobber: speed (blocks per tick), fall per tick and what is left of the speed each tick
    pub rod_speed: f32,
    pub rod_gravity: f32,
    pub rod_drag: f32,
    /// the line breaks when the bobber is further than this from who holds the rod
    pub rod_length: f32,
    /// a bobber that touches the ground stays there until it is reeled in; without it, it goes at once
    pub rod_stays: bool,
    /// everything a player deals is multiplied by this
    pub damage_factor: f32,
    /// what each block fallen beyond the eighth adds to the smash of a mace
    pub mace_far_damage: f32,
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
            item_ticks: 6000,
            crafting: true,
            void_y: (ceres_world::MIN_Y - 16) as f32,
            void_damage: 4.0,
            kb_horizontal: 0.4,
            kb_vertical: 0.4,
            kb_enchant: 0.5,
            pushes: [None; Pusher::ALL.len()],
            hit_delay: 10,
            reach: 6.0,
            criticals: true,
            classic_combat: false,
            loose_hits: false,
            rod_speed: 2.39,
            rod_gravity: 0.166,
            rod_drag: 0.91,
            rod_length: 32.0,
            rod_stays: true,
            damage_factor: 1.0,
            mace_far_damage: 1.0,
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
                "item_seconds" => set!(item_ticks, f.map(|f| (f.max(0.05) * 20.0) as u32)),
                "crafting" => set!(crafting, b),
                "void_y" => set!(void_y, f),
                "void_damage" => set!(void_damage, f.map(|f| f.max(0.0))),
                "kb_horizontal" => set!(kb_horizontal, f),
                "kb_vertical" => set!(kb_vertical, f),
                "kb_enchant" => set!(kb_enchant, f),
                "knockback" => {
                    for (name, push) in v.as_object().into_iter().flatten() {
                        let Some(i) = Pusher::ALL.iter().position(|(_, n)| n == name) else {
                            unknown.push(format!("knockback.{name}"));
                            continue;
                        };
                        let part = |i: usize| push[i].as_f64().filter(|f| f.is_finite()).map(|f| f.clamp(-10.0, 10.0) as f32);
                        match (part(0), part(1)) {
                            (Some(side), Some(up)) => self.pushes[i] = Some([side, up]),
                            _ if push.is_null() => self.pushes[i] = None,
                            _ => {}
                        }
                    }
                }
                "hit_delay" => set!(hit_delay, f.map(|f| f.clamp(0.0, 200.0) as u8)),
                "reach" => set!(reach, f.map(|f| f.clamp(0.0, 32.0))),
                "criticals" => set!(criticals, b),
                "classic_combat" => set!(classic_combat, b),
                "loose_hits" => set!(loose_hits, b),
                "rod_speed" => set!(rod_speed, f.map(|f| f.clamp(0.0, 10.0))),
                "rod_gravity" => set!(rod_gravity, f.map(|f| f.clamp(0.0, 2.0))),
                "rod_drag" => set!(rod_drag, f.map(|f| f.clamp(0.0, 1.0))),
                "rod_length" => set!(rod_length, f.map(|f| f.clamp(1.0, 256.0))),
                "rod_stays" => set!(rod_stays, b),
                "damage_factor" => set!(damage_factor, f.map(|f| f.max(0.0))),
                "mace_far_damage" => set!(mace_far_damage, f.map(|f| f.clamp(0.0, 100.0))),
                "anticheat" => set!(anticheat, b),
                _ => unknown.push(k.clone()),
            }
        }
        unknown
    }

    /// The push this world gives to what `by` hits, sideways and up; None: the one of the game.
    pub(crate) fn push_of(&self, by: Pusher) -> Option<[f32; 2]> {
        self.pushes[by as usize]
    }

    /// The push of `by` towards `dir` (any length); `own`: sideways and up when the world says nothing.
    pub(crate) fn push(&self, by: Pusher, dir: [f32; 2], own: [f32; 2]) -> [f32; 3] {
        let [side, up] = self.push_of(by).unwrap_or(own);
        let len = dir[0].hypot(dir[1]).max(0.01);
        [dir[0] / len * side, up, dir[1] / len * side]
    }

    /// Damage Sharpness adds.
    pub(crate) fn sharpness(&self, level: u8) -> f32 {
        match level {
            0 => 0.0,
            n if self.classic_combat => 0.5 * (n as f32 + 1.0),
            n => 1.25 * n as f32,
        }
    }

    pub(crate) fn to_json(self) -> serde_json::Value {
        let pushes: serde_json::Map<String, serde_json::Value> =
            Pusher::ALL.iter().filter_map(|(p, name)| Some((name.to_string(), serde_json::json!(self.push_of(*p)?)))).collect();
        serde_json::json!({
            "pvp": self.pvp, "hunger": self.hunger, "natural_regen": self.natural_regen, "exhaustion": self.exhaustion,
            "fall_damage": self.fall_damage, "fire_damage": self.fire_damage, "drowning": self.drowning,
            "keep_inventory": self.keep_inventory, "block_drops": self.block_drops, "explosions": self.explosions,
            "random_ticks": self.random_ticks, "liquids": self.liquids, "mob_spawning": self.mob_spawning,
            "instant_respawn": self.instant_respawn, "item_pickup": self.item_pickup, "item_seconds": self.item_ticks as f32 / 20.0, "crafting": self.crafting,
            "void_y": self.void_y, "void_damage": self.void_damage,
            "kb_horizontal": self.kb_horizontal, "kb_vertical": self.kb_vertical, "kb_enchant": self.kb_enchant,
            "knockback": pushes,
            "hit_delay": self.hit_delay, "reach": self.reach, "criticals": self.criticals, "classic_combat": self.classic_combat, "loose_hits": self.loose_hits,
            "rod_speed": self.rod_speed, "rod_gravity": self.rod_gravity, "rod_drag": self.rod_drag, "rod_length": self.rod_length, "rod_stays": self.rod_stays,
            "damage_factor": self.damage_factor, "mace_far_damage": self.mace_far_damage, "anticheat": self.anticheat,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_thing_that_pushes_has_its_own_knockback() {
        for (i, (p, _)) in Pusher::ALL.iter().enumerate() {
            assert_eq!(*p as usize, i);
        }
        let mut r = WorldRules::from_config(&Config::parse(""));
        let own = [0.4, 0.4];
        assert_eq!(r.push(Pusher::Arrow, [0.0, 3.0], own), [0.0, 0.4, 0.4]);
        let unknown = r.apply(&serde_json::json!({"knockback": {"arrow": [0.3, 0.5], "snowball": [0.1, 0.2], "boot": [1, 1]}}));
        assert_eq!(unknown, ["knockback.boot"]);
        assert_eq!(r.push(Pusher::Arrow, [-2.0, 0.0], own), [-0.3, 0.5, 0.0]);
        assert_eq!(r.push(Pusher::Egg, [2.0, 0.0], own), [0.4, 0.4, 0.0]);
        // one at a time: the others stay
        r.apply(&serde_json::json!({"knockback": {"arrow": null}}));
        assert_eq!((r.push_of(Pusher::Arrow), r.push_of(Pusher::Snowball)), (None, Some([0.1, 0.2])));
        assert_eq!(r.to_json()["knockback"].as_object().unwrap().len(), 1);
    }

    #[test]
    fn sharpness_of_each_time() {
        let mut r = WorldRules::from_config(&Config::parse(""));
        assert_eq!([0, 1, 5].map(|l| r.sharpness(l)), [0.0, 1.25, 6.25]);
        r.apply(&serde_json::json!({"classic_combat": true}));
        assert_eq!([0, 1, 5].map(|l| r.sharpness(l)), [0.0, 1.0, 3.0]);
    }
}
