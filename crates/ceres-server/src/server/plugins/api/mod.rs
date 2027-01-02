//! The requests a plugin can make, by subject. Each is carried out on the spot and answered with a
//! JSON object: `{"ok": true}`, the values asked for, or `{"error": "why"}`.

use super::*;

mod area;
mod bulk;
pub(crate) use bulk::Written;
mod entity;
mod general;
mod inventory;
mod item;
pub(crate) use item::lock_of;
mod picture;
mod player;
mod storage;
mod world;

const EYE_HEIGHT: f32 = 1.62;
const DAY: u64 = 20 * 60 * 60 * 24;

impl Server {
    pub(super) fn plugin_request(&mut self, idx: usize, op: &str, a: &Value) -> Value {
        if let Some(answer) = self.plugin_own_request(idx, op, a) {
            return answer;
        }
        if a["later"] == true && self.plugins.depth > 0 && matches!(op, "world.explode" | "player.damage") {
            if self.plugins.later.len() >= 1000 {
                return json!({"error": "too many requests for the next tick"});
            }
            self.plugins.later.push((idx, op.into(), a.clone()));
            return json!({"ok": true});
        }
        let Some(plugin) = self.plugins.list.get(idx).map(|p| p.name.clone()) else {
            return json!({"error": "unknown plugin"});
        };
        let moved = self.request_to_real(op, a);
        let a = moved.as_ref().unwrap_or(a);
        let answer = match op.split_once('.').map(|(subject, _)| subject) {
            Some("player") => self.player_api(&plugin, op, a),
            Some("inv") => self.inventory_api(op, a),
            Some("world") => self.world_api(op, a),
            Some("block") => self.block_api(&plugin, op, a),
            Some("blocks") => self.blocks_api(op, a),
            Some("map") => self.map_api(&plugin, op, a),
            Some("entity") => self.entity_api(&plugin, op, a),
            Some("http") | Some("sql") => self.outside_api(&plugin, op, a),
            Some("plugin") => self.plugin_link_api(&plugin, op, a),
            Some("file") if op == "file.begin" => self.file_begin(idx, a),
            Some("file") => storage::file_api(&plugin, op, a),
            _ => return self.player_request(&plugin, op, a),
        };
        let mut answer = answer.unwrap_or_else(|e| json!({"error": e}));
        self.answer_to_plugin(op, a, &mut answer);
        answer
    }

    /// What concerns the plugin itself (commands, tasks) and plain reads.
    fn plugin_own_request(&mut self, idx: usize, op: &str, a: &Value) -> Option<Value> {
        let now = self.ticks;
        let key = a["key"].as_str().unwrap_or_default();
        let who = a["player"].as_str().and_then(|n| self.player_by_name(n));
        let p = self.plugins.list.get_mut(idx)?;
        Some(match op {
            "players" => {
                let names: Vec<&str> =
                    self.players.values().filter(|p| p.state == State::Spawned).map(|p| p.name.as_str()).collect();
                json!({"players": names})
            }
            "time" => general::time(),
            "random" => general::random(),
            "proxy_value" => json!({"value": self.proxy_values.get(key)}),
            "player_proxy_value" => {
                json!({"value": who.and_then(|s| self.players.get(&s)).and_then(|p| p.proxy_values.get(key))})
            }
            "protocol" => json!({"protocol": who.and_then(|s| self.players.get(&s)).map_or(0, |p| p.protocol)}),
            "has_permission" => {
                let node = a["permission"].as_str().unwrap_or_default();
                json!({"value": who.is_some_and(|s| self.player_has(s, node))})
            }
            "permissions" => match who.and_then(|s| self.players.get(&s)).map(|p| p.name.clone()) {
                Some(name) => self.resolved_of(&name).view(),
                None => json!({"op": false, "nodes": {}}),
            },
            "register_command" => {
                let command = match command::PluginCommand::read(a) {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("[Plugins] {}: {e}", p.name);
                        return Some(json!({"error": e}));
                    }
                };
                p.commands.retain(|c| c.name != command.name);
                p.commands.push(command);
                self.plugins.commands_changed = true;
                json!({"ok": true})
            }
            "listen" => {
                p.listen.extend(a["events"].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(String::from)));
                json!({"ok": true})
            }
            "unused" => {
                p.unused.extend(a["event"].as_str().map(String::from));
                json!({"ok": true})
            }
            "ignore_in" => {
                let texts = |k: &str| a[k].as_array().into_iter().flatten().filter_map(|e| e.as_str().map(String::from)).collect::<Vec<_>>();
                for event in texts("events") {
                    p.not_from.insert(event, texts("worlds").into_iter().collect());
                }
                json!({"ok": true})
            }
            "watch_moves" => {
                p.moves = Some(super::watch::MoveWatch::read(a));
                json!({"ok": true})
            }
            "listen_packets" => {
                p.packets = a["ids"].as_array().into_iter().flatten().filter_map(|v| v.as_u64()).map(|v| v as u32).collect();
                json!({"ok": true})
            }
            "schedule" => {
                if p.tasks.len() >= 1000 {
                    return Some(json!({"error": "too many tasks"}));
                }
                let id = p.next_task;
                p.next_task += 1;
                let delay = a["delay"].as_u64().unwrap_or(0).clamp(1, DAY);
                let period = a["period"].as_u64().map(|v| v.clamp(1, DAY));
                p.tasks.push(Task { id, due: now + delay, period });
                json!({"task": id})
            }
            "cancel_task" => {
                let id = a["task"].as_u64().unwrap_or(0) as u32;
                p.tasks.retain(|t| t.id != id);
                json!({"ok": true})
            }
            _ => return None,
        })
    }

    /// Screen, inventory and movement of one player, plus the server-wide messages.
    fn player_request(&mut self, plugin: &str, op: &str, a: &Value) -> Value {
        let target = a["player"].as_str().and_then(|n| self.player_by_name(n));
        let text = |k: &str| a[k].as_str().unwrap_or_default().to_string();
        match op {
            "log" => println!("[{plugin}] {}", text("text")),
            // ';' separates the fields of the answer in the server list
            "motd" => {
                self.cfg.motd = text("text").chars().filter(|c| *c != ';' && !c.is_control()).take(128).collect();
                self.update_status();
            }
            "join_message" => self.cfg.join_message = text("text"),
            "quit_message" => self.cfg.quit_message = text("text"),
            "broadcast" => self.broadcast(&protocol::system_message(&text("text")), |_, _| true),
            "message" => {
                if let Some(sid) = target {
                    self.reply(commands::Sender::Player(sid), &text("text"));
                }
            }
            "title" => {
                if let Some(sid) = target {
                    self.show_title(sid, text("title"), text("subtitle"), [10, 70, 20]);
                }
            }
            "teleport" => {
                if let Some(sid) = target {
                    let (x, y, z) = (a["x"].as_f64(), a["y"].as_f64(), a["z"].as_f64());
                    if let (Some(mut x), Some(mut y), Some(mut z)) = (x, y, z) {
                        if a["relative"].as_bool() == Some(true) {
                            let p = &self.players[&sid];
                            x += p.pos[0] as f64;
                            y += (p.pos[1] - EYE_HEIGHT) as f64;
                            z += p.pos[2] as f64;
                        }
                        if [x, y, z].iter().all(|v| v.is_finite() && v.abs() < 30_000_000.0) {
                            self.teleport(sid, [x as f32, y as f32, z as f32]);
                        }
                    }
                }
            }
            "give" => {
                if let (Some(sid), Some(item)) = (target, self.menu_item(&a["item"])) {
                    self.give_item(sid, item);
                }
            }
            "console_command" => self.run_command(commands::Sender::Console, &text("line")),
            "transfer" => {
                if let Some(p) = target.and_then(|s| self.players.get_mut(&s)) {
                    let port = a["port"].as_u64().filter(|&v| (1..=65535).contains(&v)).unwrap_or(19132) as u16;
                    p.out.push(protocol::transfer(&text("address"), port));
                }
            }
            "clear_inventory" => {
                if let Some(sid) = target {
                    if let Some(p) = self.players.get_mut(&sid) {
                        if a["ender"] == true {
                            p.inventory.ender.fill(ItemDesc::default());
                        } else {
                            p.inventory.clear();
                        }
                    }
                    self.sync_full_inventory(sid);
                    self.broadcast_equipment(sid);
                }
            }
            "menu_open" => {
                if let Some(sid) = target {
                    let size = if a["size"] == 54 { 54 } else { 27 };
                    let mut items = vec![ItemDesc::default(); size];
                    for it in a["items"].as_array().into_iter().flatten() {
                        let slot = it["slot"].as_u64().unwrap_or(u64::MAX) as usize;
                        if slot < size {
                            if let Some(item) = self.menu_item(it) {
                                items[slot] = item;
                            }
                        }
                    }
                    let mut free = vec![false; size];
                    for slot in a["free"].as_array().into_iter().flatten().filter_map(|v| v.as_u64()) {
                        if let Some(f) = free.get_mut(slot as usize) {
                            *f = true;
                        }
                    }
                    self.open_menu(sid, plugin, &text("id"), &text("title"), items, free);
                }
            }
            "menu_soon" => {
                if let Some(p) = target.and_then(|s| self.players.get_mut(&s)) {
                    p.ext.opens_double = true;
                }
            }
            "menu_set" => {
                if let Some(sid) = target {
                    let slot = a["slot"].as_u64().unwrap_or(u64::MAX) as usize;
                    let item = if a["item"].is_null() { Some(ItemDesc::default()) } else { self.menu_item(&a["item"]) };
                    if let Some(item) = item {
                        self.set_menu_item(sid, plugin, slot, item);
                    }
                }
            }
            "actionbar" => {
                if let Some(sid) = target {
                    self.show_tip(sid, "actionbar", &text("text"));
                }
            }
            "scoreboard" => {
                if let Some(p) = target.and_then(|s| self.players.get_mut(&s)) {
                    // only remembered here: the flush sends what changed (scoreboard.rs), so a plugin
                    // may call this every tick
                    p.sidebar_want = Some(if a["clear"].as_bool() == Some(true) {
                        None
                    } else {
                        let lines = a["lines"].as_array().into_iter().flatten().filter_map(|l| l.as_str());
                        Some((text("title"), lines.map(str::to_string).collect()))
                    });
                }
            }
            "bossbar" => {
                if let Some(p) = target.and_then(|s| self.players.get_mut(&s)) {
                    let bar = (a["clear"].as_bool() != Some(true)).then(|| super::super::ext::BossBar {
                        title: text("title").chars().take(128).collect(),
                        progress: (a["progress"].as_f64().unwrap_or(1.0) as f32).clamp(0.0, 1.0),
                        color: (a["color"].as_u64().unwrap_or(0) as u8).min(6),
                    });
                    p.show_bossbar(bar);
                }
            }
            "form" => {
                if let Some(sid) = target {
                    self.send_form(sid, plugin, &text("id"), &a["form"], &a["data"]);
                }
            }
            "menu_close" => {
                if let Some(sid) = target {
                    if self.players.get(&sid).and_then(|p| p.menu.as_ref()).is_some_and(|m| m.plugin == plugin) {
                        self.close_menu(sid, true, true);
                    }
                }
            }
            _ => {
                eprintln!("[Plugins] {plugin}: unknown request {op:?}");
                return json!({"error": format!("unknown request {op}")});
            }
        }
        json!({"ok": true})
    }
}
