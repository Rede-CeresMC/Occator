//! One line of the log: what kind of news it is, and how it is shown.

use super::style::{self, BAD, DIM, INK, JOIN, OK, PLUGIN, SOFT, WARN};
use crate::lang::tr;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Info,
    Good,
    Warning,
    Error,
    Player,
    Plugin,
    Chat,
    /// only of use to find out what happened: hidden in the panel until asked for
    Detail,
}

#[derive(Clone)]
pub struct Entry {
    pub at: String,
    pub kind: Kind,
    /// shown in front, in the colour of the kind
    tag: String,
    text: String,
}

/// Tags of the server whose lines are details.
const DETAILS: [&str; 14] =
    ["Net", "RakNet", "NetherNet", "Debug", "Packets", "MobDbg", "Prof", "Menus", "Combat", "Data", "Worldgen", "Metrics", "Record", "Mobs"];
const SERVER: [&str; 13] =
    ["Server", "Game", "Auth", "Worlds", "World", "Plugins", "Packs", "Mods", "Backup", "Permissions", "Config", "Command", "Maps"];

/// "[Tag] text"
fn split_tag(line: &str) -> Option<(&str, &str)> {
    let (tag, text) = line.strip_prefix('[')?.split_once(']')?;
    (!tag.is_empty() && tag.len() <= 32).then(|| (tag, text.trim_start()))
}

/// The lines about players, in plain words: (kind, text).
fn about_players(text: &str) -> Option<(Kind, String)> {
    if let Some((name, world)) = text.split_once(" spawned in ") {
        let world = world.trim_matches('"');
        return Some((Kind::Player, tr!("{name} entrou em {world}", "{name} joined {world}")));
    }
    if let Some((name, why)) = text.strip_suffix(')').and_then(|t| t.split_once(" left (")) {
        return Some((Kind::Player, tr!("{name} saiu §8({why})", "{name} left §8({why})")));
    }
    if let Some((name, rest)) = text.strip_prefix("kicking ").and_then(|t| t.split_once(" (")) {
        let why = rest.split_once("): ").map_or("", |(_, w)| w).replace("\\n", " ");
        // most of them never got to play
        return Some((Kind::Player, if name.is_empty() { tr!("conexão recusada: {why}", "connection refused: {why}") } else { tr!("{name} foi desconectado: {why}", "{name} was disconnected: {why}") }));
    }
    (text.contains(" is logging in from ") || text.starts_with("closed ")).then(|| (Kind::Detail, text.to_string()))
}

/// The lines of the start, in plain words. The text itself stays as other programs know it.
fn about_start(line: &str) -> Option<(Kind, String)> {
    if let Some(took) = line.strip_prefix("Done (").and_then(|l| l.split_once("s)")).and_then(|(t, _)| t.parse::<f32>().ok()) {
        let took = crate::lang::number(took, 2);
        return Some((Kind::Good, tr!("Servidor pronto em {took} s. Digite help para ver os comandos.", "Server ready in {took} s. Type help to see the commands.")));
    }
    if let Some((name, versions)) = line.split_once(" for Minecraft: Bedrock Edition ").filter(|(n, _)| n.starts_with("Occator ")) {
        let versions = versions.split(" (").next().unwrap_or(versions);
        return Some((Kind::Info, tr!("§l{name}§r, Minecraft Bedrock {versions}", "§l{name}§r, Minecraft Bedrock {versions}")));
    }
    if let Some((folder, _)) = line.strip_prefix("[Worlds] loaded \"").and_then(|l| l.split_once('"')) {
        return Some((Kind::Info, tr!("Mundo §b{folder}§r aberto", "World §b{folder}§r open")));
    }
    if let Some(name) = line.strip_prefix("[Plugins] ").and_then(|l| l.strip_suffix(" enabled")) {
        return Some((Kind::Info, tr!("Plugin §d{name}§r ligado", "Plugin §d{name}§r enabled")));
    }
    Some(match line {
        "[Server] stopping: saving worlds and players..." => (Kind::Info, tr!("Desligando: salvando mundos e jogadores...", "Turning off: saving worlds and players...")),
        "[Server] stopped" => (Kind::Good, tr!("Tudo salvo. Servidor desligado.", "Everything saved. Server off.")),
        _ => return None,
    })
}

impl Entry {
    pub fn new(at: String, line: &str, error: bool) -> Entry {
        let lower = line.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| lower.contains(w));
        let wrong = error && has(&["fail", "error", "panick", "could not", "cannot", "not enabled", "disabled", "corrupted", "damaged", "não deu"]);
        let doubt = has(&["warning", "tick lento", "slow tick", "aviso:"]) || line.starts_with("[AntiCheat]");
        let level = if doubt { Some(Kind::Warning) } else if wrong { Some(Kind::Error) } else { None };
        let entry = |kind, tag: &str, text: String| Entry { at: at.clone(), kind, tag: tag.to_string(), text };
        if let Some((kind, text)) = about_start(line) {
            return entry(kind, "", text);
        }
        let Some((tag, text)) = split_tag(line) else {
            let kind = match line {
                l if l.starts_with('<') && l.contains("> ") => Kind::Chat,
                _ => level.unwrap_or(if error { Kind::Error } else { Kind::Info }),
            };
            return entry(kind, "", line.to_string());
        };
        let name = tag.split(' ').next().unwrap_or(tag);
        if name == "Command"
            && let Some((who, what)) = text.split_once(": ")
        {
            return entry(Kind::Info, "", tr!("§b{who}§7 usou §f{what}", "§b{who}§7 used §f{what}"));
        }
        if name == "Game"
            && let Some((kind, text)) = about_players(text)
        {
            return entry(kind, "", text);
        }
        let kind = match name {
            _ if level.is_some() => level.unwrap_or(Kind::Info),
            n if DETAILS.contains(&n) => Kind::Detail,
            "World" if text.starts_with("saved ") => Kind::Detail,
            "Auth" => if text.starts_with("refused") { Kind::Warning } else { Kind::Detail },
            n if SERVER.contains(&n) => if error { Kind::Warning } else { Kind::Info },
            _ => Kind::Plugin,
        };
        entry(kind, tag, text.to_string())
    }

    /// With its colours, on one line as long as it needs.
    pub fn spans(&self) -> Vec<Span<'static>> {
        let (tag, base) = match self.kind {
            Kind::Info => (SOFT, INK),
            Kind::Good => (OK, OK),
            Kind::Warning => (WARN, WARN),
            Kind::Error => (BAD, BAD),
            Kind::Player => (JOIN, JOIN),
            Kind::Plugin => (PLUGIN, INK),
            Kind::Chat => (SOFT, SOFT),
            Kind::Detail => (DIM, DIM),
        };
        let mut out = vec![Span::styled(format!("{}  ", self.at), style::fg(DIM))];
        if !self.tag.is_empty() {
            out.push(Span::styled(format!("[{}] ", self.tag), style::fg(tag)));
        }
        coloured(&self.text, style::fg(base), &mut out);
        out
    }
}

/// Text with Minecraft codes.
pub fn coloured(text: &str, base: Style, out: &mut Vec<Span<'static>>) {
    let (mut now, mut piece) = (base, String::new());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '§'
            && let Some(next) = chars.peek().and_then(|c| style::minecraft(*c, now, base))
        {
            chars.next();
            if !piece.is_empty() {
                out.push(Span::styled(std::mem::take(&mut piece), now));
            }
            now = next;
            continue;
        }
        // nothing that moves the cursor
        match c {
            '\t' => piece.push_str("    "),
            c if c.is_control() => {}
            c => piece.push(c),
        }
    }
    if !piece.is_empty() {
        out.push(Span::styled(piece, now));
    }
}

/// Cuts a long line in rows of `width`, between words when it can; the ones after the first start
/// under the text.
pub fn wrap(spans: Vec<Span<'static>>, width: usize, indent: usize) -> Vec<Line<'static>> {
    let (mut rows, mut row, mut used) = (Vec::new(), Vec::<Span>::new(), 0);
    let blank = |n: usize| Span::raw(" ".repeat(n));
    for span in spans {
        for word in span.content.split_inclusive(' ') {
            let w = Span::raw(word.trim_end_matches(' ')).width();
            if used + w > width && used > indent {
                rows.push(Line::from(std::mem::take(&mut row)));
                row.push(blank(indent));
                used = indent;
            }
            // longer than a row: cut anywhere
            let mut piece = String::new();
            for c in word.chars() {
                let w = Span::raw(c.to_string()).width();
                if used + w > width {
                    if c == ' ' {
                        continue;
                    }
                    row.push(Span::styled(std::mem::take(&mut piece), span.style));
                    rows.push(Line::from(std::mem::take(&mut row)));
                    row.push(blank(indent));
                    used = indent;
                }
                piece.push(c);
                used += w;
            }
            row.push(Span::styled(piece, span.style));
        }
    }
    rows.push(Line::from(row));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(line: &str, error: bool) -> Kind {
        Entry::new(String::new(), line, error).kind
    }

    fn text(l: &[Span]) -> String {
        l.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn each_line_has_its_kind() {
        assert_eq!(kind("[Game] Steve spawned in \"lobby\"", true), Kind::Player);
        assert_eq!(kind("[Game] Steve left (disconnected)", true), Kind::Player);
        assert_eq!(kind("[RakNet] ConnectionRequest from 1.2.3.4:5", false), Kind::Detail);
        assert_eq!(kind("[Net] NetherNet disabled: failed to bind 0.0.0.0:19132/tcp", true), Kind::Error);
        assert_eq!(kind("[Server] WARNING: xbox-auth is off", true), Kind::Warning);
        assert_eq!(kind("[BedWars] 6 mapas", false), Kind::Plugin);
        assert_eq!(kind("[Plugins] BedWars v1.0 enabled", false), Kind::Info);
        assert_eq!(kind("[Plugins] BedWars failed during \"move\"", true), Kind::Error);
        assert_eq!(kind("<Steve> oi [teste]", false), Kind::Chat);
        assert_eq!(kind("Done (0.812s)! Type \"help\" for commands.", false), Kind::Good);
    }

    #[test]
    fn codes_become_colours_and_long_lines_rows() {
        let mut spans = Vec::new();
        coloured("a§ab§cc§rd§zé\u{1b}", style::fg(INK), &mut spans);
        assert_eq!(text(&spans), "abcd§zé");
        assert_eq!(spans.iter().map(|s| s.style.fg.unwrap()).collect::<Vec<_>>(), [INK, OK, BAD, INK]);

        let rows = wrap(vec![Span::raw("10:00  "), Span::raw("uma frase comprida demais")], 18, 7);
        assert_eq!(rows.iter().map(|r| text(&r.spans).trim_end().to_string()).collect::<Vec<_>>(), ["10:00  uma frase", "       comprida", "       demais"]);
        let rows = wrap(vec![Span::raw("abcdefghij")], 4, 1);
        assert_eq!(rows.iter().map(|r| text(&r.spans)).collect::<Vec<_>>(), ["abcd", " efg", " hij"]);
    }
}
