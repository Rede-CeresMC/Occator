//! cargo run --release -p ceres-worldgen --example map -- <dimension> <seed> <radius chunks> <out.png> <pack dirs...>
//! Generates the chunks around 0,0 and draws the top block of each column.

use ceres_worldgen::{Dimension, Eval, Registry};
use std::io::Write;

fn colour(name: &str) -> [u8; 3] {
    let n = name.trim_start_matches("minecraft:");
    match n {
        "water" => [40, 90, 200],
        "lava" => [230, 90, 10],
        "grass_block" => [90, 160, 60],
        "sand" => [220, 210, 150],
        "red_sand" => [190, 100, 40],
        "gravel" => [130, 125, 120],
        "stone" | "andesite" | "diorite" | "granite" | "tuff" => [125, 125, 125],
        "deepslate" => [80, 80, 85],
        "snow_block" | "snow" | "powder_snow" => [245, 245, 250],
        "ice" | "packed_ice" | "blue_ice" => [160, 200, 250],
        "dirt" | "coarse_dirt" | "rooted_dirt" => [130, 90, 60],
        "podzol" => [100, 70, 40],
        "mycelium" => [120, 100, 120],
        "mud" => [70, 60, 60],
        "calcite" => [230, 230, 225],
        "netherrack" => [110, 40, 40],
        "soul_sand" | "soul_soil" => [80, 60, 50],
        "basalt" | "blackstone" => [50, 50, 55],
        "end_stone" => [220, 220, 160],
        "crimson_nylium" => [150, 30, 30],
        "warped_nylium" => [30, 120, 110],
        _ if n.contains("terracotta") => [170, 100, 70],
        _ if n.contains("sandstone") => [210, 200, 140],
        _ if n.contains("moss") => [90, 120, 50],
        _ => [200, 0, 200],
    }
}

fn png(path: &str, w: u32, h: u32, rgb: &[u8]) {
    fn crc(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for b in data {
            c ^= *b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    let mut raw = Vec::new();
    for y in 0..h as usize {
        raw.push(0);
        raw.extend_from_slice(&rgb[y * w as usize * 3..(y + 1) * w as usize * 3]);
    }
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(&raw).unwrap();
    let idat = z.finish().unwrap();
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |ty: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut c = ty.to_vec();
        c.extend_from_slice(data);
        out.extend_from_slice(&c);
        out.extend_from_slice(&crc(&c).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &idat);
    chunk(b"IEND", &[]);
    std::fs::write(path, out).unwrap();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args[1] == "biomes" {
        return biome_map(&args[2..]);
    }
    if args[1] == "template" {
        let packs: Vec<std::path::PathBuf> = args[3..].iter().map(Into::into).collect();
        let reg = Registry::load(&packs);
        for id in args[2].split(',') {
            match ceres_worldgen::feature::template::get(&reg, id) {
                Some(t) => {
                    let mut names: std::collections::BTreeMap<String, usize> = Default::default();
                    for b in &t.blocks {
                        *names.entry(b.state.name.clone()).or_default() += 1;
                    }
                    println!("{id}: size {:?}, {} blocks {:?}", t.size, t.blocks.len(), names);
                }
                None => println!("{id}: not found"),
            }
        }
        return;
    }
    if args[1] == "check" {
        return check(&args[2..]);
    }
    if args[1] == "xsection" {
        return xsection(&args[2..]);
    }
    if args[1] == "slice" {
        return slice(&args[2..]);
    }
    if args[1] == "decorated" {
        return decorated_map(&args[2..]);
    }
    terrain_map(&args)
}

/// biomes <dimension> <seed> <half size blocks> <step> <out.png> <packs...>: one pixel per step
fn biome_map(args: &[String]) {
    let (dim, seed, half, step, out) = (&args[0], args[1].parse::<i64>().unwrap(), args[2].parse::<i32>().unwrap(), args[3].parse::<i32>().unwrap(), &args[4]);
    let packs: Vec<std::path::PathBuf> = args[5..].iter().map(Into::into).collect();
    let reg = Registry::load(&packs);
    let d = Dimension::load(&reg, dim, seed).expect("dimension");
    let mut e = Eval::default();
    let size = (half * 2 / step) as u32;
    let mut rgb = vec![0u8; (size * size * 3) as usize];
    let mut counts = std::collections::HashMap::new();
    let t = std::time::Instant::now();
    for pz in 0..size as i32 {
        for px in 0..size as i32 {
            let (x, z) = (-half + px * step, -half + pz * step);
            let surface = d.graph.compute(d.settings.router.surface_level, &mut e, x, 0, z) as i32;
            let b = d.source.biome(&d.graph, &d.sampler, &mut e, x >> 2, surface.max(d.settings.sea_level) >> 2, z >> 2);
            let name = &d.biomes.names[b as usize];
            if std::env::var("FIND").is_ok_and(|f| *name == f) && !counts.contains_key(name) {
                println!("found {name} at {x},{z} (chunk {},{})", x >> 4, z >> 4);
            }
            *counts.entry(name.clone()).or_insert(0) += 1;
            let h = name.bytes().fold(2166136261u32, |h, c| (h ^ c as u32).wrapping_mul(16777619));
            let mut col = [(h >> 16) as u8 / 2 + 64, (h >> 8) as u8 / 2 + 64, h as u8 / 2 + 64];
            if name.contains("ocean") || name.contains("river") {
                col = [30, 60 + (h as u8 % 60), 180];
            }
            let i = ((pz as u32 * size + px as u32) * 3) as usize;
            rgb[i..i + 3].copy_from_slice(&col);
        }
        e.clear();
    }
    println!("{} samples in {:?}", size * size, t.elapsed());
    let mut top: Vec<_> = counts.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1));
    for (name, c) in top.iter().take(if std::env::var("ALL").is_ok() { usize::MAX } else { 25 }) {
        println!("  {name}: {c}");
    }
    png(out, size, size, &rgb);
}

/// decorated <dimension> <seed> <radius chunks> <out.png> <block table json> <packs...>:
/// the full pipeline (terrain + features), drawn from above.
fn decorated_map(args: &[String]) {
    let (dim_id, seed, radius, out, table) = (&args[0], args[1].parse::<i64>().unwrap(), args[2].parse::<i32>().unwrap(), &args[3], &args[4]);
    ceres_worldgen::feature::blocks::load(std::path::Path::new(table));
    let packs: Vec<std::path::PathBuf> = args[5..].iter().map(Into::into).collect();
    let reg: &'static Registry = Box::leak(Box::new(Registry::load(&packs)));
    let d = std::sync::Arc::new(Dimension::load(reg, dim_id, seed).expect("dimension"));
    let service = ceres_worldgen::pipeline::ChunkService::start(d.clone(), reg, seed, 4);
    let t = std::time::Instant::now();
    let (ox, oz) = std::env::var("CENTER").ok().and_then(|c| c.split_once(',').map(|(a, b)| (a.parse().unwrap_or(0), b.parse().unwrap_or(0)))).unwrap_or((0, 0));
    for cz in -radius..radius {
        for cx in -radius..radius {
            service.request(ox + cx, oz + cz);
        }
    }
    let total = (radius * 2 * radius * 2) as usize;
    let size = (radius * 2) as u32 * 16;
    let mut rgb = vec![0u8; (size * size * 3) as usize];
    let mut counts: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
    let mut got = 0;
    let mut entities = 0;
    while got < total {
        let Some(c) = service.try_recv() else {
            std::thread::sleep(std::time::Duration::from_millis(5));
            continue;
        };
        got += 1;
        entities += c.block_entities.len();
        for i in 0..c.blocks.len() {
            if c.blocks[i] != 0 {
                *counts.entry(d.palette.get(c.blocks[i]).name).or_default() += 1;
            }
        }
        for z in 0..16 {
            for x in 0..16 {
                let mut y = c.min_y + c.height - 1;
                while y > c.min_y && c.get(x, y, z) == 0 {
                    y -= 1;
                }
                let name = d.palette.get(c.get(x, y, z)).name;
                let mut col = colour(&name);
                if name.ends_with("leaves") { col = [40, 110, 30]; }
                if name.ends_with("_log") { col = [100, 70, 40]; }
                if name.contains("flower") || name.ends_with("poppy") || name.ends_with("dandelion") || name.ends_with("tulip") { col = [230, 210, 40]; }
                if name.ends_with("short_grass") || name.ends_with("tall_grass") || name.ends_with("fern") { col = [110, 180, 70]; }
                // shaded by height, so holes show
                let shade = (0.35 + (y - 40) as f32 / 140.0).clamp(0.2, 1.25);
                let col = col.map(|v| (v as f32 * shade).min(255.0) as u8);
                let px = ((c.x - ox + radius) * 16 + x) as u32;
                let pz = ((c.z - oz + radius) * 16 + z) as u32;
                let i = ((pz * size + px) * 3) as usize;
                rgb[i..i + 3].copy_from_slice(&col);
            }
        }
    }
    println!("{total} decorated chunks in {:?}, {entities} chests/spawners", t.elapsed());
    let mut top: Vec<_> = counts.into_iter().filter(|(n, _)| !n.ends_with(":stone") && !n.ends_with("deepslate") && !n.ends_with(":water")).collect();
    top.sort_by(|a, b| b.1.cmp(&a.1));
    for (name, c) in top.iter().take(40) {
        println!("  {name}: {c}");
    }
    png(out, size, size, &rgb);
}

/// slice <dimension> <seed> <cx> <cz> <log name> <block table> <packs...>: the first tree with
/// that log in the chunk, layer by layer from the top.
fn slice(args: &[String]) {
    let (dim_id, seed, cx, cz, log, table) = (&args[0], args[1].parse::<i64>().unwrap(), args[2].parse::<i32>().unwrap(), args[3].parse::<i32>().unwrap(), &args[4], &args[5]);
    ceres_worldgen::feature::blocks::load(std::path::Path::new(table));
    let packs: Vec<std::path::PathBuf> = args[6..].iter().map(Into::into).collect();
    let reg: &'static Registry = Box::leak(Box::new(Registry::load(&packs)));
    let d = std::sync::Arc::new(Dimension::load(reg, dim_id, seed).expect("dimension"));
    let service = ceres_worldgen::pipeline::ChunkService::start(d.clone(), reg, seed, 4);
    service.request(cx, cz);
    let c = loop {
        if let Some(c) = service.try_recv() { break c; }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    let name_at = |x: i32, y: i32, z: i32| if (0..16).contains(&x) && (0..16).contains(&z) { d.palette.get(c.get(x, y, z)).name } else { String::new() };
    for x in 3..13 {
        for z in 3..13 {
            for y in (c.min_y..c.min_y + c.height).rev() {
                if name_at(x, y, z).ends_with(log.as_str()) && !name_at(x, y + 1, z).ends_with(log.as_str()) && name_at(x, y - 1, z).ends_with(log.as_str()) {
                    println!("tree at {x},{z} top {y} ({})", d.biomes.names[c.biome(x, y, z) as usize]);
                    for yy in (y - 45..=y + 3).rev() {
                        let mut row = String::new();
                        for xx in x - 7..=x + 7 {
                            let n = name_at(xx, yy, z);
                            row.push(if n.ends_with("_log") { '#' } else if n.ends_with("leaves") { 'o' } else if n.is_empty() || n.ends_with(":air") { '.' } else { '_' });
                        }
                        println!("{yy:4} {row}");
                    }
                    return;
                }
            }
        }
    }
    println!("no {log} tree in that chunk");
}

/// check <dimension> <seed> <radius chunks> <threads> <block table> <packs...>: generates the area
/// and counts plants that stand on nothing they could grow on; prints the speed.
fn check(args: &[String]) {
    let (dim_id, seed, radius, threads, table) = (&args[0], args[1].parse::<i64>().unwrap(), args[2].parse::<i32>().unwrap(), args[3].parse::<usize>().unwrap(), &args[4]);
    ceres_worldgen::feature::blocks::load(std::path::Path::new(table));
    let packs: Vec<std::path::PathBuf> = args[5..].iter().map(Into::into).collect();
    let reg: &'static Registry = Box::leak(Box::new(Registry::load(&packs)));
    let d = std::sync::Arc::new(Dimension::load(reg, dim_id, seed).expect("dimension"));
    let service = ceres_worldgen::pipeline::ChunkService::start(d.clone(), reg, seed, threads);
    let t = std::time::Instant::now();
    let mut want = 0;
    let (ox, oz) = std::env::var("CENTER").ok().and_then(|c| c.split_once(',').map(|(a, b)| (a.parse().unwrap_or(0), b.parse().unwrap_or(0)))).unwrap_or((0, 0));
    for z in -radius..=radius {
        for x in -radius..=radius {
            service.request(ox + x, oz + z);
            want += 1;
        }
    }
    let mut chunks = std::collections::HashMap::new();
    while chunks.len() < want {
        match service.try_recv() {
            Some(c) => {
                chunks.insert((c.x, c.z), c);
            }
            None => std::thread::sleep(std::time::Duration::from_millis(2)),
        }
    }
    let el = t.elapsed();
    println!("{want} chunks in {el:?} ({:.1} ms/chunk, {threads} threads)", el.as_secs_f64() * 1000.0 / want as f64);
    let mut bad: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    let mut samples = Vec::new();
    for c in chunks.values() {
        for x in 0..16 {
            for z in 0..16 {
                for y in c.min_y + 1..c.min_y + c.height {
                    let n = d.palette.get(c.get(x, y, z)).name;
                    let plant = n.ends_with("lily_pad") || n.ends_with("_flower") || n.ends_with("orchid") || n.ends_with("tulip") || n.ends_with("lilac") || n.ends_with("peony") || n.ends_with("rose_bush") || n.ends_with("poppy") || n.ends_with("dandelion") || n.ends_with("short_grass") || n.ends_with("fern") || n.ends_with("allium") || n.ends_with("bluet") || n.ends_with("daisy") || n.ends_with("cornflower") || n.ends_with("valley") || n.ends_with("bush") || n.ends_with("petals") || n.ends_with("wildflowers");
                    if !plant {
                        continue;
                    }
                    let below = d.palette.get(c.get(x, y - 1, z)).name;
                    if below.ends_with(":air") || below.ends_with("leaves") || below.ends_with(":water") && !n.ends_with("lily_pad") || below.ends_with(":lava") {
                        *bad.entry(format!("{n} on {below}")).or_default() += 1;
                        if samples.len() < 5 {
                            samples.push((c.x * 16 + x, y, c.z * 16 + z));
                        }
                    }
                }
            }
        }
    }
    // per surface biome: trees (logs standing on dirt), grass/ferns, flowers per chunk
    let mut per: std::collections::HashMap<String, [u32; 4]> = std::collections::HashMap::new();
    for c in chunks.values() {
        let b = d.biomes.names[c.biome(8, c.top(8, 8), 8) as usize].clone();
        let e = per.entry(b).or_default();
        e[0] += 1;
        for x in 0..16 {
            for z in 0..16 {
                for y in c.min_y + 1..c.min_y + c.height {
                    let n = d.palette.get(c.get(x, y, z)).name;
                    if n.ends_with("_log") {
                        let below = d.palette.get(c.get(x, y - 1, z)).name;
                        if below.ends_with("dirt") || below.ends_with("grass_block") || below.ends_with("podzol") || below.ends_with("mud") {
                            e[1] += 1;
                        }
                    } else if n.ends_with("short_grass") || n.ends_with("fern") || n.ends_with("tall_grass") && !n.contains("dry") || n.ends_with("bush") {
                        e[2] += 1;
                    } else if n.ends_with("_flower") || n.ends_with("orchid") || n.ends_with("tulip") || n.ends_with("poppy") || n.ends_with("dandelion") || n.ends_with("allium") || n.ends_with("bluet") || n.ends_with("daisy") || n.ends_with("cornflower") || n.ends_with("valley") || n.ends_with("lilac") || n.ends_with("peony") || n.ends_with("rose_bush") || n.ends_with("wildflowers") || n.ends_with("petals") {
                        e[3] += 1;
                    }
                }
            }
        }
    }
    // blocks of the new features, over every chunk
    let watch = ["amethyst_block", "budding_amethyst", "amethyst_cluster", "pointed_dripstone", "dripstone_block", "sculk", "sculk_vein", "rooted_dirt", "hanging_roots", "bone_block", "tube_coral_block", "brain_coral_block", "fire_coral_block", "packed_ice", "blue_ice", "sulfur_spike", "calcite"];
    let mut seen = [0u64; 17];
    for c in chunks.values() {
        for i in 0..c.blocks.len() {
            let n = d.palette.get(c.blocks[i]).name;
            if let Some(k) = watch.iter().position(|w| n.strip_prefix("minecraft:") == Some(*w)) {
                seen[k] += 1;
            }
        }
    }
    println!("feature blocks: {}", watch.iter().zip(seen.iter()).map(|(w, n)| format!("{w}={n}")).collect::<Vec<_>>().join(" "));
    let mut pv: Vec<_> = per.into_iter().filter(|x| x.1[0] >= 8).collect();
    pv.sort_by(|a, b| b.1[0].cmp(&a.1[0]));
    println!("biome: chunks, per chunk: tree bases, grass/ferns, flower blocks");
    for (b, e) in pv.iter().take(20) {
        let n = e[0] as f64;
        println!("  {b}: {} chunks, {:.1} trees, {:.0} grass, {:.0} flowers", e[0], e[1] as f64 / n, e[2] as f64 / n, e[3] as f64 / n);
    }
    let mut v: Vec<_> = bad.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1));
    println!("floating plants: {}", v.iter().map(|x| x.1).sum::<u32>());
    for (k, n) in v.iter().take(15) {
        println!("  {k}: {n}");
    }
    println!("samples {samples:?}");
    ceres_worldgen::feature::print_feature_times(25);
}

/// xsection <dimension> <seed> <x> <z> <half width> <block table> <packs...>: an east-west cut
/// through the world at block x/z, as a PNG (scratch/xsection.png) and counts.
fn xsection(args: &[String]) {
    let (dim_id, seed, x, z, half, table) = (&args[0], args[1].parse::<i64>().unwrap(), args[2].parse::<i32>().unwrap(), args[3].parse::<i32>().unwrap(), args[4].parse::<i32>().unwrap(), &args[5]);
    ceres_worldgen::feature::blocks::load(std::path::Path::new(table));
    let packs: Vec<std::path::PathBuf> = args[6..].iter().map(Into::into).collect();
    let reg: &'static Registry = Box::leak(Box::new(Registry::load(&packs)));
    let d = std::sync::Arc::new(Dimension::load(reg, dim_id, seed).expect("dimension"));
    let service = ceres_worldgen::pipeline::ChunkService::start(d.clone(), reg, seed, 6);
    let (c0, c1) = ((x - half) >> 4, (x + half) >> 4);
    for cx in c0..=c1 {
        service.request(cx, z >> 4);
    }
    let mut chunks = std::collections::HashMap::new();
    while chunks.len() < (c1 - c0 + 1) as usize {
        match service.try_recv() {
            Some(c) => {
                chunks.insert(c.x, c);
            }
            None => std::thread::sleep(std::time::Duration::from_millis(2)),
        }
    }
    let (w, h) = ((half * 2 + 1) as u32, d.height() as u32);
    let mut rgb = vec![0u8; (w * h * 3) as usize];
    for i in 0..w as i32 {
        let bx = x - half + i;
        let c = &chunks[&(bx >> 4)];
        for j in 0..h as i32 {
            let y = d.min_y() + d.height() - 1 - j;
            let n = d.palette.get(c.get(bx & 15, y, z & 15)).name;
            let col = if n.ends_with(":air") || n.ends_with("cave_air") {
                [200, 225, 255]
            } else if n.ends_with("water") {
                [40, 80, 220]
            } else if n.ends_with("lava") {
                [255, 120, 0]
            } else if n.contains("grass_block") || n.contains("leaves") {
                [60, 160, 60]
            } else if n.contains("dirt") || n.contains("sand") {
                [150, 110, 70]
            } else if n.contains("deepslate") {
                [70, 70, 80]
            } else {
                [125, 125, 125]
            };
            let k = ((j as u32 * w + i as u32) * 3) as usize;
            rgb[k..k + 3].copy_from_slice(&col);
        }
    }
    png("/tmp/claude-1000/-home-pulldk-Documentos-CeresMC/e40c66b4-d254-4adf-ae7c-9294f113c947/scratchpad/xsection.png", w, h, &rgb);
    println!("written {w}x{h}");
}

fn terrain_map(args: &[String]) {
    let dim = &args[1];
    let seed: i64 = args[2].parse().unwrap();
    let radius: i32 = args[3].parse().unwrap();
    let out = &args[4];
    let packs: Vec<std::path::PathBuf> = args[5..].iter().map(Into::into).collect();
    let t = std::time::Instant::now();
    let reg = Registry::load(&packs);
    for s in &reg.sources {
        println!("pack {s}");
    }
    let d = Dimension::load(&reg, dim, seed).expect("dimension");
    println!("loaded in {:?}; {} nodes, {} noises, {} biomes", t.elapsed(), d.graph.nodes.len(), d.graph.noises.len(), d.biomes.names.len());
    let mut missing = d.missing().to_vec();
    missing.sort();
    missing.dedup();
    for m in &missing {
        println!("missing: {m}");
    }
    let size = (radius * 2) as u32 * 16;
    let mut rgb = vec![0u8; (size * size * 3) as usize];
    let mut e = Eval::default();
    let t = std::time::Instant::now();
    let mut counts = std::collections::HashMap::new();
    let ceiling = dim.contains("nether");
    for cz in -radius..radius {
        for cx in -radius..radius {
            let c = d.generate(cx, cz, &mut e);
            for z in 0..16 {
                for x in 0..16 {
                    // top block (the nether: first air from y 100 down, then the floor)
                    let mut y = c.min_y + c.height - 1;
                    if ceiling {
                        y = 100;
                        while y > c.min_y && c.get(x, y, z) != 0 { y -= 1; }
                    }
                    while y > c.min_y && c.get(x, y, z) == 0 { y -= 1; }
                    let state = d.palette.get(c.get(x, y, z));
                    *counts.entry(state.name.clone()).or_insert(0) += 1;
                    let mut col = colour(&state.name);
                    let shade = ((y - 40) as f32 / 160.0).clamp(-0.3, 0.4);
                    for v in col.iter_mut() {
                        *v = ((*v as f32) * (0.85 + shade)).clamp(0.0, 255.0) as u8;
                    }
                    let px = ((cx + radius) * 16 + x) as u32;
                    let pz = ((cz + radius) * 16 + z) as u32;
                    let i = ((pz * size + px) * 3) as usize;
                    rgb[i..i + 3].copy_from_slice(&col);
                }
            }
        }
    }
    let n = (radius * 2 * radius * 2) as f64;
    println!("{} chunks in {:?} ({:.1} ms each)", n, t.elapsed(), t.elapsed().as_secs_f64() * 1000.0 / n);
    let mut top: Vec<_> = counts.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1));
    for (name, c) in top.iter().take(15) {
        println!("  {name}: {c}");
    }
    png(out, size, size, &rgb);
}
