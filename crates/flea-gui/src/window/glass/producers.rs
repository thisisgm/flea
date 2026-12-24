//! Explicit ground owners: unknown or inherited grounds retain their opaque floor.
pub(crate) use super::recipe::RowMarks;
use super::{Mode, Windows, INK_COUNT};
use crate::palette::Theme;
use gpui::{canvas, fill, prelude::*, App, Bounds, Hsla, IntoElement, Pixels, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Producer {
    Chrome,
    Header,
    Path,
    Tabs,
    Rail,
    Status,
    Listing,
    Body,
    Unknown,
}

const PRODUCER_COUNT: usize = Producer::Unknown as usize + 1;

impl Producer {
    pub(super) const ALL: [Self; PRODUCER_COUNT] = [
        Self::Chrome,
        Self::Header,
        Self::Path,
        Self::Tabs,
        Self::Rail,
        Self::Status,
        Self::Listing,
        Self::Body,
        Self::Unknown,
    ];
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Chrome => "chrome",
            Self::Header => "header",
            Self::Path => "path",
            Self::Tabs => "tabs",
            Self::Rail => "rail",
            Self::Status => "status",
            Self::Listing => "listing",
            Self::Body => "body",
            Self::Unknown => "unknown",
        }
    }
}

pub(crate) fn requested(window: &Window, cx: &App) -> f32 {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    let clear = cx
        .try_global::<Windows>()
        .and_then(|book| {
            book.0
                .borrow()
                .get(&window.window_handle().window_id())
                .map(|v| v.clear)
        })
        .unwrap_or(false);
    if clear {
        f32::from(theme.glass.wanted_alpha) / 255.
    } else {
        1.
    }
}

pub(crate) fn chrome_theme(window: &Window, cx: &App) -> Theme {
    let mut theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    if let Some(inks) = glass_inks(&theme, window, cx) {
        super::recipe::apply(&mut theme, inks);
    }
    theme
}

fn glass_inks(theme: &Theme, window: &Window, cx: &App) -> Option<[Hsla; INK_COUNT]> {
    if requested(window, cx) < 1. && theme.glass.automatic && theme.glass.mode == Mode::Glassy {
        theme.glass.chrome_inks
    } else {
        None
    }
}

/// Resolve glyph ink independently from fills, including selected-row washes.
pub(crate) fn text_ink(color: Hsla, window: &Window, cx: &App) -> Hsla {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    glass_inks(&theme, window, cx).map_or(color, |inks| super::recipe::lookup(&theme, inks, color))
}

/// The focused cursor row's name takes the lifted bright ink, so glass never leaves it below the row's date.
pub(crate) fn cursor_name(bright: Hsla, foreground: Hsla, window: &Window, cx: &App) -> Hsla {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    glass_inks(&theme, window, cx)
        .filter(|_| foreground == theme.foreground)
        .map_or(bright, |inks| inks[1])
}

pub(crate) fn row_marks(
    background: Hsla,
    foreground: Hsla,
    window: &Window,
    cx: &App,
) -> Option<RowMarks> {
    let theme = cx.try_global::<Theme>()?;
    if background != theme.background || foreground != theme.foreground {
        return None;
    }
    glass_inks(theme, window, cx).map(super::recipe::row_marks)
}

pub(crate) fn document_theme(window: &Window, cx: &App) -> Theme {
    let mut theme = chrome_theme(window, cx);
    if let Some(inks) = glass_inks(&theme, window, cx) {
        super::recipe::apply_document(&mut theme, inks);
    }
    theme
}

pub(crate) fn marked_wash(plate: Hsla, window: &Window, cx: &App) -> Hsla {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    if plate == theme.foreground.opacity(crate::list::MARK_FILL)
        && glass_inks(&theme, window, cx).is_some()
    {
        theme.foreground.opacity(super::MARKED_WASH)
    } else {
        plate
    }
}

pub(crate) fn drop_caption(accent: Hsla, window: &Window, cx: &App) -> Hsla {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    glass_inks(&theme, window, cx)
        .filter(|_| accent == theme.accent)
        .map_or_else(
            || {
                crate::palette::on_ground(
                    accent,
                    crate::palette::color(theme.background)
                        .mix(crate::palette::color(accent), 0.18)
                        .quantized(),
                    5.55,
                )
            },
            super::recipe::drop_caption,
        )
}

pub(crate) fn hidden_name(window: &Window, cx: &App) -> Option<Hsla> {
    let theme = cx.try_global::<Theme>()?;
    glass_inks(theme, window, cx).map(|inks| inks[super::HIDDEN_NAME_SLOT])
}

pub(crate) fn listing_hidden_name(muted: Hsla, ground: Hsla, window: &Window, cx: &App) -> Hsla {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    if ground == theme.background
        && let Some(inks) = glass_inks(&theme, window, cx)
        && (muted == theme.muted || muted == inks[2])
    {
        return inks[super::HIDDEN_NAME_SLOT];
    }
    crate::palette::hidden_name_ink(muted, ground)
}

pub(crate) fn color(owner: Producer, mut color: Hsla, window: &Window, cx: &App) -> Hsla {
    let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
    let known = color == theme.background || color == theme.surface || color == theme.chrome();
    let target = requested(window, cx);
    let overlay = owner == Producer::Rail
        && cx
            .try_global::<Windows>()
            .and_then(|book| {
                book.0
                    .borrow()
                    .get(&window.window_handle().window_id())
                    .map(|v| v.rail_overlay)
            })
            .unwrap_or(false);
    let alpha = if owner == Producer::Unknown || !known || overlay {
        1.
    } else if owner == Producer::Body {
        if target < 1. {
            0.
        } else {
            1.
        }
    } else if matches!(owner, Producer::Listing | Producer::Header) {
        if target < 1. && theme.glass.automatic && theme.glass.mode == Mode::Glassy {
            f32::from(theme.glass.wanted_list_alpha) / 255.
        } else if target < 1. && !theme.glass.automatic {
            target
        } else {
            1.
        }
    } else {
        target
    };
    color.a = alpha;
    color
}

pub(crate) fn paint(
    owner: Producer,
    bounds: Bounds<Pixels>,
    color: Hsla,
    window: &mut Window,
    cx: &App,
) {
    let color = self::color(owner, color, window, cx);
    window.paint_quad(fill(bounds, color));
    super::samples::record(owner, color, window, cx);
}

pub(crate) fn backdrop(owner: Producer, color: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| paint(owner, bounds, color, window, cx),
    )
    .absolute()
    .inset_0()
    .size_full()
}

pub(crate) fn observed(
    window: &Window,
    cx: &App,
) -> ([Option<u8>; super::samples::OWNER_COUNT], bool) {
    super::samples::observed(window, cx)
}

/// Apply the root ground behind its children and observe that same paint recipe.
pub(crate) trait BodyGround {
    fn body_ground(self, color: Hsla, window: &Window, cx: &App) -> Self;
}

impl BodyGround for gpui::Div {
    fn body_ground(self, color: Hsla, window: &Window, cx: &App) -> Self {
        let color = self::color(Producer::Body, color, window, cx);
        let body = self.bg(color);
        if super::samples::active(window, cx) {
            body.child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, cx| {
                        super::samples::record(Producer::Body, color, window, cx);
                    },
                )
                .absolute()
                .size_full(),
            )
        } else {
            body
        }
    }
}

pub(crate) fn status_backdrop(color: Hsla) -> impl IntoElement {
    backdrop(Producer::Status, color)
}
