//! The chunk pipeline: terrain is made on worker threads; one coordinator thread decorates. A
//! chunk is decorated once its 3x3 neighbourhood has terrain (its features may reach into the
//! neighbours), and handed out once it and its 8 neighbours are decorated, so nothing writes into
//! it afterwards (as vanilla's chunk statuses).

use crate::chunk::{Dimension, ProtoChunk};
use crate::density::Eval;
use crate::feature::{self, BiomeFeatures, blocks::Blocks, region::Region};
use crate::registry::Registry;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

type Area = [[Option<Box<ProtoChunk>>; 3]; 3];

enum Msg {
    Request(i32, i32),
    Terrain(ProtoChunk),
    /// a decoration job is back with the 3x3 chunks it borrowed
    Decorated((i32, i32), Box<Area>),
}

pub struct ChunkService {
    tx: Sender<Msg>,
    done: Receiver<ProtoChunk>,
}

impl ChunkService {
    /// `threads` make terrain; about half as many decorate (each job borrows 3x3 chunks, so jobs
    /// never share a chunk).
    pub fn start(dim: Arc<Dimension>, registry: &'static Registry, seed: i64, threads: usize) -> ChunkService {
        let (tx, rx) = channel::<Msg>();
        let (done_tx, done_rx) = channel::<ProtoChunk>();
        let (job_tx, job_rx) = channel::<(i32, i32)>();
        let job_rx = Arc::new(Mutex::new(job_rx));
        for i in 0..threads.max(1) {
            let (jobs, back, dim) = (job_rx.clone(), tx.clone(), dim.clone());
            let _ = std::thread::Builder::new().name(format!("worldgen-terrain-{i}")).spawn(move || {
                let mut e = Eval::default();
                loop {
                    let next = jobs.lock().unwrap().recv();
                    let Ok((x, z)) = next else { break };
                    if back.send(Msg::Terrain(dim.generate(x, z, &mut e))).is_err() {
                        break;
                    }
                }
            });
        }
        let features = Arc::new(BiomeFeatures::load(&dim, registry));
        let (deco_tx, deco_rx) = channel::<((i32, i32), Box<Area>)>();
        let deco_rx = Arc::new(Mutex::new(deco_rx));
        let decorators = threads.div_ceil(2).max(1);
        for i in 0..decorators {
            let (jobs, back, dim, features) = (deco_rx.clone(), tx.clone(), dim.clone(), features.clone());
            let _ = std::thread::Builder::new().name(format!("worldgen-decorate-{i}")).spawn(move || {
                let mut blocks = Blocks::default();
                loop {
                    let next = jobs.lock().unwrap().recv();
                    let Ok((c, area)) = next else { break };
                    let (min_y, height) = (dim.settings.min_y, dim.settings.height);
                    let mut reg = Region { dim: &dim, registry, blocks: &mut blocks, cx: c.0, cz: c.1, chunks: *area, min_y, max_y: min_y + height - 1 };
                    let t = std::time::Instant::now();
                    feature::decorate(&mut reg, &features, seed);
                    timing(t);
                    let area = Box::new(std::mem::take(&mut reg.chunks));
                    if back.send(Msg::Decorated(c, area)).is_err() {
                        break;
                    }
                }
            });
        }
        let _ = std::thread::Builder::new().name("worldgen-coordinate".into()).spawn(move || {
            let mut c = Coordinator {
                protos: HashMap::new(),
                pending: HashSet::new(),
                lent: HashSet::new(),
                decorating: HashSet::new(),
                decorated: HashSet::new(),
                done: HashSet::new(),
                wanted: Vec::new(),
                jobs: job_tx,
                deco: deco_tx,
                out: done_tx,
            };
            while let Ok(msg) = rx.recv() {
                c.handle(msg);
                // take whatever else is waiting before working
                while let Ok(m) = rx.try_recv() {
                    c.handle(m);
                }
                if !c.progress() {
                    break;
                }
            }
        });
        ChunkService { tx, done: done_rx }
    }

    /// Asks for a finished chunk.
    pub fn request(&self, x: i32, z: i32) {
        let _ = self.tx.send(Msg::Request(x, z));
    }

    pub fn try_recv(&self) -> Option<ProtoChunk> {
        self.done.try_recv().ok()
    }
}

fn timing(t: std::time::Instant) {
    if std::env::var_os("WORLDGEN_TIMING").is_some() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static TOTAL: AtomicU64 = AtomicU64::new(0);
        static N: AtomicU64 = AtomicU64::new(0);
        let us = t.elapsed().as_micros() as u64;
        let total = TOTAL.fetch_add(us, Ordering::Relaxed) + us;
        let n = N.fetch_add(1, Ordering::Relaxed) + 1;
        if n % 50 == 0 {
            eprintln!("decorate: {n} chunks, {:.1} ms avg", total as f64 / n as f64 / 1000.0);
        }
    }
}

struct Coordinator {
    protos: HashMap<(i32, i32), Box<ProtoChunk>>,
    /// terrain asked for
    pending: HashSet<(i32, i32)>,
    /// out with a decoration job
    lent: HashSet<(i32, i32)>,
    decorating: HashSet<(i32, i32)>,
    decorated: HashSet<(i32, i32)>,
    done: HashSet<(i32, i32)>,
    wanted: Vec<(i32, i32)>,
    jobs: Sender<(i32, i32)>,
    deco: Sender<((i32, i32), Box<Area>)>,
    out: Sender<ProtoChunk>,
}

fn around(c: (i32, i32)) -> impl Iterator<Item = (i32, i32)> {
    (-1..=1).flat_map(move |dz| (-1..=1).map(move |dx| (c.0 + dx, c.1 + dz)))
}

impl Coordinator {
    fn handle(&mut self, m: Msg) {
        match m {
            Msg::Request(x, z) => {
                if !self.done.contains(&(x, z)) && !self.wanted.contains(&(x, z)) {
                    self.wanted.push((x, z));
                }
            }
            Msg::Terrain(p) => {
                self.pending.remove(&(p.x, p.z));
                self.protos.entry((p.x, p.z)).or_insert_with(|| Box::new(p));
            }
            Msg::Decorated(c, area) => {
                for (dz, row) in area.into_iter().enumerate() {
                    for (dx, p) in row.into_iter().enumerate() {
                        let k = (c.0 + dx as i32 - 1, c.1 + dz as i32 - 1);
                        self.lent.remove(&k);
                        if let Some(p) = p {
                            self.protos.insert(k, p);
                        }
                    }
                }
                self.decorating.remove(&c);
                self.decorated.insert(c);
            }
        }
    }

    fn need_terrain(&mut self, c: (i32, i32)) {
        if !self.protos.contains_key(&c) && !self.pending.contains(&c) && !self.lent.contains(&c) && !self.done.contains(&c) {
            self.pending.insert(c);
            let _ = self.jobs.send(c);
        }
    }

    /// Lends the 3x3 chunks around `c` to a decoration job.
    fn decorate(&mut self, c: (i32, i32)) {
        let mut area: Area = Default::default();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let k = (c.0 + dx, c.1 + dz);
                area[(dz + 1) as usize][(dx + 1) as usize] = self.protos.remove(&k);
                self.lent.insert(k);
            }
        }
        self.decorating.insert(c);
        let _ = self.deco.send((c, Box::new(area)));
    }

    /// Moves every wanted chunk on as far as it can go. False when the server is gone.
    fn progress(&mut self) -> bool {
        let wanted = self.wanted.clone();
        for c in wanted {
            let mut all = true;
            for n in around(c) {
                if self.decorated.contains(&n) {
                    continue;
                }
                all = false;
                if self.decorating.contains(&n) {
                    continue;
                }
                let missing: Vec<(i32, i32)> = around(n).filter(|m| !self.protos.contains_key(m)).collect();
                if missing.is_empty() {
                    self.decorate(n);
                } else {
                    // lent chunks come back by themselves; the rest need terrain
                    for m in missing {
                        self.need_terrain(m);
                    }
                }
            }
            if all {
                if let Some(p) = self.protos.remove(&c) {
                    if self.out.send(*p).is_err() {
                        return false;
                    }
                    self.done.insert(c);
                    self.wanted.retain(|w| *w != c);
                }
            }
        }
        true
    }
}
