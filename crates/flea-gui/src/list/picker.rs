//! The chooser reuses list rows with a leading check slot and compact foreground metadata.
use super::{
    element::{paint_mark, Shown},
    ListView, Metrics, Palette, RowStates,
};
use crate::grid::element::pictures::paint_in_slot;
use crate::row::marks::{ClipMark, Mark};
use gpui::{outline, point, px, size, App, BorderStyle, Bounds, Hsla, Pixels, Window};

/// The compact board widths are floors. Reserve a complete local YYYY-MM-DD and
/// both bold sort directions without sampling entries or resizing on sort.
pub(super) fn widths(
    state: &super::ListState,
    advance: f32,
    window: &Window,
) -> super::columns::StoredWidths {
    use super::columns::{Column, StoredWidths};
    let face = &state.typeface;
    let words = &state.view.words;
    let measure = |text: &str, font: &gpui::Font| {
        let run = super::row_text::run_of(text.len(), font);
        f32::from(
            window
                .text_system()
                .layout_line(text, face.caption, &[run], None)
                .width,
        )
    };
    let bold = face.font.clone().bold();
    let width = |label: &str, floor: f32| {
        [false, true]
            .map(|desc| measure(&crate::navigation::sort::title(label, desc), &bold))
            .into_iter()
            .fold(floor, f32::max)
            .ceil() as u32
    };
    // A fallback face can give localized digits a different advance from ASCII zero.
    let digit = (0..10)
        .filter_map(|n| char::from_u32(words.locale.zero_digit as u32 + n))
        .map(|digit| measure(&digit.to_string(), &face.font))
        .fold(advance, f32::max);
    let date = (8. * digit + 2. * measure("-", &face.font)).max(10. * advance);
    StoredWidths::default()
        .with(Column::Size, width(&words.size, 70_f32.max(9. * advance)))
        .with(Column::Date, width(&words.modified, 80_f32.max(date)))
}

pub fn check_size(small: f32, hairline: f32) -> f32 {
    small + hairline + 4. * hairline
}

pub fn leading(view: &ListView, metrics: &Metrics) -> f32 {
    if view.picker == Some(true) {
        check_size(metrics.mark / super::MARK_RATIO as f32, metrics.hairline) + metrics.gap
    } else {
        0.
    }
}

pub fn checkbox(
    bounds: Bounds<Pixels>,
    checked: bool,
    palette: &Palette,
    window: &mut Window,
    cx: &mut App,
) {
    let ink = if checked {
        palette.accent_frame
    } else {
        crate::presentation::frames::Frames::from_palette(palette, crate::compositor::corner(cx))
            .ink
    };
    let mut frame = outline(bounds, ink, BorderStyle::Solid);
    frame.border_widths = px(2.).into();
    frame.corner_radii = px(crate::compositor::corner(cx) / 2.).into();
    window.paint_quad(frame);
    if checked {
        let inset = px(4.);
        let inner = Bounds::new(
            bounds.origin + point(inset, inset),
            size(
                (bounds.size.width - inset * 2.).max(px(0.)),
                (bounds.size.height - inset * 2.).max(px(0.)),
            ),
        );
        if let Some((key, data)) = crate::g2::settings_pages::glyphs::svg("check") {
            let _ = window.paint_svg(
                inner,
                key,
                Some(data),
                gpui::TransformationMatrix::unit(),
                palette.accent,
                cx,
            );
        }
    }
}

// Only a chooser row of the chosen kind draws a check slot; a nested row's depth step is never one.
pub(super) fn paint_check(
    shown: &Shown,
    view: &ListView,
    metrics: Metrics,
    palette: Palette,
    origin: (Pixels, Pixels, Option<&flea::protocol::RowFacts>),
    window: &mut Window,
    cx: &mut App,
) -> usize {
    let (left, top, row) = origin;
    let check = leading(view, &metrics);
    if check <= 0.
        || !row.is_some_and(|row| {
            flea::ui_logic_picker_listing::directory(row.dir, row.mode, &row.icon)
                == view.picker_directory
        })
    {
        return 0;
    }
    let side = check - metrics.gap;
    checkbox(
        Bounds::new(
            point(left + px(metrics.pad), top + px((metrics.row - side) / 2.)),
            size(px(side), px(side)),
        ),
        shown.state.selected,
        &palette,
        window,
        cx,
    );
    1
}

impl super::RowState {
    pub(super) fn wash(self, palette: &Palette, focused: bool) -> Option<Hsla> {
        if self.selected {
            Some(palette.selection.fill)
        } else if self.drop_target || (self.cursor && focused) {
            Some(palette.accent.opacity(super::CURSOR_WASH))
        } else if self.cursor {
            Some(palette.foreground.opacity(super::GREY_CURSOR))
        } else if self.hover_lit {
            Some(palette.foreground.opacity(super::HOVER))
        } else {
            None
        }
    }
}

/// Dual starts with the muted frame except for the current pane's cursor.
pub(super) fn mark_ink(
    shown: &Shown,
    view: &ListView,
    palette: Palette,
    states: &RowStates,
    icons: &mut crate::palette::RowIcons,
    wash: Option<Hsla>,
) -> crate::palette::RowIcon {
    let state = shown.state;
    if state.selected && view.picker.is_none() {
        return crate::palette::RowIcon::plain(
            palette
                .selection
                .file_icon(shown.clip == Some(ClipMark::Cut)),
        );
    }
    let ink = if view.dual {
        if state.cursor && !states.other_pane {
            palette.foreground
        } else {
            palette.muted_frame
        }
    } else if state.lifted() {
        palette.foreground
    } else {
        palette.metadata_frame
    };
    let ink = if shown.clip == Some(ClipMark::Cut) {
        ink.opacity(super::CUT_DIM)
    } else {
        ink
    };
    icons.on(ink, wash, None)
}

pub(super) fn paint_icon(
    shown: &Shown,
    layout: (&ListView, Metrics),
    ink: crate::palette::RowIcon,
    origin: (Pixels, Pixels, Option<&flea::protocol::RowFacts>),
    captured: (
        &std::cell::RefCell<Vec<crate::row::language_capture::Painted>>,
        f32,
    ),
    window: &mut Window,
    cx: &mut App,
) -> (usize, usize) {
    let (view, metrics) = layout;
    let (left, top, row) = origin;
    let offset =
        leading(view, &metrics) + row.map_or(0., |row| super::outline::indent(row, &metrics));
    let cut = shown.clip == Some(ClipMark::Cut);
    if let Some(picture) = &shown.picture {
        let side = if view.dual {
            metrics.mark
        } else {
            metrics.slot
        };
        let slot = Bounds::new(
            point(
                left + px(metrics.pad + offset + (metrics.slot - side) / 2.),
                top + px((metrics.row - side) / 2.),
            ),
            size(px(side), px(side)),
        );
        paint_in_slot(picture, slot, window);
        return (1, 1);
    }
    let at = point(
        left + px(metrics.pad + offset + (metrics.slot - metrics.mark) / 2.),
        top + px((metrics.row - metrics.mark) / 2.),
    );
    let mark = row
        .and_then(|row| super::outline::mark(view, row))
        .or_else(|| shown.prepared.as_ref().map(|prepared| prepared.mark))
        .unwrap_or(Mark::File);
    let (key, data) = mark.svg();
    let slot = Bounds::new(at, size(px(metrics.mark), px(metrics.mark)));
    let ink = ink.prepare(slot, window);
    if paint_mark(key.clone(), data, at, metrics.mark, ink, window, cx) && row.is_some() {
        captured
            .0
            .borrow_mut()
            .push(crate::row::language_capture::Painted {
                index: shown.index,
                key,
                data,
                ink,
                slot,
                label_x: captured.1,
                cursor: shown.state.cursor,
                hovered: shown.state.hovered,
                cut,
                opacity: ink.a,
            });
    }
    (1, 0)
}
