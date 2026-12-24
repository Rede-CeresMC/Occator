//! The resource pack of a mod, written from its `mod.json` and its `textures/` folder. Anything in
//! `pack/` goes in as it is (sounds, particles, animations, a hand-written entity file...) and wins
//! over what is generated.

use super::network::atlas;
use super::*;
use serde_json::json;

const MAX_BYTES: u64 = 64 * 1024 * 1024;

const HUMANOID: &str = r#"{"format_version":"1.12.0","minecraft:geometry":[{"description":{"identifier":"geometry.occator.humanoid","texture_width":64,"texture_height":64,"visible_bounds_width":3,"visible_bounds_height":3,"visible_bounds_offset":[0,1,0]},"bones":[
{"name":"body","pivot":[0,24,0],"cubes":[{"origin":[-4,12,-2],"size":[8,12,4],"uv":[16,16]}]},
{"name":"head","parent":"body","pivot":[0,24,0],"cubes":[{"origin":[-4,24,-4],"size":[8,8,8],"uv":[0,0]},{"origin":[-4,24,-4],"size":[8,8,8],"uv":[32,0],"inflate":0.5}]},
{"name":"rightarm","parent":"body","pivot":[-5,22,0],"cubes":[{"origin":[-8,12,-2],"size":[4,12,4],"uv":[40,16]}]},
{"name":"rightitem","parent":"rightarm","pivot":[-6,15,1]},
{"name":"leftarm","parent":"body","pivot":[5,22,0],"cubes":[{"origin":[4,12,-2],"size":[4,12,4],"uv":[32,48]}]},
{"name":"rightleg","pivot":[-1.9,12,0],"cubes":[{"origin":[-3.9,0,-2],"size":[4,12,4],"uv":[0,16]}]},
{"name":"leftleg","pivot":[1.9,12,0],"cubes":[{"origin":[-0.1,0,-2],"size":[4,12,4],"uv":[16,48]}]}]}]}"#;

const QUADRUPED: &str = r#"{"format_version":"1.12.0","minecraft:geometry":[{"description":{"identifier":"geometry.occator.quadruped","texture_width":64,"texture_height":32,"visible_bounds_width":3,"visible_bounds_height":2,"visible_bounds_offset":[0,0.5,0]},"bones":[
{"name":"body","pivot":[0,13,2],"rotation":[90,0,0],"cubes":[{"origin":[-5,7,-5],"size":[10,16,8],"uv":[28,8]}]},
{"name":"head","pivot":[0,12,-6],"cubes":[{"origin":[-4,8,-14],"size":[8,8,8],"uv":[0,0]}]},
{"name":"leg0","pivot":[-3,6,7],"cubes":[{"origin":[-5,0,5],"size":[4,6,4],"uv":[0,16]}]},
{"name":"leg1","pivot":[3,6,7],"cubes":[{"origin":[1,0,5],"size":[4,6,4],"uv":[0,16]}]},
{"name":"leg2","pivot":[-3,6,-5],"cubes":[{"origin":[-5,0,-7],"size":[4,6,4],"uv":[0,16]}]},
{"name":"leg3","pivot":[3,6,-5],"cubes":[{"origin":[1,0,-7],"size":[4,6,4],"uv":[0,16]}]}]}]}"#;

/// A cube with the same texture on every side (each side reads the whole 16x16 image).
fn cube() -> Value {
    let side = json!({"uv": [0, 0], "uv_size": [16, 16]});
    let sides: Map<String, Value> = ["north", "south", "east", "west", "up", "down"].iter().map(|s| (s.to_string(), side.clone())).collect();
    json!({"format_version": "1.12.0", "minecraft:geometry": [{
        "description": {"identifier": "geometry.occator.block", "texture_width": 16, "texture_height": 16,
            "visible_bounds_width": 2, "visible_bounds_height": 2, "visible_bounds_offset": [0, 0.5, 0]},
        "bones": [{"name": "block", "pivot": [0, 8, 0], "cubes": [{"origin": [-8, 0, -8], "size": [16, 16, 16], "uv": sides}]}]
    }]})
}

fn animations() -> Value {
    let swing = |sign: &str, much: f32| json!({"rotation": [format!("{sign}math.cos(query.modified_distance_moved * 38.17) * query.modified_move_speed * {much}"), 0, 0]});
    let head = json!({"relative_to": {"rotation": "entity"}, "rotation": ["query.target_x_rotation", "query.target_y_rotation", 0]});
    json!({"format_version": "1.8.0", "animations": {
        "animation.occator.humanoid.walk": {"loop": true, "bones": {
            "rightarm": swing("-", 57.3), "leftarm": swing("", 57.3), "rightleg": swing("", 80.2), "leftleg": swing("-", 80.2)}},
        "animation.occator.humanoid.attack": {"loop": true, "bones": {
            "rightarm": {"rotation": ["-math.sin(variable.attack_time * 180) * 75", 0, 0]}}},
        "animation.occator.quadruped.walk": {"loop": true, "bones": {
            "leg0": swing("", 80.2), "leg1": swing("-", 80.2), "leg2": swing("-", 80.2), "leg3": swing("", 80.2)}},
        "animation.occator.look": {"loop": true, "bones": {"head": head}}
    }})
}

struct Builder<'a> {
    dir: &'a Path,
    files: Vec<(String, Vec<u8>)>,
    errors: &'a mut Vec<String>,
    total: u64,
}

impl Builder<'_> {
    fn json(&mut self, path: &str, v: Value) {
        self.raw(path, v.to_string().into_bytes());
    }

    fn raw(&mut self, path: &str, data: Vec<u8>) {
        if !self.files.iter().any(|f| f.0 == path) {
            self.files.push((path.to_string(), data));
        }
    }

    /// Puts `textures/<name>.png` (or `textures/<kind>/<name>.png`) in the pack.
    fn texture(&mut self, kind: &str, ns: &str, name: &str, who: &str) -> String {
        let path = format!("textures/{kind}/{ns}/{name}");
        if name.contains("..") || name.starts_with('/') {
            self.errors.push(format!("{who}: bad texture name \"{name}\""));
            return path;
        }
        let png = format!("{path}.png");
        if self.files.iter().any(|f| f.0 == png) {
            return path;
        }
        let places = [format!("textures/{kind}/{name}.png"), format!("textures/{name}.png")];
        match places.iter().find_map(|p| std::fs::read(self.dir.join(p)).ok()) {
            Some(data) if data.starts_with(b"\x89PNG") => self.raw(&png, data),
            Some(_) => self.errors.push(format!("{who}: the texture \"{name}\" is not a PNG image")),
            None => self.errors.push(format!("{who}: texture not found, put it in {}", places[1])),
        }
        path
    }

    /// Everything of the `pack/` folder.
    fn extra(&mut self) {
        let root = self.dir.join("pack");
        let mut stack = vec![root.clone()];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for p in rd.flatten().map(|e| e.path()) {
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                self.total += p.metadata().map(|m| m.len()).unwrap_or(0);
                if self.total > MAX_BYTES {
                    self.errors.push("the pack/ folder is too big (64 MB at most)".into());
                    return;
                }
                let Ok(rel) = p.strip_prefix(&root) else { continue };
                let rel = rel.to_string_lossy().replace('\\', "/");
                match std::fs::read(&p) {
                    Ok(data) => self.raw(&rel, data),
                    Err(e) => self.errors.push(format!("pack/{rel}: {e}")),
                }
            }
        }
    }
}

/// A stable UUID for a name. Two mods may share a namespace, so the seed has the name of the mod too:
/// a client that gets two packs with one uuid asks for it twice and is thrown out.
fn uuid(seed: &str) -> String {
    let a = fnv1_64(seed.as_bytes());
    let b = fnv1_64(format!("{seed}/2").as_bytes());
    format!("{:08x}-{:04x}-5{:03x}-8{:03x}-{:012x}", a >> 32, (a >> 16) & 0xffff, a & 0xfff, b >> 52, b & 0xffff_ffff_ffff)
}

pub(super) fn build(
    dir: &Path,
    name: &str,
    ns: &str,
    items: &[ModItem],
    blocks: &[ModBlock],
    entities: &[ModEntity],
    errors: &mut Vec<String>,
) -> Vec<(String, Vec<u8>)> {
    let mut b = Builder { dir, files: Vec::new(), errors, total: 0 };
    b.extra();

    let mut icons = Map::new();
    let mut lang = String::new();
    for it in items {
        let who = format!("items.{}", it.id);
        if !it.texture.starts_with("minecraft:") {
            let path = b.texture("items", ns, &it.texture, &who);
            icons.insert(atlas(ns, &it.texture), json!({"textures": path}));
        }
        lang += &format!("item.{}={}\nitem.{}.name={}\n", it.id, it.name, it.id, it.name);
        let Some(a) = &it.armor else { continue };
        let Some(t) = &a.texture else { continue };
        let path = b.texture("models/armor", ns, t, &who);
        let (piece, hidden) =
            [("helmet", "helmet"), ("chestplate", "chest"), ("leggings", "leg"), ("boots", "boot")][a.slot];
        let short = it.id.split(':').nth(1).unwrap_or("");
        b.json(
            &format!("attachables/{ns}_{short}.json"),
            json!({"format_version": "1.8.0", "minecraft:attachable": {"description": {
                "identifier": it.id,
                "materials": {"default": "armor", "enchanted": "armor_enchanted"},
                "textures": {"default": path, "enchanted": "textures/misc/enchanted_actor_glint"},
                "geometry": {"default": format!("geometry.humanoid.armor.{piece}")},
                "scripts": {"parent_setup": format!("variable.{hidden}_layer_visible = 0.0;")},
                "render_controllers": ["controller.render.armor"]
            }}}),
        );
    }
    if !icons.is_empty() {
        b.json("textures/item_texture.json", json!({"resource_pack_name": ns, "texture_name": "atlas.items", "texture_data": icons}));
    }

    let mut terrain = Map::new();
    let mut sounds = Map::new();
    sounds.insert("format_version".into(), json!([1, 1, 0]));
    for bl in blocks {
        for (_, t) in bl.textures.iter().filter(|(_, t)| !t.starts_with("minecraft:")) {
            let path = b.texture("blocks", ns, t, &format!("blocks.{}", bl.id));
            terrain.insert(atlas(ns, t), json!({"textures": path}));
        }
        sounds.insert(bl.id.clone(), json!({"sound": bl.sound}));
        lang += &format!("tile.{}.name={}\n", bl.id, bl.name);
    }
    if !terrain.is_empty() {
        b.json(
            "textures/terrain_texture.json",
            json!({"resource_pack_name": ns, "texture_name": "atlas.terrain", "padding": 8, "num_mip_levels": 4, "texture_data": terrain}),
        );
    }
    if !blocks.is_empty() {
        b.json("blocks.json", Value::Object(sounds));
    }

    for e in entities {
        let who = format!("entities.{}", e.id);
        lang += &format!("entity.{}.name={}\n", e.id, e.name);
        let short = e.id.split(':').nth(1).unwrap_or("");
        let file = format!("entity/{short}.entity.json");
        if b.files.iter().any(|f| f.0 == file) {
            continue; // the mod has its own
        }
        let texture = match e.texture.strip_prefix("minecraft:") {
            Some(t) if e.model == "block" => format!("textures/blocks/{t}"),
            Some(t) => format!("textures/entity/{t}"),
            None => b.texture("entity", ns, &e.texture, &who),
        };
        let (geometry, animate) = match e.model.as_str() {
            "humanoid" => {
                b.raw("models/entity/occator_humanoid.geo.json", HUMANOID.as_bytes().to_vec());
                ("geometry.occator.humanoid", json!({"walk": "animation.occator.humanoid.walk", "attack": "animation.occator.humanoid.attack", "look": "animation.occator.look"}))
            }
            "quadruped" => {
                b.raw("models/entity/occator_quadruped.geo.json", QUADRUPED.as_bytes().to_vec());
                ("geometry.occator.quadruped", json!({"walk": "animation.occator.quadruped.walk", "look": "animation.occator.look"}))
            }
            "block" => {
                b.json("models/entity/occator_block.geo.json", cube());
                let name = format!("animation.{ns}.{short}.spin");
                if let Some(seconds) = e.spin {
                    let turn = format!("math.mod(query.life_time, {seconds}) * {}", 360.0 / seconds);
                    let spin = json!({"loop": true, "bones": {"block": {"rotation": [0, turn, 0]}}});
                    let mut one = Map::new();
                    one.insert(name.clone(), spin);
                    b.json(&format!("animations/{ns}_{short}.animation.json"), json!({"format_version": "1.8.0", "animations": one}));
                }
                ("geometry.occator.block", if e.spin.is_some() { json!({"spin": name}) } else { json!({}) })
            }
            custom => (custom, json!({"look": "animation.occator.look"})),
        };
        if !geometry.starts_with("geometry.") {
            b.errors.push(format!("{who}: \"model\" must be humanoid, quadruped, block or a geometry of the pack/models folder (geometry.name)"));
        }
        b.json("animations/occator.animation.json", animations());
        let names: Vec<String> = animate.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default();
        let scripts = json!({"animate": names});
        b.json(
            "render_controllers/occator.render_controllers.json",
            json!({"format_version": "1.8.0", "render_controllers": {"controller.render.occator": {
                "geometry": "Geometry.default", "materials": [{"*": "Material.default"}], "textures": ["Texture.default"]}}}),
        );
        b.json(
            &file,
            json!({"format_version": "1.10.0", "minecraft:client_entity": {"description": {
                "identifier": e.id,
                "materials": {"default": "entity_alphatest"},
                "textures": {"default": texture},
                "geometry": {"default": geometry},
                "animations": animate,
                "scripts": scripts,
                "render_controllers": ["controller.render.occator"]
            }}}),
        );
    }

    // the same names in every language: the client falls back to en_US
    b.raw("texts/en_US.lang", lang.clone().into_bytes());
    b.raw("texts/pt_BR.lang", lang.into_bytes());
    b.raw("texts/languages.json", br#"["en_US", "pt_BR"]"#.to_vec());

    // the version follows the contents, so players download the pack again only when it changes
    b.files.sort_by(|x, y| x.0.cmp(&y.0));
    let mut all = Vec::new();
    for (path, data) in &b.files {
        all.extend_from_slice(path.as_bytes());
        all.extend_from_slice(&fnv1_64(data).to_le_bytes());
    }
    let h = fnv1_64(&all);
    let version = json!([1, (h >> 16) & 0xffff, h & 0xffff]);
    b.json(
        "manifest.json",
        json!({"format_version": 2,
            "header": {"name": name, "description": "Occator", "uuid": uuid(&format!("occator/{ns}/{name}")), "version": version, "min_engine_version": [1, 21, 0]},
            "modules": [{"type": "resources", "uuid": uuid(&format!("occator/{ns}/{name}/resources")), "version": version}]}),
    );
    b.files
}
