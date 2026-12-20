// SPDX-License-Identifier: GPL-3.0-or-later
//! Fusion's name over Horizon's text, its own strings, and the language of a first start.
//!
//! Horizon's lang files stay as they are, so its updates merge cleanly: their text gets this
//! build's name as it loads, and `assets/fusion/lang/<code>.json` goes over it.
use std::collections::HashMap;

/// Text that is about Horizon itself: its servers, its mods and its shader pack format.
const ABOUT_HORIZON: [&str; 8] = [
    "horizon.multiplayer.build_mismatch",
    "horizon.perf.not_horizon",
    concat!("horizon", ".mods."), // a prefix, not a key
    "horizon.pages.mods.tooltip",
    "horizon.pages.shader_packs.tooltip",
    "A Horizon shader pack.",
    "Picks a shader pack, Horizon's",
    "Shader packs, Horizon's",
];

/// `text` with the word `Horizon` (never part of a longer word) as Fusion.
fn renamed(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("Horizon") {
        let (before, word) = rest.split_at(at);
        let after = &word["Horizon".len()..];
        out.push_str(before);
        out.push_str(if after.starts_with(char::is_alphabetic) {
            "Horizon"
        } else {
            horizon_core::release::NAME
        });
        rest = after;
    }
    out.push_str(rest);
    out
}

pub(crate) fn rebrand(map: &mut HashMap<String, String>) {
    for (key, value) in map {
        if value.contains("Horizon") && !ABOUT_HORIZON.iter().any(|k| key.starts_with(k)) {
            *value = renamed(value);
        }
    }
}

pub(crate) fn read_own(code: &str, map: &mut HashMap<String, String>) {
    let file = match code {
        "en_us" => include_str!("../../horizon-client/assets/fusion/lang/en_us.json"),
        "pt_br" => include_str!("../../horizon-client/assets/fusion/lang/pt_br.json"),
        _ => return,
    };
    crate::lang::read_lang_file(file.as_bytes(), map);
}

/// The computer's language as a game code (`pt_BR.UTF-8` is `pt_br`), from the variables a
/// desktop sets. None when there is none, or it is English or plain `C`.
pub fn system_language() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .and_then(|value| language_of(&value))
}

fn language_of(locale: &str) -> Option<String> {
    let name = locale.split(['.', '@']).next()?;
    let (language, region) = name.split_once(['_', '-'])?;
    let plain = |s: &str| (2..=3).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphabetic());
    (plain(language) && plain(region) && !language.eq_ignore_ascii_case("en"))
        .then(|| format!("{language}_{region}").to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_changes_but_never_inside_another_word() {
        assert_eq!(renamed("Horizon Settings"), "Fusion Settings");
        assert_eq!(
            renamed("Horizon's own, Horizontal"),
            "Fusion's own, Horizontal"
        );
        let mut map = HashMap::from([
            (
                "horizon.pages.settings".to_owned(),
                "Horizon Settings".to_owned(),
            ),
            (
                "horizon.perf.not_horizon".to_owned(),
                "isn't running Horizon".to_owned(),
            ),
        ]);
        rebrand(&mut map);
        assert_eq!(map["horizon.pages.settings"], "Fusion Settings");
        assert_eq!(map["horizon.perf.not_horizon"], "isn't running Horizon");
    }

    #[test]
    fn the_desktop_locale_gives_the_game_code() {
        assert_eq!(language_of("pt_BR.UTF-8").as_deref(), Some("pt_br"));
        assert_eq!(language_of("de_DE@euro").as_deref(), Some("de_de"));
        for none in ["C", "C.UTF-8", "POSIX", "en_US.UTF-8", "../x_y"] {
            assert_eq!(language_of(none), None, "{none}");
        }
    }

    #[test]
    fn the_own_strings_have_the_placeholders_of_the_english_ones() {
        let read = |text: &str| serde_json::from_str::<HashMap<String, String>>(text).unwrap();
        let mut en = read(include_str!(
            "../../horizon-client/assets/horizon/lang/en_us.json"
        ));
        en.extend(read(include_str!(
            "../../horizon-client/assets/fusion/lang/en_us.json"
        )));
        for (key, value) in read(include_str!(
            "../../horizon-client/assets/fusion/lang/pt_br.json"
        )) {
            let english = en
                .get(&key)
                .unwrap_or_else(|| panic!("{key} is not an English key"));
            for mark in ["%s", "%%"] {
                assert_eq!(
                    value.matches(mark).count(),
                    english.matches(mark).count(),
                    "{key}"
                );
            }
        }
    }
}
