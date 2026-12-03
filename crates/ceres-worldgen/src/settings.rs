//! `worldgen/noise_settings`: height range, sea level, default blocks, the noise router, the
//! aquifer functions and the surface rule, with the density functions built for one seed.

use crate::block::BlockState;
use crate::climate::Sampler;
use crate::density::{Builder, Df, Graph};
use serde_json::Value;

#[derive(Clone, Copy, Debug)]
pub struct Router {
    pub temperature: Df,
    pub vegetation: Df,
    pub continents: Df,
    pub erosion: Df,
    pub depth: Df,
    pub ridges: Df,
    /// preliminary surface level (where the surface roughly is), used by aquifers and surface rules
    pub surface_level: Df,
    pub final_density: Df,
}

#[derive(Clone, Copy, Debug)]
pub struct AquiferConfig {
    pub barrier: Df,
    pub floodedness: Df,
    pub spread: Df,
    pub lava: Df,
    pub exclusion: Df,
    pub surface_level: Df,
}

pub struct NoiseSettings {
    pub min_y: i32,
    pub height: i32,
    pub sea_level: i32,
    pub default_block: BlockState,
    pub default_fluid: BlockState,
    pub legacy_random: bool,
    pub router: Router,
    pub aquifers: Option<AquiferConfig>,
    pub surface_rule: Value,
}

impl NoiseSettings {
    pub fn from_json(v: &Value, g: &mut Graph, b: &Builder) -> NoiseSettings {
        let r = &v["noise_router"];
        let mut f = |k: &str, alt: &str| -> Df {
            let x = if r[k].is_null() { &r[alt] } else { &r[k] };
            g.build(b, x)
        };
        let router = Router {
            temperature: f("temperature", "temperature"),
            vegetation: f("vegetation", "vegetation"),
            continents: f("continents", "continents"),
            erosion: f("erosion", "erosion"),
            depth: f("depth", "depth"),
            ridges: f("ridges", "ridges"),
            surface_level: f("chunk_surface_level", "preliminary_surface_level"),
            final_density: f("final_density", "final_density"),
        };
        let aquifers = if v["aquifers"].is_object() {
            let a = &v["aquifers"];
            Some(AquiferConfig {
                barrier: g.build(b, &a["barrier"]),
                floodedness: g.build(b, &a["fluid_level_floodedness"]),
                spread: g.build(b, &a["fluid_level_spread"]),
                lava: g.build(b, &a["lava"]),
                exclusion: g.build(b, &a["exclusion"]),
                surface_level: g.build(b, &a["surface_level"]),
            })
        } else {
            None
        };
        // the surface rule may be a reference to the material_rule registry
        let rule = match &v["material_rule"] {
            Value::Null => v["surface_rule"].clone(),
            other => other.clone(),
        };
        NoiseSettings {
            min_y: v["noise"]["min_y"].as_i64().unwrap_or(0) as i32,
            height: v["noise"]["height"].as_i64().unwrap_or(256) as i32,
            sea_level: v["sea_level"].as_i64().unwrap_or(0) as i32,
            default_block: BlockState::from_json(&v["default_block"]),
            default_fluid: BlockState::from_json(&v["default_fluid"]),
            legacy_random: v["legacy_random_source"].as_bool().unwrap_or(false),
            router,
            aquifers,
            surface_rule: rule,
        }
    }

    pub fn sampler(&self) -> Sampler {
        Sampler {
            temperature: self.router.temperature,
            humidity: self.router.vegetation,
            continentalness: self.router.continents,
            erosion: self.router.erosion,
            depth: self.router.depth,
            weirdness: self.router.ridges,
        }
    }
}
