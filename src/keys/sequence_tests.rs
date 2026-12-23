use super::{Seat, Sequence, TIMEOUT_MS};
use crate::keys::{lookup, Context, Frontend, Input, Match, CONTROL, SHIFT};

#[test]
fn vim_sequence_completes_inside_timeout_and_expires_at_timeout() {
    let seat = Seat {
        listing: 1,
        cursor: 2,
        ..Default::default()
    };
    for (arm, completed) in [
        ("cutArm", "cut"),
        ("copyArm", "copy"),
        ("pasteArm", "paste"),
        ("cursorFirstArm", "cursorFirst"),
    ] {
        let mut seq = Sequence::default();
        assert_eq!(
            seq.advance_at(arm, seat, Context::Listing, "vim", 100),
            None
        );
        assert!(seq.live_at(seat, Context::Listing, "vim", 100 + TIMEOUT_MS - 1));
        assert_eq!(seq.pending_at(100 + TIMEOUT_MS - 1), Some((arm, seat)));
        assert_eq!(
            seq.advance_at(arm, seat, Context::Listing, "vim", 100 + TIMEOUT_MS - 1),
            Some(completed)
        );
        assert_eq!(seq.pending_at(100 + TIMEOUT_MS - 1), None);

        // Armed at 500, expired at 500 + TIMEOUT_MS: must re-arm instead of completing.
        assert_eq!(
            seq.advance_at(arm, seat, Context::Listing, "vim", 500),
            None
        );
        assert!(!seq.live_at(seat, Context::Listing, "vim", 500 + TIMEOUT_MS));
        assert_eq!(seq.pending_at(500 + TIMEOUT_MS), None);
        assert_eq!(
            seq.advance_at(arm, seat, Context::Listing, "vim", 500 + TIMEOUT_MS),
            None
        );
        assert_eq!(seq.pending_at(500 + TIMEOUT_MS + 10), Some((arm, seat)));
    }
}

#[test]
fn vim_preset_binds_ctrl_shift_z_to_redo_and_keeps_ctrl_r_reload() {
    let redo = lookup(
        "vim",
        Context::Listing,
        Frontend::Gui,
        Input {
            key: "Z",
            text: "",
            modifiers: CONTROL | SHIFT,
        },
    );
    assert_eq!(redo, Match::Action("redo"));
    let reload = lookup(
        "vim",
        Context::Listing,
        Frontend::Gui,
        Input {
            key: "R",
            text: "",
            modifiers: CONTROL,
        },
    );
    assert_eq!(reload, Match::Action("reload"));
}
