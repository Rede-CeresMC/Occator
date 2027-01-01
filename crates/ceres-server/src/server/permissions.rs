//! Permissions with groups (`permissions.json`, edited by hand or with `/perm`).
//!
//! ```json
//! {
//!   "groups": {
//!     "default": { "permissions": ["occator.command.help", "occator.command.list"] },
//!     "vip":     { "inherits": ["default"], "permissions": ["occator.command.tp"] },
//!     "mod":     { "inherits": ["vip"], "permissions": ["occator.command.*", "-occator.command.stop"] }
//!   },
//!   "players": { "steve": { "groups": ["mod"], "permissions": ["-occator.command.ban"] } }
//! }
//! ```
//!
//! - a node is a dotted name; `*` (everything) and `a.b.*` (everything under `a.b`) are wildcards;
//!   `-node` takes a permission away;
//! - every player is in `default`; a group's own entries win over the groups it inherits from, and
//!   the player's own entries win over all groups; the most specific node decides;
//! - operators (ops.txt) have every permission;
//! - built-in commands need `occator.command.<name>`; plugin commands are open to everyone (the
//!   plugin asks `has_permission` itself);
//! - `occator.shortcuts` gives the chat of the game its buttons of an operator (time, weather,
//!   teleport, spawn), which still need the permission of each command.

use super::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub(crate) const FILE: &str = "permissions.json";
pub(crate) const DEFAULT_GROUP: &str = "default";
/// commands everyone could use before groups existed
const DEFAULT_COMMANDS: [&str; 5] = ["help", "list", "worlds", "tps", "plugins"];

#[derive(Clone, Default, Debug)]
pub(crate) struct Group {
    pub inherits: Vec<String>,
    pub permissions: Vec<String>,
}

#[derive(Clone, Default, Debug)]
pub(crate) struct User {
    pub groups: Vec<String>,
    pub permissions: Vec<String>,
}

#[derive(Default)]
pub(crate) struct Permissions {
    pub groups: BTreeMap<String, Group>,
    /// by lowercase player name
    pub users: BTreeMap<String, User>,
    /// what plugins gave, by lowercase player name and plugin; not saved: the plugin gives it again
    granted: HashMap<String, BTreeMap<String, Vec<String>>>,
    /// resolved permissions by lowercase player name (cleared on every change)
    cache: HashMap<String, Arc<Resolved>>,
}

/// What one player may do: node -> allowed, after groups, inheritance and their own entries.
#[derive(Default, Debug)]
pub(crate) struct Resolved {
    pub op: bool,
    nodes: HashMap<String, bool>,
}

impl Resolved {
    /// For a plugin that has many to look at: see `Permissions` in ceres-plugin, which matches them the same way.
    pub(crate) fn view(&self) -> Value {
        json!({"op": self.op, "nodes": if self.op { Default::default() } else { self.nodes.clone() }})
    }

    pub(crate) fn has(&self, node: &str) -> bool {
        if self.op {
            return true;
        }
        let node = node.to_ascii_lowercase();
        if let Some(v) = self.nodes.get(&node) {
            return *v;
        }
        // a.b.c -> a.b.* -> a.* -> *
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

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str()).map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default()
}

/// A permission node as typed: letters, digits, `_`, `-`, `.`, `*`, optionally starting with `-`.
pub(crate) fn valid_node(node: &str) -> bool {
    let n = node.strip_prefix('-').unwrap_or(node);
    !n.is_empty() && n.len() <= 128 && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '*'))
}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 32 && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

impl Permissions {
    pub(crate) fn default_file() -> Permissions {
        let mut p = Permissions::default();
        p.groups.insert(
            DEFAULT_GROUP.into(),
            Group { inherits: Vec::new(), permissions: DEFAULT_COMMANDS.iter().map(|c| format!("occator.command.{c}")).collect() },
        );
        p
    }

    pub(crate) fn from_json(v: &Value) -> Permissions {
        let mut p = Permissions::default();
        if let Some(groups) = v["groups"].as_object() {
            for (name, g) in groups {
                p.groups.insert(
                    name.to_ascii_lowercase(),
                    Group { inherits: strings(&g["inherits"]), permissions: strings(&g["permissions"]) },
                );
            }
        }
        if let Some(users) = v["players"].as_object() {
            for (name, u) in users {
                p.users.insert(name.to_ascii_lowercase(), User { groups: strings(&u["groups"]), permissions: strings(&u["permissions"]) });
            }
        }
        p.groups.entry(DEFAULT_GROUP.into()).or_default();
        p
    }

    pub(crate) fn to_json(&self) -> Value {
        let groups: serde_json::Map<String, Value> = self
            .groups
            .iter()
            .map(|(n, g)| (n.clone(), json!({"inherits": g.inherits, "permissions": g.permissions})))
            .collect();
        let players: serde_json::Map<String, Value> = self
            .users
            .iter()
            .filter(|(_, u)| !u.groups.is_empty() || !u.permissions.is_empty())
            .map(|(n, u)| (n.clone(), json!({"groups": u.groups, "permissions": u.permissions})))
            .collect();
        json!({"groups": groups, "players": players})
    }

    /// Reads the file, creating it with the default group when it does not exist.
    pub(crate) fn load() -> Result<Permissions, String> {
        match std::fs::read_to_string(FILE) {
            Ok(text) => {
                let v: Value = serde_json::from_str(&text).map_err(|e| format!("{FILE}: {e}"))?;
                Ok(Permissions::from_json(&v))
            }
            Err(_) => {
                let p = Permissions::default_file();
                p.save();
                Ok(p)
            }
        }
    }

    pub(crate) fn save(&self) {
        let text = serde_json::to_string_pretty(&self.to_json()).unwrap_or_default();
        if let Err(e) = std::fs::write(FILE, text + "\n") {
            eprintln!("[Permissions] could not save {FILE}: {e}");
        }
    }

    pub(crate) fn changed(&mut self) {
        self.cache.clear();
        self.save();
    }

    /// The group and its parents, parents first (each once; loops are cut).
    fn chain(&self, group: &str, out: &mut Vec<String>, depth: usize) {
        if depth > 32 || out.iter().any(|g| g == group) {
            return;
        }
        let Some(g) = self.groups.get(group) else { return };
        for parent in &g.inherits {
            self.chain(parent, out, depth + 1);
        }
        if !out.iter().any(|g| g == group) {
            out.push(group.to_string());
        }
    }

    /// The groups a player is in, `default` first.
    pub(crate) fn groups_of(&self, player: &str) -> Vec<String> {
        let mut out = vec![DEFAULT_GROUP.to_string()];
        if let Some(u) = self.users.get(&player.to_ascii_lowercase()) {
            for g in &u.groups {
                if !out.contains(g) {
                    out.push(g.clone());
                }
            }
        }
        out
    }

    /// `plugin` decides what a player may do, on top of the groups of the file (replaces what it
    /// gave before; empty takes it back). False when it had already given exactly this.
    pub(crate) fn grant(&mut self, plugin: &str, player: &str, nodes: Vec<String>) -> bool {
        let key = player.to_ascii_lowercase();
        if self.granted.get(&key).and_then(|g| g.get(plugin)).map_or(nodes.is_empty(), |had| *had == nodes) {
            return false;
        }
        self.cache.remove(&key);
        let given = self.granted.entry(key.clone()).or_default();
        if nodes.is_empty() {
            given.remove(plugin);
        } else {
            given.insert(plugin.to_string(), nodes);
        }
        if given.is_empty() {
            self.granted.remove(&key);
        }
        true
    }

    /// The plugin stopped: nothing it gave stays.
    pub(crate) fn take_back(&mut self, plugin: &str) {
        self.granted.retain(|_, g| {
            g.remove(plugin);
            !g.is_empty()
        });
        self.cache.clear();
    }

    pub(crate) fn resolve(&mut self, player: &str, op: bool) -> Arc<Resolved> {
        let key = player.to_ascii_lowercase();
        if let Some(r) = self.cache.get(&key).filter(|r| r.op == op) {
            return r.clone();
        }
        let mut order = Vec::new();
        for g in self.groups_of(&key) {
            self.chain(&g, &mut order, 0);
        }
        let mut nodes = HashMap::new();
        let apply = |nodes: &mut HashMap<String, bool>, entries: &[String]| {
            for e in entries {
                match e.strip_prefix('-') {
                    Some(n) => nodes.insert(n.to_string(), false),
                    None => nodes.insert(e.clone(), true),
                };
            }
        };
        for g in &order {
            apply(&mut nodes, &self.groups[g].permissions);
        }
        if let Some(u) = self.users.get(&key) {
            apply(&mut nodes, &u.permissions);
        }
        for list in self.granted.get(&key).into_iter().flat_map(|g| g.values()) {
            apply(&mut nodes, list);
        }
        let r = Arc::new(Resolved { op, nodes });
        self.cache.insert(key, r.clone());
        r
    }
}

impl Server {
    /// Whether `sender` may use the built-in command `name`.
    pub(crate) fn can_use_command(&mut self, sender: commands::Sender, name: &str) -> bool {
        match sender {
            commands::Sender::Console => true,
            commands::Sender::Player(sid) => self.player_has(sid, &format!("occator.command.{name}")),
        }
    }

    pub(crate) fn player_has(&mut self, sid: SessionId, node: &str) -> bool {
        let Some(p) = self.players.get(&sid) else { return false };
        let (name, op) = (p.name.clone(), p.op);
        self.perms.resolve(&name, op).has(node)
    }

    /// Resolved permissions of a player by name (online or not).
    pub(crate) fn resolved_of(&mut self, name: &str) -> Arc<Resolved> {
        let op = self.is_op(name);
        self.perms.resolve(name, op)
    }

    /// `/perm ...`
    pub(crate) fn perm_command(&mut self, sender: commands::Sender, args: &[&str]) {
        let usage = "§cUso: /perm group <grupo> <info|create|delete|add|remove|parent> ...\n\
                     §c/perm group list · /perm user <jogador> <info|add|remove|group> ...\n\
                     §c/perm check <jogador> <permissão> · /perm reload";
        let lower: Vec<String> = args.iter().map(|a| a.to_ascii_lowercase()).collect();
        let a: Vec<&str> = lower.iter().map(String::as_str).collect();
        let msg: String = match a.as_slice() {
            ["reload"] => match Permissions::load() {
                Ok(mut p) => {
                    p.granted = std::mem::take(&mut self.perms.granted);
                    self.perms = p;
                    self.reload_ops();
                    self.broadcast_available_commands();
                    "§aPermissões recarregadas.".into()
                }
                Err(e) => format!("§c{e}"),
            },
            ["group", "list"] | ["groups"] => {
                let names: Vec<String> = self.perms.groups.keys().cloned().collect();
                format!("§6Grupos:§r {}", names.join(", "))
            }
            ["group", g, "info"] => match self.perms.groups.get(*g) {
                Some(gr) => format!(
                    "§6Grupo {g}§r\n§7herda de:§r {}\n§7permissões:§r {}",
                    if gr.inherits.is_empty() { "-".into() } else { gr.inherits.join(", ") },
                    if gr.permissions.is_empty() { "-".into() } else { gr.permissions.join(", ") }
                ),
                None => format!("§cO grupo {g} não existe."),
            },
            ["group", g, "create"] => {
                if !valid_name(g) {
                    "§cNome de grupo inválido.".into()
                } else if self.perms.groups.contains_key(*g) {
                    format!("§cO grupo {g} já existe.")
                } else {
                    self.perms.groups.insert(g.to_string(), Group::default());
                    self.perms.changed();
                    format!("§aGrupo {g} criado.")
                }
            }
            ["group", g, "delete"] => {
                if *g == DEFAULT_GROUP {
                    "§cO grupo default não pode ser apagado.".into()
                } else if self.perms.groups.remove(*g).is_some() {
                    for gr in self.perms.groups.values_mut() {
                        gr.inherits.retain(|p| p != g);
                    }
                    for u in self.perms.users.values_mut() {
                        u.groups.retain(|p| p != g);
                    }
                    self.perms.changed();
                    format!("§aGrupo {g} apagado.")
                } else {
                    format!("§cO grupo {g} não existe.")
                }
            }
            ["group", g, op @ ("add" | "remove"), node] => {
                if !valid_node(node) {
                    "§cPermissão inválida.".into()
                } else if let Some(gr) = self.perms.groups.get_mut(*g) {
                    let had = gr.permissions.iter().any(|p| p == node);
                    gr.permissions.retain(|p| p != node);
                    if *op == "add" {
                        gr.permissions.push(node.to_string());
                    }
                    self.perms.changed();
                    match (*op, had) {
                        ("add", _) => format!("§a{node} adicionada ao grupo {g}."),
                        (_, true) => format!("§a{node} tirada do grupo {g}."),
                        _ => format!("§eO grupo {g} não tinha {node}."),
                    }
                } else {
                    format!("§cO grupo {g} não existe.")
                }
            }
            ["group", g, "parent", op @ ("add" | "remove"), parent] => {
                if !self.perms.groups.contains_key(*parent) {
                    format!("§cO grupo {parent} não existe.")
                } else if g == parent {
                    "§cUm grupo não pode herdar de si mesmo.".into()
                } else if let Some(gr) = self.perms.groups.get_mut(*g) {
                    gr.inherits.retain(|p| p != parent);
                    if *op == "add" {
                        gr.inherits.push(parent.to_string());
                    }
                    self.perms.changed();
                    format!("§aGrupo {g} agora herda de: {}", self.perms.groups[*g].inherits.join(", "))
                } else {
                    format!("§cO grupo {g} não existe.")
                }
            }
            ["user", u, "info"] => {
                let groups = self.perms.groups_of(u);
                let own = self.perms.users.get(*u).map(|x| x.permissions.join(", ")).unwrap_or_default();
                let op = self.is_op(u);
                format!(
                    "§6{u}§r{}\n§7grupos:§r {}\n§7permissões próprias:§r {}",
                    if op { " §c(operador: tem todas)" } else { "" },
                    groups.join(", "),
                    if own.is_empty() { "-".into() } else { own }
                )
            }
            ["user", u, op @ ("add" | "remove"), node] => {
                if !valid_name(u) || !valid_node(node) {
                    "§cJogador ou permissão inválida.".into()
                } else {
                    let user = self.perms.users.entry(u.to_string()).or_default();
                    user.permissions.retain(|p| p != node);
                    if *op == "add" {
                        user.permissions.push(node.to_string());
                    }
                    self.perms.changed();
                    self.refresh_commands_of(u);
                    if *op == "add" { format!("§a{u} recebeu {node}.") } else { format!("§a{node} tirada de {u}.") }
                }
            }
            ["user", u, "group", op @ ("add" | "remove"), g] => {
                if !self.perms.groups.contains_key(*g) {
                    format!("§cO grupo {g} não existe.")
                } else if *g == DEFAULT_GROUP {
                    "§eTodo jogador já está no grupo default.".into()
                } else if !valid_name(u) {
                    "§cNome de jogador inválido.".into()
                } else {
                    let user = self.perms.users.entry(u.to_string()).or_default();
                    user.groups.retain(|x| x != g);
                    if *op == "add" {
                        user.groups.push(g.to_string());
                    }
                    self.perms.changed();
                    self.refresh_commands_of(u);
                    if *op == "add" { format!("§a{u} entrou no grupo {g}.") } else { format!("§a{u} saiu do grupo {g}.") }
                }
            }
            ["check", u, node] => {
                let r = self.resolved_of(u);
                if r.has(node) { format!("§a{u} tem {node}.") } else { format!("§c{u} não tem {node}.") }
            }
            _ => usage.into(),
        };
        self.reply(sender, &msg);
    }

    /// A player whose permissions changed sees the commands they may now use.
    pub(crate) fn refresh_commands_of(&mut self, name: &str) {
        let sid = self.players.iter().find(|(_, p)| p.name.eq_ignore_ascii_case(name)).map(|(s, _)| *s);
        if let Some(sid) = sid {
            self.send_available_commands(sid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Permissions {
        Permissions::from_json(&json!({
            "groups": {
                "default": {"permissions": ["occator.command.list"]},
                "vip": {"inherits": ["default"], "permissions": ["occator.command.tp", "kits.*"]},
                "mod": {"inherits": ["vip"], "permissions": ["occator.command.*", "-occator.command.stop"]},
                "loop": {"inherits": ["loop2"]},
                "loop2": {"inherits": ["loop"], "permissions": ["x.y"]}
            },
            "players": {
                "Steve": {"groups": ["mod"], "permissions": ["-occator.command.ban"]},
                "Alex": {"groups": ["vip"], "permissions": ["-kits.diamond"]},
                "Bob": {"groups": ["loop"]}
            }
        }))
    }

    #[test]
    fn groups_inherit_and_negate() {
        let mut p = sample();
        let steve = p.resolve("steve", false);
        assert!(steve.has("occator.command.list"));
        assert!(steve.has("occator.command.tp"));
        assert!(steve.has("occator.command.kick"));
        assert!(!steve.has("occator.command.stop"));
        assert!(!steve.has("occator.command.ban"));
        let alex = p.resolve("ALEX", false);
        assert!(alex.has("kits.gold"));
        assert!(!alex.has("kits.diamond"));
        assert!(!alex.has("occator.command.kick"));
        let nobody = p.resolve("someone", false);
        assert!(nobody.has("occator.command.list"));
        assert!(!nobody.has("occator.command.tp"));
        assert!(p.resolve("someone", true).has("anything.at.all"));
        // inheritance loops end instead of hanging
        assert!(p.resolve("bob", false).has("x.y"));
    }

    #[test]
    fn json_round_trip() {
        let p = sample();
        let again = Permissions::from_json(&p.to_json());
        assert_eq!(again.groups.len(), p.groups.len());
        assert_eq!(again.users["steve"].permissions, vec!["-occator.command.ban".to_string()]);
    }

    #[test]
    fn node_names() {
        assert!(valid_node("occator.command.*"));
        assert!(valid_node("-kits.diamond"));
        assert!(!valid_node("a b"));
        assert!(!valid_node("-"));
    }

    #[test]
    fn plugins_give_and_take_back() {
        let mut p = Permissions::default();
        p.grant("Core", "Steve", vec!["kits.*".into(), "-kits.neo".into()]);
        assert!(p.resolve("steve", false).has("kits.ninja") && !p.resolve("steve", false).has("kits.neo"));
        p.grant("Core", "steve", vec!["fly".into()]);
        assert!(p.resolve("STEVE", false).has("fly") && !p.resolve("steve", false).has("kits.ninja"));
        p.take_back("Core");
        assert!(!p.resolve("steve", false).has("fly"));
    }
}
