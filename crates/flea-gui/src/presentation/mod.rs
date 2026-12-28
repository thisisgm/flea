//! Immutable presentation inputs, resolved off the UI thread and installed in one update.
mod bundled_font;
mod cache_file;
mod diagnostics;
pub mod epoch;
#[cfg(test)]
mod epoch_tests;
mod face;
mod face_cache;
#[cfg(test)]
pub(crate) mod fixture;
pub(crate) mod fonts;
#[cfg(test)]
mod frame_census;
#[cfg(test)]
pub(crate) mod frame_gate;
#[cfg(test)]
mod frame_gate_tests;
pub mod frames;
#[cfg(unix)]
mod portal;
#[cfg(not(unix))]
#[path = "../platform/windows/portal.rs"]
mod portal;
#[cfg(test)]
mod regression_tests;
mod service;
mod source;
#[cfg(test)]
mod trash_font_tests;
mod wake;
pub use fonts::Fonts;
#[cfg(test)]
pub(crate) use service::RETRY_PUBLISH;
pub use service::{Prepared, Service};
pub use source::Snapshot;
