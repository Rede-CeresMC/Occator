//! Operators: the names in `ops.txt`, `/op` and `/deop`. What they may do changes at once for whoever
//! is playing: the commands, the button of the chat, the name over the head.
//!
//! The name alone proves nothing (anyone can choose one), so it only counts for an account that was
//! verified at the login, or with `allow-unverified-ops`.

use super::*;
use crate::lang::tr;
use commands::Sender;

const OPS_FILE: &str = "ops.txt";
/// of a gamertag, with room to spare
const LONGEST_NAME: usize = 32;

fn names(text: &str) -> HashSet<String> {
    text.trim_start_matches('\u{feff}').lines().map(|l| l.trim().to_lowercase()).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
}

/// None: there is a file, but it cannot be read.
fn read() -> Option<HashSet<String>> {
    match std::fs::read(OPS_FILE) {
        Ok(text) => Some(names(&String::from_utf8_lossy(&text))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(HashSet::new()),
        Err(e) => {
            eprintln!("[Server] could not read {OPS_FILE}: {e}");
            None
        }
    }
}

pub(super) fn load_ops() -> HashSet<String> {
    read().unwrap_or_default()
}

/// The name after `/op`, which may have spaces and quotes.
fn name_in(args: &[&str]) -> Option<String> {
    let name = args.join(" ").trim_matches(|c: char| c == '"' || c.is_whitespace()).to_string();
    let good = !name.is_empty() && name.chars().count() <= LONGEST_NAME && !name.starts_with('#') && !name.contains(|c: char| c.is_control() || c == '"');
    good.then_some(name)
}

impl Server {
    fn save_ops(&self) {
        let mut names: Vec<&String> = self.ops.iter().collect();
        names.sort();
        let text: String = names.iter().map(|n| format!("{n}\n")).collect();
        if let Err(e) = std::fs::write(OPS_FILE, text) {
            eprintln!("[Server] could not write {OPS_FILE}: {e}");
        }
    }

    /// Whether who logged in with this name is an operator.
    pub(super) fn op_at_login(&self, name: &str, verified: bool) -> bool {
        (verified || self.cfg.allow_unverified_ops) && self.ops.contains(&name.to_lowercase())
    }

    /// An operator, online or not. Of who is playing, what counts is what they are now.
    pub(crate) fn is_op(&self, name: &str) -> bool {
        match self.players.values().find(|p| p.state == State::Spawned && p.name.eq_ignore_ascii_case(name)) {
            Some(p) => p.op,
            None => self.ops.contains(&name.to_lowercase()),
        }
    }

    /// Reads `ops.txt` again: somebody may have edited it.
    pub(crate) fn reload_ops(&mut self) {
        if let Some(ops) = read() {
            self.ops = ops;
            self.refresh_ops();
        }
    }

    /// Whoever is playing becomes what `ops.txt` says. Returns who changed.
    fn refresh_ops(&mut self) -> Vec<SessionId> {
        let right = |(sid, p): (&SessionId, &Player)| {
            let op = self.op_at_login(&p.name, p.ext.verified);
            (!p.name.is_empty() && p.op != op).then_some((*sid, op))
        };
        let changed: Vec<(SessionId, bool)> = self.players.iter().filter_map(right).collect();
        for (sid, op) in &changed {
            let Some(p) = self.players.get_mut(sid) else { continue };
            p.op = *op;
            // who is still logging in gets all of this with the world
            if !matches!(p.state, State::PreSpawn | State::Spawned) {
                continue;
            }
            let abilities = protocol::update_abilities(&self.abilities_of(&self.players[sid]));
            if let Some(p) = self.players.get_mut(sid) {
                p.out.push(protocol::set_commands_enabled(true));
                p.out.push(abilities);
            }
            self.send_available_commands(*sid);
            self.sync_actor_state(*sid); // the name over the head
            self.reply(Sender::Player(*sid), &if *op { tr!("§aVocê agora é operador.", "§aYou are now an operator.") } else { tr!("§eVocê não é mais operador.", "§eYou are no longer an operator.") });
        }
        changed.into_iter().map(|(sid, _)| sid).collect()
    }

    /// `/op` and `/deop`
    pub(crate) fn op_command(&mut self, sender: Sender, give: bool, args: &[&str]) {
        let command = if give { "op" } else { "deop" };
        let Some(typed) = name_in(args) else {
            let mut all: Vec<&str> = self.ops.iter().map(String::as_str).collect();
            all.sort();
            let all = if all.is_empty() { "-".into() } else { all.join(", ") };
            return self.reply(sender, &tr!("§cUso: /{command} <jogador>\n§7Operadores: §f{all}", "§cUsage: /{command} <player>\n§7Operators: §f{all}"));
        };
        // the whole name or a selector: "/op ana" must not make Anabela an operator
        let who: Vec<String> = if typed.starts_with('@') {
            let sids = self.resolve_targets(sender, Some(&typed));
            sids.iter().filter_map(|s| self.players.get(s)).map(|p| p.name.clone()).collect()
        } else {
            let online = self.players.values().find(|p| p.state == State::Spawned && p.name.to_lowercase() == typed.to_lowercase());
            vec![online.map_or(typed, |p| p.name.clone())]
        };
        if who.is_empty() {
            return;
        }
        if let Some(ops) = read() {
            self.ops = ops; // with what was edited by hand
        }
        let mut new = Vec::new();
        for name in &who {
            let key = name.to_lowercase();
            if if give { self.ops.insert(key) } else { self.ops.remove(&key) } {
                new.push(name.clone());
            }
        }
        if !new.is_empty() {
            self.save_ops();
        }
        self.refresh_ops();
        for name in who {
            let (changed, player) = (new.contains(&name), self.players.values().find(|p| p.state == State::Spawned && p.name == name));
            let text = match (give, player.map(|p| p.op)) {
                (true, Some(false)) => tr!(
                    "§e{name} está no ops.txt, mas entrou sem conta Xbox verificada, e por isso não é operador (veja xbox-auth e allow-unverified-ops).",
                    "§e{name} is in ops.txt, but came in without a verified Xbox account, so is not an operator (see xbox-auth and allow-unverified-ops)."
                ),
                (true, _) if !changed => tr!("§e{name} já é operador.", "§e{name} is an operator already."),
                (true, Some(true)) => tr!("§a{name} agora é operador.", "§a{name} is now an operator."),
                (true, None) => tr!("§a{name} será operador quando entrar.", "§a{name} will be an operator when they join."),
                (false, _) if !changed => tr!("§e{name} não era operador.", "§e{name} was not an operator."),
                (false, _) => tr!("§a{name} não é mais operador.", "§a{name} is no longer an operator."),
            };
            // who gave it to themselves was told already
            if !matches!(sender, Sender::Player(sid) if changed && self.players.get(&sid).is_some_and(|p| p.name == name)) {
                self.reply(sender, &text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_and_the_names_typed() {
        let ops = names("\u{feff}Steve\r\n# comment\n\n  Nome Com Espaço  \n");
        assert_eq!(ops, HashSet::from(["steve".into(), "nome com espaço".into()]));
        assert_eq!(name_in(&["Nome", "Com", "Espaço"]).as_deref(), Some("Nome Com Espaço"));
        assert_eq!(name_in(&["\"Nome", "Com\""]).as_deref(), Some("Nome Com"));
        assert_eq!(name_in(&["@s"]).as_deref(), Some("@s"));
        for bad in [&[][..], &["\"\""], &["#x"], &["a\nb"], &["abcdefghijklmnopqrstuvwxyzabcdefghij"]] {
            assert_eq!(name_in(bad), None, "{bad:?}");
        }
    }
}
