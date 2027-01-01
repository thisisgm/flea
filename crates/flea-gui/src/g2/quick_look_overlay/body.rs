//! What Quick Look shows for one subject, each kind as its board draws it; every string is already translated.
use super::{doc::View, glyph::Glyph};
use flea::i18n::I18n;
use flea::ui_logic_preview_core::{
    compare::DiffRow,
    kinds::{self, State},
    rect::Shape,
    swap::js_round,
};
use std::path::PathBuf;

/// preview.nameBar: whether plain pictures, video and audio draw Quick Look's header bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MediaNameBar {
    #[default]
    Hidden,
    Shown,
}

impl MediaNameBar {
    pub(crate) fn is_shown(self) -> bool {
        self == Self::Shown
    }

    pub(crate) fn of(data: &flea::jsondoc::Json) -> Self {
        let on = data
            .get("preview")
            .and_then(|preview| preview.get("nameBar"))
            .and_then(flea::jsondoc::Json::as_bool)
            == Some(true);
        if on {
            Self::Shown
        } else {
            Self::Hidden
        }
    }
}

/// A bar control left of Close, as the PDF strip lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    pub glyph: Glyph,
    pub enabled: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Pending,
    /// ql-text: the lines under the bar; count is the bar's muted tail, "4 lines".
    Text {
        lines: Vec<String>,
        count: String,
    },
    /// ql-image: the picture alone on the background, fit to the card.
    Image {
        path: PathBuf,
        w: f64,
        h: f64,
    },
    /// ql-symlink: the target's picture under a bar naming the link and the target in the metadata ink.
    Link {
        path: PathBuf,
        w: f64,
        h: f64,
        target: String,
    },
    /// ql-raw: the embedded picture over its muted caption band.
    Raw {
        path: PathBuf,
        w: f64,
        h: f64,
        caption: String,
    },
    /// ql-unsupported (calm, framed card, no bar) or ql-error (the kind's bar and controls, the error mark).
    CannotShow {
        sentence: String,
        error: bool,
        controls: Vec<Control>,
    },
    /// compare: the title, Copy Patch and the patch rows.
    Diff {
        title: String,
        copy: String,
        rows: Vec<DiffRow>,
    },
    /// compare-binary, compare-identical, compare-large: the title and why there is no patch.
    Refused {
        title: String,
        sentence: String,
    },
    /// Every other board kind: the view the preview column mounts for it, sized to the card.
    Doc(super::doc::Doc),
}

impl Body {
    pub(super) fn picture_path(&self) -> Option<&std::path::Path> {
        match self {
            Self::Image { path, .. } | Self::Link { path, .. } | Self::Raw { path, .. } => {
                Some(path)
            }
            _ => None,
        }
    }

    /// The can't-show card for a refused preview: a failed read keeps the kind's bar, its strip and the error mark.
    pub fn cannot_show(
        i18n: &I18n,
        state: State,
        too_large: bool,
        failed: bool,
        controls: Vec<Control>,
    ) -> Option<Self> {
        let key = kinds::cannot_show_key(state, too_large, failed)?;
        Some(Self::CannotShow {
            sentence: i18n.tr(key),
            error: !too_large && (failed || state == State::Error),
            controls,
        })
    }

    pub fn has_bar(&self) -> bool {
        match self {
            Self::Doc(doc) => doc.has_bar(),
            _ => !matches!(
                self,
                Self::Image { .. } | Self::Raw { .. } | Self::CannotShow { error: false, .. }
            ),
        }
    }

    /// The text, unsupported and compare cards are framed surfaces; a picture or a document pane fills a bare background.
    pub fn framed(&self, cx: &gpui::App) -> bool {
        if let Self::Doc(doc) = self {
            return doc.framed(cx);
        }
        matches!(
            self,
            Self::Text { .. }
                | Self::Diff { .. }
                | Self::Refused { .. }
                | Self::CannotShow { error: false, .. }
        )
    }

    pub fn doc(&self) -> Option<&super::doc::Doc> {
        match self {
            Self::Doc(doc) => Some(doc),
            _ => None,
        }
    }

    pub fn is_compare(&self) -> bool {
        matches!(self, Self::Diff { .. } | Self::Refused { .. })
    }

    pub fn offers_open_with(&self) -> bool {
        matches!(self, Self::CannotShow { .. })
    }

    pub fn controls(&self) -> &[Control] {
        match self {
            Self::CannotShow { controls, .. } => controls,
            _ => &[],
        }
    }
}

/// The file Quick Look is open on: its name, the icon and mode its kind mark comes from, and its body.
#[derive(Clone, Debug, PartialEq)]
pub struct Subject {
    pub name: String,
    pub hidden: bool,
    pub icon: String,
    pub mode: u32,
    pub state: State,
    pub shape: Shape,
    pub body: Body,
}

impl Subject {
    /// QuickLookBar's language mark, and CompareView's own mark for a comparison.
    pub fn mark(&self) -> Glyph {
        self.mark_with_languages(true)
    }

    /// The model view wears the cube; comparisons and other files keep their Markdown, language or kind mark.
    pub fn mark_with_languages(&self, languages: bool) -> Glyph {
        if self
            .body
            .doc()
            .is_some_and(|doc| matches!(doc.view, View::Model(_)))
        {
            return Glyph::Cube;
        }
        if self.body.is_compare() && flea::ui_logic_preview_core::kinds::is_markdown(&self.name) {
            return Glyph::Markdown;
        }
        if self.body.is_compare() {
            return Glyph::kind(&self.icon, self.mode);
        }
        Glyph::Row(crate::row::marks::Mark::for_file(
            &self.name,
            self.mode & 0o170000 == 0o040000,
            self.mode,
            &self.icon,
            languages,
        ))
    }
}

impl super::QuickLook {
    pub(super) fn picture_has_bar(&self, body: &Body) -> bool {
        matches!(body, Body::Link { .. })
            || (self.name_bar.is_shown() && matches!(body, Body::Image { .. } | Body::Raw { .. }))
    }

    pub(super) fn body_has_bar(&self, body: &Body) -> bool {
        self.picture_has_bar(body)
            || body.has_bar()
            || (self.name_bar.is_shown()
                && body
                    .doc()
                    .is_some_and(|doc| matches!(doc.view, View::Media(_))))
    }

    /// The body the card actually renders: refused pictures and refused documents become a can't-show card.
    pub(super) fn shown_body<'a>(
        &self,
        subject: &'a Subject,
        refusal: Option<super::raster::RasterRefusal>,
        cx: &gpui::App,
    ) -> std::borrow::Cow<'a, Body> {
        use super::raster::RasterRefusal;
        use std::borrow::Cow;
        match (&subject.body, refusal) {
            // With no sandbox nothing was decoded, and the card says so rather than calling the file unreadable.
            (
                Body::Image { .. } | Body::Link { .. } | Body::Raw { .. },
                Some(RasterRefusal::NoSandbox),
            ) => Cow::Owned(Body::CannotShow {
                sentence: self.i18n.tr("actions.preview.no_sandbox"),
                error: true,
                controls: Vec::new(),
            }),
            (Body::Image { .. } | Body::Link { .. } | Body::Raw { .. }, Some(refusal)) => {
                let too_large = refusal == RasterRefusal::TooLarge;
                match Body::cannot_show(
                    &self.i18n,
                    subject.state,
                    too_large,
                    !too_large,
                    Vec::new(),
                ) {
                    Some(body) => Cow::Owned(body),
                    None => Cow::Borrowed(&subject.body),
                }
            }
            // A refused code read draws the calm card in the view's place, as a refused picture does.
            _ => match self.calm_body(cx) {
                Some(body) => Cow::Owned(body),
                None => Cow::Borrowed(&subject.body),
            },
        }
    }

    pub(super) fn clear_hidden_close_focus(&mut self, cx: &gpui::App) {
        let refusal = self.svg.as_ref().and_then(|s| s.refusal);
        let (has_bar, has_floating_close) =
            self.subject.as_ref().map_or((false, false), |subject| {
                let shown = self.shown_body(subject, refusal, cx);
                (
                    self.body_has_bar(shown.as_ref()),
                    self.expanded_image_has_close(Some(shown.as_ref())),
                )
            });
        if !has_floating_close {
            self.clear_close_chip_hover();
        }
        if !has_bar && !has_floating_close {
            if self.focused == Some(super::Hit::Close) {
                self.focused = None;
            }
            if std::mem::replace(&mut self.observations.borrow_mut().close_hovered, false) {
                self.close_chip_generation = self.close_chip_generation.wrapping_add(1);
            }
        }
    }

    pub fn apply_preview_settings(
        &mut self,
        data: &flea::jsondoc::Json,
        cx: &mut gpui::Context<Self>,
    ) {
        self.ctrl_zoom = crate::grid::zoom::ctrl_zoom(data);
        let languages = data.get("langMarks").and_then(flea::jsondoc::Json::as_bool) != Some(false);
        let name_bar = super::MediaNameBar::of(data);
        let changed = self.languages != languages || self.name_bar != name_bar;
        self.languages = languages;
        if self.name_bar != name_bar {
            self.name_bar = name_bar;
            self.cancel_prefetch();
            self.clear_hidden_close_focus(cx);
        }
        if changed {
            cx.notify();
        }
    }

    pub fn header_mark(&self) -> Option<Glyph> {
        self.subject
            .as_ref()
            .map(|subject| subject.mark_with_languages(self.languages))
    }
}

/// A picture's rect inside its room, in room coordinates: a raster is never enlarged, a vector fills.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

fn scale(room_w: f64, room_h: f64, w: f64, h: f64, vector: bool) -> Option<(f64, f64)> {
    if [room_w, room_h, w, h]
        .iter()
        .any(|v| !v.is_finite() || *v <= 0.)
    {
        return None;
    }
    // A raster is never enlarged; a vector fills its room along the limiting axis (v0.3.12).
    if !vector && w <= room_w && h <= room_h {
        return Some((w, h));
    }
    // Multiply before dividing, so a whole fit stays whole: 800x600 in 171 rows is 228, never 227.99.
    Some(if room_w * h <= room_h * w {
        (room_w, h * room_w / w)
    } else {
        (w * room_h / h, room_h)
    })
}

/// The interim and RAW picture: the size rounds, then the offset; ql-image 800x600 lands 765x574 at 69,0.
pub(super) fn fit_rounded(
    room_w: f64,
    room_h: f64,
    w: f64,
    h: f64,
    vector: bool,
    minimum: f64,
) -> Option<Fit> {
    let (fw, fh) = scale(room_w, room_h, w, h, vector)?;
    let (w, h) = (js_round(fw).max(minimum), js_round(fh).max(minimum));
    Some(Fit {
        x: js_round((room_w - w) / 2.),
        y: js_round((room_h - h) / 2.),
        w,
        h,
    })
}

/// A raster at its own size, `w`x`h` logical, centred on whole pixels; none once it outgrows its room.
pub fn fit_own(room_w: f64, room_h: f64, w: f64, h: f64) -> Option<Fit> {
    (w > 0. && h > 0. && w <= room_w && h <= room_h).then(|| Fit {
        x: js_round((room_w - w) / 2.),
        y: js_round((room_h - h) / 2.),
        w,
        h,
    })
}

/// A painted aspect fit in whole pixels toward the origin. An 800x600 link fits a 902x544 pane at 725x544.
pub(super) fn fit_painted(
    room_w: f64,
    room_h: f64,
    w: f64,
    h: f64,
    vector: bool,
    minimum: f64,
) -> Option<Fit> {
    let (fw, fh) = scale(room_w, room_h, w, h, vector)?;
    let (w, h) = (fw.floor().max(minimum), fh.floor().max(minimum));
    Some(Fit {
        x: ((room_w - w).max(0.) / 2.).floor(),
        y: ((room_h - h).max(0.) / 2.).floor(),
        w,
        h,
    })
}
