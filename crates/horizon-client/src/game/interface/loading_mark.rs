// game-module-cfg: feature = "horizon-extras"
//! Fusion's mark on the branded loading overlay, where vanilla draws Mojang's logo.

use horizon_client::level_loading::{LogoFill, logo_layout};
use mod_api::LoadingOverlayStyle;

/// Fusion's tile color, as ARGB.
const TILE: u32 = 0xFF14_161C;
/// The two squares of the mark, and where they meet.
const WARM: u32 = 0xFFFF_7A45;
const COLD: u32 = 0xFF4F_C3FF;
const CORE: u32 = 0xFFFF_FFFF;

/// Put Fusion's tile color behind the overlay (black stays when the Monochrome Logo option
/// is on), and return the mark for a GUI `w` x `h`: two squares of six units that overlap in a
/// white core of two, with a spark on each free corner.
pub(in crate::game) fn brand(
    style: &mut LoadingOverlayStyle,
    dark: bool,
    w: f32,
    h: f32,
) -> [LogoFill; 5] {
    if !dark {
        style.background = TILE;
    }
    let (_, _, _, logo_height) = logo_layout(w, h);
    let (cx, cy) = ((w as i32) / 2, (h as i32) / 2);
    let unit = (logo_height / 6).max(1);
    let square = |x: i32, y: i32, side: i32, color| {
        (
            [cx + x * unit, cy + y * unit, side * unit, side * unit],
            color,
        )
    };
    [
        square(-5, -5, 6, WARM),
        square(-1, -1, 6, COLD),
        square(-1, -1, 2, CORE),
        square(3, -4, 1, COLD),
        square(-4, 3, 1, WARM),
    ]
}
