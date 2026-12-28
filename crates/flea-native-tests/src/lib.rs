//! See Cargo.toml: the shared backend's own tests, on whatever system builds this.
#![cfg(test)]
#![allow(dead_code, unused_imports)]
pub use flea::{bytename, heap, json, jsondoc, textdecode, userfile};
pub use flea::{ui_logic_file_clipboard, ui_logic_listing_filter, ui_logic_plugin_settings, uistore};

#[path = "../../../src/native/mod.rs"]
mod native;
#[cfg(windows)]
#[path = "../../../src/platform/windows/native/mod.rs"]
mod platform_os;
#[cfg(unix)]
#[path = "../../../src/platform/portable/mod.rs"]
mod platform_os;
