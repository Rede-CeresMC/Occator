//! What a map costs to draw on the player's device: faces, leaves, water, plants, block entities...
//!
//! `cargo run --release --example weigh -- <data folder> <copy of the world> [radius in chunks]`
//! The world must be a copy, or closed: LevelDB opens a folder only once.

use ceres_world::{GameData, MAX_Y, MIN_Y, World};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Air,
    /// hides whatever is behind it
    Full,
    Leaves,
    Water,
    Glass,
    /// anything that is not a cube
    Shape,
}

fn kind(gd: &GameData, id: i32) -> Kind {
    let n = gd.block_name(id).trim_start_matches("minecraft:");
    if n == "air" || n == "barrier" || n.starts_with("light_block") || n == "structure_void" {
        Kind::Air
    } else if n.contains("leaves") {
        Kind::Leaves
    } else if n.contains("water") || n.contains("lava") {
        Kind::Water
    } else if n.contains("glass") || n == "ice" || n == "slime" {
        Kind::Glass
    } else if gd.suffocates(id) || n.contains("grass_block") || n == "grass" || n.contains("packed_ice") || n.contains("blue_ice") {
        Kind::Full
    } else {
        Kind::Shape
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let gd = GameData::load(Path::new(&a[0])).expect("data");
    let mut w = World::open(Path::new(&a[1])).expect("world");
    let r: i32 = a.get(2).and_then(|r| r.parse().ok()).unwrap_or(12);
    let (cx, cz) = (w.spawn[0] >> 4, w.spawn[2] >> 4);
    let mut all: HashMap<[i32; 3], (Kind, i32)> = HashMap::new();
    let (mut lo, mut hi) = ([i32::MAX; 3], [i32::MIN; 3]);
    let mut chunks = 0;
    let mut bytes = 0;
    for x in cx - r..=cx + r {
        for z in cz - r..=cz + r {
            let mut any = false;
            for bx in x * 16..x * 16 + 16 {
                for bz in z * 16..z * 16 + 16 {
                    for y in MIN_Y..=MAX_Y {
                        let id = w.get_block([bx, y, bz], &gd);
                        if id == gd.air_id {
                            continue;
                        }
                        any = true;
                        let p = [bx, y, bz];
                        for i in 0..3 {
                            lo[i] = lo[i].min(p[i]);
                            hi[i] = hi[i].max(p[i]);
                        }
                        all.insert(p, (kind(&gd, id), id));
                    }
                }
            }
            if any {
                chunks += 1;
                bytes += w.chunk_batch(x, z, &gd, ceres_protocol::PROTOCOL, false).bytes().len();
            }
        }
    }
    // `weigh <data> <world> <radius> <file>`: every block as "x y z name" lines, for other tools
    if let Some(out) = a.get(3) {
        use std::io::Write;
        let mut f = std::io::BufWriter::new(std::fs::File::create(out).expect("output file"));
        for (p, (_, id)) in &all {
            writeln!(f, "{} {} {} {}", p[0], p[1], p[2], gd.block_name(*id).trim_start_matches("minecraft:")).expect("write");
        }
    }
    let at = |p: [i32; 3]| all.get(&p).map_or(Kind::Air, |b| b.0);
    // the air that a player outside could reach, seen through anything that is not a full cube
    let (min, max) = (lo.map(|v| v - 1), hi.map(|v| v + 1));
    let size = [0, 1, 2].map(|i| (max[i] - min[i] + 1) as usize);
    let index = |p: [i32; 3]| ((p[0] - min[0]) as usize * size[1] + (p[1] - min[1]) as usize) * size[2] + (p[2] - min[2]) as usize;
    let mut open = vec![false; size[0] * size[1] * size[2]];
    let mut todo = vec![min];
    open[index(min)] = true;
    const SIDES: [[i32; 3]; 6] = [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]];
    while let Some(p) = todo.pop() {
        for d in SIDES {
            let q = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
            if (0..3).any(|i| q[i] < min[i] || q[i] > max[i]) || open[index(q)] || at(q) == Kind::Full {
                continue;
            }
            open[index(q)] = true;
            todo.push(q);
        }
    }
    let (mut faces, mut closed, mut under, mut leaves, mut leaves_hidden, mut water, mut glass) = (0, 0, 0, 0, 0, 0, 0);
    let mut shapes: BTreeMap<&str, usize> = BTreeMap::new();
    let mut names: BTreeMap<&str, usize> = BTreeMap::new();
    let mut per_chunk: HashMap<(i32, i32), usize> = HashMap::new();
    let mut count = [0usize; 6];
    for (p, (k, id)) in &all {
        count[*k as usize] += 1;
        *names.entry(gd.block_name(*id)).or_default() += 1;
        let mut n = 0;
        let mut buried = true;
        for d in SIDES {
            let q = [p[0] + d[0], p[1] + d[1], p[2] + d[2]];
            let o = at(q);
            if o != Kind::Full && o != Kind::Leaves {
                buried = false;
            }
            match k {
                Kind::Full if o != Kind::Full => {
                    n += 1;
                    if !open[index(q)] {
                        closed += 1;
                    } else if d[1] == -1 {
                        under += 1;
                    }
                }
                Kind::Leaves if o != Kind::Full => {
                    n += 1;
                    leaves += 1;
                }
                Kind::Water if o != Kind::Full && o != Kind::Water => {
                    n += 1;
                    water += 1;
                }
                Kind::Glass if o != Kind::Full && o != Kind::Glass => {
                    n += 1;
                    glass += 1;
                }
                _ => {}
            }
        }
        if *k == Kind::Full {
            faces += n;
        }
        if *k == Kind::Leaves && buried {
            leaves_hidden += 1;
        }
        if *k == Kind::Shape {
            *shapes.entry(gd.block_name(*id)).or_default() += 1;
            n += 6;
        }
        *per_chunk.entry((p[0] >> 4, p[2] >> 4)).or_default() += n;
    }
    println!("{}: {} blocks in {chunks} chunks, {} KB sent; from {lo:?} to {hi:?}", a[1], all.len(), bytes / 1024);
    println!("  blocks: full {} leaves {} liquid {} glass {} shapes {}", count[1], count[2], count[3], count[4], count[5]);
    println!("  faces of full cubes {faces} ({closed} inside closed holes, {under} looking down)");
    println!("  faces of leaves {leaves} ({leaves_hidden} leaves nobody sees), liquid {water}, glass {glass}");
    let mut v: Vec<_> = shapes.into_iter().collect();
    v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("  shapes: {:?}", &v[..v.len().min(25)]);
    let mut v: Vec<_> = names.into_iter().collect();
    v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("  most used: {:?}", &v[..v.len().min(15)]);
    let mut v: Vec<_> = per_chunk.into_iter().collect();
    v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("  heaviest chunks: {:?}", &v[..v.len().min(8)]);
    let mut be: BTreeMap<String, usize> = BTreeMap::new();
    for (_, t) in w.block_entities() {
        *be.entry(t.get("id").and_then(|i| i.as_str()).unwrap_or("?").to_string()).or_default() += 1;
    }
    println!("  block entities: {be:?}\n");
}
