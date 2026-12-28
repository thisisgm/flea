//! pl1: devices, phones, eject and power-off, and the encrypted-drive unlock card.
pub mod card;
pub mod devices;
pub mod eject;
pub mod field;
#[cfg(unix)]
mod gio_dbus;
#[cfg(not(unix))]
#[path = "../../platform/windows/device_rail_native.rs"]
mod gio_dbus;
pub mod host;
pub mod ink;
pub mod keys;
pub mod listing;
mod lock;
pub mod mark;
pub mod phones;
pub mod probes;
pub mod process;
mod release_deadline;
pub mod seams;
pub mod secret;
pub mod source;
pub mod unlock;
pub mod view;
#[cfg(unix)]
pub(crate) mod watch;
#[cfg(not(unix))]
#[path = "../../platform/windows/device_rail_watch.rs"]
pub(crate) mod watch;
pub mod words;

#[cfg(test)]
pub(crate) mod bfx_net_tests;
#[cfg(test)]
mod bitlocker_tests;
#[cfg(test)]
mod card_tests;
#[cfg(test)]
mod devices_poll_tests;
#[cfg(test)]
mod eject_restore_tests;
#[cfg(test)]
mod eject_tests;
#[cfg(test)]
mod field_keys_tests;
#[cfg(test)]
mod host_tests;
#[cfg(test)]
mod keys_tests;
#[cfg(test)]
mod listing_tests;
#[cfg(test)]
mod lock_tests;
#[cfg(test)]
mod process_tests;
#[cfg(test)]
mod recovery_key_tests;
#[cfg(test)]
mod release_deadline_tests;
#[cfg(test)]
mod unlock_leg_tests;
#[cfg(test)]
mod unlock_tests;
#[cfg(test)]
mod view_quad_tests;
#[cfg(test)]
mod view_scale_tests;
#[cfg(test)]
mod view_tests;
#[cfg(test)]
mod watch_coverage_tests;
#[cfg(test)]
mod watch_tests;

mod ime;
pub(crate) mod private_entry;

#[cfg(test)]
mod i50_dialog_tests;
