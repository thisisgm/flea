//! Network shares and the Add a Network Share surface.
pub mod bookmarks;
pub mod browser;
mod buttons;
mod cancel;
mod child;
pub mod dialog;
mod drawing;
mod geometry;
mod keyring;
pub(crate) mod marks;
pub mod menus;
pub mod mount;
pub mod nearby;
mod pointer;
mod present;
pub mod relay;
pub mod result;
pub mod routing;
mod scrollbar;
pub mod service;
mod status;
mod validate;
pub mod view;
mod words;

#[cfg(test)]
mod accessible_entry_tests;
#[cfg(test)]
mod bfx_net_tests;
#[cfg(test)]
mod bridge_line_tests;
#[cfg(test)]
mod child_tests;
#[cfg(test)]
mod clipboard_tests;
#[cfg(test)]
mod control_tests;
#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod extra_tests;
#[cfg(test)]
mod eye_tooltip_tests;
#[cfg(test)]
mod guest_tests;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod keyring_tests;
#[cfg(test)]
mod locale_tests;
#[cfg(test)]
mod mount_peek_tests;
#[cfg(test)]
mod release_tests;
#[cfg(test)]
mod remember_fit_tests;
#[cfg(test)]
mod remember_tests;
#[cfg(test)]
mod remember_unsaved_tests;
#[cfg(test)]
mod row_columns_tests;
#[cfg(test)]
mod runtime_tests;
#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod tailnet_mount_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod word_click_tests;

mod input;
mod keys;
mod layout;
mod secret_edit;

mod mount_bridge;

mod mount_process;

mod mount_lifetime;

mod mount_peek;

mod session;
#[cfg(test)]
#[path = "session_tests.rs"]
mod session_tests;

mod view_observe;
mod view_render;

#[cfg(test)]
mod fix1_flow_tests;
#[cfg(test)]
mod fix1_tests;
#[cfg(test)]
mod fix2_tests;
#[cfg(test)]
mod m9_g2rows_19_tests;
#[cfg(test)]
mod review_tests;

#[cfg(test)]
mod i50_dialog_tests;

#[cfg(test)]
mod field_parity_tests;
