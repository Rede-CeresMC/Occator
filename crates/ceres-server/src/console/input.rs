//! The line where commands are typed.

use super::complete;
use super::Snapshot;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

const REMEMBERED: usize = 200;

#[derive(Default)]
pub struct Input {
    pub text: String,
    /// in characters
    pub cursor: usize,
    history: Vec<String>,
    /// which one of the history is shown, and what was being typed before
    back: Option<(usize, String)>,
    /// Tab pressed again goes through these
    cycle: Option<Cycle>,
}

struct Cycle {
    /// where the word starts, in bytes
    from: usize,
    options: Vec<String>,
    at: usize,
}

impl Input {
    pub fn set(&mut self, text: &str) {
        self.text = text.to_string();
        self.cursor = text.chars().count();
        self.cycle = None;
    }

    fn byte(&self, at: usize) -> usize {
        self.text.char_indices().nth(at).map_or(self.text.len(), |(i, _)| i)
    }

    pub fn at_end(&self) -> bool {
        self.byte(self.cursor) == self.text.len()
    }

    pub fn insert(&mut self, text: &str) {
        let at = self.byte(self.cursor);
        self.text.insert_str(at, text);
        self.cursor += text.chars().count();
    }

    fn delete(&mut self, from: usize, to: usize) {
        let (a, b) = (self.byte(from), self.byte(to));
        self.text.replace_range(a..b, "");
        self.cursor = from;
    }

    fn word_before(&self) -> usize {
        let before: Vec<char> = self.text.chars().take(self.cursor).collect();
        let end = before.iter().rposition(|c| *c != ' ').map_or(0, |i| i + 1);
        before[..end].iter().rposition(|c| *c == ' ').map_or(0, |i| i + 1)
    }

    /// The line, ready to run.
    pub fn take(&mut self) -> Option<String> {
        let line = self.text.trim().to_string();
        self.set("");
        self.back = None;
        if line.is_empty() {
            return None;
        }
        if self.history.last() != Some(&line) {
            self.history.push(line.clone());
            if self.history.len() > REMEMBERED {
                self.history.remove(0);
            }
        }
        Some(line)
    }

    fn older(&mut self) {
        let (i, typed) = match self.back.take() {
            Some((i, typed)) => (i.saturating_sub(1), typed),
            None if self.history.is_empty() => return,
            None => (self.history.len() - 1, self.text.clone()),
        };
        self.set(&self.history[i].clone());
        self.back = Some((i, typed));
    }

    fn newer(&mut self) {
        let Some((i, typed)) = self.back.take() else { return };
        match self.history.get(i + 1).cloned() {
            Some(line) => {
                self.set(&line);
                self.back = Some((i + 1, typed));
            }
            None => self.set(&typed),
        }
    }

    fn tab(&mut self, snapshot: &Snapshot) {
        match &mut self.cycle {
            Some(c) => c.at = (c.at + 1) % c.options.len(),
            None => {
                let (from, options) = complete::options(&self.text[..self.byte(self.cursor)], snapshot);
                if options.is_empty() || !self.at_end() {
                    return;
                }
                self.cycle = Some(Cycle { from, options, at: 0 });
            }
        }
        let Some(c) = self.cycle.take() else { return };
        let one = c.options.len() == 1;
        self.text.truncate(c.from);
        self.text.push_str(&c.options[c.at]);
        if one {
            self.text.push(' ');
        }
        self.cursor = self.text.chars().count();
        self.cycle = (!one).then_some(c);
    }

    /// Whether the key was for this line.
    pub fn key(&mut self, key: KeyEvent, snapshot: &Snapshot) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.code != KeyCode::Tab {
            self.cycle = None;
        }
        let all = self.text.chars().count();
        match key.code {
            KeyCode::Tab => self.tab(snapshot),
            KeyCode::Up => self.older(),
            KeyCode::Down => self.newer(),
            KeyCode::Left => self.cursor = if ctrl { self.word_before() } else { self.cursor.saturating_sub(1) },
            KeyCode::Right if self.cursor == all => {
                // takes what is suggested in grey
                if let Some(rest) = self.suggestion(snapshot) {
                    self.insert(&rest);
                }
            }
            KeyCode::Right => self.cursor += 1,
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = all,
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = all,
            KeyCode::Char('u') if ctrl => self.delete(0, self.cursor),
            KeyCode::Char('w') if ctrl => self.delete(self.word_before(), self.cursor),
            KeyCode::Backspace if self.cursor > 0 => self.delete(self.cursor - 1, self.cursor),
            KeyCode::Delete if self.cursor < all => self.delete(self.cursor, self.cursor + 1),
            // AltGr comes as Ctrl+Alt on Windows
            KeyCode::Char(c) if !ctrl || key.modifiers.contains(KeyModifiers::ALT) => self.insert(c.encode_utf8(&mut [0; 4])),
            _ => return false,
        }
        true
    }

    /// The rest of the word being typed.
    pub fn suggestion(&self, snapshot: &Snapshot) -> Option<String> {
        if self.text.is_empty() || self.text.ends_with(' ') || !self.at_end() || self.cycle.is_some() {
            return None;
        }
        let (from, options) = complete::options(&self.text, snapshot);
        let typed = &self.text[from..];
        // the letters already typed stay as they are
        options.first().and_then(|o| o.get(typed.len()..)).filter(|r| !r.is_empty()).map(str::to_string)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(i: &mut Input, code: KeyCode) {
        i.key(KeyEvent::new(code, KeyModifiers::NONE), &complete::tests::snapshot());
    }

    #[test]
    fn typing_history_and_tab() {
        let mut i = Input::default();
        for c in "say olá".chars() {
            press(&mut i, KeyCode::Char(c));
        }
        press(&mut i, KeyCode::Backspace);
        press(&mut i, KeyCode::Home);
        press(&mut i, KeyCode::Delete);
        assert_eq!((i.text.as_str(), i.cursor), ("ay ol", 0));
        assert_eq!(i.take().as_deref(), Some("ay ol"));
        i.insert("stop");
        i.take();
        i.insert("ga");
        press(&mut i, KeyCode::Up);
        press(&mut i, KeyCode::Up);
        assert_eq!(i.text, "ay ol");
        press(&mut i, KeyCode::Down);
        press(&mut i, KeyCode::Down);
        assert_eq!(i.text, "ga", "back to what was being typed");
        assert_eq!(i.suggestion(&complete::tests::snapshot()).as_deref(), Some("memode"));
        press(&mut i, KeyCode::Tab);
        assert_eq!(i.text, "gamemode");
        press(&mut i, KeyCode::Tab);
        assert_eq!(i.text, "gamerule");
        i.insert(" cre");
        press(&mut i, KeyCode::Tab);
        i.set("gamemode cre");
        press(&mut i, KeyCode::Tab);
        assert_eq!(i.text, "gamemode creative ");
        i.insert("al");
        press(&mut i, KeyCode::Tab);
        assert_eq!(i.text, "gamemode creative Alex ");
    }
}
