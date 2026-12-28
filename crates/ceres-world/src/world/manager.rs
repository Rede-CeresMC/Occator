//! All loaded worlds (multi-world) and dynamic world creation.

use super::*;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex};

pub struct WorldManager {
    pub root: PathBuf,
    pub worlds: Vec<World>,
    pub default: usize,
    /// void worlds other than the default one get a place of their own, far from the others
    pub spread: bool,
    /// number of the place to try first: a place just left is the last to be used again
    next_place: usize,
    /// where the chunks of the maps opened before are
    known: Arc<Mutex<place::Known>>,
    /// worlds another thread is opening
    opening: Vec<(String, Receiver<Res<World>>)>,
}

/// Opens a world and finds out where its chunks are, for which a map that was never opened here is
/// gone through whole: from a tenth of a second to many seconds, by its size.
fn open_to_place(dir: &Path, spread: bool, known: &Mutex<place::Known>) -> Res<World> {
    let stamp = if spread { place::stamp(dir) } else { None }; // opening changes the files
    let mut w = World::open(dir)?;
    // terrain without end is not moved (see `place`)
    if spread && matches!(w.generator, Generator::None) {
        let before = stamp.and_then(|s| known.lock().unwrap().get(s));
        w.areas = before.unwrap_or_else(|| {
            let areas = w.read_areas();
            if let Some(s) = stamp {
                known.lock().unwrap().add(s, &areas);
            }
            areas
        });
    }
    Ok(w)
}

impl WorldManager {
    /// Opens the worlds of the folder: all of them, or only those `wanted` accepts (the default
    /// one always; the others stay on disk until a plugin or a command loads them).
    pub fn load_all(root: &Path, default_name: &str, wanted: &dyn Fn(&str) -> bool, spread: bool, gd: &GameData) -> Res<WorldManager> {
        std::fs::create_dir_all(root).map_err(|e| format!("{}: {e}", root.display()))?;
        let mut worlds = Vec::new();
        let known = Arc::new(Mutex::new(place::Known::read(root)));
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
            .map_err(|e| format!("{}: {e}", root.display()))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join("level.dat").is_file() && p.join("db").is_dir())
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n == default_name || wanted(n)))
            .collect();
        dirs.sort();
        let mut failed = Vec::new();
        for d in dirs {
            match open_to_place(&d, spread, &known) {
                Ok(w) => {
                    println!(
                        "[Worlds] loaded \"{}\" ({}) spawn={:?}{}{}",
                        w.folder,
                        w.display_name,
                        w.spawn,
                        if w.flat { " flat" } else { "" },
                        if w.void_world { " void" } else { "" }
                    );
                    worlds.push(w);
                }
                Err(e) => {
                    eprintln!("[Worlds] failed to load {}: {e}", d.display());
                    failed.push(format!("{}: {e}", d.display()));
                }
            }
        }
        // a world that exists but did not open (locked by another server, damaged...) must never be
        // replaced by a new one with the same name: stop instead
        if !failed.is_empty() && (worlds.is_empty() || !worlds.iter().any(|w| w.folder == default_name)) {
            return Err(format!(
                "could not open {} (is another server using this folder?); not creating a new world over it",
                failed.join("; ")
            ));
        }
        if worlds.is_empty() {
            println!("[Worlds] no worlds found in {}, creating flat world \"{default_name}\"...", root.display());
            let flat = Generator::Flat { layers: generator::default_flat_layers(), biome: 1, bottom: 0 };
            let created = World::create(&root.join(default_name), default_name, &flat, gd)?;
            worlds.push(created);
        }
        let default = worlds.iter().position(|w| w.folder == default_name).unwrap_or_else(|| {
            eprintln!("[Worlds] level-name \"{default_name}\" not found, using \"{}\"", worlds[0].folder);
            0
        });
        let mut all = WorldManager { root: root.to_path_buf(), worlds, default, spread, next_place: 0, known, opening: Vec::new() };
        for i in 0..all.worlds.len() {
            all.place(i);
        }
        Ok(all)
    }

    /// Finds where to put a world just opened. The default one stays where it is on disk.
    fn place(&mut self, i: usize) {
        if !self.spread {
            return;
        }
        // terrain without end has no place where it does not meet another world: it stays where it
        // is and, unless it is the default one, nobody needs to know where its chunks are
        let endless = !matches!(self.worlds[i].generator, Generator::None);
        if endless && i != self.default {
            return;
        }
        let w = &mut self.worlds[i];
        if endless {
            w.areas = w.read_areas();
        }
        if i == self.default {
            return;
        }
        let spawn = (w.spawn[0] >> 4, w.spawn[2] >> 4);
        if w.areas.is_empty() {
            w.areas.push([spawn.0, spawn.0, spawn.1, spawn.1]);
        }
        // at start every world is in the list already: only those that have their place count
        let taken: Vec<place::Area> = self.worlds.iter().enumerate().filter(|(j, o)| *j != i && o.is_open() && (*j == self.default || o.origin != (0, 0))).flat_map(|(_, o)| o.areas()).collect();
        match place::find_place(&self.worlds[i].areas, spawn, &taken, self.next_place) {
            Some((origin, next)) => {
                self.worlds[i].set_origin(origin);
                self.next_place = next;
            }
            None => eprintln!("[Worlds] no free place for \"{}\": it stays at its own coordinates", self.worlds[i].folder),
        }
    }

    pub fn create_world(&mut self, folder: &str, generator: &Generator, gd: &GameData) -> Res<usize> {
        if self.worlds.iter().any(|w| w.folder.eq_ignore_ascii_case(folder)) {
            return Err(format!("world \"{folder}\" already exists"));
        }
        valid_folder(folder)?;
        if self.root.join(folder).exists() {
            return Err(format!("the folder \"{folder}\" already exists"));
        }
        let w = World::create(&self.root.join(folder), folder, generator, gd)?;
        Ok(self.add(w))
    }

    /// Puts a world in a free place (one left by an unloaded world) or at the end.
    fn add(&mut self, w: World) -> usize {
        let i = match self.worlds.iter().position(|o| !o.is_open()) {
            Some(i) => {
                self.worlds[i] = w;
                i
            }
            None => {
                self.worlds.push(w);
                self.worlds.len() - 1
            }
        };
        self.place(i);
        i
    }

    pub fn index_of(&self, folder: &str) -> Option<usize> {
        self.worlds.iter().position(|w| w.is_open() && w.folder.eq_ignore_ascii_case(folder))
    }

    /// Every world folder on disk, loaded or not, in alphabetical order.
    pub fn folders(&self) -> Vec<String> {
        let dirs = std::fs::read_dir(&self.root).into_iter().flatten().flatten();
        let mut l: Vec<String> =
            dirs.filter(|e| e.path().join("level.dat").is_file() && e.path().join("db").is_dir()).filter_map(|e| e.file_name().into_string().ok()).collect();
        l.sort();
        l
    }

    /// Opens a world folder that is not loaded, at once.
    pub fn load_world(&mut self, folder: &str) -> Res<usize> {
        if let Some(i) = self.index_of(folder) {
            return Ok(i);
        }
        // another thread is at it: nobody else can open the same files
        if let Some(at) = self.opening.iter().position(|(f, _)| f.eq_ignore_ascii_case(folder)) {
            let (_, done) = self.opening.swap_remove(at);
            let w = done.recv().unwrap_or_else(|_| Err("it could not be opened".into()))?;
            return Ok(self.add(w));
        }
        let w = open_to_place(&self.closed_folder(folder)?, self.spread, &self.known)?;
        Ok(self.add(w))
    }

    fn closed_folder(&self, folder: &str) -> Res<PathBuf> {
        valid_folder(folder)?;
        let dir = self.root.join(folder);
        if dir.join("level.dat").is_file() { Ok(dir) } else { Err(format!("there is no world \"{folder}\"")) }
    }

    /// Opens a world folder in another thread; `opened` tells when it is there.
    pub fn open_aside(&mut self, folder: &str) -> Res<()> {
        if self.index_of(folder).is_some() || self.opening.iter().any(|(f, _)| f.eq_ignore_ascii_case(folder)) {
            return Ok(());
        }
        let dir = self.closed_folder(folder)?;
        let (tell, done) = channel();
        let (spread, known) = (self.spread, self.known.clone());
        let run = move || {
            let _ = tell.send(open_to_place(&dir, spread, &known));
        };
        std::thread::Builder::new().name("world-open".into()).spawn(run).map_err(|e| e.to_string())?;
        self.opening.push((folder.to_string(), done));
        Ok(())
    }

    /// The worlds of `open_aside` that are open now, or could not be.
    pub fn opened(&mut self) -> Vec<(String, Res<usize>)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.opening.len() {
            let done = match self.opening[i].1.try_recv() {
                Err(TryRecvError::Empty) => {
                    i += 1;
                    continue;
                }
                Err(TryRecvError::Disconnected) => Err("it could not be opened".into()),
                Ok(done) => done,
            };
            let (folder, _) = self.opening.swap_remove(i);
            out.push((folder, done.map(|w| self.add(w))));
        }
        out
    }

    /// Copies a world (a map kept as a template) to a new folder. When it is loaded, somebody may be
    /// looking at it: the copy is what was last saved, with nothing of what is only in memory.
    pub fn copy_world(&mut self, from: &str, to: &str) -> Res<()> {
        valid_folder(from)?;
        valid_folder(to)?;
        if let Some(i) = self.index_of(from) {
            self.worlds[i].flush()?;
        }
        let (src, dst) = (self.root.join(from), self.root.join(to));
        if !src.join("level.dat").is_file() {
            return Err(format!("there is no world \"{from}\""));
        }
        if dst.exists() {
            return Err(format!("the folder \"{to}\" already exists"));
        }
        copy_dir(&src, &dst).map_err(|e| format!("copying \"{from}\": {e}"))
    }
}

/// Plugins give these names: only a plain folder inside the worlds folder is accepted.
pub fn valid_folder(name: &str) -> Res<()> {
    let bad = name.is_empty() || name.len() > 64 || name.starts_with('.') || name.contains(['/', '\\', ':', '\0']);
    if bad { Err(format!("\"{name}\" is not a valid world name")) } else { Ok(()) }
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let kind = e.file_type()?;
        if kind.is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()))?;
        } else if kind.is_file() && e.file_name() != "LOCK" {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}
