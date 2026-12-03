//! Structure templates (`data/<ns>/structure/<path>.nbt`): loading, rotation and placing them with
//! processors (vanilla's StructureTemplate): fossils now, structures later.

use super::place::{self, Pos};
use super::region::Region;
use crate::block::BlockState;
use crate::nbt::{self, Tag};
use crate::random::{AnyRandom, Random};
use crate::registry::Registry;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub struct TemplateBlock {
    pub pos: Pos,
    pub state: BlockState,
    /// block entity data (chests, spawners, jigsaws...)
    pub nbt: Option<Tag>,
}

pub struct Template {
    pub size: Pos,
    /// in vanilla's order: full blocks, then the others, then those with block entity data, each
    /// sorted by y, x, z
    pub blocks: Vec<TemplateBlock>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Rotation {
    None,
    Clockwise90,
    Clockwise180,
    Counterclockwise90,
}

impl Rotation {
    pub fn from_index(i: i32) -> Rotation {
        [Rotation::None, Rotation::Clockwise90, Rotation::Clockwise180, Rotation::Counterclockwise90][(i & 3) as usize]
    }

    pub fn random(r: &mut AnyRandom) -> Rotation {
        Rotation::from_index(r.next_int_bounded(4))
    }

    /// Size after rotating (x and z swap for quarter turns).
    pub fn size(self, s: Pos) -> Pos {
        match self {
            Rotation::Clockwise90 | Rotation::Counterclockwise90 => [s[2], s[1], s[0]],
            _ => s,
        }
    }

    /// Where a template position lands, counted from the corner of the rotated box.
    pub fn pos(self, p: Pos, size: Pos) -> Pos {
        let (mx, mz) = (size[0] - 1, size[2] - 1);
        match self {
            Rotation::None => p,
            Rotation::Clockwise90 => [mz - p[2], p[1], p[0]],
            Rotation::Clockwise180 => [mx - p[0], p[1], mz - p[2]],
            Rotation::Counterclockwise90 => [p[2], p[1], mx - p[0]],
        }
    }

    fn turns(self) -> i32 {
        match self {
            Rotation::None => 0,
            Rotation::Clockwise90 => 1,
            Rotation::Clockwise180 => 2,
            Rotation::Counterclockwise90 => 3,
        }
    }

    /// A block state turned with the template (facing, axis, rotation, sides).
    pub fn state(self, s: &BlockState) -> BlockState {
        let n = self.turns();
        if n == 0 {
            return s.clone();
        }
        const H: [&str; 4] = ["north", "east", "south", "west"];
        let turn = |d: &str| H.iter().position(|h| *h == d).map(|i| H[(i + n as usize) % 4]);
        let mut out = s.clone();
        for (k, v) in out.properties.iter_mut() {
            match k.as_str() {
                "facing" | "horizontal_facing" => {
                    if let Some(t) = turn(v) {
                        *v = t.to_string();
                    }
                }
                "axis" if n % 2 == 1 => {
                    *v = match v.as_str() {
                        "x" => "z".to_string(),
                        "z" => "x".to_string(),
                        o => o.to_string(),
                    }
                }
                "rotation" => {
                    if let Ok(r) = v.parse::<i32>() {
                        *v = ((r + 4 * n) & 15).to_string();
                    }
                }
                _ => {}
            }
        }
        // per-side properties (fences, walls, vines, glass panes...)
        let sides: Vec<(String, String)> = H.iter().filter_map(|h| s.prop(h).map(|v| (h.to_string(), v.to_string()))).collect();
        if sides.len() == 4 {
            for (h, v) in sides {
                if let Some(t) = turn(&h) {
                    place::set_prop(&mut out, t, &v);
                }
            }
        }
        out
    }
}

static CACHE: Mutex<Option<HashMap<String, Option<Arc<Template>>>>> = Mutex::new(None);

/// The template `id` ("minecraft:fossil/spine_1"), loaded once.
pub fn get(registry: &Registry, id: &str) -> Option<Arc<Template>> {
    let id = crate::registry::full_id(id);
    if let Some(t) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(&id) {
        return t.clone();
    }
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", &id));
    let t = registry.read_file(ns, &format!("structure/{path}.nbt")).and_then(|b| nbt::read(&b)).and_then(|t| parse(&t)).map(Arc::new);
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(id, t.clone());
    t
}

fn parse(root: &Tag) -> Option<Template> {
    let size = root.get("size")?.list();
    let size = [size.first()?.int()? as i32, size.get(1)?.int()? as i32, size.get(2)?.int()? as i32];
    // several palettes (shipwrecks) or one
    let palette = match root.get("palettes") {
        Some(p) => p.list().first()?.list(),
        None => root.get("palette")?.list(),
    };
    let states: Vec<BlockState> = palette
        .iter()
        .map(|e| {
            // 26.x: {id, properties}; older files: {Name, Properties}
            let mut s = BlockState::new(e.get("id").or_else(|| e.get("Name")).and_then(Tag::str).unwrap_or("minecraft:air"));
            if let Some(props) = e.get("properties").or_else(|| e.get("Properties")).and_then(Tag::compound) {
                for (k, v) in props {
                    if let Some(v) = v.str() {
                        s.properties.push((k.clone(), v.to_string()));
                    }
                }
                s.properties.sort();
            }
            s
        })
        .collect();
    let (mut full, mut other, mut with_nbt) = (Vec::new(), Vec::new(), Vec::new());
    for b in root.get("blocks")?.list() {
        let p = b.get("pos")?.list();
        let pos = [p.first()?.int()? as i32, p.get(1)?.int()? as i32, p.get(2)?.int()? as i32];
        let Some(state) = states.get(b.get("state")?.int()? as usize) else { continue };
        let block = TemplateBlock { pos, state: state.clone(), nbt: b.get("nbt").cloned() };
        if block.nbt.is_some() {
            with_nbt.push(block);
        } else if is_full(&block.state) {
            full.push(block);
        } else {
            other.push(block);
        }
    }
    for l in [&mut full, &mut other, &mut with_nbt] {
        l.sort_by_key(|b| (b.pos[1], b.pos[0], b.pos[2]));
    }
    full.extend(other);
    full.extend(with_nbt);
    Some(Template { size, blocks: full })
}

fn is_full(s: &BlockState) -> bool {
    super::blocks::flags_of_state(s).0 & super::blocks::FULL_CUBE != 0
}

/// A processor list (id or inline): block_rot, rule, protected_blocks.
pub struct Processors<'a> {
    list: Vec<&'a Value>,
}

impl<'a> Processors<'a> {
    pub fn new(v: &'a Value, registry: &'a Registry) -> Processors<'a> {
        let def = match v {
            Value::String(id) => registry.get("worldgen/processor_list", id).unwrap_or(&Value::Null),
            other => other,
        };
        let list = match def {
            Value::Array(a) => a.iter().collect(),
            _ => def["processors"].as_array().map(|a| a.iter().collect()).unwrap_or_default(),
        };
        Processors { list }
    }

    /// The block to place for a template block at `p`, or None to skip it.
    fn process(&self, reg: &mut Region, r: &mut AnyRandom, p: Pos, mut s: BlockState) -> Option<BlockState> {
        for pr in &self.list {
            match pr["processor_type"].as_str().unwrap_or("").trim_start_matches("minecraft:") {
                "block_rot" => {
                    let rottable = &pr["rottable_blocks"];
                    let applies = rottable.is_null() || reg.registry.holder_set("block", rottable).contains(&s.name);
                    if applies && r.next_float() > pr["integrity"].as_f64().unwrap_or(1.0) as f32 {
                        return None;
                    }
                }
                "protected_blocks" => {
                    let tag = pr["value"].as_str().unwrap_or("").trim_start_matches('#');
                    if reg.has_tag(p[0], p[1], p[2], tag) {
                        return None;
                    }
                }
                "rule" => {
                    for rule in pr["rules"].as_array().into_iter().flatten() {
                        let here = reg.state(p[0], p[1], p[2]);
                        if place::rule_test(&rule["input_predicate"], &s, reg, r, p[1]) && place::rule_test(&rule["location_predicate"], &here, reg, r, p[1]) {
                            s = BlockState::from_json(&rule["output_state"]);
                            break;
                        }
                    }
                }
                _ => {}
            }
        }
        Some(s)
    }
}

/// Places a template with its corner at `origin`, turned by `rotation`, only inside `bounds`
/// (min, max inclusive). Structure voids are skipped.
pub fn place(t: &Template, reg: &mut Region, r: &mut AnyRandom, origin: Pos, rotation: Rotation, processors: &Processors, bounds: (Pos, Pos)) {
    for b in &t.blocks {
        if b.state.name == "minecraft:structure_void" {
            continue;
        }
        let local = rotation.pos(b.pos, t.size);
        let p = [origin[0] + local[0], origin[1] + local[1], origin[2] + local[2]];
        if (0..3).any(|i| p[i] < bounds.0[i] || p[i] > bounds.1[i]) {
            continue;
        }
        let Some(s) = processors.process(reg, r, p, rotation.state(&b.state)) else { continue };
        reg.set_state(p[0], p[1], p[2], &s);
    }
}
