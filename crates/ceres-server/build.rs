//! Puts the vanilla data the server reads (`data/`) inside the executable, so that one file is enough
//! to run it (see src/embedded.rs). What belongs to Mojang or to other packs and only exists on a
//! developer's computer (.gitignore) stays out.

use std::io::Write;
use std::path::Path;

const LEFT_OUT: [&str; 4] = ["behavior", "worldgen/vanilla", "worldgen/packs", "worldgen/java_blocks.json"];

fn files(dir: &Path, name: &str, out: &mut Vec<(String, std::path::PathBuf)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let own = e.file_name().into_string().unwrap();
        let name = if name.is_empty() { own.clone() } else { format!("{name}/{own}") };
        if own.starts_with('.') || LEFT_OUT.contains(&name.as_str()) {
            continue;
        }
        if e.path().is_dir() { files(&e.path(), &name, out) } else { out.push((name, e.path())) }
    }
}

fn main() {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    println!("cargo:rerun-if-changed=build.rs");
    let mut list = Vec::new();
    files(&data, "", &mut list);
    let mut raw = Vec::new();
    for (name, path) in list {
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = std::fs::read(&path).unwrap();
        raw.extend((name.len() as u32).to_le_bytes());
        raw.extend(name.as_bytes());
        raw.extend((bytes.len() as u32).to_le_bytes());
        raw.extend(bytes);
    }
    // FNV-1a: only to know one version of the data from another
    let version = raw.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    println!("cargo:rustc-env=OCCATOR_DATA_VERSION={version:016x}");
    let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(&raw).unwrap();
    let out = Path::new(&std::env::var_os("OUT_DIR").unwrap()).join("data.bin");
    std::fs::write(out, z.finish().unwrap()).unwrap();
}
