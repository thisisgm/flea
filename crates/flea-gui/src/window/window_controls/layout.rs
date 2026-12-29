//! Which header buttons stand on which side, from GTK's gtk-decoration-layout.
use crate::path::chrome::{CLOSE, FULLSCREEN, MAXIMIZE, MINIMIZE};
#[cfg(any(target_os = "linux", target_os = "freebsd"))]
use gpui::WindowButtonLayout;
use gpui::{Global, WindowButton, WindowControls};

/// One side's toolbar controls in reading order, by their chrome index.
pub type Side = [Option<usize>; 4];

/// Leading is the left edge in a left-to-right window and the right edge in a mirrored one, as GTK swaps them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub leading: Side,
    pub trailing: Side,
}

impl Global for Layout {}

impl Default for Layout {
    fn default() -> Self {
        Self {
            leading: [None; 4],
            trailing: [MINIMIZE, MAXIMIZE, FULLSCREEN, CLOSE].map(Some),
        }
    }
}

impl Layout {
    /// The first settings text naming a usable layout, GTK 4 before GTK 3, else every button at the trailing edge.
    pub(crate) fn from_settings<'a>(texts: impl IntoIterator<Item = &'a str>) -> Self {
        texts
            .into_iter()
            .filter_map(flea::desktop_theme::decoration_layout)
            .find_map(Self::parse)
            .unwrap_or_default()
    }

    /// Sample input: "close,minimize,maximize:" puts three buttons at the leading edge and ":" names none.
    pub(crate) fn parse(value: &str) -> Option<Self> {
        #[cfg(any(target_os = "linux", target_os = "freebsd"))]
        let layout = {
            // GTK reads a value without a colon as the leading side.
            let layout = if value.contains(':') {
                WindowButtonLayout::parse(value)
            } else {
                WindowButtonLayout::parse(&format!("{value}:"))
            }
            .ok()?;
            Self {
                leading: side(layout.left),
                trailing: side(layout.right),
            }
        };
        #[cfg(not(any(target_os = "linux", target_os = "freebsd")))]
        let layout = {
            let (left, right) = value.split_once(':').unwrap_or((value, ""));
            let mut seen = [false; 3];
            let mut parse_side = |part: &str| {
                let mut out = [None; gpui::MAX_BUTTONS_PER_SIDE];
                let mut at = 0;
                for token in part.split(',').map(str::trim) {
                    let (idx, btn) = match token {
                        "minimize" => (0, WindowButton::Minimize),
                        "maximize" => (1, WindowButton::Maximize),
                        "close" => (2, WindowButton::Close),
                        _ => continue,
                    };
                    if !seen[idx] && at < out.len() {
                        seen[idx] = true;
                        out[at] = Some(btn);
                        at += 1;
                    }
                }
                out
            };
            Self {
                leading: side(parse_side(left)),
                trailing: side(parse_side(right)),
            }
        };
        (layout.count() > 0).then_some(layout)
    }

    /// Drops what the desktop cannot do; Close always works.
    pub(crate) fn supported(self, controls: WindowControls) -> Self {
        self.keep(|index| match index {
            MINIMIZE => controls.minimize,
            MAXIMIZE => controls.maximize,
            FULLSCREEN => controls.fullscreen,
            _ => true,
        })
    }

    pub(crate) fn keep(self, keep: impl Fn(usize) -> bool) -> Self {
        let kept = |side: Side| side.map(|slot| slot.filter(|&index| keep(index)));
        Self {
            leading: kept(self.leading),
            trailing: kept(self.trailing),
        }
    }

    pub(crate) fn holds(&self, index: usize) -> bool {
        self.leading.contains(&Some(index)) || self.trailing.contains(&Some(index))
    }

    pub(crate) fn count(&self) -> usize {
        self.leading.iter().chain(&self.trailing).flatten().count()
    }
}

/// GTK names no fullscreen button, so it follows Maximize wherever the layout puts that.
fn side(buttons: [Option<WindowButton>; gpui::MAX_BUTTONS_PER_SIDE]) -> Side {
    let mut side = [None; 4];
    let indices = buttons
        .into_iter()
        .flatten()
        .flat_map(|button| match button {
            WindowButton::Minimize => [Some(MINIMIZE), None],
            WindowButton::Maximize => [Some(MAXIMIZE), Some(FULLSCREEN)],
            WindowButton::Close => [Some(CLOSE), None],
        });
    for (slot, index) in side.iter_mut().zip(indices.flatten()) {
        *slot = Some(index);
    }
    side
}

/// The buttons one frame draws, with the two states that swap a mark and its name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Buttons {
    pub layout: Layout,
    pub maximized: bool,
    pub fullscreen: bool,
}

#[cfg(test)]
#[path = "layout_tests.rs"]
mod tests;
