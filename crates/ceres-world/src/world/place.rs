//! Where each open world is on the client's map. All worlds share one coordinate space there (the
//! client is never told that it changed world, only that it was moved), so two worlds at the same
//! coordinates show pieces of each other while chunks load. Each void world is therefore given a
//! place of its own, far from everything else that is open. Nothing on disk changes: positions are
//! moved when a chunk is read and moved back when it is written.

use super::*;

/// Chunks between one world and the nearest other one (10,000 blocks).
pub const GAP: i32 = 625;
/// Chunks from one place to the next (12,000 blocks: the gap and room for the map).
const STEP: i32 = 750;
/// Places are taken from a square of this many steps to each side. Far from the origin the
/// client's 32 bit positions get coarse, so the worlds go round it instead of along a line.
const RINGS: i32 = 6;
/// Chunks are grouped in squares of this many to a side, to tell apart maps in one world.
const GROUP: i32 = 64;

/// The chunks a group holds: x from, x to, z from, z to.
pub(crate) type Area = [i32; 4];

fn moved(a: &Area, o: (i32, i32)) -> Area {
    [a[0] + o.0, a[1] + o.0, a[2] + o.1, a[3] + o.1]
}

/// Empty chunks between two areas, on the axis where they are farther apart.
fn apart(a: &Area, b: &Area) -> i32 {
    (b[0] - a[1]).max(a[0] - b[1]).max((b[2] - a[3]).max(a[2] - b[3])) - 1
}

/// The places in the order they are given: round the origin, near ones first.
fn places() -> Vec<(i32, i32)> {
    let mut l: Vec<(i32, i32)> = (-RINGS..=RINGS).flat_map(|x| (-RINGS..=RINGS).map(move |z| (x, z))).filter(|p| *p != (0, 0)).collect();
    l.sort_by_key(|(x, z)| (x.abs().max(z.abs()), x.abs() + z.abs(), -x, -z));
    l
}

/// An origin for a world with these `areas` and this `spawn` chunk that keeps it `GAP` away from
/// `taken`, trying the places from number `next` on. Also the number of the place after it.
pub(crate) fn find_place(areas: &[Area], spawn: (i32, i32), taken: &[Area], next: usize) -> Option<((i32, i32), usize)> {
    let list = places();
    (0..list.len()).map(|i| (next + i) % list.len()).find_map(|i| {
        let origin = (list[i].0 * STEP - spawn.0, list[i].1 * STEP - spawn.1);
        let free = areas.iter().map(|a| moved(a, origin)).all(|a| taken.iter().all(|t| apart(&a, t) >= GAP));
        free.then_some((origin, i + 1))
    })
}

/// Moves the position a block entity carries, and that of its other half (double chests).
pub(crate) fn move_block_entity(tag: &mut Tag, dx: i32, dz: i32) {
    for (k, d) in [("x", dx), ("z", dz), ("pairx", dx), ("pairz", dz), ("pistonPosX", dx), ("pistonPosZ", dz)] {
        if let Some(v) = tag.get(k).and_then(|t| t.as_i64()) {
            tag.set(k, Tag::Int(v as i32 + d));
        }
    }
}

/// What identifies the saved data of a world folder that is closed: the tables (their size and their
/// end, which is the list of the blocks with a check of each one) and the log. The copies of one map
/// have the same, and opening it without changes keeps it: only the first time is it gone through to
/// know where its chunks are.
pub(crate) fn stamp(dir: &Path) -> Option<u64> {
    use std::io::{Seek, SeekFrom};
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir.join("db")).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    let mut found = Vec::new();
    for f in files {
        let name = f.file_name()?.to_str()?;
        if name.ends_with(".ldb") || name.ends_with(".sst") {
            let mut file = std::fs::File::open(&f).ok()?;
            let size = file.metadata().ok()?.len();
            found.extend_from_slice(name.as_bytes());
            found.extend_from_slice(&size.to_le_bytes());
            file.seek(SeekFrom::Start(size.saturating_sub(4096))).ok()?;
            file.read_to_end(&mut found).ok()?;
        } else if name.ends_with(".log") {
            found.extend(std::fs::read(&f).ok()?);
        }
    }
    // (one that is the same in every version: it is kept in a file)
    Some(found.iter().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3)))
}

/// Where the chunks of the maps opened before are, by the stamp of their files. Kept in a file, or
/// each start would go through every map again.
#[derive(Default)]
pub(crate) struct Known {
    file: PathBuf,
    /// the last one used at the end
    maps: Vec<(u64, Vec<Area>)>,
}

const KNOWN_FILE: &str = ".map-areas";
const MOST_KNOWN: usize = 512;

impl Known {
    pub(crate) fn read(root: &Path) -> Known {
        let file = root.join(KNOWN_FILE);
        let line = |l: &str| -> Option<(u64, Vec<Area>)> {
            let (stamp, areas) = l.split_once(' ')?;
            let area = |a: &str| -> Option<Area> { a.split(',').map(|n| n.parse().ok()).collect::<Option<Vec<i32>>>()?.try_into().ok() };
            Some((u64::from_str_radix(stamp, 16).ok()?, areas.split_whitespace().map(area).collect::<Option<_>>()?))
        };
        let maps = std::fs::read_to_string(&file).unwrap_or_default().lines().filter_map(line).collect();
        Known { file, maps }
    }

    pub(crate) fn get(&self, stamp: u64) -> Option<Vec<Area>> {
        self.maps.iter().find(|(s, _)| *s == stamp).map(|(_, a)| a.clone())
    }

    pub(crate) fn add(&mut self, stamp: u64, areas: &[Area]) {
        self.maps.retain(|(s, _)| *s != stamp);
        if self.maps.len() >= MOST_KNOWN {
            self.maps.remove(0);
        }
        self.maps.push((stamp, areas.to_vec()));
        let area = |a: &Area| format!("{},{},{},{} ", a[0], a[1], a[2], a[3]);
        let text: String = self.maps.iter().map(|(s, a)| format!("{s:x} {}\n", a.iter().map(area).collect::<String>())).collect();
        // it only saves time: without it the maps are gone through again
        let _ = std::fs::write(&self.file, text);
    }
}

/// The saved chunks of a database, in groups.
fn areas_of(db: &mut DB) -> Vec<Area> {
    use rusty_leveldb::LdbIterator;
    let mut groups: HashMap<(i32, i32), Area> = HashMap::new();
    let Ok(mut it) = db.new_iter() else { return Vec::new() };
    it.seek_to_first();
    while let Some((k, _)) = it.current() {
        if !matches!(k.len(), 9 | 10) || ![TAG_VERSION, TAG_VERSION_OLD, TAG_SUBCHUNK].contains(&k[8]) {
            if !it.advance() {
                break;
            }
            continue;
        }
        let n = |i: usize| i32::from_le_bytes(k[i..i + 4].try_into().unwrap());
        let (x, z) = (n(0), n(4));
        let g = groups.entry((x.div_euclid(GROUP), z.div_euclid(GROUP))).or_insert([x, x, z, z]);
        *g = [g[0].min(x), g[1].max(x), g[2].min(z), g[3].max(z)];
        // straight to the next chunk: the blocks of this one, most of the file, are not read
        let mut end = k[..8].to_vec();
        end.push(0xff);
        it.seek(&end);
    }
    drop(it);
    db.clear_block_cache(); // the whole map went through it
    groups.into_values().collect()
}

impl World {
    /// Blocks added to the x and z saved on disk to get where this world is for the players.
    pub fn origin(&self) -> [i32; 2] {
        [self.origin.0 * 16, self.origin.1 * 16]
    }

    /// The saved chunks, in groups, as they are on disk.
    pub(crate) fn read_areas(&mut self) -> Vec<Area> {
        self.db.as_ref().and_then(|db| db.run(areas_of).ok()).unwrap_or_default()
    }

    /// The groups of chunks where the players see them.
    pub(crate) fn areas(&self) -> impl Iterator<Item = Area> {
        self.areas.iter().map(|a| moved(a, self.origin))
    }

    /// Puts the world somewhere else. Only before any of its chunks is used.
    pub(crate) fn set_origin(&mut self, origin: (i32, i32)) {
        self.spawn[0] += (origin.0 - self.origin.0) * 16;
        self.spawn[2] += (origin.1 - self.origin.1) * 16;
        self.origin = origin;
        self.columns.clear();
        self.cache.clear();
        self.asked.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_open_world_is_far_from_the_others() {
        let map: Vec<Area> = vec![[-10, 30, -5, 32]];
        let (mut taken, mut next) = (vec![[-16, 16, -16, 16]], 0);
        for _ in 0..100 {
            let (o, n) = find_place(&map, (3, 4), &taken, next).expect("a free place");
            taken.push(moved(&map[0], o));
            next = n;
        }
        for (i, a) in taken.iter().enumerate() {
            assert!(taken[..i].iter().all(|b| apart(a, b) >= GAP));
        }
    }

    /// Values the database lists but does not find when asked for them.
    fn unreachable_keys(w: &mut World) -> usize {
        use rusty_leveldb::LdbIterator;
        let find = |db: &mut DB| {
            let mut keys = Vec::new();
            let mut it = db.new_iter().unwrap();
            while let Some((k, v)) = it.next() {
                keys.push((k.to_vec(), v.to_vec()));
            }
            keys.into_iter().filter(|(k, v)| db.get(k).is_none_or(|g| g.to_vec() != *v)).map(|(k, _)| k).collect::<Vec<Vec<u8>>>()
        };
        let lost = w.db.as_ref().unwrap().run(find).unwrap();
        let mut kinds = std::collections::BTreeMap::new();
        lost.iter().for_each(|k| *kinds.entry(k.get(8).copied()).or_insert(0) += 1);
        if !lost.is_empty() {
            println!("  by tag: {kinds:?}");
            for k in lost.iter().filter(|k| k.get(8) == Some(&TAG_SUBCHUNK)).take(8) {
                println!("  blocks from {} {} {}", i32::from_le_bytes(k[..4].try_into().unwrap()) * 16, k[9] as i8 as i32 * 16, i32::from_le_bytes(k[4..8].try_into().unwrap()) * 16);
            }
        }
        lost.len()
    }

    /// What was found in a map is remembered: for its copies, after it was opened, and at the next start.
    #[test]
    fn known_maps() {
        let root = std::env::temp_dir().join(format!("occator-known-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let gd = GameData::load(Path::new("../../data")).expect("data");
        let mut w = World::create(&root.join("a"), "a", &Generator::None, &gd).unwrap();
        let areas = w.read_areas();
        drop(w);
        let first = stamp(&root.join("a")).unwrap();
        drop(World::open(&root.join("a")).unwrap());
        assert_eq!(stamp(&root.join("a")), Some(first), "opened and closed: the same map");
        let mut known = Known::read(&root);
        assert!(known.get(first).is_none());
        known.add(first, &areas);
        known.add(7, &[]);
        let again = Known::read(&root);
        assert_eq!((again.get(first), again.get(7), again.get(8)), (Some(areas), Some(vec![]), None));
        let mut w = World::open(&root.join("a")).unwrap();
        w.set_block([500, 5, 500], gd.default_block("minecraft:stone").unwrap(), &gd);
        w.save_now(&gd).unwrap();
        drop(w);
        assert_ne!(stamp(&root.join("a")), Some(first), "it has another chunk");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Git on Windows changes the end of the line of CURRENT: a world kept in a repository still opens.
    #[test]
    fn opens_after_git_on_windows() {
        let dir = std::env::temp_dir().join(format!("occator-crlf-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let gd = GameData::load(Path::new("../../data")).expect("data");
        drop(World::create(&dir, "t", &Generator::None, &gd).unwrap());
        let current = dir.join("db/CURRENT");
        let text = std::fs::read_to_string(&current).unwrap();
        std::fs::write(&current, text.replace('\n', "\r\n")).unwrap();
        World::open(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Emptying one part of a chunk and saving must not hide the parts next to it.
    #[test]
    fn a_deleted_part_hides_nothing() {
        let dir = std::env::temp_dir().join(format!("occator-hidden-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let gd = GameData::load(Path::new("../../data")).expect("data");
        let mut w = World::create(&dir, "t", &Generator::None, &gd).unwrap();
        let stone = gd.default_block("minecraft:stone").unwrap();
        for y in [0, 20, 40] {
            w.set_block([100, y, 100], stone, &gd);
        }
        w.save_now(&gd).unwrap();
        drop(w);
        let mut w = World::open(&dir).unwrap();
        w.set_block([100, 40, 100], gd.air_id, &gd);
        // and something in another chunk, so that the new file spans the parts it does not have
        w.set_block([5, 5, 5], stone, &gd);
        w.save_now(&gd).unwrap();
        drop(w);
        let mut w = World::open(&dir).unwrap();
        assert_eq!([0, 20, 40].map(|y| w.get_block([100, y, 100], &gd)), [stone, stone, gd.air_id]);
        assert_eq!(unreachable_keys(&mut w), 0);
        drop(w);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CERES_CHECK_WORLDS=folder with worlds: every block, biome and block entity of each of them
    /// is the same after being moved, and after being written from there and read again.
    #[test]
    fn real_worlds_keep_every_block() {
        let Some(root) = std::env::var_os("CERES_CHECK_WORLDS").map(PathBuf::from) else { return };
        let part = std::env::var("CERES_CHECK_PART").ok().and_then(|p| p.split_once('/').map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap()))).unwrap_or((0, 1));
        let gd = GameData::load(Path::new("../../data")).expect("data");
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.path()).filter(|p| p.join("level.dat").is_file()).collect();
        dirs.sort();
        for dir in dirs.iter().skip(part.0).step_by(part.1) {
            let mut here = World::open(dir).unwrap();
            let hidden = unreachable_keys(&mut here);
            println!("{}: {hidden} saved values that cannot be found", dir.display());
            if std::env::var_os("CERES_CHECK_KEYS").is_some() {
                continue;
            }
            assert_eq!(hidden, 0);
            let areas = here.read_areas();
            let mut chunks = Vec::new();
            for a in &areas {
                chunks.extend((a[0]..=a[1]).flat_map(|x| (a[2]..=a[3]).map(move |z| (x, z))));
            }
            chunks.retain(|c| here.is_saved(c.0, c.1));
            let far = if std::env::var_os("CERES_CHECK_STILL").is_some() { (0, 0) } else { (-4321, 3210) };
            // what the chunk looks like with positions as on disk
            let look = |w: &mut World, x: i32, z: i32, gd: &GameData| {
                let o = w.origin;
                let c = w.column(x + o.0, z + o.1, gd);
                let mut ids: Vec<i32> = Vec::new();
                for s in &c.subs {
                    let layers = s.as_ref().map_or(0, |s| s.layers.iter().rposition(|l| !l.only(gd.air_id)).map_or(0, |i| i + 1));
                    ids.push(layers as i32);
                    for l in s.iter().flat_map(|s| s.layers.iter().take(layers)) {
                        ids.extend((0..4096).map(|i| l.get(i)));
                    }
                }
                let mut tiles: Vec<Vec<u8>> = c.block_entities.iter().map(|(p, t)| {
                    assert_eq!(t.get("x").and_then(|v| v.as_i64()), Some(p[0] as i64));
                    assert_eq!((p[0] >> 4, p[2] >> 4), (x + o.0, z + o.1), "a block entity outside its chunk");
                    let mut t = t.clone();
                    move_block_entity(&mut t, -o.0 * 16, -o.1 * 16);
                    nbt::to_le(&t)
                }).collect();
                tiles.sort();
                (ids, c.biomes.clone(), tiles, c.entities_raw.clone())
            };
            let (mut blocks, mut tiles) = (0usize, 0usize);
            let mut before = HashMap::new();
            for c in &chunks {
                let l = look(&mut here, c.0, c.1, &gd);
                blocks += l.0.len();
                tiles += l.2.len();
                before.insert(*c, l);
            }
            here.columns.clear();
            here.db = None;
            let mut there = World::open(dir).unwrap();
            there.set_origin(far);
            for c in &chunks {
                assert!(look(&mut there, c.0, c.1, &gd) == before[c], "{}: chunk {c:?} changed when moved", dir.display());
            }
            for col in there.columns.values_mut() {
                (col.dirty, col.block_entities_dirty) = (u32::MAX, true);
            }
            there.save_now(&gd).unwrap();
            there.db = None;
            let mut again = World::open(dir).unwrap();
            assert_eq!(again.read_areas().len(), areas.len());
            for c in &chunks {
                let (now, was) = (look(&mut again, c.0, c.1, &gd), &before[c]);
                if now != *was {
                    let name = |id: i32| nbt::state_key(&gd.block_states[&id].name, Some(&gd.block_states[&id].states));
                    let at = now.0.iter().zip(&was.0).position(|(a, b)| a != b);
                    let pair = at.map(|i| (was.0[i], now.0[i]));
                    println!("{}: chunk {c:?} sizes {} {} at {at:?} {pair:?} {:?}", dir.display(), was.0.len(), now.0.len(), pair.filter(|p| gd.block_states.contains_key(&p.0) && gd.block_states.contains_key(&p.1)).map(|p| (name(p.0), name(p.1))));
                    println!("  biomes {} tiles {} {} {} entities {}", now.1 == was.1, now.2 == was.2, now.2.len(), was.2.len(), now.3 == was.3);
                    panic!("changed when saved");
                }
            }
            println!("ok {:16} {} chunks, {blocks} values, {tiles} block entities, {} groups", dir.file_name().unwrap().to_string_lossy(), chunks.len(), areas.len());
        }
    }
}
