//! Authored map entity text. Shared by the cooker and legacy callers.
pub fn parse_entity_string(text: &str) -> Vec<Vec<(String, String)>> {
    let mut entities = Vec::new();
    let mut current: Option<Vec<(String, String)>> = None;
    let mut tokens = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '{' => {
                current = Some(Vec::new());
                tokens.clear();
            }
            '}' => {
                if let Some(pairs) = current.take() {
                    entities.push(pairs);
                }
                tokens.clear();
            }
            '"' => {
                let mut token = String::new();
                for c in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                    token.push(c);
                }
                tokens.push(token);
                if tokens.len() == 2 {
                    let value = tokens.pop().unwrap();
                    let key = tokens.pop().unwrap();
                    if let Some(pairs) = current.as_mut() {
                        pairs.push((key, value));
                    }
                }
            }
            _ => {}
        }
    }
    entities
}
