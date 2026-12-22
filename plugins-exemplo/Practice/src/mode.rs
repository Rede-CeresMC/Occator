//! What each mode is: kit, rules of its worlds and how a fight is won. All of it can be changed in
//! `plugin_data/Practice/modes.json`, made with these defaults the first time.

use ceres_plugin::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Win {
    /// the last one alive
    Kill,
    /// this many hits first; nobody loses health
    Hits(u32),
    /// who falls off the ring loses; nobody loses health
    Ring,
}

#[derive(Clone)]
pub struct Mode {
    pub key: String,
    pub name: String,
    pub icon: String,
    pub ffa: bool,
    pub win: Win,
    /// eating a stew heals at once
    pub soup: bool,
    pub items: Vec<(Slot, Item)>,
    pub effects: Vec<(String, u32)>,
    pub rules: Value,
}

const SLOTS: [(&str, Slot); 5] =
    [("helmet", Slot::Helmet), ("chestplate", Slot::Chestplate), ("leggings", Slot::Leggings), ("boots", Slot::Boots), ("offhand", Slot::Offhand)];

impl Mode {
    fn read(v: &Value) -> Option<Mode> {
        let text = |k: &str| v[k].as_str().map(String::from);
        let mut items = Vec::new();
        for (key, slot) in SLOTS {
            items.extend(Item::from_value(&v["armor"][key]).map(|it| (slot, it)));
        }
        let mut next = 0;
        for it in v["items"].as_array().into_iter().flatten() {
            let Some(item) = Item::from_value(it) else { continue };
            // "slots": the same item in many slots (potions, stews)
            for _ in 0..it["slots"].as_u64().unwrap_or(1) {
                if next < 36 {
                    items.push((Slot::Main(next), item.clone()));
                    next += 1;
                }
            }
        }
        Some(Mode {
            name: text("name")?,
            icon: text("icon").unwrap_or_else(|| "textures/items/iron_sword".into()),
            ffa: v["ffa"] != false,
            win: match (v["hits_to_win"].as_u64(), v["ring"] == true) {
                (Some(n), _) => Win::Hits(n.max(1) as u32),
                (_, true) => Win::Ring,
                _ => Win::Kill,
            },
            soup: v["soup"] == true,
            items,
            effects: v["effects"].as_object().into_iter().flatten().map(|(k, l)| (k.clone(), l.as_u64().unwrap_or(1) as u32)).collect(),
            rules: v["rules"].clone(),
            key: text("key")?,
        })
    }

    pub fn load() -> Vec<Mode> {
        let mut file = Storage::read_json("modes.json");
        if !file.is_array() {
            file = defaults();
            let _ = Storage::write_json("modes.json", &file);
        }
        file.as_array().into_iter().flatten().filter_map(Mode::read).collect()
    }

    /// Full health, the kit and nothing else.
    pub fn equip(&self, player: &Player) {
        fresh(player);
        let kit: Vec<_> = self.items.iter().map(|(s, i)| (*s, Some(i))).collect();
        player.set_items(&kit);
        for (effect, level) in &self.effects {
            player.add_effect(effect, *level, None, false);
        }
    }

    /// The world of this mode, for the FFA or for duels: empty, never saved.
    pub fn world(&self, kind: &str) -> Result<World, String> {
        let world = World::new(format!("practice_{kind}_{}", self.key));
        if world.is_loaded() {
            return Ok(world);
        }
        let world = World::load(&world.name, false).or_else(|_| World::create(&world.name, Generator::Void))?;
        world.set(json!({"time": 6000, "daylight": false, "autosave": false}))?;
        world.set_rules(json!({
            "pvp": true, "hunger": false, "fall_damage": false, "random_ticks": false, "mob_spawning": false,
            "block_drops": false, "instant_respawn": true, "void_y": FLOOR - 12, "void_damage": 100,
        }))?;
        if self.rules.is_object() {
            world.set_rules(self.rules.clone())?;
        }
        Ok(world)
    }
}

pub const FLOOR: i32 = 64;

/// A floor around (x, 0): a square with walls no one sees, or a round ring with nothing around.
pub fn build_arena(world: &World, x: i32, half: i32, ring: bool, floor: &str) -> Result<(), String> {
    if !ring {
        world.fill([x - half, FLOOR, -half], [x + half, FLOOR, half], floor, None)?;
        for (a, b) in [([x - half, -half], [x + half, -half]), ([x - half, half], [x + half, half]), ([x - half, -half], [x - half, half]), ([x + half, -half], [x + half, half])] {
            world.fill([a[0], FLOOR + 1, a[1]], [b[0], FLOOR + 12, b[1]], "barrier", None)?;
        }
        return Ok(());
    }
    for dz in -half..=half {
        let width = ((half * half - dz * dz) as f64).sqrt() as i32;
        world.fill([x - width, FLOOR, dz], [x + width, FLOOR, dz], floor, None)?;
    }
    Ok(())
}

pub fn fresh(player: &Player) {
    player.close_menu();
    player.clear_inventory();
    player.clear_effects();
    player.set(json!({
        "max_health": 20, "health": 20, "absorption": 0, "hunger": 20, "fire_ticks": 0, "invisible": false,
        "immobile": false, "flying": false, "may_fly": false, "held_slot": 0,
    }));
}

fn defaults() -> Value {
    let armor = |kind: &str, enchants: Value| -> Value {
        ["helmet", "chestplate", "leggings", "boots"]
            .iter()
            .map(|p| (p.to_string(), json!({"id": format!("{kind}_{p}"), "unbreakable": true, "enchants": enchants})))
            .collect::<ceres_plugin::serde_json::Map<_, _>>()
            .into()
    };
    let sword = |kind: &str, sharpness: u32| json!({"id": format!("{kind}_sword"), "unbreakable": true, "enchants": {"sharpness": sharpness}});
    json!([
        {
            "key": "nodebuff", "name": "NoDebuff", "icon": "textures/items/potion_bottle_splash_heal",
            "armor": armor("diamond", json!({"protection": 2})),
            // splash potions of Healing II
            "items": [sword("diamond", 1), {"id": "ender_pearl", "count": 16}, {"id": "splash_potion", "meta": 22, "slots": 34}],
            "effects": {"speed": 1}, "rules": {"kb_horizontal": 0.39, "kb_vertical": 0.36},
        },
        {
            "key": "gapple", "name": "Gapple", "icon": "textures/items/apple_golden",
            "armor": armor("diamond", json!({"protection": 1})),
            "items": [sword("diamond", 0), {"id": "golden_apple", "count": 12}], "rules": {},
        },
        {
            "key": "sopa", "name": "Sopa", "icon": "textures/items/mushroom_stew", "soup": true,
            "armor": armor("iron", json!({})),
            "items": [sword("diamond", 0), {"id": "mushroom_stew", "slots": 35}], "rules": {"natural_regen": false},
        },
        {
            "key": "boxe", "name": "Boxe", "icon": "textures/items/diamond_sword", "ffa": false, "hits_to_win": 100,
            "items": [sword("diamond", 0)], "effects": {"speed": 1}, "rules": {},
        },
        {
            "key": "sumo", "name": "Sumo", "icon": "textures/items/slimeball", "ffa": false, "ring": true,
            "items": [], "rules": {"kb_horizontal": 0.42, "kb_vertical": 0.38},
        },
    ])
}
