//! Copies of a map without some kinds of blocks, to see on the game itself what each kind costs.
//!
//! `cargo run --release --example without -- <data folder> <copy of the world> <kinds> [radius in chunks]`
//! kinds, with commas: `models` (chests, beds and the others the game draws one by one), `plants`,
//! `leaves`, `liquids`. Changes the world: never the real one.

use ceres_world::{GameData, MAX_Y, MIN_Y, World};
use std::path::Path;

fn kind(name: &str) -> &'static str {
    let n = name.trim_start_matches("minecraft:");
    let has = |list: &[&str]| list.iter().any(|w| n.contains(w));
    if has(&["water", "lava"]) {
        "liquids"
    } else if n.contains("leaves") {
        "leaves"
    } else if n == "bed" || has(&["chest", "campfire", "enchanting_table", "skull", "_head", "sign", "banner", "bell", "lectern", "decorated_pot", "conduit", "shulker_box"]) && !n.contains("bookshelf") {
        "models"
    } else if has(&["short_grass", "tall_grass", "fern", "vine", "bamboo", "flower", "tulip", "dandelion", "poppy", "orchid", "allium", "azure", "daisy", "lilac", "rose_bush", "peony", "sapling", "mushroom", "dripleaf", "petals", "kelp", "seagrass", "waterlily", "bush", "roots", "moss_carpet", "sprouts", "cornflower", "lily"]) && !n.contains("block") {
        "plants"
    } else {
        ""
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let gd = GameData::load(Path::new(&a[0])).expect("data");
    let mut w = World::open(Path::new(&a[1])).expect("world");
    let kinds: Vec<&str> = a[2].split(',').collect();
    let r: i32 = a.get(3).and_then(|r| r.parse().ok()).unwrap_or(12);
    let (cx, cz) = (w.spawn[0] >> 4, w.spawn[2] >> 4);
    let mut gone = std::collections::BTreeMap::new();
    for x in (cx - r) * 16..(cx + r + 1) * 16 {
        for z in (cz - r) * 16..(cz + r + 1) * 16 {
            for y in MIN_Y..=MAX_Y {
                let id = w.get_block([x, y, z], &gd);
                if id == gd.air_id {
                    continue;
                }
                let k = kind(gd.block_name(id));
                if !k.is_empty() && kinds.contains(&k) {
                    w.set_block([x, y, z], gd.air_id, &gd);
                    *gone.entry(k).or_insert(0) += 1;
                }
            }
        }
    }
    w.save_now(&gd).expect("save");
    println!("{}: {gone:?}", a[1]);
}
