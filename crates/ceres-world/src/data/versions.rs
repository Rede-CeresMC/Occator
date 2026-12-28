//! Which id each game version knows a block by. Ids are hashes of the name and states, and a client
//! shows the "update!" block (a question mark) for an id it does not know. The server speaks the
//! blocks of 1.26.60 plus the new ones of 1.26.70; `data/block_versions.json` says, for each
//! protocol, the blocks it does not have (and the closest one it does) and the states it has more
//! or less of.

use super::*;
use ceres_protocol::compat::BlockIds;
use std::sync::Arc;

pub(super) fn state_hash(name: &str, states: &Tag) -> i32 {
    let t = Tag::Compound(vec![("name".into(), Tag::String(name.into())), ("states".into(), states.clone())]);
    crate::mods::fnv1a_32(&nbt::to_le(&t)) as i32
}

/// protocol -> server id -> the client's id, only for the ones that differ.
pub(super) fn load(path: &Path, block_states: &FastMap<i32, BlockStateInfo>) -> Res<HashMap<u32, Arc<BlockIds>>> {
    let name = path.display();
    let raw = std::fs::read(path).map_err(|e| format!("{name}: {e}"))?;
    let all: HashMap<String, serde_json::Value> = serde_json::from_slice(&raw).map_err(|e| format!("{name}: {e}"))?;
    let mut by_name: HashMap<&str, Vec<&BlockStateInfo>> = HashMap::new();
    for b in block_states.values() {
        by_name.entry(&b.name).or_default().push(b);
    }
    let mut out = HashMap::new();
    for (protocol, v) in &all {
        let mut ids = HashMap::new();
        for (id, b) in block_states {
            let without = v["without"][&b.name].as_array();
            let with = v["with"][&b.name].as_object();
            let other = v["missing"][&b.name].as_str();
            if without.is_none() && with.is_none() && other.is_none() {
                continue;
            }
            let b = match other {
                Some(n) => {
                    let same = by_name.get(n).ok_or_else(|| format!("{name}: no block {n}"))?;
                    // on a tie, always the same one
                    same.iter().max_by_key(|o| (common(&o.states, &b.states), std::cmp::Reverse(nbt::state_key(n, Some(&o.states))))).unwrap()
                }
                None => b,
            };
            let mut states = b.states.as_compound().unwrap_or(&[]).to_vec();
            states.retain(|(k, _)| !without.is_some_and(|w| w.iter().any(|p| p.as_str() == Some(k))));
            for (k, x) in with.into_iter().flatten() {
                states.push((k.clone(), Tag::Byte(x.as_i64().unwrap_or(0) as i8)));
            }
            states.sort_by(|a, b| a.0.cmp(&b.0));
            ids.insert(*id, state_hash(&b.name, &Tag::Compound(states)));
        }
        out.insert(protocol.parse().map_err(|_| format!("{name}: bad protocol {protocol}"))?, Arc::new(BlockIds::new(ids)));
    }
    Ok(out)
}

/// How many states two blocks have in common.
pub(super) fn common(a: &Tag, b: &Tag) -> usize {
    let has = |(k, t): &&(String, Tag)| b.get(k).is_some_and(|s| (s.as_str(), s.as_i64()) == (t.as_str(), t.as_i64()));
    a.as_compound().unwrap_or(&[]).iter().filter(has).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every id sent to a client must be one its version has. The official palettes are not in the
    /// repository: OCCATOR_PALETTES points to a folder with 1.26.50.nbt, 1.26.60.nbt and 1.26.70.nbt.
    #[test]
    fn every_client_knows_every_block() {
        let gd = GameData::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data")).expect("load vanilla data");
        let Some(dir) = std::env::var_os("OCCATOR_PALETTES") else { return };
        for (protocol, version) in [(2193, "1.26.50"), (2225, "1.26.60"), (2259, "1.26.70")] {
            let raw = std::fs::read(Path::new(&dir).join(format!("{version}.nbt"))).unwrap();
            let mut r = R::new(&raw);
            let mut known = std::collections::HashSet::new();
            while r.p < raw.len() {
                let b = nbt::read_root(&mut r, Flavor::Network).unwrap().1;
                known.insert(state_hash(b.get("name").and_then(|t| t.as_str()).unwrap(), b.get("states").unwrap()));
            }
            let ids = gd.client_blocks(protocol);
            let bad: Vec<String> = gd.block_states.iter().filter(|(id, _)| !known.contains(&ids.get(**id))).map(|(_, b)| nbt::state_key(&b.name, Some(&b.states))).collect();
            assert!(known.len() > 20000 && bad.is_empty(), "{version}: {} unknown, like {:?}", bad.len(), &bad[..bad.len().min(5)]);
        }
    }
}
