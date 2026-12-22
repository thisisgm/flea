//! EY-297: the greyed Flash button's frame and label, against v0.3.12's DialogButton.
use super::look::{at, latte, painted, quads_at};
use super::*;
use crate::g2::archive_flash::draw_step::LABEL_INK;

/// EY-297: the greyed Flash button uses a neutral fill and disabled ink.
#[test]
fn fixchrome_ey297_the_greyed_flash_button_keeps_its_fill_and_uses_disabled_ink() {
    for theme in [Theme::default(), latte()] {
        let live = LiveFlash::with_targets(Vec::new(), false);
        LABEL_INK.with(|ink| ink.set(None));
        let (mut visual, quads, palette, scale) = painted(live, theme);
        assert_eq!(
            LABEL_INK.with(|ink| ink.get()),
            Some(palette.controls.disabled_ink),
            "the greyed Flash label uses disabled ink"
        );
        let button = at(&mut visual, "op2-flash-action");
        let quads = quads_at(&quads, button, scale);
        let want = 0.04;
        assert!(quads.iter().all(|q| q.border_widths.top.0 == 0.));
        assert!(
            quads.iter().any(|q| {
                q.background
                    .as_solid()
                    .is_some_and(|fill| (fill.a - want).abs() < 1e-3)
            }),
            "greyed Flash keeps its neutral fill"
        );
        let t = super::super::cards::Tokens::of(&palette);
        assert_eq!(
            StandIn::action_ink(&t, false),
            palette.controls.disabled_ink
        );
        assert_eq!(StandIn::action_ink(&t, true), palette.foreground);
    }
}
