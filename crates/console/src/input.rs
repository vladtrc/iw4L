pub fn normalize_command_paste(text: &str) -> String {
    text.chars()
        .map(|c| if matches!(c, '\r' | '\n') { ' ' } else { c })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptCopy {
    Ignored,

    Copied,

    Failed(String),
}

pub fn copy_prompt_selection(
    selected: Option<&str>,
    write: impl FnOnce(&str) -> Result<(), String>,
) -> PromptCopy {
    let Some(text) = selected.filter(|s| !s.is_empty()) else {
        return PromptCopy::Ignored;
    };
    match write(text) {
        Ok(()) => PromptCopy::Copied,
        Err(error) => PromptCopy::Failed(error),
    }
}

pub fn copy_prompt_echo(result: &PromptCopy) -> Option<String> {
    match result {
        PromptCopy::Ignored => None,
        PromptCopy::Copied => Some("Text copied".to_owned()),
        PromptCopy::Failed(error) => Some(format!("clipboard write failed: {error}")),
    }
}

pub fn ordered_char_range(a: usize, b: usize) -> (usize, usize) {
    if a <= b { (a, b) } else { (b, a) }
}

pub fn slice_char_range(text: &str, a: usize, b: usize) -> &str {
    let (lo, hi) = ordered_char_range(a, b);
    let mut indices = text.char_indices().map(|(i, _)| i);
    let start = indices.nth(lo).unwrap_or(text.len());
    let end = if hi == lo {
        start
    } else {
        text.char_indices()
            .map(|(i, _)| i)
            .nth(hi)
            .unwrap_or(text.len())
    };
    &text[start..end]
}

pub fn word_bounds(text: &str, at: usize) -> (usize, usize) {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return (0, 0);
    }
    let at = at.min(chars.len().saturating_sub(1));
    let word = |c: char| !c.is_whitespace();
    let want = word(chars[at]);
    let mut lo = at;
    let mut hi = at + 1;
    while lo > 0 && word(chars[lo - 1]) == want {
        lo -= 1;
    }
    while hi < chars.len() && word(chars[hi]) == want {
        hi += 1;
    }
    (lo, hi)
}
