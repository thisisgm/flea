//! The executable plugin protocol and supervised, bounded sessions shared by Flea hosts.
mod process;
pub mod protocol;
mod session;
mod stop;
pub use session::{Config, EventSink, Reply, Runtime};

#[cfg(test)]
mod emblems_failure_tests;
#[cfg(test)]
mod emblems_tests;
#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod vulkan_tests;
