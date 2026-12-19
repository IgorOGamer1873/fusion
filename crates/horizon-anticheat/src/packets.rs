//! Packets an unmodified client cannot send (docs/anticheat.md): no thresholds, no prediction.
//!
//! Each rule is read from vanilla 26.3's client:
//! - pitch: `Entity.turn` clamps `xRot` to -90..90 after every mouse movement, so a move packet
//!   (`PosRot`, `Rot`) never carries more;
//! - hotbar slot: `MultiPlayerGameMode.ensureHasSentCarriedItem` sends `SetCarriedItem` only when the
//!   selected slot (0 to 8) differs from the last one it sent;
//! - position: the world border cannot extend past 30,000,000 blocks, and the client collides with it.
//!
//! When unsure, a rule does not flag: the hotbar rule has no opinion on the first slot a client sends
//! (whether `carriedIndex` starts at 0 does not matter for what a client cannot send twice).

/// The world border's largest coordinate (`WorldBorder.MAX_SIZE` is twice this, centred on 0).
const MAX_COORDINATE: f64 = 30_000_000.0;

/// What a vanilla client cannot send.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Foul {
    /// A move with a pitch beyond straight up or down.
    Pitch(f32),
    /// A hotbar slot outside 0 to 8.
    SlotOutOfRange(i16),
    /// The hotbar slot the client sent last, again.
    SlotRepeated(i16),
    /// A move beyond the world's limit on x or z.
    Position(f64),
}

/// What the client sent last, per player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Packets {
    /// The last slot the client itself sent (not the server's selected slot: after
    /// `ClientboundSetHeldSlot` the client sends that slot back, which is legitimate).
    slot: Option<i16>,
}

impl Packets {
    /// A move packet's rotation: `ServerboundMovePlayerPacket.PosRot` / `Rot`.
    /// `server_set` is whether the server itself has last set a pitch beyond the range, until the
    /// client turns on its own.
    pub fn pitch(&mut self, pitch: f32, server_set: bool) -> Option<Foul> {
        (pitch.is_finite() && pitch.abs() > 90.0 && !server_set).then_some(Foul::Pitch(pitch))
    }

    /// `ServerboundSetCarriedItemPacket`.
    pub fn carried(&mut self, slot: i16) -> Option<Foul> {
        if !(0..=8).contains(&slot) {
            return Some(Foul::SlotOutOfRange(slot));
        }
        let repeated = self.slot == Some(slot);
        self.slot = Some(slot);
        repeated.then_some(Foul::SlotRepeated(slot))
    }

    /// A move packet's position (`None` where it has none).
    pub fn position(&mut self, pos: Option<[f64; 3]>) -> Option<Foul> {
        let [x, _, z] = pos?;
        [x, z]
            .into_iter()
            .find(|v| v.abs() > MAX_COORDINATE)
            .map(Foul::Position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pitch_is_judged_at_the_vanilla_clamp() {
        let mut p = Packets::default();
        assert_eq!(p.pitch(90.0, false), None);
        assert_eq!(p.pitch(-90.0, false), None);
        assert_eq!(p.pitch(91.0, false), Some(Foul::Pitch(91.0)));
        assert_eq!(p.pitch(-180.0, false), Some(Foul::Pitch(-180.0)));
        assert_eq!(p.pitch(91.0, true), None, "the server set it");
    }

    #[test]
    fn a_slot_repeats_only_against_what_the_client_sent() {
        let mut p = Packets::default();
        // The server may have put the player on slot 4: the client's first send of 4 is honest, as is
        // a first send of 0.
        assert_eq!(p.carried(4), None);
        assert_eq!(p.carried(0), None);
        assert_eq!(p.carried(8), None);
        assert_eq!(p.carried(8), Some(Foul::SlotRepeated(8)));
        assert_eq!(p.carried(3), None);
    }

    #[test]
    fn a_slot_outside_the_hotbar_flags_and_is_not_remembered() {
        let mut p = Packets::default();
        assert_eq!(p.carried(2), None);
        assert_eq!(p.carried(9), Some(Foul::SlotOutOfRange(9)));
        assert_eq!(p.carried(-1), Some(Foul::SlotOutOfRange(-1)));
        assert_eq!(p.carried(2), Some(Foul::SlotRepeated(2)));
    }

    #[test]
    fn position_is_judged_at_the_world_limit() {
        let mut p = Packets::default();
        assert_eq!(p.position(Some([29_999_999.9, 64.0, -30_000_000.0])), None);
        assert_eq!(p.position(None), None);
        assert_eq!(
            p.position(Some([0.0, 64.0, -30_000_000.5])),
            Some(Foul::Position(-30_000_000.5))
        );
        assert_eq!(
            p.position(Some([1.0e9, 5.0e9, 0.0])),
            Some(Foul::Position(1.0e9)),
            "height is not judged"
        );
    }
}
