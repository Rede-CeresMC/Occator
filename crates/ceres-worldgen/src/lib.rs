//! Java Edition world generation in Rust, driven by datapacks (`data/*/worldgen/...`): the
//! noise router and density functions, aquifers, surface rules and multi-noise biomes. Vanilla
//! data and packs such as Terralith, Tectonic, Incendium or Nullscape are read at runtime.
//!
//! Translated from misode's deepslate (TypeScript, MIT License, Copyright (c) 2021 Misode,
//! https://github.com/misode/deepslate); surface conditions deepslate lacks (steep, hole,
//! temperature, bandlands) follow Pumpkin (Rust, GPL-3.0, https://github.com/Pumpkin-MC/Pumpkin).

pub mod math;
pub mod nbt;
pub mod random;
pub mod noise;
pub mod interval;
pub mod density;
pub mod registry;
pub mod settings;
pub mod aquifer;
pub mod surface;
pub mod climate;
pub mod carver;
pub mod chunk;
pub mod block;
pub mod feature;
pub mod pipeline;

pub use block::{BlockState, Palette};

pub use chunk::{Dimension, ProtoChunk};
pub use density::Eval;
pub use registry::Registry;
