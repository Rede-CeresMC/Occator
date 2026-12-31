//! Sidebar scoreboard, sent as differences so plugins can update it many times a second.
//!
//! Each line is a "fake player" whose name is the text; a line's text can't be edited in place, so
//! a changed line is removed and added again with a new id, both in one SetScore pair of the same
//! batch (no flicker). Lines that did not change cost nothing, the objective is only re-created
//! when the title changes, and several requests in one tick collapse into the last one.

use super::*;

const OBJ: &str = "ceres_sidebar";
const MAX_LINES: usize = 15;
const MAX_LINE_CHARS: usize = 256;

pub(crate) struct Sidebar {
    title: String,
    /// (scoreboard id, text as sent) from top to bottom
    lines: Vec<(i64, String)>,
    next_id: i64,
}

/// The text as the client gets it: the same text twice would be one entry, so line `i` gets `i`
/// invisible §r codes (always the same for the same line, so unchanged lines stay unchanged).
fn wire_line(i: usize, text: &str) -> String {
    format!("{}{}", text.chars().take(MAX_LINE_CHARS).collect::<String>(), "§r".repeat(i))
}

impl Player {
    pub(crate) fn flush_sidebar(&mut self) {
        let Some(want) = self.sidebar_want.take() else { return };
        let Some((title, lines)) = want else {
            if self.sidebar.take().is_some() {
                self.out.push(protocol::remove_objective(OBJ));
            }
            return;
        };
        let title: String = title.chars().take(MAX_LINE_CHARS).collect();
        let lines: Vec<String> = lines.iter().take(MAX_LINES).enumerate().map(|(i, l)| wire_line(i, l)).collect();

        // first time, or a new title: the objective is made again with every line
        let new_title = self.sidebar.as_ref().is_none_or(|s| s.title != title);
        if new_title {
            let next_id = self.sidebar.as_ref().map_or(1, |s| s.next_id);
            if self.sidebar.is_some() {
                self.out.push(protocol::remove_objective(OBJ));
            }
            self.out.push(protocol::set_display_objective("sidebar", OBJ, &title, true));
            let mut s = Sidebar { title, lines: Vec::new(), next_id };
            let mut add = Vec::new();
            for (i, text) in lines.into_iter().enumerate() {
                let id = s.next_id;
                s.next_id += 1;
                add.push((id, i as i32, text.clone()));
                s.lines.push((id, text));
            }
            if !add.is_empty() {
                self.out.push(protocol::set_score_lines(OBJ, &add));
            }
            self.sidebar = Some(s);
            return;
        }

        let s = self.sidebar.as_mut().unwrap();
        let mut remove = Vec::new();
        let mut add = Vec::new();
        for (i, text) in lines.iter().enumerate() {
            match s.lines.get(i) {
                Some((_, old)) if old == text => {}
                old => {
                    if let Some((id, _)) = old {
                        remove.push(*id);
                    }
                    let id = s.next_id;
                    s.next_id += 1;
                    add.push((id, i as i32, text.clone()));
                    if i < s.lines.len() {
                        s.lines[i] = (id, text.clone());
                    } else {
                        s.lines.push((id, text.clone()));
                    }
                }
            }
        }
        // lines that are gone
        for (id, _) in s.lines.drain(lines.len().min(s.lines.len())..) {
            remove.push(id);
        }
        if !remove.is_empty() {
            self.out.push(protocol::remove_score_lines(OBJ, &remove));
        }
        if !add.is_empty() {
            self.out.push(protocol::set_score_lines(OBJ, &add));
        }
    }
}
