//! Commands of plugins: names, aliases, permission and typed parameters. The server checks what was
//! typed before the plugin sees it: a number is a number, a player is online, a position is absolute.

use super::*;
use ceres_protocol::{CommandSpec, Param, ParamType};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Kind {
    Int,
    Float,
    /// someone online, by the name in the list too: arrives with the exact name
    Player,
    /// arrives as three arguments, already absolute
    Position,
    /// one word, or several between quotes
    Text,
    /// the rest of the line
    Message,
    Choice(Vec<String>),
}

#[derive(Clone, Debug)]
pub(crate) struct Arg {
    pub name: String,
    pub kind: Kind,
    pub optional: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct PluginCommand {
    pub name: String,
    pub description: String,
    pub aliases: Vec<String>,
    /// who may see and use it (None: everyone); in "a|b" one of them is enough
    pub permission: Option<String>,
    /// takes the place of a built-in command with the same name
    pub replace: bool,
    /// the forms are only shown to who types: the plugin gets the words, whatever they are
    pub free: bool,
    /// ways of using it; none: any words, split on spaces
    pub forms: Vec<Vec<Arg>>,
}

/// `/wand` is what players type as `//wand`, and `/` alone as `//`.
fn valid_name(name: &str) -> bool {
    let word = name.strip_prefix('/').unwrap_or(name);
    !name.is_empty() && name.len() <= 32 && word.chars().all(|c| c.is_ascii_alphanumeric() || "_-.,;!".contains(c))
}

/// Names like `/;` work when typed, but the game does not complete them.
fn is_listed(name: &str) -> bool {
    name.chars().any(|c| c.is_ascii_alphanumeric()) && !name.contains(['.', ',', ';', '!'])
}

impl PluginCommand {
    pub fn read(a: &Value) -> Result<PluginCommand, String> {
        let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
        let name = text(&a["name"]).to_ascii_lowercase();
        let list = |v: &Value| -> Vec<String> { v.as_array().into_iter().flatten().map(text).collect() };
        let aliases: Vec<String> = list(&a["aliases"]).iter().map(|s| s.to_ascii_lowercase()).collect();
        if let Some(bad) = std::iter::once(&name).chain(&aliases).find(|n| !valid_name(n)) {
            return Err(format!("bad command name {bad:?}"));
        }
        let mut forms = Vec::new();
        for form in a["forms"].as_array().into_iter().flatten() {
            let mut args: Vec<Arg> = Vec::new();
            for p in form.as_array().into_iter().flatten() {
                let arg = Arg {
                    name: text(&p["name"]),
                    optional: p["optional"] == true,
                    kind: match p["type"].as_str().unwrap_or_default() {
                        "int" => Kind::Int,
                        "float" => Kind::Float,
                        "player" => Kind::Player,
                        "position" => Kind::Position,
                        "text" => Kind::Text,
                        "message" => Kind::Message,
                        "choice" => Kind::Choice(list(&p["options"])),
                        other => return Err(format!("/{name}: unknown parameter type {other:?}")),
                    },
                };
                if arg.name.is_empty() || arg.kind == Kind::Choice(vec![]) {
                    return Err(format!("/{name}: a parameter without name or options"));
                }
                if let Some(last) = args.last() {
                    if last.kind == Kind::Message {
                        return Err(format!("/{name}: nothing can come after a message ({})", last.name));
                    }
                    if last.optional && !arg.optional {
                        return Err(format!("/{name}: {} must be optional, like the one before it", arg.name));
                    }
                }
                args.push(arg);
            }
            forms.push(args);
        }
        Ok(PluginCommand {
            name,
            description: text(&a["description"]),
            aliases,
            permission: a["permission"].as_str().map(String::from),
            replace: a["replace"] == true,
            free: a["free"] == true,
            forms,
        })
    }

    pub fn answers_to(&self, name: &str) -> bool {
        self.name == name || self.aliases.iter().any(|a| a == name)
    }

    fn usage(&self, typed: &str) -> String {
        let forms: Vec<String> = self
            .forms
            .iter()
            .map(|f| {
                let args: String = f
                    .iter()
                    .map(|a| {
                        let label = match &a.kind {
                            Kind::Choice(o) if o.len() <= 6 => o.join("|"),
                            Kind::Position => format!("{}: x y z", a.name),
                            _ => a.name.clone(),
                        };
                        match (&a.kind, a.optional) {
                            (Kind::Choice(o), false) if o.len() == 1 => format!(" {label}"),
                            (_, true) => format!(" [{label}]"),
                            _ => format!(" <{label}>"),
                        }
                    })
                    .collect();
                format!("/{typed}{args}")
            })
            .collect();
        format!("§cUso: {}", forms.join("\n§c     "))
    }
}

/// A word of the line and where it starts.
type Word = (usize, String);

/// Words, with "two words" between quotes counting as one.
fn words(line: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let (mut quoted, mut escaped, mut open) = (false, false, false);
    for (i, c) in line.char_indices() {
        if !open && !c.is_whitespace() {
            open = true;
            out.push((i, String::new()));
            if c == '"' {
                quoted = true;
                continue;
            }
        }
        let Some((_, word)) = out.last_mut().filter(|_| open) else { continue };
        if escaped {
            word.push(c);
            escaped = false;
        } else if quoted && c == '\\' {
            escaped = true;
        } else if quoted && c == '"' {
            (quoted, open) = (false, false);
        } else if !quoted && c.is_whitespace() {
            open = false;
        } else {
            word.push(c);
        }
    }
    out
}

/// What the checks need from the server.
struct Around<'a> {
    online: &'a [String],
    /// name in the player list and real name of who has another there (a disguise)
    listed: &'a [(String, String)],
    /// name and feet of who typed it (None: console)
    who: Option<(&'a str, [f64; 3])>,
    line: &'a str,
}

/// Checks the words against one form. The error comes with how many parameters were right.
fn fit(form: &[Arg], typed: &[Word], around: &Around) -> Result<Vec<String>, (usize, String)> {
    let mut out = Vec::new();
    let mut at = 0;
    for (n, arg) in form.iter().enumerate() {
        let Some((start, word)) = typed.get(at) else {
            return if arg.optional { Ok(out) } else { Err((n, String::new())) };
        };
        at += 1;
        let fail = |why: String| Err((n, why));
        match &arg.kind {
            Kind::Int => match word.parse::<i64>() {
                Ok(v) => out.push(v.to_string()),
                Err(_) => return fail(format!("§c{}: \"{word}\" não é um número inteiro.", arg.name)),
            },
            Kind::Float => match word.parse::<f64>().ok().filter(|v| v.is_finite()) {
                Some(v) => out.push(v.to_string()),
                None => return fail(format!("§c{}: \"{word}\" não é um número.", arg.name)),
            },
            Kind::Player => {
                let found = match word.as_str() {
                    "@s" => around.who.map(|(n, _)| n.to_string()),
                    w => around.online.iter().find(|n| n.eq_ignore_ascii_case(w)).cloned().or_else(|| {
                        around.listed.iter().find(|(shown, _)| shown.eq_ignore_ascii_case(w)).map(|(_, real)| real.clone())
                    }),
                };
                match found {
                    Some(name) => out.push(name),
                    None => return fail(format!("§cO jogador {word} não está online.")),
                }
            }
            Kind::Position => {
                let base = around.who.map_or([0.0; 3], |(_, p)| p);
                let mut parts = split_tildes(word);
                while parts.len() < 3 {
                    let Some((_, next)) = typed.get(at) else { return Err((n, String::new())) };
                    parts.extend(split_tildes(next));
                    at += 1;
                }
                for i in 0..3 {
                    let value = match parts[i].strip_prefix('~') {
                        Some("") => Some(base[i]),
                        Some(rest) => rest.parse::<f64>().ok().map(|v| base[i] + v),
                        None => parts[i].parse::<f64>().ok(),
                    };
                    match value.filter(|v| v.is_finite() && v.abs() < 30_000_000.0 && parts.len() == 3) {
                        Some(v) => out.push(v.to_string()),
                        None => return fail(format!("§c{}: \"{}\" não é uma posição.", arg.name, parts.join(" "))),
                    }
                }
            }
            Kind::Text => out.push(word.clone()),
            Kind::Message => {
                out.push(around.line[*start..].trim_end().to_string());
                return Ok(out);
            }
            Kind::Choice(options) => match options.iter().find(|o| o.eq_ignore_ascii_case(word)) {
                Some(o) => out.push(o.clone()),
                None => return Err((n, String::new())),
            },
        }
    }
    if at < typed.len() { Err((form.len(), String::new())) } else { Ok(out) }
}

/// "~~2~" is three coordinates.
fn split_tildes(word: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for c in word.chars() {
        if c == '~' || out.is_empty() {
            out.push(String::new());
        }
        out.last_mut().unwrap().push(c);
    }
    out
}

fn arguments(command: &PluginCommand, typed_name: &str, around: &Around) -> Result<Vec<String>, String> {
    if command.free {
        return Ok(words(around.line).into_iter().map(|(_, w)| w).collect());
    }
    if command.forms.is_empty() {
        return Ok(around.line.split_whitespace().map(String::from).collect());
    }
    let typed = words(around.line);
    let mut best = (0, String::new());
    for form in &command.forms {
        match fit(form, &typed, around) {
            Ok(args) => return Ok(args),
            Err(e) if e.0 > best.0 || best.1.is_empty() => best = e,
            Err(_) => {}
        }
    }
    let usage = command.usage(typed_name);
    Err(if best.1.is_empty() { usage } else { format!("{}\n{usage}", best.1) })
}

impl Server {
    /// The plugin command that answers to this name: (plugin, command). Built-in commands win,
    /// unless the plugin asked to replace them.
    pub(crate) fn plugin_command(&self, name: &str) -> Option<(usize, PluginCommand)> {
        let mut found = None;
        for (i, p) in self.plugins.list.iter().enumerate().filter(|(_, p)| p.enabled) {
            // a real name wins over an alias
            for c in p.commands.iter().filter(|c| c.answers_to(name)) {
                if found.as_ref().is_none_or(|(_, f): &(usize, PluginCommand)| f.name != name && c.name == name) {
                    found = Some((i, c.clone()));
                }
            }
        }
        found.filter(|(_, c)| c.replace || !self.is_builtin_command(name))
    }

    /// Whether this one may see and use a command, built-in or not.
    pub(crate) fn may_run(&mut self, sender: commands::Sender, name: &str) -> bool {
        match (self.plugin_command(name), sender) {
            (Some((_, c)), commands::Sender::Player(sid)) => c.permission.is_none_or(|nodes| nodes.split('|').any(|node| self.player_has(sid, node))),
            (Some(_), commands::Sender::Console) => true,
            (None, _) => self.can_use_command(sender, name),
        }
    }

    /// Adds the plugins' commands to the list sent to players.
    pub(crate) fn add_plugin_commands(&self, commands: &mut Vec<CommandSpec>, enums: &mut Vec<(String, Vec<String>)>) {
        for c in self.plugins.list.iter().filter(|p| p.enabled).flat_map(|p| &p.commands) {
            let mut overloads: Vec<Vec<Param>> = Vec::new();
            for form in &c.forms {
                let mut params = Vec::new();
                for a in form {
                    let ty = match &a.kind {
                        Kind::Int => ParamType::Int,
                        Kind::Float => ParamType::Float,
                        Kind::Player => ParamType::Target,
                        Kind::Position => ParamType::Position,
                        Kind::Text => ParamType::String,
                        Kind::Message => ParamType::Message,
                        Kind::Choice(options) => ParamType::Enum(choice_name(enums, &a.name, options)),
                    };
                    params.push(if a.optional { Param::opt(&a.name, ty) } else { Param::new(&a.name, ty) });
                }
                overloads.push(params);
            }
            if overloads.is_empty() {
                overloads.push(vec![Param::opt("args", ParamType::Message)]);
            }
            for name in std::iter::once(&c.name).chain(&c.aliases) {
                if !is_listed(name) || self.plugin_command(name).is_none_or(|(_, owner)| owner.name != c.name) {
                    continue; // a built-in one, or of another plugin
                }
                commands.retain(|x| x.name != *name);
                commands.push(CommandSpec {
                    name: name.clone(),
                    description: c.description.clone(),
                    overloads: overloads.clone(),
                });
            }
        }
    }

    /// Runs a plugin's command: checks permission and arguments, then tells the plugin.
    pub(crate) fn run_plugin_command(&mut self, sender: commands::Sender, name: &str, line: &str, (idx, command): (usize, PluginCommand)) {
        if !self.may_run(sender, name) {
            return self.reply(sender, "§cVocê não tem permissão para usar este comando.");
        }
        let online: Vec<String> = self.players.values().filter(|p| p.state == State::Spawned).map(|p| p.name.clone()).collect();
        let listed: Vec<(String, String)> = (self.players.values().filter(|p| p.state == State::Spawned))
            .filter_map(|p| p.info.as_ref().filter(|i| i.name != p.name).map(|i| (i.name.clone(), p.name.clone())))
            .collect();
        let who = match sender {
            commands::Sender::Player(sid) => match self.players.get(&sid) {
                Some(p) => Some((p.name.clone(), [p.pos[0] as f64, (p.pos[1] - 1.62) as f64, p.pos[2] as f64])),
                None => return,
            },
            commands::Sender::Console => None,
        };
        let around = Around { online: &online, listed: &listed, who: who.as_ref().map(|(n, p)| (n.as_str(), *p)), line };
        match arguments(&command, name, &around) {
            Ok(args) => {
                let player = who.map(|(n, _)| n);
                self.plugin_event(idx, json!({"event": "command", "player": player, "command": command.name, "typed": name, "args": args}));
            }
            Err(why) => self.reply(sender, &why),
        }
    }
}

/// The name of the list with these options, adding it when it is new. The client shows that name; for
/// a single word (a subcommand) it is the word itself.
fn choice_name(enums: &mut Vec<(String, Vec<String>)>, param: &str, options: &[String]) -> String {
    let base = if let [one] = options { one.as_str() } else { param };
    let mut name = base.to_string();
    let mut n = 1;
    while let Some((_, values)) = enums.iter().find(|(e, _)| *e == name) {
        if values == options {
            return name;
        }
        n += 1;
        name = format!("{base}{n}");
    }
    enums.push((name.clone(), options.to_vec()));
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clan() -> PluginCommand {
        PluginCommand::read(&json!({"name": "clan", "forms": [
            [{"name": "acao", "type": "choice", "options": ["criar"]}, {"name": "nome", "type": "text"}, {"name": "cor", "type": "int", "optional": true}],
            [{"name": "acao", "type": "choice", "options": ["convidar"]}, {"name": "jogador", "type": "player"}],
            [{"name": "acao", "type": "choice", "options": ["base"]}, {"name": "lugar", "type": "position"}, {"name": "aviso", "type": "message", "optional": true}],
        ]}))
        .unwrap()
    }

    fn run(line: &str) -> Result<Vec<String>, String> {
        let online = ["Ana Lua".to_string(), "Beto".to_string()];
        let listed = [("Zezinho".to_string(), "Ana Lua".to_string()), ("Beto".to_string(), "Ana Lua".to_string())];
        arguments(&clan(), "clan", &Around { online: &online, listed: &listed, who: Some(("Beto", [10.0, 64.0, -3.5])), line })
    }

    #[test]
    fn arguments_are_checked() {
        assert_eq!(run("criar \"Os Bons\" 3").unwrap(), ["criar", "Os Bons", "3"]);
        assert_eq!(run("CRIAR Bons").unwrap(), ["criar", "Bons"]);
        assert_eq!(run("convidar \"ana lua\"").unwrap(), ["convidar", "Ana Lua"]);
        assert_eq!(run("convidar @s").unwrap(), ["convidar", "Beto"]);
        // a disguise is of who wears it, except where it is someone's real name; a text stays as typed
        assert_eq!(run("convidar zezinho").unwrap(), ["convidar", "Ana Lua"]);
        assert_eq!(run("convidar beto").unwrap(), ["convidar", "Beto"]);
        assert_eq!(run("criar Zezinho").unwrap(), ["criar", "Zezinho"]);
        assert_eq!(run("base ~ ~1 5 olha  \"isto\" ").unwrap(), ["base", "10", "65", "5", "olha  \"isto\""]);
        assert_eq!(run("base ~~2~").unwrap(), ["base", "10", "66", "-3.5"]);
        assert!(run("criar Bons muitos").unwrap_err().contains("número inteiro"));
        assert!(run("convidar Zeca").unwrap_err().contains("não está online"));
        for bad in ["", "criar", "base 1 2", "base 1 2 a", "sair", "criar a 1 2", "base ~~~~"] {
            assert!(run(bad).unwrap_err().contains("Uso: /clan criar <nome> [cor]"), "{bad}");
        }
    }

    #[test]
    fn wrong_commands_are_refused() {
        let read = |forms: Value| PluginCommand::read(&json!({"name": "x", "forms": [forms]}));
        assert!(read(json!([{"name": "a", "type": "message"}, {"name": "b", "type": "int"}])).is_err());
        assert!(read(json!([{"name": "a", "type": "int", "optional": true}, {"name": "b", "type": "int"}])).is_err());
        assert!(read(json!([{"name": "a", "type": "cor"}])).is_err());
        assert!(PluginCommand::read(&json!({"name": "dois nomes"})).is_err());
        assert!(PluginCommand::read(&json!({"name": ""})).is_err());
        // "//", "/;" and the like of who comes from other servers
        assert!(PluginCommand::read(&json!({"name": "/", "aliases": ["/set", ";", "!", ".s"]})).is_ok());
        assert!(is_listed("/set") && is_listed("brush") && !is_listed("/") && !is_listed(".s"));
    }

    #[test]
    fn lists_with_the_same_name_do_not_mix() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let mut enums = Vec::new();
        assert_eq!(choice_name(&mut enums, "acao", &s(&["a", "b"])), "acao");
        assert_eq!(choice_name(&mut enums, "acao", &s(&["a", "b"])), "acao");
        assert_eq!(choice_name(&mut enums, "acao", &s(&["c", "d"])), "acao2");
        assert_eq!(choice_name(&mut enums, "acao", &s(&["criar"])), "criar");
    }
}
