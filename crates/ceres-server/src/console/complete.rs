//! What can come next in a command, from the same list the players' game gets.

use super::Snapshot;
use ceres_protocol::{CommandSpec, Param, ParamType};

fn starting<'a>(typed: &str, options: impl Iterator<Item = &'a str>) -> Vec<String> {
    let typed = typed.to_lowercase();
    let mut out: Vec<String> = options.filter(|o| o.to_lowercase().starts_with(&typed)).map(str::to_string).collect();
    out.sort_by_key(|o| o.to_lowercase());
    out.dedup();
    out
}

fn command<'a>(line: &str, snapshot: &'a Snapshot) -> Option<&'a CommandSpec> {
    let name = line.trim_start().trim_start_matches('/').split(' ').next()?;
    snapshot.commands.list.iter().find(|c| c.name.eq_ignore_ascii_case(name))
}

/// Where the word being typed starts and what it can be.
pub fn options(line: &str, snapshot: &Snapshot) -> (usize, Vec<String>) {
    let from = line.rfind(' ').map_or(0, |i| i + 1);
    let typed = &line[from..];
    let before: Vec<&str> = line[..from].split_whitespace().collect();
    if before.is_empty() {
        let slash = typed.len() - typed.trim_start_matches('/').len();
        return (from + slash, starting(&typed[slash..], snapshot.commands.list.iter().map(|c| c.name.as_str())));
    }
    let Some(spec) = command(line, snapshot) else { return (from, Vec::new()) };
    let mut all = Vec::new();
    for overload in &spec.overloads {
        match overload.get(before.len() - 1).map(|p| &p.ty) {
            Some(ParamType::Enum(name)) => {
                let values = snapshot.commands.enums.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_slice()).unwrap_or_default();
                all.extend(values.iter().map(String::as_str));
            }
            Some(ParamType::Target) => all.extend(snapshot.players.iter().map(|p| p.name.as_str()).chain(["@a"])),
            _ => {}
        }
    }
    (from, starting(typed, all.into_iter()))
}

/// "<modo> [jogador]": what the command still expects.
pub fn usage(line: &str, snapshot: &Snapshot) -> String {
    let given = line.split_whitespace().count().saturating_sub(1).max(1) - 1;
    let shown = |p: &Param| if p.optional { format!("[{}]", p.name) } else { format!("<{}>", p.name) };
    let Some(spec) = command(line, snapshot) else { return String::new() };
    let first = spec.overloads.iter().find(|o| o.len() > given);
    first.map(|o| o.iter().map(shown).collect::<Vec<_>>().join(" ")).unwrap_or_default()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::console::{Commands, PlayerRow};

    pub fn snapshot() -> Snapshot {
        let spec = |name: &str, overloads: Vec<Vec<Param>>| CommandSpec { name: name.into(), overloads, ..Default::default() };
        let mode = Param::new("modo", ParamType::Enum("GameMode".into()));
        Snapshot {
            players: ["Steve", "Alex"].map(|n| PlayerRow { name: n.into(), ..Default::default() }).to_vec(),
            commands: std::sync::Arc::new(Commands {
                list: vec![spec("gamemode", vec![vec![mode, Param::opt("jogador", ParamType::Target)]]), spec("gamerule", vec![]), spec("stop", vec![])],
                enums: vec![("GameMode".into(), ["survival", "creative"].map(String::from).to_vec())],
            }),
            ..Default::default()
        }
    }

    #[test]
    fn commands_values_and_players() {
        let s = snapshot();
        assert_eq!(options("/game", &s), (1, vec!["gamemode".into(), "gamerule".into()]));
        assert_eq!(options("gamemode CRE", &s), (9, vec!["creative".into()]));
        assert_eq!(options("gamemode creative ", &s), (18, vec!["@a".into(), "Alex".into(), "Steve".into()]));
        assert_eq!(options("nada x", &s).1, Vec::<String>::new());
        assert_eq!(usage("/gamemode ", &s), "<modo> [jogador]");
        assert_eq!(usage("stop", &s), "");
    }
}
