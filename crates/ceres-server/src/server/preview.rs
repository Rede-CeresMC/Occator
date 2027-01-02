//! Blocks only one player sees: a building of millions of them shown before it is there (`player.preview`).
//! The model is kept once, in pieces of 16x16x16 of its own, and laid over the chunks of that player as they
//! are sent: to move it only its place changes. The world never knows about it.
//!
//! The player goes through it: what is close to them is left out, and comes back when they are gone. Without
//! that a block that is only on the screen would hold whoever flies into it, and the server would not know.

use super::*;
use ceres_codec::FastMap;
use ceres_world::world::Cells;
use std::collections::BTreeMap;
use std::sync::Arc;

/// Pieces a model may have: 33 million blocks.
const MOST_PIECES: usize = 8192;
/// Up to this many blocks, before and after, it is told block by block.
const ONE_BY_ONE: usize = 3000;
/// Blocks left out around the feet of the player: to the sides, down and up.
const ROOM: [i32; 3] = [3, 3, 4];
/// "nothing here": the world is seen
const NOTHING: i32 = -1;

struct Piece {
    kinds: Vec<i32>,
    /// by kind, in the order of [`Cells`]; empty when there is a single one
    cells: Box<[u16]>,
}

impl Piece {
    fn of(cells: &Cells) -> Option<(Piece, usize)> {
        let (mut kinds, mut place) = (Vec::new(), FastMap::<i32, u16>::default());
        let (mut last, mut number) = (i32::MIN, 0);
        let mut all = Vec::with_capacity(4096);
        for id in cells {
            if *id != last {
                last = *id;
                number = *place.entry(*id).or_insert_with(|| {
                    kinds.push(*id);
                    kinds.len() as u16 - 1
                });
            }
            all.push(number);
        }
        let blocks = cells.iter().filter(|id| **id != NOTHING).count();
        let cells = if kinds.len() > 1 { all.into_boxed_slice() } else { Box::default() };
        (blocks > 0).then_some((Piece { kinds, cells }, blocks))
    }

    fn get(&self, i: usize) -> i32 {
        self.kinds[self.cells.get(i).copied().unwrap_or(0) as usize]
    }
}

fn index(p: [i32; 3]) -> usize {
    ((p[0] & 15) << 8 | (p[2] & 15) << 4 | (p[1] & 15)) as usize
}

#[derive(Default)]
pub(crate) struct Model {
    pieces: FastMap<[i32; 3], Piece>,
    blocks: usize,
}

impl Model {
    fn get(&self, p: [i32; 3]) -> Option<i32> {
        self.pieces.get(&p.map(|c| c >> 4)).map(|s| s.get(index(p))).filter(|id| *id != NOTHING)
    }

    fn each(&self) -> impl Iterator<Item = ([i32; 3], i32)> + '_ {
        self.pieces.iter().flat_map(|(at, piece)| {
            let cell = move |i: i32| [at[0] * 16 + (i >> 8), at[1] * 16 + (i & 15), at[2] * 16 + (i >> 4 & 15)];
            (0..4096).map(move |i| (cell(i), piece.get(i as usize))).filter(|(_, id)| *id != NOTHING)
        })
    }

    /// Joins its fences, walls, panes and stairs to each other, as they will be.
    fn shape(&mut self, gd: &GameData) {
        let mut new = Vec::new();
        for (at, piece) in &self.pieces {
            let shaped: Vec<bool> = piece.kinds.iter().map(|id| *id != NOTHING && gd.has_shape(*id)).collect();
            if !shaped.contains(&true) {
                continue;
            }
            for i in (0..4096).filter(|i| shaped[piece.cells.get(*i as usize).copied().unwrap_or(0) as usize]) {
                let p = [at[0] * 16 + (i >> 8), at[1] * 16 + (i & 15), at[2] * 16 + (i >> 4 & 15)];
                let before = piece.get(i as usize);
                let id = gd.shaped(before, &mut |d| self.get([p[0] + d[0], p[1] + d[1], p[2] + d[2]]).unwrap_or(gd.air_id));
                if id != before {
                    new.push((p, id));
                }
            }
        }
        for (p, id) in new {
            let Some(piece) = self.pieces.get_mut(&p.map(|c| c >> 4)) else { continue };
            if piece.cells.is_empty() {
                piece.cells = vec![0; 4096].into_boxed_slice();
            }
            let n = piece.kinds.iter().position(|k| *k == id).unwrap_or_else(|| {
                piece.kinds.push(id);
                piece.kinds.len() - 1
            });
            piece.cells[index(p)] = n as u16;
        }
    }
}

/// A model where a player sees it.
#[derive(Clone)]
pub(crate) struct Preview {
    world: usize,
    /// where its [0, 0, 0] is
    at: [i32; 3],
    model: Arc<Model>,
    /// the block the feet are in
    feet: [i32; 3],
}

fn close(feet: [i32; 3], p: [i32; 3]) -> bool {
    (p[0] - feet[0]).abs() <= ROOM[0] && (p[2] - feet[2]).abs() <= ROOM[0] && (-ROOM[1]..=ROOM[2]).contains(&(p[1] - feet[1]))
}

impl Preview {
    /// The block it shows there.
    pub(crate) fn get(&self, p: [i32; 3]) -> Option<i32> {
        if close(self.feet, p) {
            return None;
        }
        self.model.get(std::array::from_fn(|i| p[i] - self.at[i]))
    }

    fn chunks(&self) -> HashSet<(i32, i32)> {
        let mut all = HashSet::new();
        for s in self.model.pieces.keys() {
            let (x, z) = (self.at[0] + s[0] * 16, self.at[2] + s[2] * 16);
            for (x, z) in [(x, z), (x + 15, z), (x, z + 15), (x + 15, z + 15)] {
                all.insert((x >> 4, z >> 4));
            }
        }
        all
    }

    /// Lays it over a section of the world. False: it has nothing there.
    pub(crate) fn lay(&self, at: [i32; 3], cells: &mut Cells) -> bool {
        let mut any = false;
        let from: [i32; 3] = std::array::from_fn(|i| at[i] * 16 - self.at[i]);
        for n in 0..8 {
            // the piece that has this corner of the section, and how much of it is in
            let piece: [i32; 3] = std::array::from_fn(|i| (from[i] >> 4) + (n >> i & 1));
            let Some(p) = self.model.pieces.get(&piece) else { continue };
            let lo: [i32; 3] = std::array::from_fn(|i| (piece[i] * 16 - from[i]).max(0));
            let hi: [i32; 3] = std::array::from_fn(|i| (piece[i] * 16 + 16 - from[i]).min(16));
            for x in lo[0]..hi[0] {
                for z in lo[2]..hi[2] {
                    for y in lo[1]..hi[1] {
                        let id = p.get(index([from[0] + x, from[1] + y, from[2] + z]));
                        if id != NOTHING && !close(self.feet, [at[0] * 16 + x, at[1] * 16 + y, at[2] * 16 + z]) {
                            cells[index([x, y, z])] = id;
                            any = true;
                        }
                    }
                }
            }
        }
        any
    }
}

impl Server {
    /// `ceres.section`, a piece of the model that comes next. 1: kept.
    pub(crate) fn preview_piece(&mut self, player: &str, at: [i32; 3], cells: &Cells) -> i32 {
        let Some(p) = self.player_by_name(player).and_then(|sid| self.players.get_mut(&sid)) else { return -1 };
        let model = p.ext.preview_next.get_or_insert_default();
        if at.iter().any(|c| c.abs() > 1_000_000) || model.pieces.len() >= MOST_PIECES {
            return -1;
        }
        if let Some((piece, blocks)) = Piece::of(cells) {
            model.blocks += blocks;
            model.pieces.insert(at, piece);
        }
        1
    }

    /// Shows at `at` the pieces that came since the last time or, without new ones, moves what is there.
    /// None: takes it away.
    pub(crate) fn show_preview(&mut self, sid: SessionId, at: Option<[i32; 3]>) {
        let gd = self.gd.clone();
        let Some(p) = self.players.get_mut(&sid) else { return };
        let (old, next, world) = (p.ext.preview.take(), p.ext.preview_next.take(), p.world);
        let old = old.filter(|o| o.world == world);
        let model = match next {
            Some(mut m) => {
                m.shape(&gd);
                Some(Arc::new(m))
            }
            None => old.as_ref().map(|o| o.model.clone()),
        };
        let feet = p.feet().map(|c| c.floor() as i32);
        let new = at.zip(model).map(|(at, model)| Preview { world, at, model, feet });
        p.ext.preview = new.clone();
        let blocks = |v: &Option<Preview>| v.as_ref().map_or(0, |v| v.model.blocks);
        if blocks(&old) + blocks(&new) <= ONE_BY_ONE {
            let mut seen: BTreeMap<[i32; 3], [Option<i32>; 2]> = BTreeMap::new();
            for (k, v) in [&old, &new].into_iter().enumerate() {
                for (q, _) in v.iter().flat_map(|v| v.model.each().map(|(q, id)| (std::array::from_fn(|i| q[i] + v.at[i]), id))) {
                    seen.entry(q).or_default()[k] = v.as_ref().and_then(|v| v.get(q));
                }
            }
            for (q, _) in seen.into_iter().filter(|(_, [a, b])| a != b) {
                self.tell_seen(sid, q);
            }
            return;
        }
        let mut chunks: HashSet<(i32, i32)> = [&old, &new].into_iter().flatten().flat_map(Preview::chunks).collect();
        chunks.retain(|c| p.sent.contains(c));
        let (x, z) = p.center.unwrap_or_default();
        let mut chunks: Vec<(i32, i32)> = chunks.into_iter().collect();
        // the closest first
        chunks.sort_unstable_by_key(|c| std::cmp::Reverse((c.0 - x).pow(2) + (c.1 - z).pow(2)));
        p.ext.preview_moved |= !chunks.is_empty();
        for c in chunks {
            p.sent.remove(&c);
            p.queue.push_front(c);
        }
    }

    /// Tells a player what there is for them at `pos`.
    pub(crate) fn tell_seen(&mut self, sid: SessionId, pos: [i32; 3]) {
        let Some(p) = self.players.get(&sid).filter(|p| p.sent.contains(&(pos[0] >> 4, pos[2] >> 4))) else { return };
        let (shown, world) = (p.ext.preview.as_ref().and_then(|v| v.get(pos)), p.world);
        let mut out = Vec::new();
        match shown {
            Some(id) => out.push(protocol::update_block(pos, id)),
            None => {
                let w = &mut self.worlds.worlds[world];
                out.push(protocol::update_block(pos, w.get_block(pos, &self.gd)));
                out.extend(w.get_block_entity(pos, &self.gd).map(|tag| protocol::block_actor_data(pos, &tag)));
            }
        }
        if let Some(p) = self.players.get_mut(&sid) {
            p.out.extend(out);
        }
    }

    /// A block of the world changed: who has something of their own there goes on seeing it.
    pub(crate) fn keep_previews(&mut self, world: usize, pos: [i32; 3]) {
        for p in self.players.values_mut().filter(|p| p.world == world) {
            if let Some(id) = p.ext.preview.as_ref().and_then(|v| v.get(pos)) {
                p.out.push(protocol::update_block(pos, id));
            }
        }
    }

    /// Opens the way of who is in the middle of one, and closes it behind them.
    pub(crate) fn tick_previews(&mut self) {
        let mut all = Vec::new();
        for (sid, p) in self.players.iter_mut() {
            let now = p.feet().map(|c| c.floor() as i32);
            let Some(v) = &mut p.ext.preview else { continue };
            let before = std::mem::replace(&mut v.feet, now);
            if before == now {
                continue;
            }
            for (here, there) in [(before, now), (now, before)] {
                for x in -ROOM[0]..=ROOM[0] {
                    for z in -ROOM[0]..=ROOM[0] {
                        for y in -ROOM[1]..=ROOM[2] {
                            let q = [here[0] + x, here[1] + y, here[2] + z];
                            if !close(there, q) && v.model.get(std::array::from_fn(|i| q[i] - v.at[i])).is_some() {
                                all.push((*sid, q));
                            }
                        }
                    }
                }
            }
        }
        for (sid, q) in all {
            self.tell_seen(sid, q);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(blocks: &[([i32; 3], i32)]) -> Arc<Model> {
        let mut m = Model::default();
        let mut pieces: BTreeMap<[i32; 3], Cells> = BTreeMap::new();
        for (p, id) in blocks {
            pieces.entry(p.map(|c| c >> 4)).or_insert([NOTHING; 4096])[index(*p)] = *id;
        }
        for (at, cells) in pieces {
            let (piece, n) = Piece::of(&cells).unwrap();
            m.blocks += n;
            m.pieces.insert(at, piece);
        }
        Arc::new(m)
    }

    #[test]
    fn laid_over_the_sections_wherever_it_is() {
        let blocks = [([0, 0, 0], 5), ([15, 15, 15], 6), ([16, 3, -1], 7), ([40, 20, 9], 8)];
        for at in [[0, 0, 0], [5, -61, 7], [-33, 90, 15], [1, 1, 1]] {
            let v = Preview { world: 0, at, model: model(&blocks), feet: [9000, 0, 0] };
            assert_eq!(v.model.blocks, 4);
            for (p, id) in blocks {
                let q: [i32; 3] = std::array::from_fn(|i| p[i] + at[i]);
                let mut cells = [1; 4096];
                assert!(v.lay(q.map(|c| c >> 4), &mut cells));
                assert_eq!((cells[index(q)], v.get(q)), (id, Some(id)), "{p:?} at {at:?}");
                assert!(v.chunks().contains(&(q[0] >> 4, q[2] >> 4)));
            }
            let mut cells = [1; 4096];
            assert!(!v.lay([100, 0, 0], &mut cells) && cells == [1; 4096]);
        }
    }

    #[test]
    fn whoever_is_inside_has_room() {
        let blocks: Vec<([i32; 3], i32)> = (0..16).flat_map(|x| (0..16).flat_map(move |y| (0..16).map(move |z| ([x, y, z], 5)))).collect();
        let v = Preview { world: 0, at: [0; 3], model: model(&blocks), feet: [8, 8, 8] };
        assert!(v.model.pieces[&[0; 3]].cells.is_empty());
        let mut cells = [1; 4096];
        v.lay([0; 3], &mut cells);
        assert_eq!(cells.iter().filter(|c| **c == 1).count(), 7 * 7 * 8);
        assert_eq!((v.get([8, 9, 8]), v.get([8, 13, 8]), v.get([8, 12, 8])), (None, Some(5), None));
    }
}
