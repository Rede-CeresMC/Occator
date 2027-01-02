//! What the player's own screen does: camera, camera shake, fades and the parts of the HUD.

use crate::packet;
use ceres_codec::binary::W;

/// Which camera [`camera_set`] turns on: the place of each preset in [`camera_presets`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Camera {
    /// anywhere in the world
    Free = 3,
    ThirdPerson = 4,
    ThirdPersonFront = 5,
    /// first person, higher or lower than the eyes
    Raised = 6,
}

fn optional<T>(w: &mut W, v: Option<T>, write: impl FnOnce(&mut W, T)) {
    w.bool(v.is_some());
    if let Some(v) = v {
        write(w, v);
    }
}

fn floats<const N: usize>(w: &mut W, v: [f32; N]) {
    v.into_iter().for_each(|f| w.f32_le(f));
}

/// CameraPresets (0xc6): must arrive before the first [`camera_set`]. `raised`: blocks over the eyes
/// of [`Camera::Raised`].
pub fn camera_presets(raised: f32) -> Vec<u8> {
    // name, parent, a place of its own, (view offset, entity offset), radius
    type Preset = (&'static str, &'static str, bool, Option<[f32; 3]>, Option<f32>);
    let presets: [Preset; 7] = [
        ("minecraft:first_person", "", false, None, None),
        ("minecraft:fixed_boom", "", false, Some([0.0; 3]), None),
        ("minecraft:follow_orbit", "", false, Some([0.0; 3]), Some(10.0)),
        ("minecraft:free", "", true, None, None),
        ("minecraft:third_person", "", false, None, None),
        ("minecraft:third_person_front", "", false, None, None),
        ("occator:raised", "minecraft:first_person", false, Some([0.0, raised, 0.0]), None),
    ];
    packet(0xc6, |w| {
        w.uvarint(presets.len() as u32);
        for (name, parent, free, offset, radius) in presets {
            w.string(name);
            w.string(parent);
            for _ in 0..5 {
                optional(w, free.then_some(0.0), W::f32_le); // x, y, z, pitch, yaw
            }
            for _ in 0..6 {
                w.bool(false); // rotation speed, snap, both rotation limits, targeting, listening radius
            }
            optional(w, offset.filter(|_| parent.is_empty()).map(|_| [0.0; 2]), floats);
            optional(w, offset, floats);
            optional(w, radius, W::f32_le);
            w.bool(false); // yaw limits
            w.bool(false);
            optional(w, free.then_some(0), W::u8); // hears from the camera
            for _ in 0..3 {
                w.bool(false); // player effects, aim assist, control scheme
            }
            w.bool(false); // inherited starting rotation
            w.bool(false); // starting rotation
        }
    })
}

/// CameraInstruction (0x12c): the first three of its nine fields.
fn instruction(set: Option<&dyn Fn(&mut W)>, clear: bool, fade: Option<&dyn Fn(&mut W)>) -> Vec<u8> {
    packet(0x12c, |w| {
        optional(w, set, |w, f| f(w));
        optional(w, clear.then_some(true), W::bool);
        optional(w, fade, |w, f| f(w));
        for _ in 0..6 {
            w.bool(false); // target, remove target, field of view, spline, attach, detach
        }
    })
}

/// Where [`Camera::Free`] looks.
#[derive(Debug, Clone, Copy)]
pub enum Look {
    /// pitch, yaw
    Turned([f32; 2]),
    At([f32; 3]),
}

/// `seconds`: gliding there, starting and stopping gently (0: at once).
pub fn camera_set(camera: Camera, pos: Option<[f32; 3]>, look: Option<Look>, seconds: f32) -> Vec<u8> {
    let set = |w: &mut W| {
        w.u32_le(camera as u32);
        optional(w, (seconds > 0.0).then_some(seconds), |w, s| {
            w.u8(16); // in_out_sine
            w.f32_le(s);
        });
        optional(w, pos, floats);
        optional(w, look.and_then(|l| if let Look::Turned(r) = l { Some(r) } else { None }), floats);
        optional(w, look.and_then(|l| if let Look::At(p) = l { Some(p) } else { None }), floats);
        for _ in 0..3 {
            w.bool(false); // view offset, entity offset, default
        }
        w.bool(false); // ignore starting values
    };
    instruction(Some(&set), false, None)
}

/// Back to the player's own view.
pub fn camera_clear() -> Vec<u8> {
    instruction(None, true, None)
}

/// The screen fades to a colour (0-1 each), stays, and comes back. Times in seconds.
pub fn camera_fade(color: [f32; 3], fade_in: f32, stay: f32, fade_out: f32) -> Vec<u8> {
    let fade = |w: &mut W| {
        optional(w, Some([fade_in, stay, fade_out]), floats);
        optional(w, Some(color), floats);
    };
    instruction(None, false, Some(&fade))
}

/// CameraShake (0x9f); an intensity of 0 stops it.
pub fn camera_shake(intensity: f32, seconds: f32) -> Vec<u8> {
    packet(0x9f, |w| {
        w.f32_le(intensity);
        w.f32_le(seconds);
        w.u8(0); // the camera moves, not turns
        w.u8((intensity <= 0.0) as u8);
    })
}

/// The parts of the screen [`set_hud`] knows, by their number.
pub const HUD: [&str; 13] = [
    "paper_doll", "armor", "tooltips", "touch_controls", "crosshair", "hotbar", "health", "xp", "food", "air_bubbles", "horse_health",
    "status_effects", "item_text",
];

/// What a player can be kept from doing, and its bit in [`input_locks`].
pub const INPUT_LOCKS: [(&str, u32); 5] = [("camera", 1 << 1), ("move", 1 << 4), ("sneak", 1 << 5), ("jump", 1 << 6), ("dismount", 1 << 8)];

/// UpdateClientInputLocks (0xc4): the controls that do nothing from now on (0: all work again).
pub fn input_locks(locks: u32) -> Vec<u8> {
    packet(0xc4, |w| w.uvarint(locks))
}

/// SetHud (0x134): hides these parts of the screen, or gives them back.
pub fn set_hud(parts: &[usize], visible: bool) -> Vec<u8> {
    packet(0x134, |w| {
        w.uvarint(parts.len() as u32);
        parts.iter().for_each(|p| w.varint(*p as i32));
        w.varint(visible as i32);
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ceres_codec::binary::R;

    /// The header (id) and then the body.
    fn body(pk: &[u8], id: u32) -> R<'_> {
        let mut r = R::new(pk);
        assert_eq!(r.uvarint().unwrap() & 0x3ff, id);
        r
    }

    #[test]
    fn a_free_camera_reads_as_the_game_reads_it() {
        let pk = camera_set(Camera::Free, Some([1.0, 2.0, 3.0]), Some(Look::At([4.0, 5.0, 6.0])), 1.5);
        let mut r = body(&pk, 0x12c);
        assert!(r.bool().unwrap());
        assert_eq!(r.u32_le().unwrap(), 3);
        assert!(r.bool().unwrap());
        assert_eq!((r.u8().unwrap(), r.f32_le().unwrap()), (16, 1.5));
        assert!(r.bool().unwrap());
        assert_eq!([r.f32_le().unwrap(), r.f32_le().unwrap(), r.f32_le().unwrap()], [1.0, 2.0, 3.0]);
        assert!(!r.bool().unwrap()); // no rotation
        assert!(r.bool().unwrap());
        assert_eq!([r.f32_le().unwrap(), r.f32_le().unwrap(), r.f32_le().unwrap()], [4.0, 5.0, 6.0]);
        // 4 of the set, clear, fade and the 6 others: nothing more
        for _ in 0..12 {
            assert!(!r.bool().unwrap());
        }
        assert!(r.bool().is_err());
    }

    #[test]
    fn the_presets_have_every_field() {
        let pk = camera_presets(0.8);
        let mut r = body(&pk, 0xc6);
        for i in 0..r.uvarint().unwrap() {
            let name = r.string().unwrap();
            assert_eq!(name == "minecraft:free", i == Camera::Free as u32);
            r.string().unwrap();
            // how many bytes each optional field has
            for size in [4, 4, 4, 4, 4, 4, 1, 8, 8, 1, 4, 8, 12, 4, 4, 4, 1, 1, 0, 1] {
                if r.bool().unwrap() {
                    (0..size).for_each(|_| { r.u8().unwrap(); });
                }
            }
            assert!(!r.bool().unwrap());
            assert!(!r.bool().unwrap());
        }
        assert!(r.u8().is_err());
    }
}

/// A shape only drawn on the screen of who gets it, through the blocks too.
pub struct Shape {
    /// the same number again replaces it
    pub id: u64,
    /// ARGB
    pub color: u32,
    /// None: until it is taken away
    pub seconds: Option<f32>,
    pub kind: ShapeKind,
}

pub enum ShapeKind {
    Line { from: [f32; 3], to: [f32; 3] },
    Box { at: [f32; 3], size: [f32; 3] },
    Gone,
}

/// PrimitiveShapes: lines and boxes of any size.
pub fn primitive_shapes(shapes: &[Shape]) -> Vec<u8> {
    const PRIMITIVE_SHAPES: u32 = 0x148;
    const LINE: u8 = 0;
    const BOX: u8 = 1;
    let vec3 = |w: &mut W, v: &[f32; 3]| v.iter().for_each(|c| w.f32_le(*c));
    packet(PRIMITIVE_SHAPES, |w| {
        w.uvarint(shapes.len() as u32);
        for s in shapes {
            w.uvarlong(s.id);
            let (kind, at) = match &s.kind {
                ShapeKind::Line { from, .. } => (Some(LINE), Some(from)),
                ShapeKind::Box { at, .. } => (Some(BOX), Some(at)),
                ShapeKind::Gone => (None, None),
            };
            w.bool(kind.is_some());
            kind.iter().for_each(|k| w.u8(*k));
            w.bool(at.is_some());
            at.iter().for_each(|at| vec3(w, at));
            w.bool(false); // scale
            w.bool(false); // rotation
            w.bool(s.seconds.is_some());
            s.seconds.iter().for_each(|t| w.f32_le(*t));
            w.bool(false); // how far it is seen
            w.bool(kind.is_some());
            if kind.is_some() {
                w.u32_le(s.color);
            }
            w.bool(false); // dimension
            w.bool(false); // entity it is attached to
            match &s.kind {
                ShapeKind::Line { to, .. } => {
                    w.uvarint(4);
                    vec3(w, to);
                }
                ShapeKind::Box { size, .. } => {
                    w.uvarint(3);
                    vec3(w, size);
                }
                ShapeKind::Gone => w.uvarint(0),
            }
        }
    })
}
