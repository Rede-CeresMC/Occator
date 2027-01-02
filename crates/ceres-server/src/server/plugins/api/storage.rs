//! `file.*`: files of the plugin, only inside `plugin_data/<Plugin>/`.

use super::*;
use crate::server::disk::disk;
use base64::Engine;
use std::io::{BufRead, Read, Write};

const ROOT: &str = "plugin_data";
const MAX_FILE: usize = 4 * 1024 * 1024;
/// of `file.read_bytes`, after opening it
const MAX_BYTES: u64 = 64 * 1024 * 1024;

/// `players/steve.json`: plain names separated by `/`, nothing that leaves the folder.
pub(super) fn path_of(plugin: &str, file: &str, allow_root: bool) -> Result<PathBuf, String> {
    let base = Path::new(ROOT).join(plugin.replace(['/', '\\', '.', ':'], "_"));
    if file.is_empty() && allow_root {
        return Ok(base);
    }
    let good = file.len() <= 200
        && file.split('/').all(|p| !p.is_empty() && !p.starts_with('.') && !p.contains(['\\', ':', '\0']));
    if good { Ok(base.join(file)) } else { Err(format!("bad file name {file:?}")) }
}

/// `path_of`, for a file about to be opened: a link would lead out of the folder.
pub(super) fn open_path(plugin: &str, file: &str, allow_root: bool) -> Result<PathBuf, String> {
    let path = path_of(plugin, file, allow_root)?;
    // a link inside the folder could point anywhere
    let mut part = path.clone();
    while part.pop() && !part.as_os_str().is_empty() && part != Path::new(ROOT) {
        if part.is_symlink() {
            return Err("links are not followed".into());
        }
    }
    if path.is_symlink() {
        return Err("links are not followed".into());
    }
    Ok(path)
}

pub(super) fn file_api(plugin: &str, op: &str, a: &Value) -> Result<Value, String> {
    let file = a["file"].as_str().unwrap_or_default();
    let path = open_path(plugin, file, op == "file.list")?;
    let err = |e: std::io::Error| format!("{file}: {e}");
    // these look at the folder itself
    if matches!(op, "file.png" | "file.delete" | "file.list") {
        disk().flush();
    }
    match op {
        "file.read" => match read_text(&path) {
            Ok(text) => Ok(json!({"text": text})),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({"text": Value::Null})),
            Err(e) => Err(err(e)),
        },
        // the thread of the files writes it: a save of many players takes nothing from the tick.
        // When the last one failed (a full disk) it is done here, so that the plugin hears of it.
        "file.write" => {
            let text = a["text"].as_str().ok_or("no text")?;
            if text.len() > MAX_FILE {
                return Err(format!("{file}: more than {MAX_FILE} bytes"));
            }
            if disk().failing() {
                disk().write_now(&path, text.as_bytes()).map_err(err)?;
            } else {
                disk().write(path, text.into());
            }
            Ok(json!({"ok": true}))
        }
        // bytes, in base64; "gunzip" opens a compressed one
        "file.read_bytes" => {
            disk().flush();
            let raw = match std::fs::File::open(&path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!({"bytes": Value::Null})),
                f => f.map_err(err)?,
            };
            let mut raw = std::io::BufReader::new(raw);
            let squeezed = raw.fill_buf().map_err(err)?.starts_with(&[0x1f, 0x8b]);
            let mut bytes = Vec::new();
            let n = match a["gunzip"] == true && squeezed {
                true => flate2::read::GzDecoder::new(raw).take(MAX_BYTES + 1).read_to_end(&mut bytes),
                false => raw.take(MAX_BYTES + 1).read_to_end(&mut bytes),
            };
            if n.map_err(err)? as u64 > MAX_BYTES {
                return Err(format!("{file}: more than {MAX_BYTES} bytes"));
            }
            Ok(json!({"bytes": base64::engine::general_purpose::STANDARD.encode(bytes)}))
        }
        "file.write_bytes" => {
            let mut bytes = base64::engine::general_purpose::STANDARD.decode(a["bytes"].as_str().ok_or("no bytes")?).map_err(|e| e.to_string())?;
            if a["gzip"] == true {
                let mut w = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                w.write_all(&bytes).map_err(err)?;
                bytes = w.finish().map_err(err)?;
            }
            if disk().failing() {
                disk().write_now(&path, &bytes).map_err(err)?;
            } else {
                disk().write(path, bytes);
            }
            Ok(json!({"ok": true}))
        }
        // a picture of the plugin, as RGBA
        "file.png" => {
            let (w, h, pixels) = crate::server::png::decode(&std::fs::read(&path).map_err(err)?)?;
            Ok(json!({"width": w, "height": h, "pixels": base64::engine::general_purpose::STANDARD.encode(pixels)}))
        }
        // the plugin may have just written what replaces it
        "file.delete" if disk().failing() => Err(format!("{file}: the disk is not taking files")),
        "file.delete" => match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(err(e)),
            _ => Ok(json!({"ok": true})),
        },
        "file.list" => {
            let when = |e: &std::fs::DirEntry| e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |t| t.as_millis() as u64);
            let mut files: Vec<(String, u64)> = std::fs::read_dir(&path)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| (e.file_name().to_string_lossy().into_owned(), when(&e)))
                .collect();
            files.sort();
            let (files, times): (Vec<String>, Vec<u64>) = files.into_iter().unzip();
            Ok(json!({"files": files, "times": times}))
        }
        _ => Err(format!("unknown request {op}")),
    }
}

/// The newest text of a file, written already or still waiting.
fn read_text(path: &Path) -> std::io::Result<String> {
    match disk().waiting(path) {
        Some(bytes) => String::from_utf8(bytes.to_vec()).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e)),
        None => std::fs::read_to_string(path),
    }
}
