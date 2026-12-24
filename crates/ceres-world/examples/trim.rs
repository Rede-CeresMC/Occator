//! Makes a map lighter to draw without changing how it looks: leaves buried inside a tree become a
//! full block of the same colour, so the leaves around them stop drawing the faces between them.
//!
//! `cargo run --release --example trim -- <data folder> <world> [radius in chunks]`
//! Changes the world: keep a copy. Not for maps where players break trees.

use ceres_world::{GameData, MAX_Y, MIN_Y, World};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let gd = GameData::load(Path::new(&a[0])).expect("data");
    let mut w = World::open(Path::new(&a[1])).expect("world");
    let r: i32 = a.get(2).and_then(|r| r.parse().ok()).unwrap_or(12);
    let (cx, cz) = (w.spawn[0] >> 4, w.spawn[2] >> 4);
    let leaves = |id: i32| gd.block_name(id).contains("leaves");
    let mut buried = Vec::new();
    for x in (cx - r) * 16..(cx + r + 1) * 16 {
        for z in (cz - r) * 16..(cz + r + 1) * 16 {
            for y in MIN_Y + 1..MAX_Y {
                let id = w.get_block([x, y, z], &gd);
                if !leaves(id) {
                    continue;
                }
                let sides = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
                let hidden = sides.iter().all(|d| {
                    let o = w.get_block([x + d[0], y + d[1], z + d[2]], &gd);
                    leaves(o) || gd.suffocates(o)
                });
                if hidden {
                    buried.push(([x, y, z], if gd.block_name(id).contains("cherry") { "minecraft:pink_wool" } else { "minecraft:green_terracotta" }));
                }
            }
        }
    }
    for (pos, name) in &buried {
        w.set_block(*pos, gd.default_block(name).expect("block"), &gd);
    }
    w.save_now(&gd).expect("save");
    println!("{}: {} leaves inside trees changed", a[1], buried.len());
}
