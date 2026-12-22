//! The flash pane's strip, section titles and file rows, laid out by design-hig flash.png's numbers.
use super::cards::*;
use super::draw::StandIn;
use super::draw_flash::FlashTaps;
use super::flash::{
    DriveRow, ImageRow, SEL_CURSOR_EDGE, SEL_CURSOR_EDGE_LIVE, SEL_DRIVE_ROW, SEL_IMAGE_HINT,
    SEL_IMAGE_ROW,
};
use crate::g2::open_with_properties::shell::glyph;
use crate::g2::status_feedback::caption::{caseless, heading_for, Tracked};
use crate::g2::trash_browser::board::{Glyph as StripGlyph, CBTN_GLYPH, CBTN_W, HAIR, STRIP_H};
use crate::g2::trash_browser::glyph::GlyphBox;
use crate::list::Palette;
use crate::palette::Selection;
use gpui::{div, prelude::*, px, AnyElement, Div, Hsla};

/// `.row` and `.rh`: the pane's 14 inset on both sides.
pub(super) const INSET: f32 = 14.;
/// `.rh`: a 30 tall title, 3 above its first row; the first title sits 9 under the strip.
pub(super) const TITLE_H: f32 = 30.;
pub(super) const TITLE_GAP: f32 = 3.;
pub(super) const BODY_TOP: f32 = 9.;
/// A later title opens 11 under the rows above it, as the rail's `.rgap` does.
pub(super) const GROUP_GAP: f32 = 11.;
/// The refusal line: caption 12 on a 15 line, 9 under its row and 7 above what follows.
pub(super) const HINT_ABOVE: f32 = 9.;
pub(super) const HINT_LINE: f32 = 15.;
pub(super) const HINT_BELOW: f32 = 7.;
/// The drive's model column, 160 wide and 9 before the size; the size column, 102 wide.
pub(super) const DETAIL_W: f32 = 160.;
pub(super) const SIZE_W: f32 = 102.;
/// Section titles keep Omarchy's caption capitals: regular weight, 1 px tracking.
pub(super) const TRACKING: f32 = 1.;

/// The inks the rows take beyond the card tokens: the caption ink, the board's metadata ink, the strip's chrome and the selection plate with its own text and glyph inks.
#[derive(Clone, Copy)]
pub(super) struct RowInk {
    pub caption: Hsla,
    pub meta: Hsla,
    pub chrome: Hsla,
    pub marked: Hsla,
    pub marked_ink: Hsla,
    pub marked_icon: Hsla,
}

/// One drive row's inks: the plate under it, then its name, mark, model and size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DriveInks {
    pub plate: Option<Hsla>,
    pub name: Hsla,
    pub mark: Hsla,
    pub model: Hsla,
    pub size: Hsla,
}

impl RowInk {
    /// The row inks with the selection already resolved against the pane's ground for this frame.
    pub(super) fn of(palette: &Palette, chrome: Hsla, selection: Selection) -> Self {
        Self {
            caption: palette.muted,
            meta: palette.metadata,
            chrome,
            marked: selection.fill,
            marked_ink: selection.ink,
            marked_icon: selection.icon,
        }
    }

    /// FlashDriveRows.qml: off the cursor, the chosen drive keeps the selection plate and reads in its ink.
    pub(super) fn drive(&self, t: &Tokens, row: &DriveRow) -> DriveInks {
        if !row.cursor && row.selected {
            return DriveInks {
                plate: Some(self.marked),
                name: self.marked_ink,
                mark: self.marked_icon,
                model: self.marked_ink,
                size: self.marked_ink,
            };
        }
        DriveInks {
            plate: None,
            name: t.fg,
            mark: if row.dimmed { t.muted_frame } else { t.fg },
            model: if row.cursor || row.selected {
                t.fg
            } else {
                self.caption
            },
            size: t.fg,
        }
    }
}

impl StandIn {
    /// The 2 px cursor edge, flush on the pane's left, accent while the pane holds the keys.
    pub(super) fn cursor_edge(&self, draw: &Draw, focused: bool) -> Div {
        div()
            .debug_selector(|| SEL_CURSOR_EDGE.into())
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .w(px(CURSOR_EDGE))
            .bg(if focused {
                draw.t.controls.focus
            } else {
                draw.t.controls.quiet
            })
            .child(
                div()
                    .size_full()
                    .debug_selector(|| SEL_CURSOR_EDGE_LIVE.into()),
            )
    }

    /// One `.row`: the cursor rung under a 19 mark and the name.
    pub(super) fn plate(&self, draw: &Draw, cursor: bool, focused: bool) -> Div {
        self.dimmed_plate(draw, cursor, focused, false)
    }

    /// The resting step keeps its cursor shape in disabled ink.
    pub(super) fn dimmed_plate(
        &self,
        draw: &Draw,
        cursor: bool,
        focused: bool,
        resting: bool,
    ) -> Div {
        let t = draw.t;
        div()
            .relative()
            .h(draw.px(ROW_HEIGHT))
            .flex()
            .items_center()
            .pl(draw.px(INSET))
            .pr(draw.px(INSET))
            .text_color(t.fg)
            .when(cursor && focused, |d| d.bg(t.accent.opacity(ROW_WASH)))
            .when(cursor, |d| {
                d.child(
                    self.cursor_edge(draw, focused)
                        .when(resting, |edge| edge.bg(t.controls.disabled_ink)),
                )
            })
    }

    pub(super) fn name(&self, draw: &Draw, mark: Glyph, ink: Hsla, name: &str) -> [Div; 2] {
        [
            div()
                .mr(draw.px(ROW_GAP))
                .flex_none()
                .child(glyph(mark, MARK * draw.s, ink)),
            crate::row::filename::caption(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap(),
                name.to_owned(),
            ),
        ]
    }

    pub(super) fn detail(&self, draw: &Draw, ink: Hsla, text: &str) -> Div {
        draw.text(CAPTION)
            .w(draw.px(DETAIL_W))
            .mr(draw.px(ROW_GAP))
            .flex_none()
            .overflow_hidden()
            .text_ellipsis()
            .text_color(ink)
            .child(text.to_owned())
    }

    pub(super) fn size(&self, draw: &Draw, ink: Hsla, text: &str) -> Div {
        draw.text(CAPTION)
            .w(draw.px(SIZE_W))
            .flex_none()
            .flex()
            .justify_end()
            .text_color(ink)
            .child(text.to_owned())
    }

    /// The refusal under a row, at the name's column in the caption ink.
    pub(super) fn hint(&self, draw: &Draw, ink: Hsla, text: &str) -> Div {
        draw.text(CAPTION)
            .pl(draw.px(MARK_INDENT))
            .pr(draw.px(INSET))
            .pt(draw.px(HINT_ABOVE))
            .pb(draw.px(HINT_BELOW))
            .line_height(draw.px(HINT_LINE))
            .text_color(ink)
            .child(text.to_owned())
    }

    /// `.rh.title`: caption capitals in the caption ink, regular, tracked 1, at the pane's inset.
    pub(super) fn title(&self, draw: &Draw, ink: Hsla, text: &str, index: usize) -> Div {
        // The shared tracked caption the rail headings use: one shaped line, so the tracking stays 1 px.
        let letters = Tracked {
            text: heading_for(text, draw.language).into(),
            font: draw.typeface.font.clone(),
            size: draw.px(CAPTION),
            line: draw.px(HINT_LINE),
            tracking: draw.px(if caseless(draw.language) {
                0.
            } else {
                TRACKING
            }),
            color: ink,
        };
        draw.text(CAPTION)
            .debug_selector(move || format!("op2-flash-title-{index}"))
            .h(draw.px(TITLE_H))
            .mt(draw.px(if index == 0 { BODY_TOP } else { GROUP_GAP }))
            .mb(draw.px(TITLE_GAP))
            .px(draw.px(INSET))
            .flex()
            .items_center()
            .text_color(ink)
            .child(letters)
    }

    /// The IMAGE row: the image's mark and name in foreground, its size in the metadata ink until the cursor lifts it.
    pub(super) fn image_row(
        &self,
        draw: &Draw,
        ink: RowInk,
        row: &ImageRow,
        focused: bool,
        taps: &FlashTaps,
    ) -> AnyElement {
        let leaf = |ink| {
            if row.refused {
                draw.t.controls.disabled_ink
            } else {
                ink
            }
        };
        let lift = leaf(if row.cursor { draw.t.fg } else { ink.meta });
        let line = self
            .plate(draw, row.cursor, focused)
            .children(self.name(draw, row.mark(), leaf(draw.t.fg), &row.name))
            .when(!row.detail.is_empty(), |d| {
                d.child(self.detail(draw, lift, &row.detail))
            })
            .child(self.size(draw, lift, &row.size));
        let line = match &taps.image {
            Some(tap) => {
                let tap = tap.clone();
                line.id(SEL_IMAGE_ROW)
                    .debug_selector(|| SEL_IMAGE_ROW.into())
                    .on_click(move |ev, window, cx| tap(ev, window, cx))
                    .into_any_element()
            }
            None => line.into_any_element(),
        };
        if row.hint.is_empty() {
            return line;
        }
        div()
            .flex()
            .flex_col()
            .child(line)
            .child(
                self.hint(draw, ink.caption, &row.hint)
                    .debug_selector(|| SEL_IMAGE_HINT.into()),
            )
            .into_any_element()
    }

    /// A DRIVES row: the chosen or cursor drive lifts its model to foreground; a refused drive dims with its refusal under it.
    pub(super) fn drive_row(
        &self,
        draw: &Draw,
        ink: RowInk,
        at: usize,
        row: &DriveRow,
        focused: bool,
        taps: &FlashTaps,
    ) -> AnyElement {
        let inks = ink.drive(&draw.t, row);
        let leaf = |ink| {
            if row.dimmed {
                draw.t.controls.disabled_ink
            } else {
                ink
            }
        };
        let line = self
            .plate(draw, row.cursor, focused)
            .when_some(inks.plate, |d, plate| d.bg(plate).text_color(inks.name))
            .children(self.name(draw, Glyph::Drive, leaf(inks.mark), &row.name))
            .child(self.detail(draw, leaf(inks.model), &row.detail))
            .child(self.size(draw, leaf(inks.size), &row.size));
        let line = match taps.drives.get(at) {
            Some(tap) => {
                let tap = tap.clone();
                line.id((SEL_DRIVE_ROW, at))
                    .debug_selector(move || format!("{SEL_DRIVE_ROW}-{at}"))
                    .on_click(move |ev, window, cx| tap(ev, window, cx))
                    .into_any_element()
            }
            None => line.into_any_element(),
        };
        if row.hint.is_empty() {
            return line;
        }
        div()
            .flex()
            .flex_col()
            .child(line)
            .child(
                self.hint(draw, ink.caption, &row.hint)
                    .debug_selector(move || format!("op2-flash-drive-hint-{at}")),
            )
            .into_any_element()
    }

    /// The pane's own strip: Back, an unavailable Up and the title, as the Trash strip draws them.
    pub(super) fn strip(
        &self,
        draw: &Draw,
        ink: RowInk,
        title: &str,
        taps: &FlashTaps,
    ) -> AnyElement {
        let t = draw.t;
        let button = |mark: StripGlyph, enabled: bool, id: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .w(draw.px(CBTN_W))
                .h(draw.px(STRIP_H))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .child(GlyphBox {
                    glyph: mark,
                    side: CBTN_GLYPH * draw.s,
                    ink: if enabled {
                        t.fg
                    } else {
                        t.controls.disabled_ink
                    },
                })
        };
        let mut back =
            crate::controls::toolbar(button(StripGlyph::Back, true, "op2-flash-back"), t.controls);
        if let Some(tap) = &taps.back {
            let tap = tap.clone();
            back = back.on_click(move |ev, window, cx| tap(ev, window, cx));
        }
        div()
            .debug_selector(|| "op2-flash-strip".into())
            .h(draw.px(STRIP_H))
            .flex_none()
            .relative()
            .child(crate::window::glass::producers::backdrop(
                crate::window::glass::producers::Producer::Listing,
                ink.chrome,
            ))
            .child(
                draw.text(CAPTION)
                    .size_full()
                    .flex()
                    .items_center()
                    .px(draw.px(INSET))
                    .gap(draw.px(ROW_GAP))
                    .border_b(px(1.))
                    .border_color(t.fg.opacity(HAIR))
                    .text_color(t.fg)
                    .child(back)
                    .child(button(StripGlyph::Up, false, "op2-flash-up"))
                    .child(div().flex_none().child(title.to_owned())),
            )
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "draw_flash_plate_tests.rs"]
mod plate_tests;
