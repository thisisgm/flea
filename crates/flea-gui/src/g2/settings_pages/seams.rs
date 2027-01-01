//! Join seams for the G1 contracts Settings needs and BASE does not yet carry; each names its replacement.
use crate::list::Palette;
use flea::jsondoc::Json;
use flea::ui_logic_settings_pages::{about, Text};
use gpui::{Hsla, TextStyle};

/// Contrast floor for muted glyph frames on a keyboard-focused settings row.
pub(crate) const FOCUSED_FRAME_CONTRAST: f64 = 3.8;
/// Contrast floor for muted text on a keyboard-focused settings row.
pub(crate) const FOCUSED_TEXT_CONTRAST: f64 = 4.6;
/// Contrast floor for tag color swatches on a keyboard-focused settings row.
pub(crate) const FOCUSED_TAG_CONTRAST: f64 = 3.05;

/// Contrast floor for the icon of an unavailable settings row.
const GREYED_FRAME_CONTRAST: f64 = 3.;

/// The ink roles Settings draws with. Seam for G1's theme service: filled from the inherited text style until it lands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ink {
    pub(crate) controls: crate::controls::Colors,
    pub background: Hsla,
    pub surface: Hsla,
    pub foreground: Hsla,
    pub muted: Hsla,
    pub muted_frame: Hsla,
    pub accent: Hsla,
    pub accent_frame: Hsla,
    pub error: Hsla,
    // The boards' rule, hairline and search match washes.
    pub rule: Hsla,
    pub hair: Hsla,
    pub hover: Hsla,
    pub wash14: Hsla,
    pub scrim: Hsla,
    pub tags: [Hsla; 7],
}

impl Ink {
    pub fn inherited(style: &TextStyle, theme: crate::palette::Theme) -> Self {
        let palette = Palette::inherited(style, theme);
        // HIG settings-view and keymap draw .card on --surface, so its red is the one lifted there.
        let (surface, error) = if palette.background == theme.background {
            (theme.surface, palette.error_on_surface)
        } else {
            (palette.background, palette.error)
        };
        let frame = |mark| crate::palette::row_control(surface, palette.foreground, mark);
        Self::mixed(Self {
            background: palette.background,
            controls: palette.controls,
            surface,
            foreground: palette.foreground,
            muted: palette.controls.muted,
            muted_frame: frame(palette.muted_frame),
            accent: crate::palette::on_ground(
                palette.accent,
                crate::palette::color(surface)
                    .mix(crate::palette::color(palette.foreground), 0.08)
                    .quantized(),
                5.55,
            ),
            accent_frame: frame(palette.accent_frame),
            error,
            tags: theme.tag_menu_inks,
            ..Self::default()
        })
    }

    /// Tracked and joined headings inherit one ink across the match and the bare surface.
    pub(super) fn matched_heading(self) -> Hsla {
        use crate::palette::{color, on_ground};
        let ground = color(self.wash14).over(color(self.surface)).quantized();
        let base = on_ground(self.muted, color(self.surface).quantized(), 4.6);
        on_ground(base, ground, 4.6)
    }

    /// Resolve controls against the stronger keyboard wash without changing resting ink.
    pub(crate) fn focused_row(self) -> Self {
        use crate::palette::{color, on_ground};
        let ground = color(self.foreground.opacity(crate::controls::ROW_FOCUS))
            .over(color(self.surface))
            .quantized();
        let lift = |ink, floor| on_ground(ink, ground, floor);
        Self {
            // Small outlined glyphs lose coverage when rasterized between pixels.
            muted_frame: lift(self.muted_frame, FOCUSED_FRAME_CONTRAST),
            muted: lift(self.muted, FOCUSED_TEXT_CONTRAST),
            ..self
        }
    }

    /// Lift tag swatches against the keyboard-focused row ground lazily for focused tag rows only.
    pub(crate) fn focused_tags(self) -> [Hsla; 7] {
        use crate::palette::{color, on_ground};
        let ground = color(self.foreground.opacity(crate::controls::ROW_FOCUS))
            .over(color(self.surface))
            .quantized();
        let resting_hex = self.tags.map(|ink| color(ink).quantized().hex());
        let lifted_hex = flea::ui_logic_rail_places::tagtheme::lift_on_ground(
            &resting_hex,
            &ground.hex(),
            FOCUSED_TAG_CONTRAST,
        );
        std::array::from_fn(|at| {
            if lifted_hex[at] == resting_hex[at] {
                self.tags[at]
            } else {
                u32::from_str_radix(lifted_hex[at].trim_start_matches('#'), 16).map_or_else(
                    |_| on_ground(self.tags[at], ground, FOCUSED_TAG_CONTRAST),
                    |v| gpui::rgb(v).into(),
                )
            }
        })
    }

    /// An unavailable row's inks: icons rest below labels, so a greyed icon dims from its own ink.
    pub(super) fn greyed(self) -> Self {
        use crate::palette::{color, on_ground, role};
        let surface = color(self.surface);
        let dimmed = surface.mix(color(self.muted_frame), 0.7).quantized();
        let label = self.controls.disabled_ink;
        Self {
            foreground: label,
            muted: label,
            muted_frame: on_ground(role(dimmed), surface, GREYED_FRAME_CONTRAST),
            ..self
        }
    }

    pub(super) fn row_icon(self, seed: Hsla, floor: f64) -> Hsla {
        use crate::palette::{color, on_ground};
        let ground = color(self.foreground.opacity(crate::controls::ROW_FOCUS))
            .over(color(self.surface))
            .quantized();
        on_ground(seed, ground, floor)
    }

    /// Fills the mixes from the base roles, as the boards' CSS mixes them.
    pub fn mixed(base: Self) -> Self {
        Self {
            rule: base.muted_frame.opacity(0.4),
            hair: base.foreground.opacity(0.12),
            hover: base.foreground.opacity(crate::list::HOVER),
            wash14: base.accent.opacity(0.14),
            scrim: base.background.opacity(0.5),
            ..base
        }
    }
}

/// The ui.json document and its writer. Seam for the wire's atomic state writer, which the window owns.
pub trait Store {
    fn document(&self) -> &Json;
    /// Merges a patch; a refused write names itself, and the panel keeps the session's values.
    fn write(&mut self, patch: &Json) -> Result<(), Text>;
}

/// An in-memory store: objects merge leaf by leaf, anything else replaces, as the state writer merges a patch.
#[derive(Clone, Debug)]
pub struct MemoryStore {
    pub document: Json,
    pub refuse: bool,
    pub writes: usize,
}

impl MemoryStore {
    pub fn new(document: Json) -> Self {
        Self {
            document,
            refuse: false,
            writes: 0,
        }
    }
}

pub fn merge(into: &mut Json, patch: &Json) {
    match (into, patch) {
        (Json::Obj(fields), Json::Obj(changes)) => {
            for (key, value) in changes {
                match fields.iter_mut().find(|(name, _)| name == key) {
                    Some((_, held)) => merge(held, value),
                    None => fields.push((key.clone(), value.clone())),
                }
            }
        }
        (into, patch) => *into = patch.clone(),
    }
}

impl Store for MemoryStore {
    fn document(&self) -> &Json {
        &self.document
    }

    fn write(&mut self, patch: &Json) -> Result<(), Text> {
        if self.refuse {
            return Err(Text::Key("settings.error.not_saved"));
        }
        if !matches!(self.document, Json::Obj(_)) {
            self.document = Json::Obj(Vec::new());
        }
        let hidden_delta = patch
            .get("places")
            .and_then(|places| places.get("hiddenDevices"))
            .and_then(Json::as_object);
        if hidden_delta.is_some()
            && let Ok(next) = flea::uistate::patched(&self.document, patch)
        {
            self.document = next;
        } else {
            merge(&mut self.document, patch);
        }
        self.writes += 1;
        Ok(())
    }
}

/// Unreadable compositor rounding is square until the live service answers.
pub const COMPOSITOR_CORNER_DEFAULT: f32 = crate::compositor::CORNER_DEFAULT;

/// What Settings reads but never writes. Seam for G1's Omarchy font and compositor services and the About facts.
#[derive(Clone, Debug)]
pub struct Facts {
    /// Hyprland's decoration rounding; seam for G1's compositor service, which reads it live.
    pub corner: f32,
    pub home: String,
    pub base_size: u32,
    pub monitor_scale: f64,
    pub hyprland_session: bool,
    /// Hyprland's animations:enabled; off, the Animations row is greyed and says so.
    pub hypr_animations: bool,
    pub language: String,
    /// The focused pane's folder, which Chosen folder stores; seam for G1's pane state.
    pub pane_path: String,
    pub about: about::Facts,
    /// The rail's inspection of each favourite, in Places order: a missing or unreadable folder's line.
    pub favourite_statuses: Vec<Text>,
    /// The Plugins section as search reads it, handed over by the plugin pane once it lists.
    pub plugin_rows: Vec<flea::ui_logic_settings_pages::rows::Row>,
}

impl Default for Facts {
    fn default() -> Self {
        Self {
            corner: COMPOSITOR_CORNER_DEFAULT,
            home: String::new(),
            base_size: 14,
            monitor_scale: f64::NAN,
            hyprland_session: true,
            hypr_animations: true,
            language: String::new(),
            pane_path: String::new(),
            favourite_statuses: Vec::new(),
            plugin_rows: Vec::new(),
            about: about::Facts {
                version: flea::build_info::version().into(),
                ..about::Facts::default()
            },
        }
    }
}

/// What the panel hands its host. Seam for G1's dialog shell and focus ring, which open, close and route.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    Close,
    OpenSheet,
    SaveKeys(
        flea::keys::user::write::Seen,
        flea::keys::user::write::Change,
    ),
    /// A row whose effect is the window's: a favourite, the start folder, a web route, the updater.
    Host(String),
    /// A favourite dragged by its grip from one place in the list to another.
    MoveFavourite {
        from: usize,
        to: usize,
    },
    /// A favourite's own remove mark.
    RemoveFavourite(usize),
    /// A Plugins search hit: the plugin's id, then the row on its page, empty for the plugin itself.
    OpenPlugin(String, String),
}
