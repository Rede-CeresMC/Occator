//! What is kept about each player, in `plugin_data/Practice/stats.json`.

use ceres_plugin::*;
use std::collections::BTreeMap;

const START_ELO: i64 = 1000;

#[derive(Default)]
pub struct Stats {
    players: BTreeMap<String, BTreeMap<String, i64>>,
    changed: bool,
}

impl Stats {
    pub fn load() -> Stats {
        let one = |v: &Value| v.as_object().into_iter().flatten().map(|(k, n)| (k.clone(), n.as_i64().unwrap_or(0))).collect();
        let file = Storage::read_json("stats.json");
        Stats { players: file.as_object().into_iter().flatten().map(|(n, s)| (n.clone(), one(s))).collect(), changed: false }
    }

    pub fn save(&mut self) {
        if std::mem::take(&mut self.changed) {
            if let Err(e) = Storage::write_json("stats.json", &json!(self.players)) {
                log(&e);
            }
        }
    }

    pub fn get(&self, player: &str, key: &str) -> i64 {
        let start = if key.starts_with("elo_") { START_ELO } else { 0 };
        self.players.get(player).and_then(|s| s.get(key)).copied().unwrap_or(start)
    }

    fn set(&mut self, player: &str, key: &str, value: i64) {
        self.players.entry(player.to_string()).or_default().insert(key.to_string(), value);
        self.changed = true;
    }

    /// Returns the killer's streak.
    pub fn kill(&mut self, killer: Option<&str>, dead: &str) -> i64 {
        self.set(dead, "deaths", self.get(dead, "deaths") + 1);
        self.set(dead, "streak", 0);
        let Some(k) = killer else { return 0 };
        let streak = self.get(k, "streak") + 1;
        self.set(k, "kills", self.get(k, "kills") + 1);
        self.set(k, "streak", streak);
        self.set(k, "best_streak", streak.max(self.get(k, "best_streak")));
        streak
    }

    /// Returns how many points changed hands.
    pub fn duel(&mut self, winner: &str, loser: &str, mode: &str) -> i64 {
        let key = format!("elo_{mode}");
        let (w, l) = (self.get(winner, &key), self.get(loser, &key));
        let expected = 1.0 / (1.0 + 10f64.powf((l - w) as f64 / 400.0));
        let points = (32.0 * (1.0 - expected)).round().max(1.0) as i64;
        self.set(winner, &key, w + points);
        self.set(loser, &key, (l - points).max(0));
        self.set(winner, "wins", self.get(winner, "wins") + 1);
        self.set(loser, "losses", self.get(loser, "losses") + 1);
        points
    }

    pub fn top(&self, key: &str) -> Vec<(&str, i64)> {
        let mut list: Vec<(&str, i64)> = self.players.iter().filter_map(|(n, s)| Some((n.as_str(), *s.get(key)?))).collect();
        list.sort_by_key(|(_, v)| -v);
        list.truncate(10);
        list
    }
}
