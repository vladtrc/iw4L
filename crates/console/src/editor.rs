#[derive(Debug, Default, Clone)]
pub struct ConsoleEditor {
    pub line: String,

    pub caret: usize,
    pub selected: usize,
    pub anchor: Option<usize>,
}

impl ConsoleEditor {
    pub fn insert(&mut self, text: &str) {
        self.delete_selection();
        let byte = char_byte(&self.line, self.caret);
        self.line.insert_str(byte, text);
        self.caret += text.chars().count();
        self.selected = 0;
    }

    pub fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.anchor?;
        let range = (anchor.min(self.caret), anchor.max(self.caret));
        (range.0 != range.1).then_some(range)
    }

    pub fn selected_text(&self) -> Option<&str> {
        let (lo, hi) = self.selection()?;
        Some(&self.line[char_byte(&self.line, lo)..char_byte(&self.line, hi)])
    }

    pub fn move_to(&mut self, caret: usize, extend: bool) {
        if extend {
            self.anchor.get_or_insert(self.caret);
        } else {
            self.anchor = None;
        }
        self.caret = caret.min(self.line.chars().count());
        self.selected = 0;
    }

    pub fn move_horizontal(&mut self, right: bool, extend: bool) {
        let caret = if let Some((lo, hi)) = self.selection().filter(|_| !extend) {
            if right { hi } else { lo }
        } else if right {
            self.caret.saturating_add(1)
        } else {
            self.caret.saturating_sub(1)
        };
        self.move_to(caret, extend);
    }

    pub fn delete_selection(&mut self) -> bool {
        let Some((lo, hi)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        self.line
            .replace_range(char_byte(&self.line, lo)..char_byte(&self.line, hi), "");
        self.caret = lo;
        self.anchor = None;
        self.selected = 0;
        true
    }

    pub fn erase(&mut self, backward: bool) {
        if self.delete_selection() {
            return;
        }
        let (lo, hi) = if backward {
            (self.caret.saturating_sub(1), self.caret)
        } else {
            (self.caret, (self.caret + 1).min(self.line.chars().count()))
        };
        self.line
            .replace_range(char_byte(&self.line, lo)..char_byte(&self.line, hi), "");
        self.caret = lo;
        self.selected = 0;
    }

    pub fn kill_word(&mut self) {
        if self.delete_selection() {
            return;
        }
        if self.caret == 0 {
            return;
        }
        let chars: Vec<char> = self.line.chars().collect();
        let mut end = self.caret;
        while end > 0 && chars[end - 1].is_whitespace() {
            end -= 1;
        }
        let mut start = end;
        while start > 0 && !chars[start - 1].is_whitespace() {
            start -= 1;
        }
        let a = char_byte(&self.line, start);
        let b = char_byte(&self.line, self.caret);
        self.line.replace_range(a..b, "");
        self.caret = start;
        self.selected = 0;
    }

    pub fn token_at_caret(&self) -> (usize, usize, String) {
        let (start, end) = token_bounds(&self.line, self.caret);
        let text = self.line.chars().skip(start).take(end - start).collect();
        (start, end, text)
    }

    pub fn arg_index(&self) -> usize {
        let chars: Vec<char> = self.line.chars().collect();
        let caret = self.caret.min(chars.len());
        let before: String = chars[..caret].iter().collect();
        let trailing_space = before.ends_with(|c: char| c.is_whitespace());
        let tokens = before.split_whitespace().count();
        if tokens == 0 {
            0
        } else if trailing_space {
            tokens
        } else {
            tokens - 1
        }
    }

    pub fn accept(&mut self, suggestions: &[String]) -> bool {
        if suggestions.is_empty() {
            return false;
        }
        self.anchor = None;
        let value = &suggestions[self.selected % suggestions.len()];
        let (start, end) = token_bounds(&self.line, self.caret);
        let a = char_byte(&self.line, start);
        let b = char_byte(&self.line, end);
        self.line.replace_range(a..b, value);
        self.caret = start + value.chars().count();
        if self.line.chars().nth(self.caret) != Some(' ') {
            self.insert(" ");
        }
        self.selected = 0;
        true
    }

    pub fn take(&mut self) -> String {
        self.anchor = None;
        self.caret = 0;
        self.selected = 0;
        std::mem::take(&mut self.line)
    }
}

pub fn char_byte(value: &str, char_index: usize) -> usize {
    value
        .char_indices()
        .nth(char_index)
        .map_or(value.len(), |(index, _)| index)
}

fn token_bounds(value: &str, caret: usize) -> (usize, usize) {
    let chars: Vec<char> = value.chars().collect();
    let mut start = caret.min(chars.len());
    while start > 0 && !chars[start - 1].is_whitespace() {
        start -= 1;
    }
    let mut end = caret.min(chars.len());
    while end < chars.len() && !chars[end].is_whitespace() {
        end += 1;
    }
    (start, end)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_selection_and_replacement() {
        let mut editor = ConsoleEditor::default();
        editor.insert("aé漢z");
        editor.move_to(1, false);
        editor.move_to(3, true);
        assert_eq!(editor.selected_text(), Some("é漢"));
        editor.insert("!");
        assert_eq!(editor.line, "a!z");
        assert_eq!(editor.caret, 2);
        editor.erase(true);
        assert_eq!(editor.line, "az");
        editor.erase(false);
        assert_eq!(editor.line, "a");
    }

    #[test]
    fn arrows_collapse_selection() {
        let mut editor = ConsoleEditor::default();
        editor.insert("abcd");
        editor.move_to(1, true);
        editor.move_horizontal(false, false);
        assert_eq!(editor.caret, 1);
        assert!(editor.selection().is_none());
    }
}
