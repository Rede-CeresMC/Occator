//! The colours, always with the same meaning: green went well, yellow asks for attention, red is
//! wrong, blue is players, purple is plugins, grey is detail.

use ratatui::style::{Color, Modifier, Style};

// 256 colours: every terminal of today has them, also through SSH and tmux
pub const INK: Color = Color::Indexed(254);
pub const SOFT: Color = Color::Indexed(247);
pub const DIM: Color = Color::Indexed(242);
pub const LINE: Color = Color::Indexed(238);
pub const OK: Color = Color::Indexed(114);
pub const WARN: Color = Color::Indexed(221);
pub const BAD: Color = Color::Indexed(209);
pub const JOIN: Color = Color::Indexed(117);
pub const PLUGIN: Color = Color::Indexed(177);

pub fn fg(c: Color) -> Style {
    Style::new().fg(c)
}

pub fn bold(c: Color) -> Style {
    fg(c).add_modifier(Modifier::BOLD)
}

pub fn of_tps(tps: f32) -> Color {
    if tps >= 19.0 { OK } else if tps >= 15.0 { WARN } else { BAD }
}

/// The work of a tick, which has 50 ms.
pub fn of_tick(ms: f32) -> Color {
    if ms < 35.0 { OK } else if ms < 50.0 { WARN } else { BAD }
}

/// What one plugin takes of each tick.
pub fn of_plugin(ms: f32) -> Color {
    if ms < 1.0 { OK } else if ms < 5.0 { WARN } else { BAD }
}

pub fn of_ping(ms: f32) -> Color {
    if ms < 120.0 { SOFT } else if ms < 250.0 { WARN } else { BAD }
}

/// A Minecraft code (§a, §l...) over the style in use; `base` is what §r goes back to.
pub fn minecraft(code: char, now: Style, base: Style) -> Option<Style> {
    let colour = match code.to_ascii_lowercase() {
        '0' | '8' => 242,
        '1' | '9' => 75,
        '2' | 'a' => 114,
        '3' | 'b' => 117,
        '4' | 'c' => 209,
        '5' | 'd' => 177,
        '6' | 'g' => 215,
        '7' => 247,
        'e' => 221,
        'f' => 254,
        'l' => return Some(now.add_modifier(Modifier::BOLD)),
        'o' => return Some(now.add_modifier(Modifier::ITALIC)),
        'r' => return Some(base),
        'k' | 'm' | 'n' => return Some(now),
        _ => return None,
    };
    Some(base.fg(Color::Indexed(colour)))
}
