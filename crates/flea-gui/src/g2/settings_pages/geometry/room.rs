use super::{
    Scale, CAPTION_SHARE, CHECK, GAP, GRIP_W, LAYOUT_SLACK, MARK_SLOT, PAD_X, VALUE_SHARE,
    VIEW_MARK,
};
use crate::controls::SegmentedTrack;
use flea::ui_logic_settings_pages::{
    pages::column_grip,
    rows::{Kind, Row},
    visible, Text,
};

/// Minimum pane width before overflowing captions stack under their label; keeps compact tiny windows single-line.
const STACK_CAPTION_MIN_PANE: f32 = 240.;

/// What a control row gives its label, value and caption, in SettingsRow.qml's order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub label: f32,
    /// The value's widest draw, under VALUE_SHARE and never into the label's longest word.
    pub value: f32,
    /// The caption's widest draw, under CAPTION_SHARE and never into the label's longest word.
    pub caption: f32,
    pub stacked: bool,
    pub stacked_caption: bool,
}

/// A control row's room: the fixed parts come off first, then the value and the caption take what the label's longest `word` leaves, so a label wraps between words and never inside one.
pub fn control_room(
    row: &Row,
    segment: bool,
    width: f32,
    s: Scale,
    word: f32,
    body: impl Fn(&Text) -> f32,
    caption: impl Fn(&Text) -> f32,
) -> Room {
    let segment = row.kind == Kind::Choice && segment && row.labels.len() > 1;
    let steps = row.kind == Kind::Choice && !segment;
    let mut fixed = Vec::new();
    if segment && visible::marks(row) {
        let count = row.labels.len();
        fixed.push(SegmentedTrack::width(
            s.segments(),
            (0..count).map(|_| s.even(VIEW_MARK)),
            count,
        ));
    } else if segment {
        let count = row.labels.len();
        fixed.push(SegmentedTrack::width(
            s.segments(),
            row.labels.iter().map(&caption),
            count,
        ));
    }
    if steps || (row.kind == Kind::Action && !row.inert) || row.kind == Kind::Lock {
        fixed.push(s.of(MARK_SLOT));
    }
    if column_grip(row) {
        fixed.push(s.even(GRIP_W));
    }
    if row.kind == Kind::Check {
        fixed.push(s.even(CHECK));
    }
    let mut free =
        width - s.label_x() - s.of(PAD_X) - fixed.iter().map(|part| part + s.of(GAP)).sum::<f32>();
    let mut room = Room {
        label: 0.,
        value: 0.,
        caption: 0.,
        stacked: false,
        stacked_caption: false,
    };
    // A clamped value or caption leaves the word plus the slack the label keeps in hand, so its box still holds the word.
    let word = word + 2. * LAYOUT_SLACK;
    if matches!(row.kind, Kind::Fact | Kind::Action)
        || steps
        || (row.kind == Kind::Check && !row.value.is_empty())
    {
        room.value = (width * VALUE_SHARE).min((free - s.of(GAP) - word).max(0.));
        let value = body(&row.value);
        let shortcut_cap = s.of(24.);
        let inline_shortcut = row.kind == Kind::Action
            && !row.value.is_empty()
            && value > 0.
            && value <= shortcut_cap
            && free - s.of(GAP) - value >= s.of(60.);
        if inline_shortcut && room.value < value {
            room.value = value.ceil();
        }
        let action_summary =
            row.kind == Kind::Action && matches!(row.value, Text::List(_)) && !row.value.is_empty();
        let fact_overflow = row.kind == Kind::Fact
            && !row.value.is_empty()
            && !row.elide_head
            && value > room.value;
        let action_overflow = row.kind == Kind::Action
            && !row.value.is_empty()
            && !row.id.is_empty()
            && row.id != "startFolder"
            && !matches!(row.value, Text::List(_))
            && !inline_shortcut
            && value > room.value;
        let min_action_value = s.of(80.);
        // Use the longest choice so switching values does not move the label between layouts;
        // stack action summaries, overflowing non-path facts/actions when single-line room collapses.
        if row.caption.is_empty()
            && !row.elide_right
            && ((steps
                && (value > room.value || row.labels.iter().any(|label| body(label) > room.value)))
                || (action_summary
                    && free >= min_action_value
                    && room.value < value.min(min_action_value))
                || fact_overflow
                || action_overflow)
        {
            room.stacked = true;
            room.value = (free - LAYOUT_SLACK).floor().max(1.);
        } else {
            free -= value.min(room.value) + s.of(GAP);
        }
    }
    if !row.caption.is_empty() {
        let inline = (width * CAPTION_SHARE)
            .round()
            .min((free - s.of(GAP) - word).max(0.));
        let cap_w = caption(&row.caption);
        if !row.elide_right
            && !room.stacked
            && cap_w > inline
            && width >= STACK_CAPTION_MIN_PANE
            && free >= s.of(100.).max(100.)
        {
            room.stacked_caption = true;
            room.caption = (free - LAYOUT_SLACK).floor().max(1.);
        } else {
            room.caption = inline;
            free -= cap_w.min(room.caption) + s.of(GAP);
        }
    }
    room.label = free - LAYOUT_SLACK;
    room
}
