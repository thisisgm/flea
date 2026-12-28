//! The desktop backend for systems without Flea's Linux one: the wire protocol, listings, search, sizes,
//! transfers, undo and previews, written once. `platform::Platform` is all an OS has to supply; see
//! docs/architecture/platform-adapters.md.
// An adapter without a buffer or a drawing thread makes those types `()`; the calls stay the same.
#![allow(clippy::let_unit_value)]

mod actions;
mod archive;
mod bulk_rename;
mod cli;
mod clip;
mod code_preview;
mod git;
mod jobs;
mod kinds;
mod lanes;
mod listing;
mod menu;
mod meta;
mod places;
pub mod platform;
mod plugins;
mod requests;
mod search;
mod server;
mod sizes;
mod stores;
mod thumbs;
mod transfer;
mod trash;
mod tree;
mod undo;
mod update;
mod view;
mod walk;
mod wire;

#[cfg(test)]
mod tests;

pub use cli::{main, window};
