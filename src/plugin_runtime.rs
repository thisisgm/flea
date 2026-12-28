//! The executable plugin protocol and supervised, bounded sessions shared by Flea hosts.
#[cfg(unix)]
mod process;
#[cfg(not(unix))]
#[path = "platform/windows/plugin_runtime_process.rs"]
mod process;
pub mod protocol;
mod session;
#[cfg(unix)]
mod stop;
#[cfg(not(unix))]
#[path = "platform/windows/plugin_runtime_stop.rs"]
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
