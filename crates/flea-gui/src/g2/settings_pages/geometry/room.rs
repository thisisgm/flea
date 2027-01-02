use super::{
    Scale, BORDER, CAPTION_SHARE, CHECK, FADE, GAP, GROUP_ACTION_GAP, GROUP_BOTTOM, GROUP_LINE,
    LAYOUT_SLACK, MARK_SLOT, PAD_X, VALUE_SHARE, VIEW_MARK,
};
use crate::controls::SegmentedTrack;
use flea::ui_logic_settings_pages::{
    pages::column_grip,
    rows::{Kind, Row},
    visible, Text,
};

/// Minimum pane width before overflowing captions stack under their label; keeps compact tiny windows single-line.
const STACK_CAPTION_MIN_PANE: f32 = 240.;

/// Heading layout mode for `Kind::Group` rows, shared between paint and height/scroll geometry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GroupLayoutKind {
    /// Plain heading or inline search-result heading (fits beside section label on one line).
    #[default]
    Plain,
    /// Master checkbox heading on a section page.
    Master,
    /// Group action button rendered inline beside the heading.
    InlineAction,
    /// Group action button stacked onto a second row below the heading.
    StackedAction,
    /// Search-result section label stacked onto a bounded second line below the heading.
    StackedSection,
}

impl GroupLayoutKind {
    pub fn default_for(row: &Row) -> Self {
        if row.kind != Kind::Group {
            Self::Plain
        } else if row.master {
            Self::Master
        } else if !row.action.is_empty() {
            Self::InlineAction
        } else {
            Self::Plain
        }
    }

    pub fn title_height(self, lines: f32, s: Scale) -> f32 {
        let action_h = s.segment_pill().max(crate::controls::HIT_MIN);
        match self {
            Self::Master => s.even(CHECK).max(s.line(GROUP_LINE) * lines),
            Self::StackedAction => s.line(GROUP_LINE) * lines + s.of(GROUP_ACTION_GAP) + action_h,
            Self::StackedSection => {
                s.line(GROUP_LINE) * lines + s.of(GROUP_ACTION_GAP) + s.line(GROUP_LINE)
            }
            Self::InlineAction => action_h.max(s.line(GROUP_LINE) * lines),
            Self::Plain => s.line(GROUP_LINE) * lines,
        }
    }
}

/// Actionable vertical band `(band_top, band_bottom)` for a row: for a `StackedAction` group
/// heading, the painted action plate; for all other rows, the full row span.
pub fn actionable_band(
    row: &Row,
    row_top: f32,
    row_height: f32,
    group: GroupLayoutKind,
    s: Scale,
) -> (f32, f32) {
    let row_bottom = row_top + row_height;
    if row.kind == Kind::Group && group == GroupLayoutKind::StackedAction {
        let action_h = s.segment_pill().max(crate::controls::HIT_MIN);
        let band_bottom = (row_bottom - s.line(GROUP_BOTTOM)).clamp(row_top, row_bottom);
        let band_top = (band_bottom - action_h).clamp(row_top, band_bottom);
        (band_top, band_bottom)
    } else {
        (row_top, row_bottom)
    }
}

/// Scroll target for `cursor`, prioritizing the actionable plate band when a `StackedAction`
/// group heading is taller than `viewport` and preserving `geometry::reveal` otherwise.
pub fn reveal_with_groups(
    rows: &[Row],
    heights: &[f32],
    groups: &[GroupLayoutKind],
    cursor: usize,
    scroll: f32,
    viewport: f32,
    s: Scale,
) -> f32 {
    let (Some(row), Some(&height)) = (rows.get(cursor), heights.get(cursor)) else {
        return super::reveal(rows, heights, cursor, scroll, viewport, s);
    };
    let group = groups
        .get(cursor)
        .copied()
        .unwrap_or_else(|| GroupLayoutKind::default_for(row));
    if row.kind != Kind::Group
        || group != GroupLayoutKind::StackedAction
        || height <= viewport
        || viewport <= 0.
    {
        return super::reveal(rows, heights, cursor, scroll, viewport, s);
    }
    let total: f32 = heights.iter().sum();
    let most = (total - viewport).max(0.);
    let row_top: f32 = heights.iter().take(cursor).sum();
    let row_bottom = row_top + height;
    let (band_top, band_bottom) = actionable_band(row, row_top, height, group, s);
    let min_scroll = (band_bottom - viewport).max(0.);
    let max_scroll = band_top.min(most);
    if min_scroll > max_scroll {
        return band_top.clamp(0., most);
    }
    let fade = if total - row_bottom > BORDER {
        s.of(FADE)
    } else {
        0.
    };
    let target_bottom = row_bottom + fade;
    let desired = (target_bottom - viewport).clamp(min_scroll, max_scroll);
    if band_top < scroll || target_bottom > scroll + viewport {
        return desired;
    }
    scroll.clamp(0., most)
}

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
        fixed.push(s.action_slot());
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
