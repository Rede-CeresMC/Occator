//! Smithing table: the client picks a smithing recipe from CraftingData (`CraftRecipe` request
//! action) and takes one item from each of the three slots (template, base, addition). The server
//! checks the slots against the recipe and makes the result itself:
//! - transform (netherite upgrade): the base becomes the recipe's output item and keeps its
//!   damage, name, enchantments and trim;
//! - trim: the base gets `Trim { Material, Pattern }`, pattern from the template, material from the
//!   addition (an armor that already has that exact trim is refused, as vanilla).

use super::*;
use ceres_codec::nbt::Tag;
use ceres_protocol::ItemDesc;
use ceres_world::{Recipe, Smithing};
use durability as dur;

pub(crate) const SMITHING_UI: u8 = 0xf8;
/// container ids of the three slots in item stack requests, and their slot numbers
pub(crate) const UI_SMITH_INPUT: u8 = 3;
pub(crate) const UI_SMITH_MATERIAL: u8 = 4;
pub(crate) const UI_SMITH_TEMPLATE: u8 = 61;
pub(crate) const SLOT_SMITH_INPUT: u8 = 51;
pub(crate) const SLOT_SMITH_MATERIAL: u8 = 52;
pub(crate) const SLOT_SMITH_TEMPLATE: u8 = 53;

/// Trim material id of an addition item.
fn trim_material(name: &str) -> Option<&'static str> {
    Some(match name.strip_prefix("minecraft:")? {
        "amethyst_shard" => "amethyst",
        "copper_ingot" => "copper",
        "diamond" => "diamond",
        "emerald" => "emerald",
        "gold_ingot" => "gold",
        "iron_ingot" => "iron",
        "lapis_lazuli" => "lapis",
        "netherite_ingot" => "netherite",
        "quartz" => "quartz",
        "redstone" => "redstone",
        "resin_brick" => "resin",
        _ => return None,
    })
}

/// Trim pattern id of a template item ("minecraft:coast_armor_trim_smithing_template" -> "coast").
fn trim_pattern(name: &str) -> Option<&str> {
    name.strip_prefix("minecraft:")?.strip_suffix("_armor_trim_smithing_template")
}

/// What the recipe makes from these three slots, or None when they do not fit it.
pub(crate) fn result(r: &Recipe, template: &ItemDesc, base: &ItemDesc, addition: &ItemDesc, gd: &GameData) -> Option<ItemDesc> {
    let kind = r.smithing?;
    let [t, b, a] = r.inputs.as_slice() else { return None };
    for (ing, it) in [(t, template), (b, base), (a, addition)] {
        if it.is_empty() || !gd.ingredient_matches(&ing.0, it) {
            return None;
        }
    }
    let mut out = base.clone();
    out.count = 1;
    out.stack_id = 0;
    match kind {
        Smithing::Transform => {
            out.id = r.output.id;
            out.block_runtime_id = r.output.block_runtime_id;
        }
        Smithing::Trim => {
            let name = |i: &ItemDesc| gd.items_by_id.get(&i.id).map(|x| x.name.clone()).unwrap_or_default();
            let material = trim_material(&name(addition))?;
            let template_name = name(template);
            let pattern = trim_pattern(&template_name)?;
            let current = dur::item_field(base, "Trim");
            let same = current.as_ref().is_some_and(|t| {
                t.get("Material").and_then(|v| v.as_str()) == Some(material)
                    && t.get("Pattern").and_then(|v| v.as_str()) == Some(pattern)
            });
            if same {
                return None;
            }
            dur::set_item_field(
                &mut out,
                "Trim",
                Some(Tag::Compound(vec![
                    ("Material".into(), Tag::String(material.into())),
                    ("Pattern".into(), Tag::String(pattern.into())),
                ])),
            );
        }
    }
    Some(out)
}

impl Server {
    /// After a smithing table was used: its sound for everyone near.
    pub(crate) fn finish_smithing(&mut self, sid: SessionId) {
        let Some(c) = self.players.get(&sid).and_then(|p| p.inventory.container.as_ref()) else { return };
        let (world, pos) = (c.world, c.pos);
        let center = [pos[0] as f32 + 0.5, pos[1] as f32 + 0.5, pos[2] as f32 + 0.5];
        self.broadcast(&protocol::level_sound_event("smithing_table.use", center, -1), |_, q| q.world == world);
    }
}
