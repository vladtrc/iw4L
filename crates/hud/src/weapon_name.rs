use assets::{BoundWeapons, PreparedLocalizedStrings};

pub(crate) fn localized_weapon_name(
    viewmodel_index: u32,
    weapons: Option<&BoundWeapons<'_>>,
    strings: Option<&PreparedLocalizedStrings>,
) -> Option<String> {
    let Some(weapons) = weapons else {
        diag::warn_once!(Ui, "no weapon catalog is loaded");
        return None;
    };
    let Some(key) = weapons.registry().display_name_key_of(viewmodel_index) else {
        diag::warn_once!(
            Ui,
            "weapon index {viewmodel_index} carries no display-name key"
        );
        return None;
    };

    let Some(strings) = strings else {
        diag::warn_once!(Ui, "no localized string table is loaded");
        return None;
    };
    let text = match weapons.registry().identity_namespace_of(viewmodel_index) {
        Some(namespace) => strings.0.text_in(namespace, key),
        None => strings.0.text(key),
    };
    match text {
        Some(text) => {
            let mut name = text.to_owned();
            for key in weapons
                .registry()
                .attachment_caption_keys_of(viewmodel_index)
            {
                let caption = match weapons.registry().identity_namespace_of(viewmodel_index) {
                    Some(namespace) => strings.0.text_in(namespace, key),
                    None => strings.0.text(key),
                };
                if let Some(caption) = caption {
                    name.push(' ');
                    name.push_str(caption);
                }
            }
            Some(name)
        }
        None => {
            diag::warn_once!(
                Ui,
                "key `{key}` has no row in the loaded language",
                key = key.to_owned()
            );
            None
        }
    }
}

pub(crate) fn with_supported_glyphs<'a>(
    font: &asset_game::FontDef,
    text: &'a str,
) -> std::borrow::Cow<'a, str> {
    let cyrillic = |letter: char| matches!(letter, 'А'..='я' | 'Ё' | 'ё');
    if !text
        .chars()
        .filter(|&letter| cyrillic(letter))
        .any(|letter| {
            font.glyph(letter as u32)
                .is_none_or(|glyph| u32::from(glyph.letter) != letter as u32)
        })
    {
        return text.into();
    }

    // A cross-family weapon can have Russian captions on an English HUD atlas.
    const LATIN: [&str; 32] = [
        "a", "b", "v", "g", "d", "e", "zh", "z", "i", "y", "k", "l", "m", "n", "o", "p", "r", "s",
        "t", "u", "f", "kh", "ts", "ch", "sh", "shch", "", "y", "", "e", "yu", "ya",
    ];
    let mut readable = String::with_capacity(text.len());
    for letter in text.chars() {
        let latin = match letter {
            'А'..='Я' => LATIN[(letter as u32 - 'А' as u32) as usize],
            'а'..='я' => LATIN[(letter as u32 - 'а' as u32) as usize],
            'Ё' | 'ё' => "yo",
            _ => {
                readable.push(letter);
                continue;
            }
        };
        if letter.is_uppercase()
            && let Some((first, rest)) = latin.split_at_checked(1)
        {
            readable.push_str(&first.to_ascii_uppercase());
            readable.push_str(rest);
        } else {
            readable.push_str(latin);
        }
    }
    readable.into()
}
