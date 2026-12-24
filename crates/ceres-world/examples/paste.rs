//! Puts blocks from a list into a world, without the server.
//!
//! `cargo run --release --example paste -- <data folder> <world> <list>`
//! Each line of the list: `x y z minecraft:block [state=value ...]`. Changes the world: keep a copy.

use ceres_codec::nbt::Tag;
use ceres_world::{GameData, World};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let gd = GameData::load(Path::new(&a[0])).expect("data");
    let mut w = World::open(Path::new(&a[1])).expect("world");
    let mut count = 0;
    for line in std::fs::read_to_string(&a[2]).expect("list").lines().filter(|l| !l.trim().is_empty()) {
        let part: Vec<&str> = line.split_whitespace().collect();
        let at = |i: usize| part[i].parse::<i32>().expect("coordinate");
        let mut id = gd.default_block(part[3]).unwrap_or_else(|| panic!("no such block: {line}"));
        for state in &part[4..] {
            let (key, value) = state.split_once('=').expect("state=value");
            // the kind of value that this state has
            let tags = [value.parse::<i8>().ok().map(Tag::Byte), value.parse::<i32>().ok().map(Tag::Int), Some(Tag::String(value.into()))];
            id = tags.into_iter().flatten().find_map(|t| gd.with_states(id, &[(key, t)])).unwrap_or_else(|| panic!("no such state: {line}"));
        }
        w.set_block([at(0), at(1), at(2)], id, &gd);
        count += 1;
    }
    w.save_now(&gd).expect("save");
    println!("{}: {count} blocks", a[1]);
}
