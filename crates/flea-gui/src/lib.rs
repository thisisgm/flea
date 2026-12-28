mod accessibility;
pub(crate) mod agent;
pub mod backend;
pub(crate) mod backoff;
mod bench_thumbs;
mod capture;
#[cfg(test)]
#[path = "../../../tests/lib/cargo_artifacts.rs"]
mod cargo_artifacts;
pub mod columns;
pub(crate) mod compositor;
#[cfg(test)]
mod compositor_surface_tests;
mod controls;
#[cfg(unix)]
pub(crate) mod dirwake;
#[cfg(not(unix))]
#[path = "platform/windows/dirwake.rs"]
pub(crate) mod dirwake;
pub mod driver_notice;
pub mod dual;
pub mod feedback;
#[cfg(test)]
mod font_gate;
pub mod g2;
pub(crate) mod gif_clock;
pub(crate) mod glyph_cut;
pub mod grid;
mod heap_trim;
pub mod input;
pub mod ipc;
pub mod leaf;
pub mod list;
pub mod locale_geometry;
pub(crate) mod motion;
pub(crate) mod name_tip;
pub mod navigation;
pub mod palette;
pub mod pane;
pub mod path;
pub mod presentation;
pub(crate) mod preview_quality;
pub(crate) mod preview_trace;
pub mod rail;
mod reveal;
pub mod row;
pub mod state;
pub mod strips;
pub mod tabs;
mod visual;
pub mod window;

#[cfg(test)]
#[path = "../../../src/i18n/test_catalogs.rs"]
mod test_catalogs;
// test_catalogs reaches the catalog types through super.
#[cfg(test)]
use flea::i18n::{I18n, Paths};

#[cfg(test)]
mod test_window;
#[cfg(test)]
mod theme_gate;

#[cfg(test)]
mod bfx_cols_tests;
#[cfg(test)]
#[path = "../../../tests/lib/tiff_preview_fixtures.rs"]
mod tiff_preview_fixtures;
