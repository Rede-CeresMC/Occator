//! What an arena is: read from `plugin_data/BedWars/arenas.json` (see the README of this plugin).

use ceres_plugin::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Mode {
    Solo,
    Duos,
    Squads,
}

impl Mode {
    pub const ALL: [Mode; 3] = [Mode::Solo, Mode::Duos, Mode::Squads];

    pub fn parse(s: &str) -> Option<Mode> {
        match s.to_lowercase().as_str() {
            "solo" => Some(Mode::Solo),
            "dupla" | "duplas" | "duos" => Some(Mode::Duos),
            "squad" | "squads" | "quarteto" => Some(Mode::Squads),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Mode::Solo => "Solo",
            Mode::Duos => "Duplas",
            Mode::Squads => "Squad",
        }
    }
    pub fn team_size(self) -> usize {
        match self {
            Mode::Solo => 1,
            Mode::Duos => 2,
            Mode::Squads => 4,
        }
    }
}

/// A colour a team may have: key of the file, name, chat code, dye.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub key: &'static str,
    pub name: &'static str,
    pub code: &'static str,
    pub rgb: u32,
}

pub const COLORS: [Color; 16] = [
    Color { key: "red", name: "Vermelho", code: "§c", rgb: 0xB02E26 },
    Color { key: "blue", name: "Azul", code: "§9", rgb: 0x3C44AA },
    Color { key: "green", name: "Verde", code: "§2", rgb: 0x5E7C16 },
    Color { key: "yellow", name: "Amarelo", code: "§e", rgb: 0xFED83D },
    Color { key: "cyan", name: "Ciano", code: "§3", rgb: 0x169C9C },
    Color { key: "white", name: "Branco", code: "§f", rgb: 0xF9FFFE },
    Color { key: "pink", name: "Rosa", code: "§d", rgb: 0xF38BAA },
    Color { key: "gray", name: "Cinza", code: "§8", rgb: 0x474F52 },
    Color { key: "orange", name: "Laranja", code: "§6", rgb: 0xF9801D },
    Color { key: "magenta", name: "Magenta", code: "§d", rgb: 0xC74EBD },
    Color { key: "light_blue", name: "Azul Claro", code: "§b", rgb: 0x3AB3DA },
    Color { key: "lime", name: "Verde Claro", code: "§a", rgb: 0x80C71F },
    Color { key: "light_gray", name: "Cinza Claro", code: "§7", rgb: 0x9D9D97 },
    Color { key: "purple", name: "Roxo", code: "§5", rgb: 0x8932B8 },
    Color { key: "brown", name: "Marrom", code: "§6", rgb: 0x835432 },
    // (black letters cannot be read in the chat)
    Color { key: "black", name: "Preto", code: "§8", rgb: 0x1D1D21 },
];

impl Color {
    pub fn parse(key: &str) -> Color {
        COLORS.into_iter().find(|c| c.key == key).unwrap_or(COLORS[5])
    }
    /// The number of the dye, as the game counts them (white is 0, black is 15).
    pub fn dye_number(&self) -> usize {
        const DYES: [&str; 16] =
            ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black"];
        DYES.iter().position(|d| *d == self.key).unwrap_or(14)
    }
    /// e.g. "minecraft:red_wool"
    pub fn block(&self, kind: &str) -> String {
        format!("minecraft:{}_{kind}", self.key)
    }
}

/// A place and where to look.
#[derive(Debug, Clone, Copy, Default)]
pub struct Spot {
    pub pos: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
}

impl Spot {
    fn read(v: &Value) -> Option<Spot> {
        let n = |i: usize| v[i].as_f64();
        Some(Spot { pos: [n(0)?, n(1)?, n(2)?], yaw: n(3).unwrap_or(0.0) as f32, pitch: n(4).unwrap_or(0.0) as f32 })
    }
}

#[derive(Debug, Clone)]
pub struct TeamSpec {
    pub color: Color,
    pub spawn: Spot,
    pub respawn: Spot,
    pub bed: [i32; 3],
    pub cages: Vec<Spot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Iron,
    Gold,
    Diamond,
    Emerald,
}

impl Resource {
    pub const ALL: [Resource; 4] = [Resource::Iron, Resource::Gold, Resource::Diamond, Resource::Emerald];

    fn parse(s: &str) -> Option<Resource> {
        Some(match s {
            "iron" => Resource::Iron,
            "gold" => Resource::Gold,
            "diamond" => Resource::Diamond,
            "emerald" => Resource::Emerald,
            _ => return None,
        })
    }
    pub fn item(self) -> &'static str {
        match self {
            Resource::Iron => "minecraft:iron_ingot",
            Resource::Gold => "minecraft:gold_ingot",
            Resource::Diamond => "minecraft:diamond",
            Resource::Emerald => "minecraft:emerald",
        }
    }
    pub fn color(self) -> &'static str {
        ["§f", "§6", "§b", "§a"][self as usize]
    }
    pub fn name(self, n: u32) -> &'static str {
        match (self, n) {
            (Resource::Iron, 1) => "Ferro",
            (Resource::Iron, _) => "Ferros",
            (Resource::Gold, 1) => "Ouro",
            (Resource::Gold, _) => "Ouros",
            (Resource::Diamond, 1) => "Diamante",
            (Resource::Diamond, _) => "Diamantes",
            (Resource::Emerald, 1) => "Esmeralda",
            (Resource::Emerald, _) => "Esmeraldas",
        }
    }
}

#[derive(Debug, Clone)]
pub struct GeneratorSpec {
    pub kind: Resource,
    /// team that owns it (iron and gold)
    pub team: Option<usize>,
    pub pos: [f64; 3],
}

#[derive(Debug, Clone)]
pub struct Arena {
    pub name: String,
    pub mode: Mode,
    /// folder in worlds/
    pub world: String,
    pub teams: Vec<TeamSpec>,
    pub generators: Vec<GeneratorSpec>,
    /// (upgrades shop?, where)
    pub shops: Vec<(bool, Spot)>,
    /// chests that say how to put things in them
    pub chests: Vec<[i32; 3]>,
    pub build_max_y: i32,
    pub center: [f64; 2],
    pub radius: f64,
    pub void_y: f64,
}

impl Arena {
    pub fn max_players(&self) -> usize {
        self.teams.len() * self.mode.team_size()
    }

    pub fn read(v: &Value) -> Result<Arena, String> {
        let name = v["name"].as_str().ok_or("arena sem nome")?.to_string();
        let err = |what: &str| format!("arena {name}: {what}");
        let mode = v["mode"].as_str().and_then(Mode::parse).ok_or_else(|| err("modo desconhecido"))?;
        let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
        let mut teams = Vec::new();
        for t in list("teams") {
            let spawn = Spot::read(&t["spawn"]).ok_or_else(|| err("time sem spawn"))?;
            let bed = Spot::read(&t["bed"]).ok_or_else(|| err("time sem cama"))?.pos;
            teams.push(TeamSpec {
                color: Color::parse(t["color"].as_str().unwrap_or_default()),
                spawn,
                respawn: Spot::read(&t["respawn"]).unwrap_or(spawn),
                bed: bed.map(|c| c.floor() as i32),
                cages: t["cages"].as_array().into_iter().flatten().filter_map(Spot::read).collect(),
            });
        }
        if teams.len() < 2 {
            return Err(err("precisa de pelo menos 2 times"));
        }
        let mut generators = Vec::new();
        for g in list("generators") {
            let kind = g["type"].as_str().and_then(Resource::parse).ok_or_else(|| err("gerador desconhecido"))?;
            let pos = Spot::read(&g["pos"]).ok_or_else(|| err("gerador sem posição"))?.pos;
            let team = g["team"].as_str().and_then(|k| teams.iter().position(|t| t.color.key == k)).or_else(|| {
                // iron and gold without a team belong to the nearest one
                matches!(kind, Resource::Iron | Resource::Gold).then(|| nearest(&teams, pos))
            });
            generators.push(GeneratorSpec { kind, team, pos });
        }
        let shops = list("shops").iter().filter_map(|s| Some((s["kind"] == "upgrade", Spot::read(&s["pos"])?))).collect();
        let chests = list("chests").iter().filter_map(Spot::read).map(|s| cell(s.pos)).collect();
        let n = teams.len() as f64;
        let mid = |axis: usize| teams.iter().map(|t| t.spawn.pos[axis]).sum::<f64>() / n;
        let lowest = generators.iter().map(|g| g.pos[1]).chain(teams.iter().map(|t| t.spawn.pos[1])).fold(f64::MAX, f64::min);
        let num = |k: &str, d: f64| v[k].as_f64().unwrap_or(d);
        Ok(Arena {
            mode,
            world: v["world"].as_str().ok_or_else(|| err("sem mundo"))?.to_string(),
            build_max_y: num("build_max_y", lowest + 40.0) as i32,
            center: [v["center"][0].as_f64().unwrap_or(mid(0)), v["center"][1].as_f64().unwrap_or(mid(2))],
            radius: num("radius", 150.0),
            void_y: num("void_y", lowest - 40.0),
            teams,
            generators,
            shops,
            chests,
            name,
        })
    }
}

fn nearest(teams: &[TeamSpec], pos: [f64; 3]) -> usize {
    let d = |t: &TeamSpec| dist(t.spawn.pos, pos);
    (0..teams.len()).min_by(|a, b| d(&teams[*a]).total_cmp(&d(&teams[*b]))).unwrap_or(0)
}

pub fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

pub fn cell(p: [f64; 3]) -> [i32; 3] {
    p.map(|c| c.floor() as i32)
}
