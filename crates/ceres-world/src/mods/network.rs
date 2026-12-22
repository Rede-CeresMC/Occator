//! The mods as the client gets them: item components, block definitions and entity identifiers.

use super::*;
use ceres_codec::nbt::{self, Tag};

fn compound(fields: Vec<(&str, Tag)>) -> Tag {
    Tag::Compound(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn text(s: &str) -> Tag {
    Tag::String(s.to_string())
}

fn flag(b: bool) -> Tag {
    Tag::Byte(b as i8)
}

fn texts(list: &[String]) -> Tag {
    Tag::List(8, list.iter().map(|s| text(s)).collect())
}

/// Name of a texture in the atlas: "minecraft:diamond" is the game's own, the others are of the mod.
pub(super) fn atlas(ns: &str, texture: &str) -> String {
    match texture.strip_prefix("minecraft:") {
        Some(vanilla) => vanilla.to_string(),
        None => format!("{ns}.{texture}"),
    }
}

pub(crate) fn category_number(c: &str) -> i32 {
    match c {
        "construction" => 1,
        "nature" => 2,
        "equipment" => 3,
        _ => 4,
    }
}

const ARMOR_SLOTS: [(&str, &str); 4] =
    [("slot.armor.head", "armor_head"), ("slot.armor.chest", "armor_torso"), ("slot.armor.legs", "armor_legs"), ("slot.armor.feet", "armor_feet")];

/// Block tags a tool is good at: the current ones and the older ones the client also knows.
fn diggable(tool: &str) -> &'static str {
    match tool {
        "pickaxe" => "q.any_tag('minecraft:is_pickaxe_item_destructible', 'stone', 'metal')",
        "axe" => "q.any_tag('minecraft:is_axe_item_destructible', 'wood', 'pumpkin')",
        "shovel" => "q.any_tag('minecraft:is_shovel_item_destructible', 'sand', 'dirt', 'gravel', 'grass', 'snow')",
        "hoe" => "q.any_tag('minecraft:is_hoe_item_destructible')",
        "sword" => "q.any_tag('minecraft:is_sword_item_destructible')",
        _ => "q.any_tag('minecraft:is_shears_item_destructible')",
    }
}

impl ModItem {
    pub fn namespace(&self) -> &str {
        self.id.split(':').next().unwrap_or("")
    }

    /// Every tag of the item, the ones of its tool included.
    pub(crate) fn all_tags(&self) -> Vec<String> {
        let mut tags = self.tags.clone();
        if let Some(t) = &self.tool {
            tags.push(format!("minecraft:is_{}", t.kind));
            tags.push(format!("minecraft:{}_tier", t.level));
        }
        if self.armor.is_some() {
            tags.push("minecraft:is_armor".into());
        }
        if self.food.is_some() {
            tags.push("minecraft:is_food".into());
        }
        tags
    }

    /// Mining speed on the blocks of its kind.
    pub fn tool_speed(&self) -> f32 {
        let Some(t) = &self.tool else { return 1.0 };
        t.speed.unwrap_or(match t.level.as_str() {
            "wooden" => 2.0,
            "stone" => 4.0,
            "copper" => 5.0,
            "iron" => 6.0,
            "golden" => 12.0,
            "diamond" => 8.0,
            _ => 9.0,
        })
    }

    pub(crate) fn components(&self) -> Tag {
        let enchant = match (&self.armor, &self.tool) {
            (Some(a), _) => ARMOR_SLOTS[a.slot].1,
            (_, Some(t)) => t.kind.as_str(),
            _ => "none",
        };
        let enchant_value = if enchant == "none" { 0 } else { 10 };
        let damage = self.damage.unwrap_or(0.0).round() as i32;
        let eating = self.food.as_ref();
        let icon = compound(vec![("textures", compound(vec![("default", text(&atlas(self.namespace(), &self.texture)))]))]);
        let mut c = vec![
            (
                "item_properties",
                compound(vec![
                    ("allow_off_hand", flag(self.offhand)),
                    ("can_destroy_in_creative", flag(self.tool.as_ref().is_none_or(|t| t.kind != "sword"))),
                    ("creative_category", Tag::Int(category_number(&self.category))),
                    ("creative_group", text("")),
                    ("damage", Tag::Int(damage)),
                    ("enchantable_slot", text(enchant)),
                    ("enchantable_value", Tag::Int(enchant_value)),
                    ("foil", flag(self.glint)),
                    ("frame_count", Tag::Int(1)),
                    ("hand_equipped", flag(self.hand)),
                    ("liquid_clipped", flag(false)),
                    ("max_stack_size", Tag::Int(self.stack as i32)),
                    ("minecraft:icon", icon),
                    ("mining_speed", Tag::Float(1.0)),
                    ("should_despawn", flag(true)),
                    ("stacked_by_data", flag(false)),
                    ("use_animation", Tag::Int(eating.is_some() as i32)),
                    ("use_duration", Tag::Int(eating.map_or(0, |f| f.ticks as i32))),
                ]),
            ),
            ("minecraft:display_name", compound(vec![("value", text(&self.name))])),
            ("minecraft:max_stack_size", compound(vec![("value", Tag::Byte(self.stack as i8))])),
        ];
        let tags = self.all_tags();
        if !tags.is_empty() {
            c.push(("item_tags", texts(&tags)));
            c.push(("minecraft:tags", compound(vec![("tags", texts(&tags))])));
        }
        if self.hand {
            c.push(("minecraft:hand_equipped", compound(vec![("value", flag(true))])));
        }
        if damage > 0 {
            c.push(("minecraft:damage", compound(vec![("value", Tag::Short(damage as i16))])));
        }
        if let Some(d) = self.durability {
            let chance = compound(vec![("max", Tag::Int(100)), ("min", Tag::Int(0))]);
            c.push(("minecraft:durability", compound(vec![("damage_chance", chance), ("max_durability", Tag::Int(d as i32))])));
        }
        if enchant_value > 0 {
            c.push(("minecraft:enchantable", compound(vec![("slot", text(enchant)), ("value", Tag::Byte(enchant_value as i8))])));
        }
        if let Some(a) = &self.armor {
            c.push((
                "minecraft:wearable",
                compound(vec![("dispensable", flag(true)), ("protection", Tag::Int(a.points)), ("slot", text(ARMOR_SLOTS[a.slot].0))]),
            ));
        }
        if let Some(t) = &self.tool {
            let speed = compound(vec![
                (
                    "block",
                    compound(vec![("name", text("")), ("states", Tag::empty_compound()), ("tags", text(diggable(&t.kind)))]),
                ),
                ("speed", Tag::Int(self.tool_speed().round().max(1.0) as i32)),
            ]);
            c.push((
                "minecraft:digger",
                compound(vec![("destroy_speeds", Tag::List(10, vec![speed])), ("use_efficiency", flag(true))]),
            ));
        }
        if let Some(f) = eating {
            // the client works the saturation out as hunger x modifier x 2
            let modifier = if f.hunger > 0.0 { f.saturation / (f.hunger * 2.0) } else { 0.0 };
            c.push((
                "minecraft:food",
                compound(vec![
                    ("can_always_eat", flag(f.always)),
                    ("nutrition", Tag::Int(f.hunger as i32)),
                    ("saturation_modifier", Tag::Float(modifier)),
                    ("using_converts_to", Tag::empty_compound()),
                ]),
            ));
            c.push(("minecraft:use_animation", compound(vec![("value", text("eat"))])));
            c.push((
                "minecraft:use_modifiers",
                compound(vec![
                    ("emit_vibrations", flag(true)),
                    ("movement_modifier", Tag::Float(0.35)),
                    ("start_using", text("always")),
                    ("use_duration", Tag::Float(f.ticks as f32 / 20.0)),
                ]),
            ));
        }
        if let Some(t) = self.fuel {
            c.push(("minecraft:fuel", compound(vec![("duration", Tag::Float(t as f32 / 20.0))])));
        }
        compound(vec![("components", compound(c)), ("id", Tag::Int(self.net_id as i32)), ("name", text(&self.id))])
    }
}

impl ModBlock {
    pub fn namespace(&self) -> &str {
        self.id.split(':').next().unwrap_or("")
    }

    /// The item of the block: blocks past the old ids are counted down from 255.
    pub(crate) fn item_id(&self) -> i16 {
        (255 - self.net_id) as i16
    }

    /// The states of every version of the block, the default first.
    pub(crate) fn states(&self) -> Vec<Tag> {
        if self.rotates {
            (2..=5).map(|f| compound(vec![(FACING, Tag::Int(f))])).collect()
        } else {
            vec![Tag::empty_compound()]
        }
    }

    pub(crate) fn definition(&self) -> Tag {
        let method = match (self.model.as_str(), self.transparent) {
            ("cube", false) => "opaque",
            ("cube", true) => "blend",
            ("cross", _) => "alpha_test_single_sided",
            _ => "alpha_test",
        };
        // light and shade follow the faces on whole blocks only (packed_bools: 1 = face dimming)
        let flat = self.model == "cross";
        let mut materials = Vec::new();
        for (face, t) in &self.textures {
            materials.push((
                face.clone(),
                compound(vec![
                    ("ambient_occlusion", Tag::Float(if flat { 0.0 } else { 1.0 })),
                    ("packed_bools", Tag::Byte(!flat as i8)),
                    ("render_method", text(method)),
                    ("texture", text(&atlas(self.namespace(), t))),
                    ("tint_method", text("none")),
                ]),
            ));
        }
        let cube = self.model == "cube";
        let geometry = match self.model.as_str() {
            "cube" => "minecraft:geometry.full_block",
            "cross" => "minecraft:geometry.cross",
            other => other,
        };
        let b = self.shape.unwrap_or([0.0, 0.0, 0.0, 16.0, 16.0, 16.0]);
        let boxes = if self.solid {
            let names = ["minX", "minY", "minZ", "maxX", "maxY", "maxZ"];
            vec![compound(names.iter().zip(b).map(|(n, v)| (*n, Tag::Float(v))).collect())]
        } else {
            Vec::new()
        };
        let floats = |v: [f32; 3]| Tag::List(5, v.iter().map(|x| Tag::Float(*x)).collect());
        let mut c = vec![
            ("minecraft:collision_box", compound(vec![("boxes", Tag::List(10, boxes)), ("enabled", flag(self.solid))])),
            ("minecraft:destructible_by_mining", compound(vec![("value", Tag::Float(self.hardness))])),
            (
                "minecraft:destructible_by_explosion",
                compound(vec![("explosion_resistance", Tag::Int(if self.explosion_proof { 1200 } else { self.hardness.max(0.0) as i32 }))]),
            ),
            ("minecraft:display_name", compound(vec![("value", text(&self.name))])),
            ("minecraft:friction", compound(vec![("value", Tag::Float(self.friction))])),
            (
                "minecraft:geometry",
                compound(vec![
                    ("bone_visibility", Tag::empty_compound()),
                    ("culling", text("")),
                    ("culling_layer", text("minecraft:culling_layer.undefined")),
                    ("culling_shape", text("")),
                    ("identifier", text(geometry)),
                    ("ignoreGeometryForIsSolid", flag(cube)),
                    ("needsLegacyTopRotation", flag(false)),
                    ("useBlockTypeLightAbsorption", flag(false)),
                    ("uv_lock", flag(false)),
                ]),
            ),
            ("minecraft:light_dampening", compound(vec![("lightLevel", Tag::Byte(if cube && !self.transparent { 15 } else { 0 }))])),
            ("minecraft:light_emission", compound(vec![("emission", Tag::Byte(self.light as i8))])),
            (
                "minecraft:material_instances",
                compound(vec![("mappings", Tag::empty_compound()), ("materials", Tag::Compound(materials))]),
            ),
            (
                "minecraft:selection_box",
                compound(vec![
                    ("enabled", flag(true)),
                    ("origin", floats([b[0] - 8.0, b[1], b[2] - 8.0])),
                    ("size", floats([b[3] - b[0], b[4] - b[1], b[5] - b[2]])),
                ]),
            ),
        ];
        if self.rotates {
            c.push(("minecraft:on_player_placing", Tag::empty_compound()));
        }
        let mut vanilla = vec![("block_id", Tag::Int(self.net_id)), ("material", text(if self.solid { "solid" } else { "plant" }))];
        if self.level.is_some() {
            vanilla.push(("requires_correct_tool_for_drops", flag(true)));
        }
        let mut def = vec![
            ("components", compound(c)),
            (
                "menu_category",
                compound(vec![("category", text(&self.category)), ("group", text("")), ("is_hidden_in_commands", flag(false))]),
            ),
            ("molangVersion", Tag::Int(13)),
            ("vanilla_block_data", compound(vanilla)),
        ];
        if let Some(t) = &self.tool {
            def.push(("blockTags", texts(&[format!("minecraft:is_{t}_item_destructible")])));
        }
        if self.rotates {
            let mut turns = Vec::new();
            // quarter turns of the model, which faces north
            for (facing, ry) in [(2, 0), (3, 2), (4, 1), (5, 3)] {
                let turn = compound(vec![
                    ("RX", Tag::Int(0)),
                    ("RY", Tag::Int(ry)),
                    ("RZ", Tag::Int(0)),
                    ("SX", Tag::Float(1.0)),
                    ("SY", Tag::Float(1.0)),
                    ("SZ", Tag::Float(1.0)),
                    ("TX", Tag::Float(0.0)),
                    ("TY", Tag::Float(0.0)),
                    ("TZ", Tag::Float(0.0)),
                ]);
                turns.push(compound(vec![
                    ("components", compound(vec![("minecraft:transformation", turn)])),
                    ("condition", text(&format!("query.block_state('{FACING}') == {facing}"))),
                ]));
            }
            def.push(("permutations", Tag::List(10, turns)));
            let values = Tag::List(3, (2..=5).map(Tag::Int).collect());
            def.push(("properties", Tag::List(10, vec![compound(vec![("enum", values), ("name", text(FACING))])])));
        }
        compound(def)
    }

    /// Network id of one of its states: the hash of the name and the states.
    pub(crate) fn state_id(&self, states: &Tag) -> i32 {
        let t = compound(vec![("name", text(&self.id)), ("states", states.clone())]);
        super::fnv1a_32(&nbt::to_le(&t)) as i32
    }
}

impl ModEntity {
    /// Entry of the list of entities the client is told about.
    pub(crate) fn identifier(&self, n: i32) -> Tag {
        compound(vec![
            ("bid", text("")),
            ("hasspawnegg", flag(false)),
            ("id", text(&self.id)),
            ("rid", Tag::Int(n)),
            ("summonable", flag(true)),
        ])
    }
}
