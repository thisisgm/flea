use crate::{palette::Theme, row::NameInk};
use gpui::{Hsla, TextStyle};

/// The resolved theme roles shared by viewport rows and window chrome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub background: Hsla,
    pub(crate) surface: Hsla,
    pub(crate) controls: crate::controls::Colors,
    pub foreground: Hsla,
    pub muted: Hsla,
    pub(crate) hidden_name: Option<Hsla>,
    pub error: Hsla,
    pub error_on_surface: Hsla,
    pub metadata: Hsla,
    pub metadata_frame: Hsla,
    pub accent: Hsla,
    pub accent_frame: Hsla,
    pub symlink: Hsla,
    pub executable: Hsla,
    pub marked: Hsla,
    pub(crate) selection: crate::palette::Selection,
    pub muted_frame: Hsla,
    /// The seven tag inks a surface draws its solid tag squares in.
    pub tags: [Hsla; 7],
}

impl Palette {
    /// An inherited background keeps its own text colour and derived inks; otherwise Omarchy's theme sets every role.
    pub fn inherited(style: &TextStyle, theme: Theme) -> Self {
        let (background, foreground) = match style.background_color {
            Some(background) => (background, style.color),
            None => (theme.background, theme.foreground),
        };
        let roles = if background == theme.background && foreground == theme.foreground {
            theme.roles()
        } else {
            crate::palette::Roles::for_inherited(background, foreground, theme.urgent)
        };
        let selection =
            crate::palette::Selection::new(foreground, theme.accent).themed(&theme, foreground);
        Self {
            background,
            surface: if background == theme.background {
                theme.surface
            } else {
                background
            },
            controls: crate::controls::Colors::for_theme(theme, background, foreground),
            foreground,
            muted: roles.muted,
            hidden_name: None,
            error: roles.error,
            error_on_surface: roles.error_on_surface,
            metadata: roles.metadata,
            metadata_frame: roles.metadata_frame,
            accent: theme.accent,
            accent_frame: theme.accent_frame,
            symlink: roles.symlink,
            executable: roles.executable,
            marked: selection.fill,
            selection,
            muted_frame: roles.muted_frame,
            tags: theme.tag_menu_inks,
        }
    }

    /// Glyph roles use the glass contrast recipe; callers retain the original palette for fills.
    pub(crate) fn text_inks(mut self, window: &gpui::Window, cx: &gpui::App) -> Self {
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        if self.background != theme.background || self.foreground != theme.foreground {
            return self;
        }
        let lifted = crate::window::glass::producers::chrome_theme(window, cx);
        self.hidden_name = crate::window::glass::producers::hidden_name(window, cx);
        self.controls.bright = crate::window::glass::producers::cursor_name(
            self.controls.bright,
            self.foreground,
            window,
            cx,
        );
        self.foreground = lifted.foreground;
        self.muted = lifted.muted;
        self.metadata = lifted.metadata;
        self.metadata_frame = lifted.metadata_frame;
        self.muted_frame = lifted.muted_frame;
        self.symlink = lifted.symlink;
        self.executable = lifted.executable;
        self.error = lifted.error;
        self.error_on_surface = lifted.error_on_surface;
        self
    }

    pub(crate) fn mark_inks(mut self, window: &gpui::Window, cx: &gpui::App) -> Self {
        if let Some(marks) =
            crate::window::glass::producers::row_marks(self.background, self.foreground, window, cx)
        {
            self.foreground = marks.active;
            self.metadata_frame = marks.metadata_frame;
            self.muted_frame = marks.muted_frame;
        }
        self
    }

    /// v0.3.12's quiet text: a caption in effect in the foreground, every other one in Theme.color.muted.
    pub fn caption(&self, lit: bool) -> Hsla {
        if lit {
            self.foreground
        } else {
            self.muted
        }
    }

    /// ChromeButton.qml and TabBar.qml: a mark in effect in the foreground, every other one in Theme.color.mutedFrame.
    pub fn mark(&self, lit: bool) -> Hsla {
        if lit {
            self.foreground
        } else {
            self.muted_frame
        }
    }

    pub fn name(&self, ink: NameInk, lifted: bool) -> Hsla {
        match (lifted, ink) {
            (true, _) | (false, NameInk::Foreground) => self.foreground,
            (false, NameInk::Hidden) => self
                .hidden_name
                .unwrap_or_else(|| crate::palette::hidden_name_ink(self.muted, self.background)),
            (false, NameInk::Symlink) => self.symlink,
            (false, NameInk::Executable) => self.executable,
        }
    }
}
