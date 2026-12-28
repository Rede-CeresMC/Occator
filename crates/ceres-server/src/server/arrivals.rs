//! Worlds that arrive while the server runs: a folder copied into `worlds/`, or a `.mcworld`/`.zip`
//! dropped there, which becomes one. Nothing has to be restarted: the name shows up in the
//! suggestions of `/world`, and `/world <name>` opens it and goes there.
//!
//! The disk is only looked at from a thread of its own, every two seconds. Something is only taken
//! as ready when it did not change between two looks: a big map takes time to copy.

use super::*;
use crate::lang::tr;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const LOOK_EVERY: Duration = Duration::from_secs(2);
const MAX_FILES: usize = 100_000;
/// a zip of the kind the game makes cannot be bigger
const MAX_BYTES: u64 = 8 << 30;

#[derive(Debug, PartialEq)]
pub(crate) enum News {
    Arrived(String),
    Left,
    Trouble(String),
}

/// How a file or folder looks: when all that is in it was written and how big it is.
type Look = (usize, u64, Option<SystemTime>);

fn look(path: &Path) -> Look {
    let own = |p: &Path| p.metadata().map(|m| (m.len(), m.modified().ok())).unwrap_or_default();
    if path.is_file() {
        let (size, at) = own(path);
        return (1, size, at);
    }
    let inside = [path.to_path_buf(), path.join("db")];
    let files = inside.iter().flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten()).map(|e| own(&e.path()));
    files.fold((0, 0, None), |(n, size, last), (s, at)| (n + 1, size + s, last.max(at)))
}

fn is_world(dir: &Path) -> bool {
    dir.join("level.dat").is_file() && dir.join("db").is_dir()
}

/// "Meu Mapa (1)" is not a name one can type in a command.
pub(crate) fn plain_name(name: &str) -> String {
    let plain = |c: char| match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        c if c.is_ascii_alphanumeric() || c == '-' => c,
        _ => '_',
    };
    let clean: String = name.chars().map(|c| if c.is_uppercase() { c.to_lowercase().map(plain).collect::<String>().to_uppercase() } else { plain(c).to_string() }).collect();
    let parts: Vec<&str> = clean.split('_').filter(|p| !p.is_empty()).collect();
    parts.join("_").chars().take(48).collect()
}

/// Makes the folder `to` out of a `.mcworld` or `.zip`, whatever folder the world is in inside it.
/// It only gets its name when all of it is written.
pub(crate) fn unpack(zip: &Path, to: &Path) -> Result<(), String> {
    let data = std::fs::read(zip).map_err(|e| e.to_string())?;
    let mut names = Vec::new();
    // only the names: the contents are not kept
    crate::packs::each_in_zip(&data, MAX_FILES, MAX_BYTES, |name, _| {
        names.push(name);
        Ok(())
    })?;
    let root = names.iter().filter_map(|n| n.strip_suffix("level.dat")).filter(|p| p.is_empty() || p.ends_with('/')).min_by_key(|p| p.len());
    let root = root.ok_or_else(|| tr!("não tem level.dat: não é um mundo do Bedrock", "it has no level.dat: not a Bedrock world"))?;
    if !names.iter().any(|n| n.strip_prefix(root).is_some_and(|n| n.starts_with("db/"))) {
        return Err(tr!("não tem a pasta db: parece um mundo do Java", "it has no db folder: it looks like a Java world"));
    }
    let name = to.file_name().and_then(|n| n.to_str()).unwrap_or("world");
    let part = to.with_file_name(format!(".{name}.part"));
    let _ = std::fs::remove_dir_all(&part);
    let done = crate::packs::each_in_zip(&data, MAX_FILES, MAX_BYTES, |name, contents| {
        let Some(name) = name.strip_prefix(root) else { return Ok(()) };
        let path = part.join(name);
        std::fs::create_dir_all(path.parent().unwrap_or(&part)).and_then(|_| std::fs::write(&path, contents)).map_err(|e| format!("{name}: {e}"))
    });
    let done = done.and_then(|_| std::fs::rename(&part, to).map_err(|e| e.to_string()));
    if done.is_err() {
        let _ = std::fs::remove_dir_all(&part);
    }
    done
}

#[derive(Default)]
struct Watcher {
    root: PathBuf,
    known: BTreeSet<String>,
    /// new ones still being copied
    coming: BTreeMap<PathBuf, Look>,
    /// files already dealt with, as they were
    seen: BTreeMap<PathBuf, Look>,
}

impl Watcher {
    fn new(root: PathBuf) -> Watcher {
        let mut w = Watcher { root, ..Default::default() };
        let (folders, zips) = w.list();
        w.known = folders.into_iter().collect();
        // one whose world is there was unpacked some other day
        w.seen = zips.into_iter().filter(|z| w.folder_of(z).exists()).map(|z| (z.clone(), look(&z))).collect();
        w
    }

    fn folder_of(&self, zip: &Path) -> PathBuf {
        self.root.join(plain_name(&zip.file_stem().unwrap_or_default().to_string_lossy()))
    }

    fn list(&self) -> (Vec<String>, Vec<PathBuf>) {
        let (mut folders, mut zips) = (Vec::new(), Vec::new());
        for e in std::fs::read_dir(&self.root).into_iter().flatten().flatten() {
            let path = e.path();
            let Ok(name) = e.file_name().into_string() else { continue };
            if name.starts_with('.') {
                continue;
            }
            if is_world(&path) {
                folders.push(name);
            } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("mcworld") || x.eq_ignore_ascii_case("zip")) && path.is_file() {
                zips.push(path);
            }
        }
        (folders, zips)
    }

    /// Whether it is as it was the last time.
    fn settled(&mut self, path: &Path) -> bool {
        let now = look(path);
        if self.coming.get(path) == Some(&now) {
            self.coming.remove(path);
            return true;
        }
        self.coming.insert(path.to_path_buf(), now);
        false
    }

    fn step(&mut self) -> Vec<News> {
        let mut news = Vec::new();
        let (folders, zips) = self.list();
        let gone = self.known.len();
        self.known.retain(|k| folders.contains(k));
        if self.known.len() < gone {
            news.push(News::Left);
        }
        for f in folders {
            let dir = self.root.join(&f);
            if self.known.contains(&f) || !self.settled(&dir) {
                continue;
            }
            // the ones plugins make for a match are not news
            if !dir.join(worlds::MADE_BY_PLUGIN).is_file() {
                news.push(News::Arrived(f.clone()));
            }
            self.known.insert(f);
        }
        for z in zips {
            if self.seen.get(&z) == Some(&look(&z)) || !self.settled(&z) {
                continue;
            }
            self.seen.insert(z.clone(), look(&z));
            let to = self.folder_of(&z);
            let (file, name) = (z.file_name().unwrap_or_default().to_string_lossy().to_string(), to.file_name().unwrap_or_default().to_string_lossy().to_string());
            if name.is_empty() || to == self.root {
                news.push(News::Trouble(tr!("{file}: dê um nome com letras ao arquivo", "{file}: give the file a name with letters")));
            } else if to.exists() {
                news.push(News::Trouble(tr!(
                    "{file}: já existe o mundo {name}. Para trocar: /world unload {name}, apague a pasta e solte o arquivo de novo",
                    "{file}: there is a world {name} already. To replace it: /world unload {name}, delete the folder and drop the file again"
                )));
            } else {
                match unpack(&z, &to) {
                    // whole already
                    Ok(()) => {
                        self.known.insert(name.clone());
                        news.push(News::Arrived(name));
                    }
                    Err(e) => news.push(News::Trouble(format!("{file}: {e}"))),
                }
            }
        }
        self.coming.retain(|p, _| p.exists());
        news
    }
}

/// Starts looking at the folder of the worlds.
pub(crate) fn watch(root: PathBuf) -> std::sync::mpsc::Receiver<News> {
    let (tx, rx) = std::sync::mpsc::channel();
    let run = move || {
        let mut w = Watcher::new(root);
        loop {
            std::thread::sleep(LOOK_EVERY);
            if w.step().into_iter().any(|n| tx.send(n).is_err()) {
                return;
            }
        }
    };
    if let Err(e) = std::thread::Builder::new().name("worlds".into()).spawn(run) {
        eprintln!("[Worlds] new folders will not be noticed: {e}");
    }
    rx
}

impl Server {
    /// Tells who can go to it that a world arrived.
    pub(crate) fn world_arrivals(&mut self) {
        let mut changed = false;
        while let Ok(news) = self.arrivals.try_recv() {
            changed = true;
            match news {
                News::Left => {}
                News::Trouble(what) => eprintln!("[Worlds] {what}"),
                News::Arrived(name) if self.world_index(&name).is_some() => {}
                News::Arrived(name) => {
                    println!("{}", tr!("[Worlds] mundo novo: {name}. Entre com /world {name}", "[Worlds] new world: {name}. Go there with /world {name}"));
                    let sids: Vec<SessionId> = self.players.iter().filter(|(_, p)| p.state == State::Spawned).map(|(s, _)| *s).collect();
                    for sid in sids.into_iter().map(commands::Sender::Player) {
                        if self.may_run(sid, "world") {
                            self.reply(sid, &tr!("§aMundo novo: §f{name}§a. Entre com §f/world {name}", "§aNew world: §f{name}§a. Go there with §f/world {name}"));
                        }
                    }
                }
            }
        }
        if changed {
            self.broadcast_available_commands();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(dir: &Path) {
        std::fs::create_dir_all(dir.join("db")).unwrap();
        std::fs::write(dir.join("level.dat"), "x").unwrap();
        std::fs::write(dir.join("db/CURRENT"), "x").unwrap();
    }

    #[test]
    fn folders_and_files_dropped_while_running() {
        let root = std::env::temp_dir().join(format!("occator-arrivals-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        world(&root.join("old"));
        let mut w = Watcher::new(root.clone());
        assert!(w.step().is_empty(), "the ones of the start are not news");

        world(&root.join("Castelo"));
        assert!(w.step().is_empty(), "seen once: it may still be copied");
        std::fs::write(root.join("Castelo/db/000005.ldb"), "more").unwrap();
        assert!(w.step().is_empty(), "it was");
        assert_eq!(w.step(), [News::Arrived("Castelo".into())]);
        assert!(w.step().is_empty());

        let files = ["level.dat", "db/CURRENT", "db/000005.ldb"].map(|n| (format!("Mapa/{n}"), b"abc".to_vec()));
        std::fs::write(root.join("Minha Ilha Ênfase (1).mcworld"), crate::packs::write_zip(&files)).unwrap();
        w.step();
        assert_eq!(w.step(), [News::Arrived("Minha_Ilha_Enfase_1".into())]);
        assert_eq!(std::fs::read(root.join("Minha_Ilha_Enfase_1/db/000005.ldb")).unwrap(), b"abc");
        assert!(w.step().is_empty());

        std::fs::write(root.join("java.zip"), crate::packs::write_zip(&[("level.dat".into(), vec![]), ("region/r.0.0.mca".into(), vec![])])).unwrap();
        w.step();
        assert!(matches!(&w.step()[..], [News::Trouble(t)] if t.contains("db")));
        assert!(w.step().is_empty(), "said once");

        std::fs::remove_dir_all(root.join("Castelo")).unwrap();
        assert_eq!(w.step(), [News::Left]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn nothing_is_written_outside_the_folder() {
        let zip = crate::packs::write_zip(&[("level.dat".into(), vec![]), ("db/../../../evil".into(), vec![1])]);
        let dir = std::env::temp_dir().join(format!("occator-evil-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("evil.mcworld"), zip).unwrap();
        assert!(unpack(&dir.join("evil.mcworld"), &dir.join("evil")).is_err());
        assert!(!dir.join("evil").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
