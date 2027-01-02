//! Plugins: Rust compiled to WebAssembly, run isolated (wasmi). A plugin that traps, loops or
//! eats memory is switched off instead of taking the server down.
//!
//! `plugins/` holds:
//! - folders with `plugin.yml` + `Cargo.toml`: compiled by the server (cargo, target
//!   wasm32-unknown-unknown) when it starts and on `/reload`;
//! - folders with `plugin.yml` + `plugin.wasm`, or loose `Name.wasm` files: used as they are.
//!
//! The plugin side (crates/ceres-plugin) sends JSON requests through one host function, carried
//! out on the spot: what a plugin reads right after a change is already the new value.
//! - `host.rs`: the WebAssembly instance and that function;
//! - `events.rs`: queueing, delivering and cancelling events;
//! - `coords.rs`: positions as plugins know them and as they really are;
//! - `command.rs`: the plugins' commands and their arguments;
//! - `outside.rs`: web requests and MySQL, in other threads;
//! - `api/`: the requests, by subject (player, inventory, world, entities...).

use super::*;
use ceres_protocol::ItemDesc;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

mod api;
pub(crate) use api::{Written, lock_of};
mod command;
mod coords;
mod events;
mod host;
mod outside;
mod watch;

pub(crate) const DIR: &str = "plugins";

/// A plugin ready to load: its name and compiled code.
pub(crate) struct PluginSource {
    pub name: String,
    pub version: String,
    pub wasm: Vec<u8>,
    /// plugins it needs, enabled before it (`depend:`)
    pub depend: Vec<String>,
    /// plugins enabled before it when they exist (`softdepend:`)
    pub after: Vec<String>,
    /// the most memory it may take, in MB (`memory:`)
    pub memory: usize,
}

/// ticks a refused use of an item stands for the clicks right after it
const SAME_TOUCH: u64 = 4;
/// ticks an identical form is not sent again
const SAME_FORM: u64 = 60;

/// A form a plugin sent, waiting for the answer.
pub(crate) struct PendingForm {
    pub plugin: String,
    pub id: String,
    /// "form", "modal" or "custom_form"
    pub kind: String,
    /// buttons (simple) or fields (custom)
    pub entries: usize,
    pub json: String,
    /// what the plugin wants back with the answer
    pub data: Value,
    pub at: u64,
}

/// A scheduled task: (id, due tick, repeat period)
pub(crate) struct Task {
    pub id: u32,
    pub due: u64,
    pub period: Option<u64>,
}

pub(crate) struct LoadedPlugin {
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub commands: Vec<command::PluginCommand>,
    /// plugins it cannot do without
    depend: Vec<String>,
    /// frequent events it asked for with `listen` (see events::OPT_IN)
    pub listen: HashSet<String>,
    /// events it has no method for: not sent any more
    pub unused: HashSet<String>,
    /// by event: worlds whose players' events it does not want (`ignore_in`)
    pub not_from: HashMap<String, HashSet<String>>,
    /// which steps it wants to know of (None: all)
    pub moves: Option<watch::MoveWatch>,
    /// packets of players it asked to see (`listen_packets`)
    pub packets: HashSet<u32>,
    pub tasks: Vec<Task>,
    next_task: u32,
    /// files another thread is reading for it: (number, what comes)
    pub readings: Vec<(u64, std::sync::mpsc::Receiver<Vec<u8>>)>,
    /// the WebAssembly instance; None while it is handling an event
    rt: Option<host::Runtime>,
    /// how much it costs: events handled and time spent, since it was loaded
    pub events: u64,
    pub busy: Duration,
    pub slowest: Duration,
    /// the same by event, over the last minutes (timings.rs)
    pub costs: super::timings::Costs,
    /// when it was last told that an event of it held the server
    pub slow_told: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Plugins {
    pub list: Vec<LoadedPlugin>,
    /// events waiting to be delivered: (plugin index, event)
    pub queue: std::collections::VecDeque<(usize, Value)>,
    /// requests to carry out at the next tick (`later`): (plugin index, name, fields)
    pub later: Vec<(usize, String, Value)>,
    /// how many events are being delivered, one inside the other
    pub depth: usize,
    /// time of the events inside the one being delivered: it belongs to other plugins
    inside: Duration,
    /// a /reload compiling in the background
    pub building: Option<std::sync::mpsc::Receiver<(Vec<PluginSource>, Vec<String>)>>,
    /// web requests and database
    pub outside: outside::Outside,
    /// a command was registered: the players' lists are sent again at the end of the tick
    pub commands_changed: bool,
}

impl Plugins {
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.list.iter().position(|p| p.name.eq_ignore_ascii_case(name))
    }
}

impl LoadedPlugin {
    fn new(src: PluginSource) -> Result<LoadedPlugin, String> {
        let rt = host::Runtime::new(&src.wasm, src.memory)?;
        Ok(LoadedPlugin {
            name: src.name,
            version: src.version,
            enabled: false,
            commands: Vec::new(),
            depend: src.depend,
            listen: HashSet::new(),
            unused: HashSet::new(),
            not_from: HashMap::new(),
            moves: None,
            packets: HashSet::new(),
            tasks: Vec::new(),
            next_task: 1,
            readings: Vec::new(),
            rt: Some(rt),
            events: 0,
            busy: Duration::ZERO,
            slowest: Duration::ZERO,
            costs: Default::default(),
            slow_told: None,
        })
    }

    fn switch_off(&mut self) {
        self.enabled = false;
        self.commands.clear();
        self.tasks.clear();
        self.listen.clear();
        self.packets.clear();
        self.readings.clear();
    }
}

/// plugin.yml: just `key: value` lines (name, version, description...).
fn read_plugin_yml(path: &Path) -> HashMap<String, String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.starts_with('#') {
                return None;
            }
            let (k, v) = l.split_once(':')?;
            // " # comment" at the end
            let v = if v.trim_start().starts_with(['"', '\'']) { v } else { v.split(" #").next().unwrap_or(v) };
            Some((k.trim().to_ascii_lowercase(), v.trim().trim_matches('"').trim_matches('\'').to_string()))
        })
        .collect()
}

/// The [package] name of a Cargo.toml.
fn crate_name(manifest: &Path) -> Option<String> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let mut in_package = false;
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_package = l == "[package]";
        } else if in_package {
            if let Some(v) = l.strip_prefix("name").map(str::trim).and_then(|v| v.strip_prefix('=')) {
                return Some(v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

/// Finds (and compiles when needed) every plugin of `plugins/`. Returns them and the errors.
pub(crate) fn build_all() -> (Vec<PluginSource>, Vec<String>) {
    let dir = Path::new(DIR);
    let mut out = Vec::new();
    let mut errors = Vec::new();
    if !dir.exists() {
        let _ = std::fs::create_dir_all(dir);
        return (out, errors);
    }
    let mut entries: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    entries.sort();
    for path in entries {
        let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if file_name.starts_with('.') {
            continue; // .build and other hidden folders
        }
        if path.is_file() {
            if path.extension().is_some_and(|e| e == "wasm") {
                let name = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                match std::fs::read(&path) {
                    Ok(wasm) => out.push(PluginSource { name, version: "?".into(), wasm, depend: vec![], after: vec![], memory: host::MEMORY }),
                    Err(e) => errors.push(format!("{file_name}: {e}")),
                }
            }
            continue;
        }
        let yml = read_plugin_yml(&path.join("plugin.yml"));
        let name = yml.get("name").cloned().unwrap_or_else(|| file_name.clone());
        let version = yml.get("version").cloned().unwrap_or_else(|| "?".into());
        let manifest = path.join("Cargo.toml");
        let wasm = if manifest.is_file() {
            match compile(&manifest) {
                Ok(w) => w,
                Err(e) => {
                    errors.push(format!("{name}: {e}"));
                    continue;
                }
            }
        } else if path.join("plugin.wasm").is_file() {
            match std::fs::read(path.join("plugin.wasm")) {
                Ok(w) => w,
                Err(e) => {
                    errors.push(format!("{name}: {e}"));
                    continue;
                }
            }
        } else {
            continue;
        };
        let names = |key: &str| -> Vec<String> {
            let list = yml.get(key).map(String::as_str).unwrap_or_default().trim_matches(['[', ']']);
            list.split(',').map(|n| n.trim().trim_matches(['"', '\'']).to_string()).filter(|n| !n.is_empty()).collect()
        };
        out.push(PluginSource { name, version, wasm, depend: names("depend"), after: names("softdepend"), memory: yml.get("memory").and_then(|m| m.parse().ok()).unwrap_or(host::MEMORY) });
    }
    (out, errors)
}

/// The order to enable plugins in: each after the ones it depends on, otherwise as they came.
/// The ones that cannot be (a dependency is missing, or they depend on each other) become errors.
fn in_order(mut sources: Vec<PluginSource>, errors: &mut Vec<String>) -> Vec<PluginSource> {
    fn has(list: &[PluginSource], name: &str) -> bool {
        list.iter().any(|s| s.name.eq_ignore_ascii_case(name))
    }
    let mut done: Vec<PluginSource> = Vec::new();
    while !sources.is_empty() {
        let ready = |s: &PluginSource, soft: bool| {
            s.depend.iter().all(|d| has(&done, d)) && (!soft || s.after.iter().all(|d| !has(&sources, d)))
        };
        let next = sources.iter().position(|s| ready(s, true)).or_else(|| sources.iter().position(|s| ready(s, false)));
        let Some(i) = next else {
            for s in &sources {
                let missing: Vec<&str> = s.depend.iter().filter(|d| !has(&done, d)).map(String::as_str).collect();
                errors.push(format!("{}: not loaded, it needs {}", s.name, missing.join(", ")));
            }
            break;
        };
        done.push(sources.remove(i));
    }
    done
}

/// `cargo build` of one plugin; returns its .wasm.
fn compile(manifest: &Path) -> Result<Vec<u8>, String> {
    let krate = crate_name(manifest).ok_or("Cargo.toml without [package] name")?;
    let target_dir = Path::new(DIR).join(".build");
    println!("[Plugins] compiling {krate}...");
    let output = std::process::Command::new("cargo")
        .args(["build", "--release", "--target", "wasm32-unknown-unknown", "--manifest-path"])
        .arg(manifest)
        .env("CARGO_TARGET_DIR", &target_dir)
        .output()
        .map_err(|e| format!("cannot run cargo (is Rust installed?): {e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        // the first error lines are the useful ones
        let first: Vec<&str> = err.lines().filter(|l| !l.trim_start().starts_with("Compiling")).take(25).collect();
        return Err(format!("compilation failed:\n{}", first.join("\n")));
    }
    let wasm = target_dir.join("wasm32-unknown-unknown").join("release").join(format!("{}.wasm", krate.replace('-', "_")));
    std::fs::read(&wasm).map_err(|e| format!("{}: {e} (is crate-type = [\"cdylib\"] set?)", wasm.display()))
}

impl Server {
    /// Loads compiled plugins and enables them.
    pub(crate) fn load_plugins(&mut self, sources: Vec<PluginSource>, mut errors: Vec<String>) {
        let sources = in_order(sources, &mut errors);
        for e in errors {
            eprintln!("[Plugins] {e}");
        }
        for src in sources {
            if self.plugins.index_of(&src.name).is_some() {
                eprintln!("[Plugins] two plugins named {}: the second was skipped", src.name);
                continue;
            }
            let name = src.name.clone();
            match LoadedPlugin::new(src) {
                Ok(p) => {
                    self.plugins.list.push(p);
                    let idx = self.plugins.list.len() - 1;
                    self.enable_plugin(idx);
                }
                Err(e) => eprintln!("[Plugins] {name}: {e}"),
            }
        }
        self.plugins.commands_changed = false;
        self.broadcast_available_commands();
    }

    pub(crate) fn enable_plugin(&mut self, idx: usize) {
        let Some(p) = self.plugins.list.get_mut(idx) else { return };
        if p.enabled {
            return;
        }
        let (name, depend) = (p.name.clone(), p.depend.clone());
        // one that failed to start does not take the others with it by surprise
        if let Some(d) = depend.iter().find(|d| !self.plugins.index_of(d).is_some_and(|i| self.plugins.list[i].enabled)) {
            eprintln!("[Plugins] {name} not enabled: it needs {d}");
            return;
        }
        let p = &mut self.plugins.list[idx];
        p.enabled = true;
        println!("[Plugins] {} v{} enabled", p.name, p.version);
        self.plugin_event(idx, json!({"event": "enable"}));
        // players already online count as joining
        let names: Vec<String> = self.players.values().filter(|p| p.state == State::Spawned).map(|p| p.name.clone()).collect();
        for n in names {
            self.plugin_event(idx, json!({"event": "join", "player": n}));
        }
    }

    /// Switches a plugin off: it gets on_disable, its menus close and its commands go away.
    pub(crate) fn disable_plugin(&mut self, idx: usize) {
        let Some(p) = self.plugins.list.get(idx) else { return };
        if !p.enabled {
            return;
        }
        let name = p.name.clone();
        // before on_disable: what players left in a menu must reach the plugin while it can save it
        let with_menu: Vec<SessionId> = self
            .players
            .iter()
            .filter(|(_, q)| q.menu.as_ref().is_some_and(|m| m.plugin == name))
            .map(|(s, _)| *s)
            .collect();
        for sid in with_menu {
            self.close_menu(sid, true, true);
        }
        self.plugin_event(idx, json!({"event": "disable"}));
        self.remove_puppets_of(&name);
        self.perms.take_back(&name);
        if let Some(p) = self.plugins.list.get_mut(idx) {
            p.switch_off();
        }
        for q in self.players.values_mut() {
            q.forms.retain(|_, f| f.plugin != name);
        }
        println!("[Plugins] {name} disabled");
    }

    pub(super) fn disable_plugin_after_error(&mut self, idx: usize) {
        let Some(p) = self.plugins.list.get_mut(idx) else { return };
        p.switch_off();
        let name = p.name.clone();
        self.remove_puppets_of(&name);
        self.perms.take_back(&name);
        let with_menu: Vec<SessionId> = self
            .players
            .iter()
            .filter(|(_, q)| q.menu.as_ref().is_some_and(|m| m.plugin == name))
            .map(|(s, _)| *s)
            .collect();
        for sid in with_menu {
            self.close_menu(sid, true, false);
        }
        self.broadcast_available_commands();
    }

    /// "item_use": the player uses the item in hand, in the air or `on` a block and one of its sides. False
    /// if a plugin cancelled it.
    pub(crate) fn item_use_allowed(&mut self, sid: SessionId, on: Option<([i32; 3], u8)>) -> bool {
        let Some(p) = self.players.get(&sid) else { return true };
        let held = p.inventory.held_item();
        if held.is_empty() {
            return true;
        }
        let item = self.gd.items_by_id.get(&held.id).map(|i| i.name.clone()).unwrap_or_default();
        let name = p.name.clone();
        if self.on_cooldown(sid, &format!("plugin:{item}")) {
            if let Some(p) = self.players.get_mut(&sid) {
                // the client may think it used it
                p.out.push(protocol::inventory_content(protocol::window::INVENTORY as u32, &p.inventory.main));
            }
            return false;
        }
        // one touch arrives as a click on the block and another in the air: a plugin that already
        // took it is not asked again
        let (id, now) = (held.id, self.ticks);
        if p.ext.refused_use.is_some_and(|(it, at)| it == id && now < at + SAME_TOUCH) {
            self.give_back_thrown(sid, &item);
            return false;
        }
        let world = p.world;
        let mut ev = json!({"event": "item_use", "player": name, "item": item});
        if let Some((pos, face)) = on.filter(|_| self.any_listener("item_use")) {
            let block = self.worlds.worlds[world].get_block(pos, &self.gd);
            ev = self.block_event_json("item_use", sid, world, pos, block);
            ev["item"] = json!(item);
            ev["face"] = json!(face);
        }
        let allowed = self.plugins_allow(ev);
        if let Some(p) = self.players.get_mut(&sid) {
            p.ext.refused_use = (!allowed).then_some((id, now));
        }
        if !allowed {
            self.give_back_thrown(sid, &item);
        }
        allowed
    }

    /// The game takes what is thrown out of the hand before asking: it is told what is really there.
    fn give_back_thrown(&mut self, sid: SessionId, item: &str) {
        if !projectiles::leaves_the_hand(item) {
            return;
        }
        if let Some(p) = self.players.get_mut(&sid) {
            let slot = (p.inventory.held_slot as usize).min(8);
            p.out.push(protocol::inventory_slot(protocol::window::INVENTORY as u32, slot as u32, &p.inventory.main[slot]));
        }
    }

    /// "item_drop": the player throws item `id` on the ground. False if a plugin cancelled it.
    pub(crate) fn item_drop_allowed(&mut self, sid: SessionId, id: i16) -> bool {
        let Some(p) = self.players.get(&sid) else { return true };
        let item = self.gd.items_by_id.get(&id).map(|i| i.name.clone()).unwrap_or_default();
        let name = p.name.clone();
        self.plugins_allow(json!({"event": "item_drop", "player": name, "item": item}))
    }

    pub(crate) fn player_by_name(&self, name: &str) -> Option<SessionId> {
        let sid = self.by_name.get(&name.to_ascii_lowercase())?;
        self.players.get(sid).filter(|p| p.state == State::Spawned).map(|_| *sid)
    }

    pub(super) fn send_form(&mut self, sid: SessionId, plugin: &str, id: &str, form: &Value, data: &Value) {
        let kind = form["type"].as_str().unwrap_or_default().to_string();
        let entries = match kind.as_str() {
            "form" => form["buttons"].as_array().map_or(0, |a| a.len()),
            "custom_form" => form["content"].as_array().map_or(0, |a| a.len()),
            "modal" => 2,
            _ => return,
        };
        let json = form.to_string();
        if json.len() > 256 * 1024 {
            return;
        }
        let form_id = self.next_form_id;
        self.next_form_id = self.next_form_id.wrapping_add(1).max(1);
        let Some(p) = self.players.get_mut(&sid) else { return };
        // the same form again while the first is on its way: one X would not close both
        let now = self.ticks;
        if p.forms.values().any(|f| f.json == json && f.data == *data && now < f.at + SAME_FORM) {
            return;
        }
        // the client shows one at a time: one that was never answered gives its place to the new one
        while p.forms.len() >= 16 {
            let Some(oldest) = p.forms.iter().min_by_key(|(_, f)| f.at).map(|(id, _)| *id) else { break };
            p.forms.remove(&oldest);
        }
        p.forms.insert(form_id, PendingForm { plugin: plugin.to_string(), id: id.to_string(), kind, entries, json: json.clone(), data: data.clone(), at: now });
        p.out.push(protocol::modal_form_request(form_id, &json));
        let links = form["buttons"].as_array().is_some_and(|b| b.iter().any(|b| b["image"]["type"] == "url"));
        p.ext.form_images = if links { 5 } else { 0 };
    }

    /// Takes every form away from the screen; the plugins hear that they were closed.
    pub(crate) fn close_forms(&mut self, sid: SessionId) {
        let Some(p) = self.players.get_mut(&sid).filter(|p| !p.forms.is_empty()) else { return };
        p.out.push(protocol::close_forms());
        p.ext.form_images = 0;
        let (name, forms) = (p.name.clone(), std::mem::take(&mut p.forms));
        for f in forms.into_values() {
            if let Some(idx) = self.plugins.index_of(&f.plugin) {
                self.plugin_event(idx, json!({"event": "form", "player": name, "form": f.id, "kind": f.kind, "response": null, "data": f.data}));
            }
        }
    }

    /// The client only draws a form's link images when something else on the screen changes (MCPE-52950): the
    /// attributes, sent again a few times after the form, do that without changing anything.
    pub(crate) fn tick_form_images(&mut self) {
        if self.ticks % 10 != 0 {
            return;
        }
        for p in self.players.values_mut().filter(|p| p.ext.form_images > 0) {
            p.ext.form_images -= 1;
            let pk = p.vitals_packet();
            p.out.push(pk);
        }
    }

    /// The answer to a form: checked against what was sent, then given to the plugin.
    pub(crate) fn on_form_response(&mut self, sid: SessionId, form_id: u32, data: Option<String>) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let Some(f) = p.forms.remove(&form_id) else { return };
        let name = p.name.clone();
        let answer: Value = data.as_deref().and_then(|d| serde_json::from_str(d.trim()).ok()).unwrap_or(Value::Null);
        let valid = match (f.kind.as_str(), &answer) {
            (_, Value::Null) => Value::Null,
            ("form", Value::Number(n)) if n.as_u64().is_some_and(|i| (i as usize) < f.entries) => answer.clone(),
            ("modal", Value::Bool(_)) => answer.clone(),
            // some clients add values at the end: keep one per field
            ("custom_form", Value::Array(a)) if a.len() >= f.entries => Value::Array(a[..f.entries].to_vec()),
            _ => Value::Null,
        };
        if let Some(idx) = self.plugins.index_of(&f.plugin) {
            self.plugin_event(idx, json!({"event": "form", "player": name, "form": f.id, "kind": f.kind, "response": valid, "data": f.data}));
        }
    }

    /// Adds an item to the player's inventory; the rest drops at their feet.
    pub(crate) fn give_item(&mut self, sid: SessionId, item: ItemDesc) {
        let Some(p) = self.players.get_mut(&sid) else { return };
        let (changed, leftover) = p.inventory.add_item(item.clone(), &self.gd);
        for s in &changed {
            let idx = *s as usize;
            p.out.push(protocol::inventory_slot(protocol::window::INVENTORY as u32, idx as u32, &p.inventory.main[idx]));
        }
        if changed.contains(&p.inventory.held_slot) {
            self.broadcast_equipment(sid);
        }
        if leftover > 0 {
            let mut rest = item;
            rest.count = leftover;
            self.drop_from_player(sid, rest);
        }
    }

    /// `/plugins`, `/reload`, `/plugin enable|disable <name>`
    pub(crate) fn plugin_admin_command(&mut self, sender: commands::Sender, name: &str, args: &[&str]) {
        match name {
            "plugins" => {
                let list: Vec<String> = self
                    .plugins
                    .list
                    .iter()
                    .map(|p| format!("{}{} v{}", if p.enabled { "§a" } else { "§c" }, p.name, p.version))
                    .collect();
                let msg = if list.is_empty() {
                    "§7Nenhum plugin carregado (pasta plugins/).".to_string()
                } else {
                    format!("§6Plugins ({}):§r {}", list.len(), list.join("§r, "))
                };
                self.reply(sender, &msg);
            }
            "reload" => {
                if self.plugins.building.is_some() {
                    return self.reply(sender, "§eJá está recarregando...");
                }
                // what a plugin sets comes after this, when it is enabled again
                let file = crate::config::Config::load(std::path::Path::new("server.properties"));
                (self.cfg.join_message, self.cfg.quit_message) = (file.join_message, file.quit_message);
                self.reply(sender, "§eRecarregando plugins (compilando se precisar)...");
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(build_all());
                });
                self.plugins.building = Some(rx);
            }
            "plugin" => {
                let usage = "§cUso: /plugin <enable|disable> <nome>";
                let (Some(action), Some(pname)) = (args.first(), args.get(1)) else { return self.reply(sender, usage) };
                let Some(idx) = self.plugins.index_of(pname) else {
                    return self.reply(sender, &format!("§cPlugin não encontrado: {pname}"));
                };
                match action.to_ascii_lowercase().as_str() {
                    "enable" | "ligar" => self.enable_plugin(idx),
                    "disable" | "desligar" => self.disable_plugin(idx),
                    _ => return self.reply(sender, usage),
                }
                self.broadcast_available_commands();
                let state = if self.plugins.list[idx].enabled { "§aligado" } else { "§cdesligado" };
                let pname = self.plugins.list[idx].name.clone();
                self.reply(sender, &format!("§ePlugin {pname} {state}§e."));
            }
            _ => {}
        }
    }

    /// A finished /reload: the old plugins go, the new ones come.
    pub(crate) fn poll_plugin_reload(&mut self) {
        let Some(rx) = &self.plugins.building else { return };
        let Ok((sources, errors)) = rx.try_recv() else { return };
        self.plugins.building = None;
        // the ones others depend on go last
        for idx in (0..self.plugins.list.len()).rev() {
            self.disable_plugin(idx);
        }
        self.plugins.list.clear();
        let count = sources.len() + errors.len();
        self.load_plugins(sources, errors);
        let loaded = self.plugins.list.iter().filter(|p| p.enabled).count();
        let failed = count - loaded.min(count);
        let msg = format!("§aPlugins recarregados: {loaded} de {count} ligados{}.", if failed > 0 {
            format!(", §c{failed} com erro (veja o console)")
        } else {
            String::new()
        });
        println!("[Plugins] reloaded: {loaded}/{count} enabled, {failed} failed");
        let ops: Vec<SessionId> = self.players.iter().filter(|(_, p)| p.op).map(|(s, _)| *s).collect();
        for sid in ops {
            self.reply(commands::Sender::Player(sid), &msg);
        }
    }

    /// Delivers the tasks that are due.
    pub(crate) fn tick_plugin_tasks(&mut self) {
        self.poll_outside();
        if std::mem::take(&mut self.plugins.commands_changed) {
            self.broadcast_available_commands();
        }
        // no plugin is running here: the one that asked is told of the damage like the others
        for (idx, op, a) in std::mem::take(&mut self.plugins.later) {
            if self.plugins.list.get(idx).is_some_and(|p| p.enabled) {
                self.plugin_request(idx, &op, &a);
            }
        }
        let now = self.ticks;
        for idx in 0..self.plugins.list.len() {
            let p = &mut self.plugins.list[idx];
            if !p.enabled {
                continue;
            }
            let mut due = Vec::new();
            p.tasks.retain_mut(|t| {
                if t.due > now {
                    return true;
                }
                due.push(t.id);
                match t.period {
                    Some(period) => {
                        t.due = now + period;
                        true
                    }
                    None => false,
                }
            });
            for id in due {
                self.plugin_event(idx, json!({"event": "task", "task": id}));
            }
        }
    }

    /// The plugins get their last event before the server stops.
    pub(crate) fn disable_all_plugins(&mut self) {
        for idx in (0..self.plugins.list.len()).rev() {
            self.disable_plugin(idx);
        }
        self.finish_outside();
    }
}
