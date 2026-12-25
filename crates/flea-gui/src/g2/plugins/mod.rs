//! Application-wide plugin service: one owner process, shared by every window and pane.
pub(crate) mod custom_icons;
pub(crate) mod emblems;
pub(crate) mod file_icons;
mod host;
pub(crate) mod input;
mod join;
pub(crate) mod limits;
mod marks;
mod shelf;
pub(crate) use host::{service, Closed, Host, Response, WireLine};
pub(crate) use join::Join;

pub(crate) mod menu;
mod place;
mod place_jobs;
mod place_model;
mod place_ops;
mod place_route;
pub(crate) use place_jobs::FIRST_TRANSFER;
pub(crate) mod rail;
pub(crate) mod tailnet;

#[cfg(test)]
mod outline_undo_route_tests;
#[cfg(test)]
mod place_route_tests;
#[cfg(test)]
mod place_validation_tests;
#[cfg(test)]
mod plugin_place_paste_tests;
#[cfg(test)]
mod rail_activation_tests;
#[cfg(test)]
mod rail_covered_tests;
#[cfg(test)]
mod rail_focus_tests;
#[cfg(test)]
mod rail_handoff_tests;
#[cfg(test)]
mod rail_heading_tests;
#[cfg(test)]
mod rail_navigated_tests;
#[cfg(test)]
mod rail_outrank_tests;
#[cfg(test)]
mod rail_place_fixture;
#[cfg(test)]
mod rail_place_tests;
#[cfg(test)]
mod rail_queued_tests;
#[cfg(test)]
mod rail_superseded_tests;
#[cfg(test)]
pub(crate) mod tailnet_fixture;
#[cfg(test)]
mod tailnet_open_tests;
#[cfg(test)]
mod tailnet_rail_tests;
