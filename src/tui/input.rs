use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

#[derive(Debug, Clone, Default)]
pub struct Input {
    pub text: String,
    pub cursor: usize,
}

impl Input {
    pub fn new(text: &str) -> Input {
        Input { text: text.into(), cursor: text.chars().count() }
    }

    fn byte(&self, at: usize) -> usize {
        self.text.char_indices().nth(at).map_or(self.text.len(), |(i, _)| i)
    }

    pub fn on_key(&mut self, key: KeyEvent) -> bool {
        let len = self.text.chars().count();
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char(c) if ctrl => match latin(c) {
                'u' => {
                    self.text.clear();
                    self.cursor = 0;
                    return true;
                }
                'a' => self.cursor = 0,
                'e' => self.cursor = len,
                _ => {}
            },
            KeyCode::Char(c) if !c.is_control() => {
                let at = self.byte(self.cursor);
                self.text.insert(at, c);
                self.cursor += 1;
                return true;
            }
            KeyCode::Backspace if self.cursor > 0 => {
                self.cursor -= 1;
                let at = self.byte(self.cursor);
                self.text.remove(at);
                return true;
            }
            KeyCode::Delete if self.cursor < len => {
                let at = self.byte(self.cursor);
                self.text.remove(at);
                return true;
            }
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(len),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = len,
            _ => {}
        }
        false
    }
}

pub fn latin(c: char) -> char {
    const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбю";
    const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,.";
    let c = c.to_lowercase().next().unwrap_or(c);
    match RU.chars().position(|r| r == c) {
        Some(i) => EN.chars().nth(i).unwrap_or(c),
        None => c,
    }
}

impl Input {
    pub fn window(&self, width: usize) -> (String, usize) {
        use unicode_width::UnicodeWidthChar;
        let chars: Vec<char> = self.text.chars().collect();
        let size = |c: &char| c.width().unwrap_or(0);
        let mut start = 0;
        while chars[start..self.cursor].iter().map(size).sum::<usize>() >= width.max(1) {
            start += 1;
        }
        let mut used = 0;
        let text = chars[start..]
            .iter()
            .take_while(|c| {
                used += size(c);
                used <= width
            })
            .collect();
        (text, chars[start..self.cursor].iter().map(size).sum())
    }
}
