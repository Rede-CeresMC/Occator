//! The vanilla data that comes inside the executable (packed by build.rs). The server reads it from
//! `data/`: the folder is made the first time, and made again when a new version brings other data.

use std::io::Read;
use std::path::Path;

static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/data.bin"));
const VERSION: &str = env!("OCCATOR_DATA_VERSION");
/// says which version of the executable wrote the folder
const MARK: &str = ".occator";

/// Every file inside: its path under `data/` and its bytes.
fn each(mut f: impl FnMut(&str, &[u8]) -> std::io::Result<()>) -> std::io::Result<()> {
    let mut raw = Vec::new();
    flate2::read::DeflateDecoder::new(PACKED).read_to_end(&mut raw)?;
    let mut at = 0;
    let mut piece = || {
        let n = u32::from_le_bytes(raw.get(at..at + 4)?.try_into().ok()?) as usize;
        at += 4 + n;
        raw.get(at - n..at)
    };
    while let (Some(name), Some(bytes)) = (piece(), piece()) {
        f(std::str::from_utf8(name).map_err(std::io::Error::other)?, bytes)?;
    }
    Ok(())
}

/// Leaves `data/` complete. A folder this did not write (a copy of the repository, or one somebody
/// takes care of) keeps its files and only gets the ones it does not have.
pub fn unpack(data: &Path) -> std::io::Result<()> {
    let mark = data.join(MARK);
    let written = std::fs::read_to_string(&mark).ok();
    if written.as_deref().map(str::trim) == Some(VERSION) {
        return Ok(());
    }
    let ours = written.is_some() || !data.exists();
    each(|name, bytes| {
        let path = data.join(name);
        if !ours && path.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(path.parent().unwrap_or(data))?;
        std::fs::write(path, bytes)
    })?;
    if ours { std::fs::write(mark, VERSION) } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_inside_is_the_one_of_the_repository() {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let mut names = Vec::new();
        each(|name, bytes| {
            assert_eq!(std::fs::read(repo.join(name))?, bytes, "{name}");
            names.push(name.to_string());
            Ok(())
        })
        .unwrap();
        assert!(names.iter().any(|n| n == "block_palette.nbt"));
        assert!(!names.iter().any(|n| n.starts_with("behavior") || n.starts_with("worldgen/vanilla")), "not ours to give away");
    }

    #[test]
    fn a_folder_of_somebody_else_is_only_completed() {
        let dir = std::env::temp_dir().join(format!("occator-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("recipes.json"), "mine").unwrap();
        unpack(&dir).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("recipes.json")).unwrap(), "mine");
        assert!(dir.join("block_palette.nbt").is_file());
        std::fs::remove_dir_all(&dir).unwrap();
        // one it wrote itself is brought up to date
        unpack(&dir).unwrap();
        std::fs::write(dir.join("recipes.json"), "old").unwrap();
        std::fs::write(dir.join(MARK), "another version").unwrap();
        unpack(&dir).unwrap();
        assert_ne!(std::fs::read_to_string(dir.join("recipes.json")).unwrap(), "old");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
