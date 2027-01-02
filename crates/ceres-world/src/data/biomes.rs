//! BiomeDefinitionList built from biome_definitions.nbt.

use super::*;

/// Mirrors BiomeDefinitionListPacket::fromDefinitions(): rebuilds the string pool in first-use order.
pub(crate) fn encode_biomes(root: &Tag) -> Res<Vec<u8>> {
    let strings_in: Vec<&str> = root
        .get("biomeStringList")
        .and_then(|t| t.as_list())
        .ok_or("biome_definitions: no biomeStringList")?
        .iter()
        .map(|t| t.as_str().unwrap_or(""))
        .collect();
    let mut pool: Vec<String> = Vec::new();
    let mut index: HashMap<String, u16> = HashMap::new();
    let mut add = |s: &str| -> u16 {
        if let Some(i) = index.get(s) {
            return *i;
        }
        let i = pool.len() as u16;
        pool.push(s.to_string());
        index.insert(s.to_string(), i);
        i
    };
    let lookup = |i: i64| -> &str { strings_in.get((i & 0xffff) as usize).copied().unwrap_or("") };

    let entries = root.get("biomeData").and_then(|t| t.as_list()).ok_or("biome_definitions: no biomeData")?;
    let mut body = W::new();
    body.uvarint(entries.len() as u32);
    for e in entries {
        let d = e.get("data").ok_or("biome without data")?;
        let f = |k: &str| d.get(k).and_then(|t| t.as_f32()).unwrap_or(0.0);
        let name_idx = add(lookup(e.get("index").and_then(|t| t.as_i64()).unwrap_or(0)));
        body.u16_le(name_idx);
        body.u16_le(d.get("id").and_then(|t| t.as_i64()).unwrap_or(0) as u16);
        body.f32_le(f("temperature"));
        body.f32_le(f("downfall"));
        body.f32_le(f("foliageSnow"));
        body.f32_le(f("depth"));
        body.f32_le(f("scale"));
        body.u32_le(d.get("mapWaterColorARGB").and_then(|t| t.as_i64()).unwrap_or(0) as u32);
        body.bool(d.get("rain").and_then(|t| t.as_i64()).unwrap_or(0) != 0);
        match d.get("tags").and_then(|t| t.get("tags")).and_then(|t| t.as_list()) {
            Some(tags) => {
                body.bool(true);
                body.uvarint(tags.len() as u32);
                for t in tags {
                    let idx = add(lookup(t.as_i64().unwrap_or(0)));
                    body.u16_le(idx);
                }
            }
            None => body.bool(false),
        }
        body.bool(false); // chunk gen data
    }
    Ok(packet(id::BIOME_DEFINITION_LIST, |w| {
        w.bytes(&body.0);
        w.uvarint(pool.len() as u32);
        for s in &pool {
            w.string(s);
        }
    }))
}

/// What mob spawning and behaviour filters need to know about a biome.
#[derive(Clone, Debug, Default)]
pub struct BiomeInfo {
    pub name: String,
    pub tags: Vec<String>,
    pub temperature: f32,
    pub rain: bool,
}

/// name -> number, without "minecraft:".
pub(crate) fn biome_numbers(dir: &Path) -> HashMap<String, i32> {
    std::fs::read(dir.join("biome_id_map.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

/// Biome id -> name, tags and temperature, from biome_definitions.nbt. The ones of the game come there
/// without a number: `numbers` is the list of them, by name.
pub(crate) fn biome_infos(root: &Tag, numbers: &HashMap<String, i32>) -> HashMap<i32, BiomeInfo> {
    let mut out = HashMap::new();
    let strings: Vec<&str> =
        root.get("biomeStringList").and_then(|t| t.as_list()).unwrap_or(&[]).iter().map(|t| t.as_str().unwrap_or("")).collect();
    let lookup = |i: i64| strings.get((i & 0xffff) as usize).copied().unwrap_or("").to_string();
    for e in root.get("biomeData").and_then(|t| t.as_list()).unwrap_or(&[]) {
        let Some(d) = e.get("data") else { continue };
        let name = lookup(e.get("index").and_then(|t| t.as_i64()).unwrap_or(0));
        let own = d.get("id").and_then(|t| t.as_i64()).map(|id| id & 0xffff).filter(|id| *id != 0xffff);
        let Some(id) = own.map(|id| id as i32).or_else(|| numbers.get(name.strip_prefix("minecraft:").unwrap_or(&name)).copied()) else { continue };
        let tags = d
            .get("tags")
            .and_then(|t| t.get("tags"))
            .and_then(|t| t.as_list())
            .unwrap_or(&[])
            .iter()
            .map(|t| lookup(t.as_i64().unwrap_or(0)))
            .collect();
        let temperature = d.get("temperature").and_then(|t| t.as_f32()).unwrap_or(0.8);
        let rain = d.get("rain").and_then(|t| t.as_i64()).unwrap_or(0) != 0;
        out.insert(id, BiomeInfo { name, tags, temperature, rain });
    }
    out
}
