//! Ranks, mines and prices, from `plugin_data/Rankup/config.json` (made with these defaults).

use ceres_plugin::*;
use std::collections::BTreeMap;

pub struct Rank {
    pub name: String,
    /// what it costs to get here
    pub cost: u64,
    /// blocks of its mine and their weights
    pub mine: Vec<(String, f64)>,
}

#[derive(Default)]
pub struct Config {
    pub ranks: Vec<Rank>,
    /// item id -> what one is worth
    pub prices: BTreeMap<String, u64>,
    /// a mine fills again when this share of it was mined, or after these minutes
    pub reset_share: f64,
    pub reset_minutes: u64,
    /// side of a plot of land
    pub plot_size: i32,
}

impl Config {
    pub fn load() -> Config {
        let mut v = Storage::read_json("config.json");
        if !v.is_object() {
            v = defaults();
            let _ = Storage::write_json("config.json", &v);
        }
        let rank = |r: &Value| {
            Some(Rank {
                name: r["name"].as_str()?.to_string(),
                cost: r["cost"].as_u64().unwrap_or(0),
                mine: r["mine"].as_object()?.iter().filter_map(|(b, w)| Some((b.clone(), w.as_f64()?))).collect(),
            })
        };
        Config {
            ranks: v["ranks"].as_array().into_iter().flatten().filter_map(rank).collect(),
            prices: v["prices"].as_object().into_iter().flatten().filter_map(|(k, p)| Some((format!("minecraft:{k}"), p.as_u64()?))).collect(),
            reset_share: v["reset_share"].as_f64().unwrap_or(0.6),
            reset_minutes: v["reset_minutes"].as_u64().unwrap_or(5).max(1),
            plot_size: v["plot_size"].as_i64().unwrap_or(32).clamp(8, 128) as i32,
        }
    }
}

fn defaults() -> Value {
    json!({
        "reset_share": 0.6,
        "reset_minutes": 5,
        "plot_size": 32,
        "ranks": [
            {"name": "Pedra", "cost": 0, "mine": {"stone": 85, "coal_ore": 15}},
            {"name": "Cobre", "cost": 2_000, "mine": {"stone": 65, "coal_ore": 15, "copper_ore": 20}},
            {"name": "Ferro", "cost": 10_000, "mine": {"stone": 55, "copper_ore": 20, "iron_ore": 25}},
            {"name": "Ouro", "cost": 40_000, "mine": {"stone": 50, "iron_ore": 25, "gold_ore": 25}},
            {"name": "Diamante", "cost": 150_000, "mine": {"stone": 55, "gold_ore": 25, "diamond_ore": 20}},
            {"name": "Esmeralda", "cost": 500_000, "mine": {"stone": 50, "diamond_ore": 25, "emerald_ore": 25}},
        ],
        "prices": {
            "cobblestone": 1, "stone": 2, "coal": 5, "raw_copper": 4, "raw_iron": 14, "raw_gold": 25, "diamond": 70, "emerald": 120,
        },
    })
}
