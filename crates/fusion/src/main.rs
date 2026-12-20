// SPDX-License-Identifier: GPL-3.0-or-later
//! The Fusion executable.
#![forbid(unsafe_code)]

/// The game identity marker a launcher looks for, retained by `main`.
static GAME_IDENTITY: [u8; horizon_game::GAME_IDENTITY.len()] = horizon_game::GAME_IDENTITY;

fn main() {
    horizon_game::run_main(|| {
        std::hint::black_box(&GAME_IDENTITY);
        fusion::register();
        horizon_game::main();
    });
}
