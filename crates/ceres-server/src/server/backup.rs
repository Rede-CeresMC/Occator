//! Backups of the worlds and players (`/backup`, and automatically every `backup-interval`
//! minutes). Each backup is a folder `backups/<date>_<time>Z/` with `worlds/`, `players/` and the
//! server's lists (ops, bans, whitelist). Everything is saved first; then the LevelDB tables
//! (`*.ldb`/`*.sst`, never changed once written) are hard links to the live files, so a backup
//! takes a moment and almost no disk, and the other files (log, MANIFEST, level.dat...) are
//! copied. To restore: stop the server and copy the folders back. Only the newest `backup-keep`
//! backups are kept.

use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const BACKUP_DIR: &str = "backups";
const LISTS: [&str; 5] = ["ops.txt", "banned-players.txt", "banned-ips.txt", "white-list.txt", "server.properties"];

/// UTC date and time for a folder name: 2026-11-29_14-30-05Z.
fn stamp() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let days = (secs / 86_400) as i64;
    // civil date from days since 1970-01-01 (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}_{:02}-{:02}-{:02}Z", secs / 3600 % 24, secs / 60 % 60, secs % 60)
}

/// LevelDB tables are immutable once written: a hard link is enough.
fn immutable(path: &Path) -> bool {
    matches!(path.extension().and_then(|e| e.to_str()), Some("ldb" | "sst"))
}

/// How many times a folder is looked at again because its files changed meanwhile.
const TRIES: u32 = 20;

/// A file changed a moment ago may change again without its date showing it: dates move in steps.
const SETTLED: Duration = Duration::from_millis(100);

/// The names in a folder.
fn names(dir: &Path) -> std::io::Result<BTreeSet<OsString>> {
    std::fs::read_dir(dir)?.map(|e| e.map(|e| e.file_name())).collect()
}

struct File {
    len: u64,
    date: SystemTime,
    link: bool,
    /// it had not changed for a while: the same size and date later mean the same file
    settled: bool,
}

/// What was already copied of a folder.
#[derive(Default)]
struct Copied {
    files: BTreeMap<OsString, File>,
    /// bytes copied and linked of the folders inside
    folders: BTreeMap<OsString, (u64, u64)>,
}

/// Copies `from` into `to` (hard links for LevelDB tables). Returns the bytes copied (links cost
/// nothing) and the bytes linked. The database tidies itself up in the background: when files came
/// or went during the copy its index would name tables the copy does not have, so what changed is
/// copied again. Only that: a slow disk would never catch a busy database by starting over.
pub(crate) fn copy_tree(from: &Path, to: &Path) -> std::io::Result<(u64, u64)> {
    std::fs::create_dir_all(to)?;
    let mut done = Copied::default();
    for _ in 1..TRIES {
        let before = names(from)?;
        match copy_changes(from, to, &mut done) {
            Ok(total) if names(from)? == before => return Ok(total),
            // (on Windows a file being deleted is "access denied")
            Err(e) if !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied) => return Err(e),
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    copy_changes(from, to, &mut done)
}

/// Brings `to` up to date with `from`; `done` is what it already has.
fn copy_changes(from: &Path, to: &Path, done: &mut Copied) -> std::io::Result<(u64, u64)> {
    let now = names(from)?;
    for gone in done.files.keys().filter(|f| !now.contains(*f)).cloned().collect::<Vec<_>>() {
        std::fs::remove_file(to.join(&gone))?;
        done.files.remove(&gone);
    }
    for gone in done.folders.keys().filter(|f| !now.contains(*f)).cloned().collect::<Vec<_>>() {
        std::fs::remove_dir_all(to.join(&gone))?;
        done.folders.remove(&gone);
    }
    for name in now {
        let (src, dst) = (from.join(&name), to.join(&name));
        let about = std::fs::symlink_metadata(&src)?;
        if about.is_dir() {
            if !done.folders.contains_key(&name) {
                let total = copy_tree(&src, &dst)?;
                done.folders.insert(name, total);
            }
        } else if about.is_file() && name != "LOCK" {
            let (len, date) = (about.len(), about.modified()?);
            let settled = date.elapsed().is_ok_and(|t| t > SETTLED);
            match done.files.get(&name) {
                Some(f) if f.link || (f.settled && (f.len, f.date) == (len, date)) => continue,
                _ => {}
            }
            // what an earlier try left there may be a link: writing over it would empty the original
            match std::fs::remove_file(&dst) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            let link = immutable(&src) && std::fs::hard_link(&src, &dst).is_ok();
            if !link {
                std::fs::copy(&src, &dst)?;
            }
            done.files.insert(name, File { len, date, link, settled });
        }
    }
    let of = |link: bool| done.files.values().filter(|f| f.link == link).map(|f| f.len).sum::<u64>();
    let inside = |f: fn(&(u64, u64)) -> u64| done.folders.values().map(f).sum::<u64>();
    Ok((of(false) + inside(|f| f.0), of(true) + inside(|f| f.1)))
}

/// Backup folders, oldest first.
pub(crate) fn list() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(BACKUP_DIR)
        .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).filter(|p| p.is_dir() && !is_partial(p)).collect())
        .unwrap_or_default();
    out.sort();
    out
}

fn is_partial(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "partial")
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
}

impl Server {
    /// Saves everything and makes a backup now. Returns a line for whoever asked.
    pub(crate) fn make_backup(&mut self) -> Result<String, String> {
        self.save_worlds();
        for w in self.worlds.worlds.iter_mut() {
            let _ = w.save_level_dat();
        }
        let started = Instant::now();
        let name = stamp();
        let root = Path::new(BACKUP_DIR);
        // written under a temporary name: an interrupted backup is never taken for a good one
        let partial = root.join(format!("{name}.partial"));
        let _ = std::fs::remove_dir_all(&partial);
        let (mut copied, mut linked) = (0u64, 0u64);
        let mut run = || -> std::io::Result<()> {
            // a world that was deleted stays in the list, with no folder
            for w in self.worlds.worlds.iter().filter(|w| w.dir.is_dir()) {
                let (c, l) = copy_tree(&w.dir, &partial.join("worlds").join(&w.folder))?;
                copied += c;
                linked += l;
            }
            if Path::new("players").is_dir() {
                let (c, l) = copy_tree(Path::new("players"), &partial.join("players"))?;
                copied += c;
                linked += l;
            }
            for f in LISTS {
                if Path::new(f).is_file() {
                    copied += std::fs::copy(f, partial.join(f))?;
                }
            }
            std::fs::rename(&partial, root.join(&name))
        };
        if let Err(e) = run() {
            let _ = std::fs::remove_dir_all(&partial);
            return Err(format!("backup falhou: {e}"));
        }
        // keep only the newest ones
        let all = list();
        let keep = self.cfg.backup_keep.max(1);
        if all.len() > keep {
            for old in &all[..all.len() - keep] {
                let _ = std::fs::remove_dir_all(old);
            }
        }
        Ok(format!(
            "backup {name} feito em {} ms ({} copiados, {} em links)",
            started.elapsed().as_millis(),
            mb(copied),
            mb(linked)
        ))
    }

    /// Automatic backups every `backup-interval` minutes (0 = off).
    pub(crate) fn tick_backups(&mut self) {
        let minutes = self.cfg.backup_interval_minutes;
        if minutes == 0 || self.ticks % (minutes * 60 * 20) != 0 {
            return;
        }
        match self.make_backup() {
            Ok(line) => println!("[Backup] {line}"),
            Err(e) => eprintln!("[Backup] {e}"),
        }
    }

    /// `/backup [list]`.
    pub(crate) fn backup_command(&mut self, sender: commands::Sender, args: &[&str]) {
        if args.first().is_some_and(|a| a.eq_ignore_ascii_case("list")) {
            let all = list();
            if all.is_empty() {
                return self.reply(sender, "§eNenhum backup ainda.");
            }
            let names: Vec<String> =
                all.iter().rev().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())).collect();
            return self.reply(sender, &format!("§6Backups ({}):§r {}", names.len(), names.join(", ")));
        }
        self.reply(sender, "§eFazendo backup...");
        match self.make_backup() {
            Ok(line) => {
                println!("[Backup] {line}");
                self.reply(sender, &format!("§a{line}"));
            }
            Err(e) => self.reply(sender, &format!("§c{e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_looks_like_a_date() {
        let s = stamp();
        assert_eq!(s.len(), 20, "{s}");
        assert!(s.starts_with("20") && s.ends_with('Z'), "{s}");
    }

    #[test]
    fn starting_over_does_not_empty_the_original() {
        let base = std::env::temp_dir().join(format!("occator-backup-again-{}", std::process::id()));
        let (src, to) = (base.join("src"), base.join("to"));
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("1.ldb"), b"table").unwrap();
        for _ in 0..2 {
            copy_tree(&src, &to).unwrap();
        }
        assert_eq!(std::fs::read(src.join("1.ldb")).unwrap(), b"table");
        assert_eq!(std::fs::read(to.join("1.ldb")).unwrap(), b"table");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_copy_has_every_table_its_index_names() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let base = std::env::temp_dir().join(format!("occator-backup-busy-{}", std::process::id()));
        let src = base.join("src");
        std::fs::create_dir_all(&src).unwrap();
        for i in 0..40 {
            std::fs::write(src.join(format!("{i:03}.log")), b"log").unwrap();
        }
        std::fs::write(src.join("1000.ldb"), b"table").unwrap();
        std::fs::write(src.join("MANIFEST"), "1000.ldb").unwrap();
        let stop = AtomicBool::new(false);
        std::thread::scope(|t| {
            t.spawn(|| {
                // what a compaction does: a new table, the index naming it, the old one gone
                let mut n = 1000;
                while !stop.load(Ordering::Relaxed) {
                    std::fs::write(src.join(format!("{}.ldb", n + 1)), b"table").unwrap();
                    std::fs::write(src.join("new"), format!("{}.ldb", n + 1)).unwrap();
                    std::fs::rename(src.join("new"), src.join("MANIFEST")).unwrap();
                    std::fs::remove_file(src.join(format!("{n}.ldb"))).unwrap();
                    n += 1;
                    std::thread::sleep(Duration::from_millis(12));
                }
            });
            for i in 0..60 {
                let to = base.join(format!("dst{i}"));
                let done = copy_tree(&src, &to);
                let index = std::fs::read_to_string(to.join("MANIFEST")).unwrap_or_default();
                if done.is_err() || !to.join(&index).exists() {
                    stop.store(true, Ordering::Relaxed);
                    panic!("copy {i}: {done:?}, index {index:?}");
                }
            }
            stop.store(true, Ordering::Relaxed);
        });
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn copy_links_tables_and_copies_the_rest() {
        let base = std::env::temp_dir().join(format!("occator-backup-test-{}", std::process::id()));
        let src = base.join("src");
        std::fs::create_dir_all(src.join("db")).unwrap();
        std::fs::write(src.join("db/000005.ldb"), b"table").unwrap();
        std::fs::write(src.join("db/000006.log"), b"log").unwrap();
        std::fs::write(src.join("db/LOCK"), b"").unwrap();
        std::fs::write(src.join("level.dat"), b"dat").unwrap();
        let (copied, linked) = copy_tree(&src, &base.join("dst")).unwrap();
        assert_eq!((copied, linked), (6, 5));
        assert!(!base.join("dst/db/LOCK").exists());
        // the live log keeps changing; the backup copy does not
        std::fs::write(src.join("db/000006.log"), b"log and more").unwrap();
        assert_eq!(std::fs::read(base.join("dst/db/000006.log")).unwrap(), b"log");
        std::fs::remove_dir_all(&base).unwrap();
    }
}
