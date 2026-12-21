// SPDX-License-Identifier: GPL-3.0-or-later
//! Fusion: Horizon's game platform with Fusion's own parts plugged in.
//!
//! Left out on purpose, because they are Horizon's own services: the "I'm playing" ping, the
//! official server in the list, the Discord application, cosmetics and shared performance captures.
//! Play with Friends stays: it connects the two computers directly (docs/play-with-friends.md).
#![forbid(unsafe_code)]

mod mod_audio;

use horizon_platform::hooks::{self, Hooks};
use horizon_platform::{lang, pages, settings};

const ICON_PNG: &[u8] = include_bytes!("../icons/fusion-64.png");

const PARTS: [&dyn Hooks; 3] = [
    &horizon_friends::game::HOOKS,
    &horizon_name_tag::HOOKS,
    &horizon_pregen::HOOKS,
];
const STORES: [&dyn settings::Store; 3] = [
    &horizon_name_tag::SETTING,
    &horizon_pregen::SETTING,
    &mod_audio::SETTING,
];
const PAGES: [&dyn pages::Page; 3] = [
    &horizon_name_tag::SECTION,
    &horizon_pregen::SECTION,
    &mod_audio::SECTION,
];

/// The built-in mods' text.
static MOD_TEXT: &lang::Files = &[
    (
        "en_us",
        include_str!("../../../extras/mods/zoom/assets/zoom/lang/en_us.json"),
    ),
    (
        "en_us",
        include_str!("../../../extras/mods/fps-overlay/assets/fps_overlay/lang/en_us.json"),
    ),
    (
        "en_us",
        include_str!("../../../extras/mods/coords-hud/assets/coords_hud/lang/en_us.json"),
    ),
    (
        "en_us",
        include_str!("../../../extras/mods/keystrokes/assets/keystrokes/lang/en_us.json"),
    ),
    ("pt_br", include_str!("../lang/mods_pt_br.json")),
];

fn no_legacy(_: &str, _: &mut dyn FnMut(&str, bool), _: &mut dyn FnMut(&str, String)) {}

macro_rules! builtin {
    ($mod:ident) => {
        horizon_game::register_builtin_mod(horizon_game::BuiltinMod {
            built: $mod::BUILT,
            manifest_toml: $mod::MANIFEST_TOML,
            entry: $mod::entry,
            legacy_preferences: no_legacy,
        })
    };
}

/// Registers Fusion's parts. Called once, before the game starts.
pub fn register() {
    horizon_game::set_icon_png(ICON_PNG);
    horizon_game::give_menu_look();
    horizon_game::register_builtin_mod(horizon_game::BuiltinMod {
        built: horizon_inventory::BUILT,
        manifest_toml: horizon_inventory::MANIFEST_TOML,
        entry: horizon_inventory::entry,
        legacy_preferences: horizon_inventory::settings::legacy_preferences,
    });
    builtin!(fusion_mod_zoom);
    builtin!(fusion_mod_fps_overlay);
    builtin!(fusion_mod_coords_hud);
    builtin!(fusion_mod_keystrokes);
    builtin!(fusion_mod_java_bridge);
    let late = PARTS.into_iter().map(hooks::register);
    let late = late.chain(STORES.into_iter().map(settings::register));
    let late = late.chain(PAGES.into_iter().map(pages::register));
    for result in late.chain([lang::register(MOD_TEXT)]) {
        if let Err(e) = result {
            log::warn!("Fusion: an in-game part did not register: {e}");
        }
    }
}
