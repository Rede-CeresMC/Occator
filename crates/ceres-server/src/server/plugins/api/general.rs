//! The clock, chance, and plugins talking to each other.

use super::*;

impl Server {
    pub(super) fn plugin_link_api(&mut self, plugin: &str, op: &str, a: &Value) -> Result<Value, String> {
        let name = a["name"].as_str().unwrap_or_default();
        match op {
            "plugin.list" => {
                let list: Vec<Value> = self
                    .plugins
                    .list
                    .iter()
                    .map(|p| json!({"name": p.name, "version": p.version, "enabled": p.enabled}))
                    .collect();
                Ok(json!({"plugins": list}))
            }
            // a question to another plugin, answered on the spot
            "plugin.call" => {
                let target = a["plugin"].as_str().unwrap_or_default();
                let idx = self.plugins.index_of(target).ok_or_else(|| format!("no plugin named {target}"))?;
                if !self.plugins.list[idx].enabled {
                    return Err(format!("{target} is disabled"));
                }
                let event = json!({"event": "request", "from": plugin, "name": name, "data": a["data"]});
                let answer = self.ask_plugin(idx, &event)?;
                Ok(json!({"answer": answer}))
            }
            // news for every other plugin
            "plugin.emit" => {
                let event = json!({"event": "plugin_event", "from": plugin, "name": name, "data": a["data"]});
                self.plugin_event_others(plugin, event);
                Ok(json!({"ok": true}))
            }
            // permissions of a player, online or not, while this plugin runs
            "plugin.grant" => {
                let player = a["player"].as_str().unwrap_or_default().to_string();
                let nodes: Vec<String> =
                    a["permissions"].as_array().into_iter().flatten().filter_map(|n| n.as_str()).map(str::to_ascii_lowercase).collect();
                if let Some(bad) = nodes.iter().find(|n| !crate::server::permissions::valid_node(n)) {
                    return Err(format!("bad permission {bad:?}"));
                }
                if self.perms.grant(plugin, &player, nodes) {
                    self.refresh_commands_of(&player);
                }
                Ok(json!({"ok": true}))
            }
            _ => Err(format!("unknown request {op}")),
        }
    }
}

pub(super) fn time() -> Value {
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    json!({"ms": ms})
}

pub(super) fn random() -> Value {
    json!({"value": rand::random::<u64>()})
}
