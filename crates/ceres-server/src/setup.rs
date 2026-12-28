//! The first time: a few questions instead of a file to edit. Enter takes the answer already there.

use crate::lang::{self, tr};
use ceres_codec::nbt::Tag;
use ceres_world::{GameData, Generator, World, generator};
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::style::{Attribute, Color, Print, ResetColor, SetAttribute, SetForegroundColor};
use crossterm::{cursor, queue, terminal};
use std::io::Write;
use std::path::{Path, PathBuf};

const OK: Color = Color::AnsiValue(114);
const ASK: Color = Color::AnsiValue(117);
const SOFT: Color = Color::AnsiValue(247);
const BAD: Color = Color::AnsiValue(209);

#[derive(Clone, PartialEq, Debug)]
enum Start {
    Void,
    Flat,
    Island,
    /// a folder, a .mcworld or a .zip
    Mine(PathBuf),
}

/// What was answered and is only done once the blocks are known.
pub struct First {
    start: Start,
}

type Asked<T> = std::io::Result<T>;

fn paint(out: &mut impl Write, c: Color, text: &str) -> std::io::Result<()> {
    queue!(out, SetForegroundColor(c), Print(text), ResetColor)
}

fn say(c: Color, text: &str) -> std::io::Result<()> {
    let mut out = std::io::stdout();
    paint(&mut out, c, text)?;
    queue!(out, Print("\r\n"))?;
    out.flush()
}

/// One question on its own lines; `draw` writes them and says how many it used.
struct Question {
    rows: u16,
}

impl Question {
    fn again(&mut self) -> std::io::Result<()> {
        let mut out = std::io::stdout();
        queue!(out, Print("\r"))?;
        if self.rows > 0 {
            queue!(out, cursor::MoveUp(self.rows))?;
        }
        queue!(out, terminal::Clear(terminal::ClearType::FromCursorDown))
    }

    /// The answer stays, in one line.
    fn done(&mut self, label: &str, answer: &str) -> std::io::Result<()> {
        self.again()?;
        let mut out = std::io::stdout();
        paint(&mut out, OK, "✓ ")?;
        queue!(out, Print(format!("{label}: ")), SetAttribute(Attribute::Bold), Print(answer), SetAttribute(Attribute::Reset), Print("\r\n"))?;
        out.flush()
    }
}

/// The next key; Ctrl+C gives up on everything.
fn key() -> Asked<KeyCode> {
    loop {
        match event::read()? {
            Event::Key(k) if k.kind == KeyEventKind::Release => {}
            Event::Key(k) if k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('c') => {
                let _ = terminal::disable_raw_mode();
                std::println!();
                std::process::exit(130);
            }
            Event::Key(k) => return Ok(k.code),
            _ => {}
        }
    }
}

/// A text, checked before it is taken.
fn text(label: &str, start: &str, hint: &str, check: impl Fn(&str) -> Result<String, String>) -> Asked<String> {
    let mut answer = start.to_string();
    let mut wrong = String::new();
    let mut q = Question { rows: 0 };
    loop {
        q.again()?;
        let mut out = std::io::stdout();
        paint(&mut out, ASK, "? ")?;
        queue!(out, Print(format!("{label}: {answer}")), cursor::SavePosition)?;
        paint(&mut out, SOFT, &format!("   {hint}"))?;
        q.rows = 0;
        if !wrong.is_empty() {
            queue!(out, Print("\r\n"))?;
            paint(&mut out, BAD, &format!("  {wrong}"))?;
            queue!(out, Print("\r"), cursor::MoveUp(1), cursor::MoveToColumn((label.chars().count() + answer.chars().count() + 4) as u16))?;
        } else {
            queue!(out, cursor::MoveToColumn((label.chars().count() + answer.chars().count() + 4) as u16))?;
        }
        out.flush()?;
        match key()? {
            KeyCode::Enter => match check(answer.trim()) {
                Ok(shown) => {
                    q.done(label, &shown)?;
                    return Ok(answer.trim().to_string());
                }
                Err(e) => wrong = e,
            },
            KeyCode::Backspace => {
                answer.pop();
                wrong.clear();
            }
            KeyCode::Char(c) => {
                answer.push(c);
                wrong.clear();
            }
            _ => {}
        }
    }
}

/// One of a few, with the arrows.
fn choice(label: &str, options: &[(String, String)], start: usize) -> Asked<usize> {
    let wide = options.iter().map(|(n, _)| n.chars().count()).max().unwrap_or(0) + 3;
    let (mut at, mut q) = (start, Question { rows: 0 });
    loop {
        q.again()?;
        let mut out = std::io::stdout();
        paint(&mut out, ASK, "? ")?;
        queue!(out, Print(label), Print("\r\n"))?;
        for (i, (name, what)) in options.iter().enumerate() {
            let line = format!("{}{name:<wide$}", if i == at { "  ❯ " } else { "    " });
            if i == at { paint(&mut out, ASK, &line)? } else { queue!(out, Print(line))? }
            paint(&mut out, SOFT, what)?;
            queue!(out, Print("\r\n"))?;
        }
        out.flush()?;
        q.rows = options.len() as u16 + 1;
        match key()? {
            KeyCode::Up => at = (at + options.len() - 1) % options.len(),
            KeyCode::Down | KeyCode::Tab => at = (at + 1) % options.len(),
            KeyCode::Char(c) if c.is_ascii_digit() && (c as usize).wrapping_sub('1' as usize) < options.len() => at = c as usize - '1' as usize,
            KeyCode::Enter => {
                q.done(label, &options[at].0)?;
                return Ok(at);
            }
            _ => {}
        }
    }
}

/// Whether the game can listen there: players come by UDP, and the new connection also by TCP.
fn free(port: u16) -> bool {
    std::net::UdpSocket::bind(("0.0.0.0", port)).is_ok() && std::net::TcpListener::bind(("0.0.0.0", port)).is_ok()
}

fn check_port(text: &str) -> Result<String, String> {
    match text.parse::<u16>() {
        Ok(p) if p >= 1024 => {
            if free(p) { Ok(text.to_string()) } else { Err(tr!("a porta {p} já está em uso neste computador", "port {p} is in use on this computer")) }
        }
        _ => Err(tr!("um número de 1024 a 65535", "a number from 1024 to 65535")),
    }
}

/// A path as people give it: with quotes, or dragged to the terminal.
fn path_of(text: &str) -> PathBuf {
    let text = text.trim().trim_matches(['"', '\'']);
    let text = if cfg!(windows) { text.to_string() } else { text.replace("\\ ", " ") };
    match (text.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => Path::new(&home).join(rest),
        _ => text.into(),
    }
}

fn check_world(text: &str) -> Result<String, String> {
    let p = path_of(text);
    let packed = p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mcworld") || e.eq_ignore_ascii_case("zip"));
    if (packed && p.is_file()) || (p.join("level.dat").is_file() && p.join("db").is_dir()) {
        return Ok(p.display().to_string());
    }
    Err(if p.join("region").is_dir() {
        tr!("esse mundo é do Java; precisa ser do Bedrock", "that is a Java world; it has to be a Bedrock one")
    } else {
        tr!("não achei um mundo aí: indique a pasta que tem level.dat, ou um arquivo .mcworld", "no world there: give the folder with level.dat, or a .mcworld file")
    })
}

/// A folder with other things in it is not where a server should spread its files.
fn best_folder(here: &Path) -> &'static str {
    let own = std::env::current_exe().ok().and_then(|p| p.file_name().map(|n| n.to_os_string()));
    let others = std::fs::read_dir(here).into_iter().flatten().flatten().filter(|e| {
        let name = e.file_name();
        let text = name.to_string_lossy().to_lowercase();
        Some(&name) != own.as_ref() && !text.starts_with('.') && !text.ends_with(".md") && !text.ends_with(".txt") && !["occator", "data", "plugins", "worlds", "resource_packs"].contains(&text.as_str())
    });
    if others.count() > 0 { "occator" } else { "." }
}

/// Asks, and leaves server.properties ready.
pub fn ask() -> std::io::Result<First> {
    terminal::enable_raw_mode()?;
    let done = questions();
    let _ = terminal::disable_raw_mode();
    done
}

fn questions() -> std::io::Result<First> {
    say(OK, "\r\nOccator")?;
    let languages = [("Português".to_string(), String::new()), ("English".to_string(), String::new())];
    let l = choice("Idioma / Language", &languages, lang::english() as usize)?;
    let code = ["pt", "en"][l];
    lang::set(code);
    say(SOFT, &tr!("Vamos criar o seu servidor. Enter aceita o que já está escrito.", "Let's make your server. Enter takes what is already there."))?;

    let here = std::env::current_dir()?;
    if best_folder(&here) != "." {
        let hint = tr!("os arquivos do servidor ficam nela", "the files of the server go in it");
        let label = tr!("Pasta do servidor", "Folder of the server");
        let dir = text(&label, best_folder(&here), &hint, |t| if t.is_empty() { Err(tr!("escreva um nome", "write a name")) } else { Ok(here.join(path_of(t)).display().to_string()) })?;
        let dir = here.join(path_of(&dir));
        std::fs::create_dir_all(&dir)?;
        std::env::set_current_dir(&dir)?;
        if Path::new("server.properties").exists() {
            say(SOFT, &tr!("Já existe um servidor aí: abrindo.", "There is a server there: opening it."))?;
            return Ok(First { start: Start::Void });
        }
    }

    let name = text(&tr!("Nome do servidor", "Name of the server"), &tr!("Meu Servidor", "My Server"), "", |t| if t.is_empty() { Err(tr!("escreva um nome", "write a name")) } else { Ok(t.to_string()) })?;
    let port = (19132..19200).find(|p| free(*p)).unwrap_or(19132).to_string();
    let port = text(&tr!("Porta", "Port"), &port, &tr!("a do Minecraft é 19132", "Minecraft's own is 19132"), check_port)?;
    let hint = tr!("para ser operador; pode ficar vazio", "to be an operator; can be left empty");
    let owner = text(&tr!("Seu nome no Minecraft", "Your name in Minecraft"), "", &hint, |t| Ok(if t.is_empty() { "-".into() } else { t.to_string() }))?;

    let options = [
        (tr!("Vazio", "Empty"), tr!("lobby e minigames", "lobby and minigames")),
        (tr!("Plano", "Flat"), tr!("construir e testar", "to build and test")),
        (tr!("Ilha", "Island"), tr!("base de Skyblock", "the start of a Skyblock")),
        (tr!("Já tenho um mundo", "I have a world"), tr!("pasta ou .mcworld", "a folder or a .mcworld")),
    ];
    let start = match choice(&tr!("Começar com qual mundo?", "Which world to start with?"), &options, 0)? {
        0 => Start::Void,
        1 => Start::Flat,
        2 => Start::Island,
        _ => {
            let hint = tr!("pode arrastar para cá", "you can drag it here");
            let p = text(&tr!("Onde ele está", "Where it is"), "", &hint, check_world)?;
            Start::Mine(path_of(&p))
        }
    };

    let island = start == Start::Island;
    let answers = [
        ("language", code),
        ("motd", &name),
        ("server-port", &port),
        ("gamemode", if island { "survival" } else { "creative" }),
        ("difficulty", if island { "normal" } else { "peaceful" }),
        ("survival", if island { "on" } else { "off" }),
    ];
    std::fs::write("server.properties", properties(&answers))?;
    if !owner.is_empty() {
        std::fs::write("ops.txt", format!("{}\n", owner.to_lowercase()))?;
    }
    say(SOFT, &tr!("Pronto. Isso tudo fica em {} e pode ser mudado depois.", "Done. All of it is in {} and can be changed later.", std::env::current_dir()?.join("server.properties").display()))?;
    say(SOFT, "")?;
    Ok(First { start })
}

/// The example file, which explains every line, with these values.
fn properties(answers: &[(&str, &str)]) -> String {
    let example = include_str!("../../../server.properties.example");
    let line = |l: &str| {
        let key = l.split_once('=').map(|(k, _)| k);
        match answers.iter().find(|(k, _)| Some(*k) == key) {
            // one line is one answer
            Some((k, v)) => format!("{k}={}\n", v.replace(['\n', '\r'], " ")),
            None => format!("{l}\n"),
        }
    };
    example.lines().map(line).collect()
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() {
        if e.path().is_dir() {
            copy(&e.path(), &to.join(e.file_name()))?;
        } else if e.file_name() != "LOCK" {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

impl First {
    pub fn make_world(self, dir: &Path, gd: &GameData) -> Result<(), String> {
        if dir.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(dir.parent().unwrap_or(dir)).map_err(|e| e.to_string())?;
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("world");
        match self.start {
            Start::Void => World::create(dir, name, &Generator::None, gd).map(drop),
            Start::Flat => World::create(dir, name, &Generator::Flat { layers: generator::default_flat_layers(), biome: 1, bottom: 0 }, gd).map(drop),
            Start::Mine(from) if from.is_dir() => copy(&from, dir).map_err(|e| format!("{}: {e}", from.display())),
            Start::Mine(from) => crate::server::unpack_world(&from, dir).map_err(|e| format!("{}: {e}", from.display())),
            Start::Island => {
                let mut w = World::create(dir, name, &Generator::None, gd)?;
                island(&mut w, gd);
                w.save(gd)?;
                w.flush()
            }
        }
    }
}

/// Grass over dirt in an L, with a tree and a chest: what every Skyblock starts from.
fn island(w: &mut World, gd: &GameData) {
    let [x, y, z] = w.spawn;
    let mut put = |dx: i32, dy: i32, dz: i32, name: &str| {
        if let Some(id) = gd.default_block(name) {
            w.set_block([x + dx, y + dy, z + dz], id, gd);
        }
    };
    // the platform of an empty world
    for dx in -4..=4 {
        for dz in -4..=4 {
            put(dx, -1, dz, "air");
        }
    }
    for dx in -1..=4 {
        for dz in -1..=4 {
            if dx > 1 && dz > 1 {
                continue;
            }
            put(dx, -1, dz, "grass_block");
            put(dx, -2, dz, "dirt");
            put(dx, -3, dz, "dirt");
        }
    }
    put(0, -3, 0, "bedrock");
    let (tx, tz) = (4, 0);
    for dy in 2..=5 {
        let r = if dy < 4 { 2 } else { 1 };
        for dx in -r..=r {
            for dz in -r..=r {
                let corner = i32::abs(dx) == r && i32::abs(dz) == r;
                if !corner || dy == 2 {
                    put(tx + dx, dy, tz + dz, "oak_leaves");
                }
            }
        }
    }
    for dy in 0..=4 {
        put(tx, dy, tz, "oak_log");
    }
    put(0, 0, 4, "chest");
    let item = |slot: i8, name: &str, count: i8| {
        Tag::Compound(vec![
            ("Name".into(), Tag::String(format!("minecraft:{name}"))),
            ("Count".into(), Tag::Byte(count)),
            ("Damage".into(), Tag::Short(0)),
            ("Slot".into(), Tag::Byte(slot)),
        ])
    };
    let items = vec![item(12, "ice", 2), item(13, "lava_bucket", 1), item(14, "melon_seeds", 1), item(15, "sugar_cane", 1)];
    let at = [x, y, z + 4];
    let chest = vec![
        ("id".into(), Tag::String("Chest".into())),
        ("x".into(), Tag::Int(at[0])),
        ("y".into(), Tag::Int(at[1])),
        ("z".into(), Tag::Int(at[2])),
        ("Items".into(), Tag::List(10, items)),
    ];
    w.set_block_entity(at, Tag::Compound(chest), gd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_has_the_answers_and_the_explanations() {
        let t = properties(&[("motd", "Ilha\ndo Zé"), ("server-port", "19140"), ("language", "pt")]);
        assert!(t.contains("\nmotd=Ilha do Zé\n") && t.contains("\nserver-port=19140\n") && t.contains("\nlanguage=pt\n"));
        assert!(t.contains("# how many backups to keep") && !t.contains("19132\n"));
    }

    #[test]
    fn a_path_with_quotes_or_dragged() {
        assert_eq!(path_of("\"/srv/meu mapa\""), Path::new("/srv/meu mapa"));
        #[cfg(unix)]
        assert_eq!(path_of("/srv/meu\\ mapa"), Path::new("/srv/meu mapa"));
        assert!(check_world("/nada/aqui").is_err());
    }
}
