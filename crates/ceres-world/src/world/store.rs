//! The files of a world, on a thread of their own. The game hands over what changed and goes on: it
//! never waits for the disk, nor for the database putting its files in order (which takes a tenth of
//! a second now and then). The same thread reads the chunks and makes the ones that do not exist yet.

use super::*;
use ceres_worldgen::chunk::ProtoChunk;
use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

type Job = Box<dyn FnOnce(&mut DB) + Send>;

/// What the thread has to do. What somebody waits for and what is written go first, in order, so that
/// what is read is what was last written; chunks asked for in advance come after.
#[derive(Default)]
struct Queue {
    first: VecDeque<Job>,
    after: VecDeque<Job>,
    closed: bool,
}

type Shared = Arc<(Mutex<Queue>, Condvar)>;

/// A chunk that was asked for.
pub(crate) struct Found {
    pub(crate) key: (i32, i32),
    /// none: it is not on disk, and somebody else has to make it
    pub(crate) column: Option<Column>,
    /// springs that must start flowing
    pub(crate) fluid_ticks: Vec<[i32; 3]>,
}

pub(crate) struct Store {
    queue: Shared,
    thread: Option<JoinHandle<()>>,
    found: (Sender<Found>, Receiver<Found>),
    /// what went wrong while writing
    error: Arc<Mutex<Option<String>>>,
}

fn work(queue: &Shared, db: &mut DB) {
    let (jobs, news) = &**queue;
    let mut q = jobs.lock().unwrap();
    loop {
        let job = match q.first.pop_front() {
            Some(j) => j,
            None if q.closed => return,
            None => match q.after.pop_front() {
                Some(j) => j,
                None => {
                    q = news.wait(q).unwrap();
                    continue;
                }
            },
        };
        drop(q);
        job(db);
        q = jobs.lock().unwrap();
    }
}

impl Store {
    pub(crate) fn open(dir: &Path) -> Res<Store> {
        let path = dir.join("db");
        let queue = Shared::default();
        let (tell, opened) = channel();
        let theirs = queue.clone();
        let run = move || match DB::open(path, bedrock_options()) {
            Ok(mut db) => {
                let _ = tell.send(Ok(()));
                work(&theirs, &mut db);
            }
            Err(e) => {
                let _ = tell.send(Err(e.to_string()));
            }
        };
        let thread = std::thread::Builder::new().name("world-files".into()).spawn(run).map_err(|e| e.to_string())?;
        opened.recv().map_err(|e| e.to_string())??;
        Ok(Store { queue, thread: Some(thread), found: channel(), error: Arc::default() })
    }

    fn first(&self, job: impl FnOnce(&mut DB) + Send + 'static) {
        self.queue.0.lock().unwrap().first.push_back(Box::new(job));
        self.queue.1.notify_one();
    }

    fn after(&self, job: impl FnOnce(&mut DB) + Send + 'static) {
        self.queue.0.lock().unwrap().after.push_back(Box::new(job));
        self.queue.1.notify_one();
    }

    /// Runs something there and waits for the answer.
    pub(crate) fn run<T: Send + 'static>(&self, job: impl FnOnce(&mut DB) -> T + Send + 'static) -> Res<T> {
        let (tell, answer) = channel();
        self.first(move |db| {
            let _ = tell.send(job(db));
        });
        answer.recv().map_err(|_| "the files of this world are closed".into())
    }

    pub(crate) fn read(&self, x: i32, z: i32) -> Res<Option<RawColumn>> {
        self.run(move |db| RawColumn::read(db, x, z))
    }

    /// Asks for the chunk at `key`: the saved one or, when there is none, one made by `generator`.
    pub(crate) fn ask(&self, key: (i32, i32), origin: (i32, i32), generator: Generator, gd: Arc<GameData>) {
        let tell = self.found.0.clone();
        self.after(move |db| {
            let saved = RawColumn::read(db, key.0 - origin.0, key.1 - origin.1).map(|raw| Column::at(raw, origin, &gd));
            let column = match saved {
                Some(Ok(c)) => Some(c),
                saved => {
                    if let Some(Err(e)) = saved {
                        eprintln!("[Worlds] chunk {},{} is corrupted: {e}", key.0, key.1);
                    }
                    generator.generate(key.0, key.1, &gd)
                }
            };
            let _ = tell.send(Found { key, column, fluid_ticks: Vec::new() });
        });
    }

    /// Converts a chunk of the Java generator; `found` gives it.
    pub(crate) fn convert(&self, p: ProtoChunk, converter: Arc<Mutex<java_gen::Converter>>, gd: Arc<GameData>) {
        let tell = self.found.0.clone();
        self.after(move |_| {
            let column = Some(converter.lock().unwrap().to_column(&p, &gd));
            let _ = tell.send(Found { key: (p.x, p.z), column, fluid_ticks: p.fluid_ticks });
        });
    }

    pub(crate) fn found(&self) -> Option<Found> {
        self.found.1.try_recv().ok()
    }

    pub(crate) fn write(&self, batch: WriteBatch) {
        let error = self.error.clone();
        self.first(move |db| {
            if let Err(e) = db.write(batch, false).and_then(|_| db.flush()) {
                *error.lock().unwrap() = Some(format!("leveldb write: {e}"));
            }
        });
    }

    /// What went wrong since the last time it was asked.
    pub(crate) fn trouble(&self) -> Res<()> {
        self.error.lock().unwrap().take().map_or(Ok(()), Err)
    }

    /// Waits until everything handed over is on the disk.
    pub(crate) fn flush(&self) -> Res<()> {
        self.run(|db| db.flush().map_err(|e| format!("leveldb flush: {e}")))??;
        self.trouble()
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        // the thread ends once everything is written; the folder may be opened again right after
        self.queue.0.lock().unwrap().closed = true;
        self.queue.1.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The values of a chunk as they are on disk.
pub(crate) struct RawColumn {
    pub(crate) subs: Vec<(usize, Vec<u8>)>,
    pub(crate) biomes: Option<Vec<u8>>,
    pub(crate) block_entities: Option<Vec<u8>>,
    pub(crate) entities: Option<Vec<u8>>,
}

impl RawColumn {
    fn read(db: &mut DB, x: i32, z: i32) -> Option<RawColumn> {
        let mut get = |tag: u8, sub: Option<i8>| db.get(&chunk_key(x, z, tag, sub)).map(|b| b.to_vec());
        if get(TAG_VERSION, None).is_none() && get(TAG_VERSION_OLD, None).is_none() {
            return None;
        }
        Some(RawColumn {
            subs: (MIN_SUBCHUNK..=MAX_SUBCHUNK).enumerate().filter_map(|(i, y)| Some((i, get(TAG_SUBCHUNK, Some(y as i8))?))).collect(),
            biomes: get(TAG_DATA_3D, None),
            block_entities: get(TAG_BLOCK_ENTITIES, None),
            entities: get(TAG_ENTITIES, None),
        })
    }
}
