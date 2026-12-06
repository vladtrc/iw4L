extern crate alloc;

use alloc::string::String;




#[must_use]
pub fn fade_color(now: i32, start: i32, duration: i32, fade_tail: i32) -> Option<f32> {
    if start == 0 {
        return None;
    }
    let elapsed = now - start;
    if elapsed >= duration {
        return None;
    }
    let remaining = duration - elapsed;
    if fade_tail < 1 || remaining >= fade_tail {
        Some(1.0)
    } else {
        Some(remaining as f32 / fade_tail as f32)
    }
}

#[must_use]
pub fn centerprint_replace_name(template: &str, name: &str) -> String {
    if !template.contains("&&") {
        return String::from(template);
    }
    replace_and_and_one(template, name)
}

fn replace_and_and_one(template: &str, value: &str) -> String {
    template.replace("&&1", value)
}
