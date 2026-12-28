//! The language of what the server itself writes: `language=pt` or `language=en`.
//! `tr!("texto {x}", "text {x}")` gives the one in use.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set(code: &str) {
    ENGLISH.store(code.trim().to_ascii_lowercase().starts_with("en"), Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Relaxed)
}

macro_rules! tr {
    ($pt:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if crate::lang::english() { format!($en $(, $arg)*) } else { format!($pt $(, $arg)*) }
    };
}
pub(crate) use tr;

/// 1,5 in Portuguese, 1.5 in English.
pub fn number(v: f32, decimals: usize) -> String {
    let text = format!("{v:.decimals$}");
    if english() { text } else { text.replace('.', ",") }
}

/// What the computer speaks, for the first question of a new server.
pub fn of_the_system() -> &'static str {
    #[cfg(windows)]
    let name = {
        let mut buf = [0u16; 85];
        let n = unsafe { windows_sys::Win32::Globalization::GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize])
    };
    #[cfg(not(windows))]
    let name = ["LC_ALL", "LC_MESSAGES", "LANG"].iter().filter_map(|k| std::env::var(k).ok()).find(|v| !v.is_empty()).unwrap_or_default();
    if name.to_ascii_lowercase().starts_with("pt") { "pt" } else { "en" }
}
