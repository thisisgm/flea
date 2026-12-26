//! Presentation words for the fuzzy jump strip: jump label, compact `3 / 14` match counter, and exit hint.
use super::jump::Jump;
use crate::g2::listing_filter::present::{StripKind, StripText, SummaryTone};
use flea::i18n::I18n;
use flea::ui_logic_listing_filter::position_of;

fn count(i18n: &I18n, value: usize) -> String {
    i18n.locale()
        .format_count(i64::try_from(value).unwrap_or(i64::MAX))
}

/// Compact `3 / 14` counter once matches have landed, or the "Jump to" label on an empty line.
pub fn summary(jump: &Jump, listing: usize, cursor: Option<usize>, i18n: &I18n) -> String {
    if jump.query().is_empty() {
        return i18n.tr("jump.label");
    }
    let Some(drawn) = jump.drawn(listing) else {
        return String::new();
    };
    let total = drawn.rows.len();
    let at = if total == 0 {
        0
    } else {
        position_of(&drawn.rows, cursor).map_or(0, |idx| idx + 1)
    };
    i18n.tr_args("jump.count", &[&count(i18n, at), &count(i18n, total)])
}

/// The strip's translated text snapshot for one pane's fuzzy jump state.
pub fn strip(jump: &Jump, listing: usize, cursor: Option<usize>, i18n: &I18n) -> StripText {
    let no_match = !jump.query().is_empty()
        && jump
            .drawn(listing)
            .is_some_and(|drawn| drawn.rows.is_empty());
    StripText {
        kind: StripKind::Jump,
        query: jump.query().to_owned().into(),
        caret: jump.typing(),
        summary: summary(jump, listing, cursor, i18n).into(),
        summary_tone: if no_match {
            SummaryTone::Warning
        } else {
            SummaryTone::Neutral
        },
        way_out: i18n.tr("filter.esc_clears").into(),
        pin: None,
        jump_clear: Some(i18n.tr("jump.clear").into()),
    }
}
