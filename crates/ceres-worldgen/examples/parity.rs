//! cargo run --release -p ceres-worldgen --example parity -- <samples.json> <vanilla data dir>
//! Compares the six climate values with vanilla's for seed 0 (quart coordinates, values * 10000).

use ceres_worldgen::{Dimension, Eval, Registry};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let samples: Vec<Vec<i64>> = serde_json::from_str(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let reg = Registry::load(&[args[2].clone().into()]);
    let d = Dimension::load(&reg, "minecraft:overworld", 0).unwrap();
    let mut e = Eval::default();
    let s = d.sampler;
    let fns = [s.temperature, s.humidity, s.continentalness, s.erosion, s.depth, s.weirdness];
    let names = ["temperature", "humidity", "continentalness", "erosion", "depth", "weirdness"];
    let mut bad = [0usize; 6];
    let mut shown = 0;
    for row in samples.iter().take(2000) {
        let (x, y, z) = (row[0] as i32 * 4, row[1] as i32 * 4, row[2] as i32 * 4);
        for k in 0..6 {
            let v = d.graph.compute(fns[k], &mut e, x, y, z);
            let q = (v as f32 * 10000.0) as i64;
            if q != row[3 + k] {
                bad[k] += 1;
                if shown < 12 {
                    shown += 1;
                    println!("{} at {:?}: got {q} ({v}), vanilla {}", names[k], (row[0], row[1], row[2]), row[3 + k]);
                }
            }
        }
    }
    for k in 0..6 {
        println!("{}: {} of {} differ", names[k], bad[k], samples.len().min(2000));
    }
}
