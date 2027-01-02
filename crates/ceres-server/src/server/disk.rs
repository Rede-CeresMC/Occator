//! Files written behind the game's back: players, mobs and maps are handed over as bytes and a thread
//! writes them, each to a temporary name first (a crash never leaves half a file). Whoever reads one
//! that is still waiting gets the new bytes.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

/// What a file will have.
#[derive(Clone)]
struct File {
    bytes: Arc<Vec<u8>>,
    /// compressed by the thread, and not by who handed it over
    gzip: bool,
}

#[derive(Default)]
struct Waiting {
    files: HashMap<PathBuf, File>,
    order: VecDeque<PathBuf>,
    /// the last one could not be written (a full disk)
    failing: bool,
}

pub(crate) struct Disk {
    waiting: Arc<(Mutex<Waiting>, Condvar)>,
}

/// The one of the server: files of players, maps, mobs and plugins go through the same thread.
pub(crate) fn disk() -> &'static Disk {
    static DISK: std::sync::OnceLock<Disk> = std::sync::OnceLock::new();
    DISK.get_or_init(Disk::new)
}

impl Disk {
    pub(crate) fn new() -> Disk {
        let waiting: Arc<(Mutex<Waiting>, Condvar)> = Arc::default();
        let w = waiting.clone();
        std::thread::Builder::new().name("files".into()).spawn(move || work(&w)).expect("a thread for the files");
        Disk { waiting }
    }

    /// The newest bytes win: a file changed twice while waiting is written once.
    pub(crate) fn write(&self, path: PathBuf, bytes: Vec<u8>) {
        self.hand_over(path, bytes, false);
    }

    /// The same, compressed on the way to the disk.
    pub(crate) fn write_gzip(&self, path: PathBuf, bytes: Vec<u8>) {
        self.hand_over(path, bytes, true);
    }

    fn hand_over(&self, path: PathBuf, bytes: Vec<u8>, gzip: bool) {
        let mut w = self.waiting.0.lock().unwrap();
        if w.files.insert(path.clone(), File { bytes: Arc::new(bytes), gzip }).is_none() {
            w.order.push_back(path);
        }
        self.waiting.1.notify_all();
    }

    pub(crate) fn read(&self, path: &Path) -> Option<Vec<u8>> {
        self.waiting(path).map(|b| b.to_vec()).or_else(|| std::fs::read(path).ok())
    }

    /// Waits until everything is written.
    pub(crate) fn flush(&self) {
        let w = self.waiting.0.lock().unwrap();
        drop(self.waiting.1.wait_while(w, |w| !w.files.is_empty()));
    }

    /// The bytes of a file still waiting to be written, as they were handed over.
    pub(crate) fn waiting(&self, path: &Path) -> Option<Arc<Vec<u8>>> {
        self.waiting.0.lock().unwrap().files.get(path).map(|f| f.bytes.clone())
    }

    /// Writes it here and now: the only way to know whether it worked.
    pub(crate) fn write_now(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        self.flush();
        let done = put(path, bytes);
        self.waiting.0.lock().unwrap().failing = done.is_err();
        done
    }

    pub(crate) fn failing(&self) -> bool {
        self.waiting.0.lock().unwrap().failing
    }
}

fn work((waiting, changed): &(Mutex<Waiting>, Condvar)) {
    let mut w = waiting.lock().unwrap();
    loop {
        let Some(path) = w.order.pop_front() else {
            w = changed.wait(w).unwrap();
            continue;
        };
        let Some(file) = w.files.get(&path).cloned() else { continue };
        drop(w);
        let done = if file.gzip { gzip(&file.bytes).and_then(|b| put(&path, &b)) } else { put(&path, &file.bytes) };
        if let Err(e) = &done {
            eprintln!("[Server] could not write {}: {e}", path.display());
        }
        w = waiting.lock().unwrap();
        w.failing = done.is_err();
        // changed while it was being written: once more, with the new bytes
        if w.files.get(&path).is_some_and(|f| Arc::ptr_eq(&f.bytes, &file.bytes)) {
            w.files.remove(&path);
        } else {
            w.order.push_back(path);
        }
        changed.notify_all();
    }
}

pub(crate) fn gzip(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    use std::io::Write;
    let mut w = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    w.write_all(bytes)?;
    w.finish()
}

fn put(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_bytes_win_and_are_read_at_once() {
        let dir = std::env::temp_dir().join(format!("occator-disk-{}", std::process::id()));
        let d = Disk::new();
        for n in 0..200u32 {
            for file in 0..5 {
                let path = dir.join(format!("{file}.nbt"));
                d.write(path.clone(), n.to_le_bytes().to_vec());
                assert_eq!(d.read(&path).unwrap(), n.to_le_bytes());
            }
        }
        d.flush();
        for file in 0..5 {
            assert_eq!(std::fs::read(dir.join(format!("{file}.nbt"))).unwrap(), 199u32.to_le_bytes());
        }
        let path = dir.join("0.nbt");
        d.write_gzip(path.clone(), vec![7; 5000]);
        assert_eq!(d.read(&path).unwrap(), [7; 5000], "what waits is read as it came");
        d.flush();
        let mut open = Vec::new();
        std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&std::fs::read(&path).unwrap()[..]), &mut open).unwrap();
        assert_eq!(open, [7; 5000]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 5, "a temporary file was left");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
