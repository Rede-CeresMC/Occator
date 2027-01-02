//! What players wear: reading their skin, changing it, and dressing it with models (hats, wings)
//! that become part of the skin itself: nothing in the helmet slot, nothing in front of the eyes.

use crate::{EntityBuilder, Player, Value, call, json, try_call};

const CANVAS: u32 = 128;

/// A picture: RGBA, four bytes a pixel, line by line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Image {
    /// All transparent.
    pub fn new(width: u32, height: u32) -> Image {
        Image { width, height, pixels: vec![0; (width * height * 4) as usize] }
    }

    /// A PNG of the plugin's folder.
    pub fn read_png(file: &str) -> Result<Image, String> {
        let v = try_call(json!({"op": "file.png", "file": file}))?;
        Ok(Image::from_json(&v))
    }

    fn from_json(v: &Value) -> Image {
        let size = |k: &str| v[k].as_u64().unwrap_or(0) as u32;
        Image { width: size("width"), height: size("height"), pixels: from_base64(v["pixels"].as_str().unwrap_or_default()) }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if x >= self.width || y >= self.height {
            return [0; 4];
        }
        let i = ((y * self.width + x) * 4) as usize;
        self.pixels.get(i..i + 4).map_or([0; 4], |p| [p[0], p[1], p[2], p[3]])
    }

    pub fn set_pixel(&mut self, x: u32, y: u32, color: [u8; 4]) {
        if x < self.width && y < self.height {
            let i = ((y * self.width + x) * 4) as usize;
            self.pixels[i..i + 4].copy_from_slice(&color);
        }
    }

    /// Another size; when smaller, each pixel is the average of the ones it covers.
    pub fn resized(&self, width: u32, height: u32) -> Image {
        if (width, height) == (self.width, self.height) {
            return self.clone();
        }
        let mut out = Image::new(width, height);
        for y in 0..height {
            for x in 0..width {
                let (x0, y0) = (x * self.width / width, y * self.height / height);
                let (x1, y1) = (((x + 1) * self.width / width).max(x0 + 1), ((y + 1) * self.height / height).max(y0 + 1));
                let (mut sum, mut alpha, mut n) = ([0u32; 3], 0u32, 0u32);
                for (sx, sy) in (y0..y1).flat_map(|sy| (x0..x1).map(move |sx| (sx, sy))) {
                    let p = self.pixel(sx, sy);
                    for c in 0..3 {
                        sum[c] += p[c] as u32 * p[3] as u32;
                    }
                    alpha += p[3] as u32;
                    n += 1;
                }
                if alpha > 0 {
                    out.set_pixel(x, y, [(sum[0] / alpha) as u8, (sum[1] / alpha) as u8, (sum[2] / alpha) as u8, (alpha / n) as u8]);
                }
            }
        }
        out
    }

    /// Paints a box with one color.
    pub fn fill(&mut self, corner: [u32; 2], size: [u32; 2], color: [u8; 4]) {
        let (x0, x1) = (corner[0].min(self.width), corner[0].saturating_add(size[0]).min(self.width));
        let row = color.repeat((x1 - x0) as usize);
        for y in corner[1]..corner[1].saturating_add(size[1]).min(self.height) {
            let i = ((y * self.width + x0) * 4) as usize;
            self.pixels[i..i + row.len()].copy_from_slice(&row);
        }
    }

    /// Copies a box of another picture to `at`, over what is there. What falls outside of the other
    /// one comes transparent.
    pub fn copy(&mut self, from: &Image, corner: [u32; 2], size: [u32; 2], at: [u32; 2]) {
        // whole lines at a time: a plugin pays for each step it takes
        let w = size[0].min(self.width.saturating_sub(at[0]));
        let inside = w.min(from.width.saturating_sub(corner[0]));
        for y in 0..size[1].min(self.height.saturating_sub(at[1])) {
            let to = (((at[1] + y) * self.width + at[0].min(self.width)) * 4) as usize;
            let (to, rest) = self.pixels[to..to + w as usize * 4].split_at_mut(inside as usize * 4);
            let i = (((corner[1] + y) * from.width + corner[0]) * 4) as usize;
            match from.pixels.get(i..i + to.len()).filter(|_| corner[1] + y < from.height) {
                Some(line) => to.copy_from_slice(line),
                None => to.fill(0),
            }
            rest.fill(0);
        }
    }
}

/// Something to wear: a Bedrock model (`minecraft:geometry`) and its texture. Its loose bones follow
/// the head; the ones with a bone of the body as parent ("body", "rightArm"...) follow that one.
#[derive(Clone, Debug)]
pub struct WearModel {
    pub name: String,
    pub geometry: Value,
    pub texture: Image,
}

impl WearModel {
    /// Both files are of the plugin's folder.
    pub fn read(name: &str, geometry: &str, png: &str) -> Result<WearModel, String> {
        let model = crate::Storage::read_json(geometry);
        if model["minecraft:geometry"][0]["bones"].as_array().is_none() {
            return Err(format!("{geometry}: not a model"));
        }
        Ok(WearModel { name: name.into(), geometry: model, texture: Image::read_png(png)? })
    }
}

/// A skin: 64x64 (or 64x32, 128x128) with its geometry, and a 64x32 cape.
#[derive(Clone, Debug, Default)]
pub struct Skin {
    pub image: Image,
    /// RGBA of 64x32, or nothing
    pub cape: Option<Image>,
    /// "geometry.humanoid.custom", "geometry.humanoid.customSlim" or one of `geometry`
    pub geometry_name: String,
    /// the model file, or empty for the ones of the game
    pub geometry: String,
    /// thin arms
    pub slim: bool,
    /// made in the character creator: its picture only fits its own geometry
    pub persona: bool,
}

impl Skin {
    /// A skin picture with the body of the game.
    pub fn classic(image: Image, slim: bool) -> Skin {
        let name = if slim { "geometry.humanoid.customSlim" } else { "geometry.humanoid.custom" };
        Skin { image, slim, geometry_name: name.into(), ..Default::default() }
    }

    fn from_json(v: &Value) -> Skin {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
        let cape = from_base64(&text("cape"));
        let geometry = text("geometry_json");
        let name = text("geometry_name");
        let thin = |g: &str| {
            let g: Value = crate::serde_json::from_str(g).unwrap_or_default();
            let arm = g["minecraft:geometry"][0]["bones"].as_array().into_iter().flatten().find(|b| b["name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case("rightArm")));
            arm.and_then(|b| b["cubes"][0]["size"][0].as_f64()).is_some_and(|w| w <= 3.0)
        };
        Skin {
            image: Image::from_json(v),
            cape: (cape.len() == 64 * 32 * 4).then_some(Image { width: 64, height: 32, pixels: cape }),
            slim: v["slim"] == true || name.to_ascii_lowercase().contains("slim") || thin(&geometry),
            geometry: if geometry == "{}" { String::new() } else { geometry },
            geometry_name: name,
            persona: v["persona"] == true,
        }
    }

    pub(crate) fn json(&self) -> Value {
        let mut v = json!({
            "width": self.image.width, "height": self.image.height, "pixels": to_base64(&self.image.pixels),
            "cape": self.cape.as_ref().map(|c| to_base64(&c.pixels)).unwrap_or_default(), "slim": self.slim,
        });
        if !self.geometry_name.is_empty() {
            v["geometry_name"] = json!(self.geometry_name);
        }
        if !self.geometry.is_empty() {
            v["geometry_json"] = json!(self.geometry);
        }
        v
    }

    /// The same body with more bones, drawn from a 128x128 `picture` that leaves its first quarter to the skin.
    /// The bones keep their names, so an animation of a pack moves the body and them together. `reach`: blocks
    /// around it the animation goes to (the game stops animating what it thinks is off the screen).
    /// None for a skin of the character creator: its picture only fits its own geometry.
    pub fn with_bones(&self, name: &str, picture: Option<&Image>, bones: &[Value], reach: f64) -> Option<Skin> {
        if self.persona {
            return None;
        }
        let mut canvas = picture.cloned().unwrap_or_else(|| Image::new(CANVAS, CANVAS)).resized(CANVAS, CANVAS);
        let old = self.image.height * 2 == self.image.width;
        let body = self.image.resized(64, if old { 32 } else { 64 });
        canvas.copy(&body, [0, 0], [64, body.height], [0, 0]);
        let mut all = body_bones(self.slim, old);
        all.extend_from_slice(bones);
        let name = format!("geometry.{name}{}{}", if self.slim { ".slim" } else { "" }, if old { ".old" } else { "" });
        let geometry = json!({"format_version": "1.12.0", "minecraft:geometry": [{
            "description": {"identifier": name, "texture_width": CANVAS, "texture_height": CANVAS,
                "visible_bounds_width": reach * 2.0, "visible_bounds_height": reach * 2.0, "visible_bounds_offset": [0.0, reach * 0.75, 0.0]},
            "bones": all,
        }]});
        Some(Skin { image: canvas, cape: None, geometry_name: name, geometry: geometry.to_string(), slim: self.slim, persona: false })
    }

    /// The same skin wearing these models. The picture becomes 128x128: the skin in one quarter and
    /// the textures of the models in the others (moved piece by piece when they do not fit whole).
    /// Err: they do not fit together.
    ///
    /// A bone "wing_left" of a model is called "c_wing_left" in the skin: an animation of a pack finds it by
    /// that name (played by the player entity of the pack, or with [`Player::animate_loop`]).
    pub fn wearing(&self, models: &[WearModel]) -> Result<Skin, String> {
        if models.is_empty() {
            return Ok(self.clone());
        }
        let quarters = [[0u32, 0u32], [64, 0], [0, 64], [64, 64]];
        let mut parts: Vec<Part> = models.iter().map(Part::new).collect::<Result<_, _>>()?;
        parts.sort_by_key(|p| p.size[0] > 64 || p.size[1] > 64);
        let mut canvas = Image::new(CANVAS, CANVAS);
        let mut skin_at = [0, 0];
        let one_big = parts.len() == 1 && (parts[0].size[0] > 64 || parts[0].size[1] > 64);
        let gap = quarters.into_iter().find(|q| !parts[0].uses(*q));
        if one_big && gap.is_some() {
            // drawn as it is, with the skin in the quarter it leaves alone
            skin_at = gap.unwrap_or_default();
            let size = parts[0].size;
            canvas.copy(&parts[0].texture, [0, 0], size, [0, 0]);
        } else {
            let mut free: Vec<[u32; 2]> = quarters[1..].to_vec();
            let mut packer: Option<Packer> = None;
            for part in &mut parts {
                if part.size[0] <= 64 && part.size[1] <= 64 && !free.is_empty() && packer.is_none() {
                    let at = free.remove(0);
                    canvas.copy(&part.texture, [0, 0], part.size, at);
                    part.move_all(at);
                } else {
                    let packer = packer.get_or_insert_with(|| Packer::new(&free));
                    part.repack(&mut canvas, packer)?;
                }
            }
        }
        let body = if self.persona { Image::new(64, 64) } else { self.image.resized(64, if self.image.height * 2 == self.image.width { 32 } else { 64 }) };
        canvas.copy(&body, [0, 0], [64, body.height], skin_at);

        let old = body.height == 32;
        let mut bones = body_bones(self.slim, old);
        for b in &mut bones {
            for c in b["cubes"].as_array_mut().into_iter().flatten() {
                move_uv(c, skin_at[0] as f64, skin_at[1] as f64);
            }
        }
        let known: Vec<String> = bones.iter().map(|b| b["name"].as_str().unwrap_or_default().to_string()).collect();
        let mut taken: Vec<String> = Vec::new();
        for (i, part) in parts.into_iter().enumerate() {
            let own: Vec<String> = part.bones.iter().filter_map(|b| b["name"].as_str().map(String::from)).collect();
            // the same bone in two models: the second one gets a number
            let names: Vec<String> = own.iter().map(|n| if taken.contains(n) { format!("c_{n}_{i}") } else { format!("c_{n}") }).collect();
            let named = |n: &str| own.iter().position(|o| o == n).map(|at| names[at].clone());
            for mut b in part.bones {
                let Some(name) = b["name"].as_str().map(String::from) else { continue };
                b["name"] = json!(named(&name));
                let parent = b["parent"].as_str().unwrap_or_default().to_string();
                b["parent"] = json!(if let Some(p) = named(&parent) {
                    p
                } else if known.contains(&parent) {
                    parent
                } else {
                    "head".to_string()
                });
                if let Some(o) = b.as_object_mut() {
                    o.remove("binding");
                }
                bones.push(b);
            }
            taken.extend(own);
        }
        // the client remembers geometries by name: one name for each combination
        let mut names: Vec<String> = models.iter().map(|m| m.name.replace([':', ' ', '.'], "_")).collect();
        names.sort();
        let name = format!("geometry.wear.{}{}{}{}", names.join("."), if self.slim { ".slim" } else { "" }, if old { ".old" } else { "" }, if skin_at == [0, 0] { "" } else { ".moved" });
        let geometry = json!({"format_version": "1.12.0", "minecraft:geometry": [{
            "description": {"identifier": name, "texture_width": CANVAS, "texture_height": CANVAS,
                "visible_bounds_width": 3, "visible_bounds_height": 4.5, "visible_bounds_offset": [0, 1.75, 0]},
            "bones": bones,
        }]});
        Ok(Skin { image: canvas, cape: self.cape.clone(), geometry_name: name, geometry: geometry.to_string(), slim: self.slim, persona: false })
    }
}

struct Part {
    bones: Vec<Value>,
    texture: Image,
    size: [u32; 2],
}

impl Part {
    fn new(m: &WearModel) -> Result<Part, String> {
        let g = &m.geometry["minecraft:geometry"][0];
        let bones = g["bones"].as_array().cloned().ok_or_else(|| format!("{}: not a model", m.name))?;
        let side = |k: &str, own: u32| g["description"][k].as_f64().map(|v| v as u32).filter(|v| *v > 0).unwrap_or(own);
        let size = [side("texture_width", m.texture.width), side("texture_height", m.texture.height)];
        if size.iter().any(|s| *s > CANVAS || *s == 0) {
            return Err(format!("{}: a texture of {}x{} is too big to wear", m.name, size[0], size[1]));
        }
        Ok(Part { bones, texture: m.texture.resized(size[0], size[1]), size })
    }

    fn cubes(&self) -> impl Iterator<Item = &Value> {
        self.bones.iter().flat_map(|b| b["cubes"].as_array().into_iter().flatten())
    }

    fn uses(&self, q: [u32; 2]) -> bool {
        let (x, y) = (q[0] as f64, q[1] as f64);
        self.cubes().flat_map(uv_boxes).any(|b| b[0] < x + 64.0 && b[1] < y + 64.0 && b[2] > x && b[3] > y)
    }

    fn move_all(&mut self, by: [u32; 2]) {
        for c in self.bones.iter_mut().flat_map(|b| b["cubes"].as_array_mut().into_iter().flatten()) {
            move_uv(c, by[0] as f64, by[1] as f64);
        }
    }

    /// Moves the texture of each cube to a free place.
    fn repack(&mut self, canvas: &mut Image, packer: &mut Packer) -> Result<(), String> {
        let mut placed: Vec<([u32; 4], [u32; 2])> = Vec::new();
        for c in self.bones.iter_mut().flat_map(|b| b["cubes"].as_array_mut().into_iter().flatten()) {
            let Some(all) = uv_boxes(c).into_iter().reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]) else { continue };
            let (x, y) = (all[0].max(0.0).floor() as u32, all[1].max(0.0).floor() as u32);
            let (x1, y1) = ((all[2].ceil().max(0.0) as u32).min(self.size[0]), (all[3].ceil().max(0.0) as u32).min(self.size[1]));
            if x1 <= x || y1 <= y {
                continue;
            }
            let key = [x, y, x1 - x, y1 - y];
            let at = match placed.iter().find(|p| p.0 == key) {
                Some(p) => p.1,
                None => {
                    let at = packer.place(key[2], key[3]).ok_or("these models do not fit together in one skin")?;
                    canvas.copy(&self.texture, [x, y], [key[2], key[3]], at);
                    placed.push((key, at));
                    at
                }
            };
            move_uv(c, at[0] as f64 - x as f64, at[1] as f64 - y as f64);
        }
        Ok(())
    }
}

/// Rows of boxes in the free quarters.
struct Packer(Vec<([u32; 4], [u32; 3])>);

impl Packer {
    fn new(free: &[[u32; 2]]) -> Packer {
        let mut spaces: Vec<([u32; 4], [u32; 3])> = Vec::new();
        for q in free {
            // two quarters side by side are one wide space
            match spaces.iter_mut().find(|s| s.0[1] == q[1] && s.0[0] + s.0[2] == q[0]) {
                Some(s) => s.0[2] += 64,
                None => spaces.push(([q[0], q[1], 64, 64], [0; 3])),
            }
        }
        Packer(spaces)
    }

    fn place(&mut self, w: u32, h: u32) -> Option<[u32; 2]> {
        for ([x, y, width, height], [along, row, tall]) in &mut self.0 {
            if w > *width || h > *height {
                continue;
            }
            if *along + w > *width {
                (*row, *along, *tall) = (*row + *tall, 0, 0);
            }
            if *row + h > *height {
                continue;
            }
            let at = [*x + *along, *y + *row];
            *along += w;
            *tall = (*tall).max(h);
            return Some(at);
        }
        None
    }
}

/// [left, top, right, bottom] of the texture a cube uses.
fn uv_boxes(cube: &Value) -> Vec<[f64; 4]> {
    let n = |v: &Value| v.as_f64().unwrap_or(0.0);
    match &cube["uv"] {
        Value::Array(uv) if uv.len() == 2 => {
            let [dx, dy, dz] = [0, 1, 2].map(|i| n(&cube["size"][i]).floor());
            let (x, y) = (n(&uv[0]), n(&uv[1]));
            vec![[x, y, x + 2.0 * (dx + dz), y + dy + dz]]
        }
        Value::Object(faces) => faces
            .values()
            .filter(|f| f["uv"].is_array())
            .map(|f| {
                let (x, y, w, h) = (n(&f["uv"][0]), n(&f["uv"][1]), n(&f["uv_size"][0]), n(&f["uv_size"][1]));
                [x + w.min(0.0), y + h.min(0.0), x + w.max(0.0), y + h.max(0.0)]
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn move_uv(cube: &mut Value, dx: f64, dy: f64) {
    let shift = |uv: &mut Value| {
        for (i, d) in [dx, dy].into_iter().enumerate() {
            uv[i] = json!(uv[i].as_f64().unwrap_or(0.0) + d);
        }
    };
    match cube.get_mut("uv") {
        Some(uv @ Value::Array(_)) => shift(uv),
        Some(Value::Object(faces)) => faces.values_mut().filter(|f| f["uv"].is_array()).for_each(|f| shift(&mut f["uv"])),
        _ => {}
    }
}

/// The player's body, with the names the animations of the game look for. `old`: a 64x32 skin.
fn body_bones(slim: bool, old: bool) -> Vec<Value> {
    let bone = |name: &str, parent: &str, pivot: [f64; 3], cube: Option<([f64; 3], [i32; 3], [i32; 2], f64)>, mirror: bool| {
        let mut b = json!({"name": name, "pivot": pivot});
        if !parent.is_empty() {
            b["parent"] = json!(parent);
        }
        if let Some((origin, size, uv, inflate)) = cube {
            b["cubes"] = json!([{"origin": origin, "size": size, "uv": uv, "inflate": inflate}]);
        }
        if mirror {
            b["mirror"] = json!(true);
        }
        b
    };
    let (arm, drop) = if slim { (3, 0.5) } else { (4, 0.0) };
    let (rx, lx) = (if slim { -7.0 } else { -8.0 }, 4.0);
    let (shoulder, low) = (22.0 - drop, 12.0 - drop);
    let limb = [arm, 12, 4];
    let (left_arm, left_leg) = if old { ([40, 16], [0, 16]) } else { ([32, 48], [16, 48]) };
    let mut out = vec![
        bone("root", "", [0.0, 0.0, 0.0], None, false),
        bone("waist", "root", [0.0, 12.0, 0.0], None, false),
        bone("body", "waist", [0.0, 24.0, 0.0], Some(([-4.0, 12.0, -2.0], [8, 12, 4], [16, 16], 0.0)), false),
        bone("head", "body", [0.0, 24.0, 0.0], Some(([-4.0, 24.0, -4.0], [8, 8, 8], [0, 0], 0.0)), false),
        bone("hat", "head", [0.0, 24.0, 0.0], Some(([-4.0, 24.0, -4.0], [8, 8, 8], [32, 0], 0.5)), false),
        bone("rightArm", "body", [-5.0, shoulder, 0.0], Some(([rx, low, -2.0], limb, [40, 16], 0.0)), false),
        bone("rightItem", "rightArm", [-6.0, 15.0, 1.0], None, false),
        bone("leftArm", "body", [5.0, shoulder, 0.0], Some(([lx, low, -2.0], limb, left_arm, 0.0)), old),
        bone("leftItem", "leftArm", [6.0, 15.0, 1.0], None, false),
        bone("rightLeg", "root", [-1.9, 12.0, 0.0], Some(([-3.9, 0.0, -2.0], [4, 12, 4], [0, 16], 0.0)), false),
        bone("leftLeg", "root", [1.9, 12.0, 0.0], Some(([-0.1, 0.0, -2.0], [4, 12, 4], left_leg, 0.0)), old),
    ];
    out[6]["locators"] = json!({"lead_hold": [-6, 15, 1]});
    if !old {
        out.extend([
            bone("jacket", "body", [0.0, 24.0, 0.0], Some(([-4.0, 12.0, -2.0], [8, 12, 4], [16, 32], 0.25)), false),
            bone("rightSleeve", "rightArm", [-5.0, shoulder, 0.0], Some(([rx, low, -2.0], limb, [40, 32], 0.25)), false),
            bone("leftSleeve", "leftArm", [5.0, shoulder, 0.0], Some(([lx, low, -2.0], limb, [48, 48], 0.25)), false),
            bone("rightPants", "rightLeg", [-1.9, 12.0, 0.0], Some(([-3.9, 0.0, -2.0], [4, 12, 4], [0, 32], 0.25)), false),
            bone("leftPants", "leftLeg", [1.9, 12.0, 0.0], Some(([-0.1, 0.0, -2.0], [4, 12, 4], [0, 48], 0.25)), false),
        ]);
    }
    out
}

impl Player {
    /// The skin the player came with, whatever they are wearing now.
    pub fn skin(&self) -> Option<Skin> {
        let v = call(json!({"op": "player.skin", "player": self.name}));
        v["pixels"].is_string().then(|| Skin::from_json(&v))
    }

    /// Everybody sees the player with this skin, until they leave or [`Player::reset_skin`].
    ///
    /// ```ignore
    /// let hat = WearModel::read("hat", "models/hat.geo.json", "models/hat.png")?;
    /// player.set_skin(&player.skin().unwrap().wearing(&[hat])?)?;
    /// ```
    pub fn set_skin(&self, skin: &Skin) -> Result<(), String> {
        try_call(json!({"op": "player.set_skin", "player": self.name, "skin": skin.json()})).map(|_| ())
    }

    /// Back to their own skin.
    pub fn reset_skin(&self) {
        call(json!({"op": "player.set_skin", "player": self.name}));
    }
}

impl crate::Entity {
    /// A person with this skin.
    pub fn person_skin(skin: &Skin) -> EntityBuilder {
        EntityBuilder(json!({"look": "person", "skin": skin.json()}))
    }
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Two digits at a time: a plugin pays for each step it takes, and a picture has 65536 bytes.
static PAIRS: [[u8; 2]; 4096] = {
    let mut t = [[0; 2]; 4096];
    let mut i = 0;
    while i < 4096 {
        t[i] = [DIGITS[i >> 6], DIGITS[i & 63]];
        i += 1;
    }
    t
};

pub(crate) fn to_base64(data: &[u8]) -> String {
    let mut out = vec![b'='; data.len().div_ceil(3) * 4];
    let digit = |n: u32, shift: u32| DIGITS[(n >> shift) as usize & 63];
    let whole = data.chunks_exact(3);
    let rest = whole.remainder();
    for (c, to) in whole.zip(out.chunks_exact_mut(4)) {
        let n = (c[0] as usize) << 16 | (c[1] as usize) << 8 | c[2] as usize;
        let ([a, b], [c, d]) = (PAIRS[n >> 12 & 4095], PAIRS[n & 4095]);
        to.copy_from_slice(&[a, b, c, d]);
    }
    if let Some(first) = rest.first() {
        let n = (*first as u32) << 16 | (*rest.get(1).unwrap_or(&0) as u32) << 8;
        let at = data.len() / 3 * 4;
        (out[at], out[at + 1]) = (digit(n, 18), digit(n, 12));
        if rest.len() == 2 { out[at + 2] = digit(n, 6) }
    }
    String::from_utf8(out).unwrap_or_default()
}

pub(crate) fn from_base64(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut n, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => break,
        };
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boxes_are_painted_and_copied_inside_the_picture() {
        let (red, none) = ([255, 0, 0, 255], [0; 4]);
        let mut a = Image::new(4, 4);
        a.fill([2, 3], [9, 9], red);
        assert_eq!((a.pixel(2, 3), a.pixel(3, 3), a.pixel(1, 3), a.pixel(2, 2)), (red, red, none, none));
        a.fill([7, 0], [2, 2], red);
        let mut b = Image::new(3, 3);
        b.fill([0, 0], [3, 3], [1; 4]);
        b.copy(&a, [3, 3], [2, 2], [0, 0]);
        // outside of the other picture there is nothing to copy
        assert_eq!((b.pixel(0, 0), b.pixel(1, 0), b.pixel(0, 1), b.pixel(2, 0)), (red, none, none, [1; 4]));
        b.copy(&a, [2, 3], [2, 1], [2, 2]);
        assert_eq!((b.pixel(2, 2), b.pixel(1, 2)), (red, [1; 4]));
        for n in 0..5usize {
            let data: Vec<u8> = (0..n as u8).map(|i| i * 77 + 3).collect();
            assert_eq!(from_base64(&to_base64(&data)), data);
            assert_eq!(to_base64(&data).len(), n.div_ceil(3) * 4);
        }
        assert_eq!(to_base64(b"Oi"), "T2k=");
    }

    fn model(name: &str, size: u32, uv: [u32; 2], cube: [u32; 3], parent: &str) -> WearModel {
        let mut texture = Image::new(size, size);
        for y in 0..size {
            for x in 0..size {
                texture.set_pixel(x, y, [x as u8, y as u8, 99, 255]);
            }
        }
        let geometry = json!({"minecraft:geometry": [{"description": {"texture_width": size, "texture_height": size},
            "bones": [{"name": "a", "parent": parent, "cubes": [{"origin": [0, 0, 0], "size": cube, "uv": uv}]}]}]});
        WearModel { name: name.into(), geometry, texture }
    }

    fn skin() -> Skin {
        let mut image = Image::new(64, 64);
        image.pixels.fill(200);
        Skin::classic(image, false)
    }

    /// The first texel of the worn cube, wherever it went.
    fn seen(s: &Skin, bone: &str) -> [u8; 4] {
        let g: Value = crate::serde_json::from_str(&s.geometry).unwrap();
        let b = g["minecraft:geometry"][0]["bones"].as_array().unwrap().iter().find(|b| b["name"] == bone).unwrap().clone();
        let uv = &b["cubes"][0]["uv"];
        s.image.pixel(uv[0].as_f64().unwrap() as u32, uv[1].as_f64().unwrap() as u32)
    }

    #[test]
    fn base64_goes_and_comes_back() {
        for n in 0..20u8 {
            let data: Vec<u8> = (0..n).map(|i| i.wrapping_mul(37)).collect();
            assert_eq!(from_base64(&to_base64(&data)), data);
        }
        assert_eq!(to_base64(b"ab"), "YWI=");
    }

    #[test]
    fn small_big_and_many_models_fit() {
        let hat = model("hat", 64, [8, 4], [4, 4, 4], "");
        let s = skin().wearing(std::slice::from_ref(&hat)).unwrap();
        assert_eq!((s.image.width, seen(&s, "c_a"), seen(&s, "head")), (128, [8, 4, 99, 255], [200; 4]));
        // fills a corner of a big texture: the skin takes another quarter
        let wings = model("wings", 128, [2, 3], [10, 10, 1], "body");
        let s = skin().wearing(std::slice::from_ref(&wings)).unwrap();
        assert_eq!((seen(&s, "c_a"), seen(&s, "head")), ([2, 3, 99, 255], [200; 4]));
        let s = skin().wearing(&[wings, hat]).unwrap();
        assert_eq!((seen(&s, "c_a"), seen(&s, "c_a_1"), seen(&s, "head")), ([8, 4, 99, 255], [2, 3, 99, 255], [200; 4]));
        assert!(s.geometry.contains(r#""parent":"body""#) && s.geometry_name.starts_with("geometry.wear.hat.wings"));
        let huge = model("huge", 128, [0, 0], [60, 60, 4], "");
        assert!(skin().wearing(&[huge.clone(), model("x", 128, [0, 0], [64, 64, 0], "")]).is_err());
    }
}
