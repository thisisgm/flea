//! The executable plugin protocol and supervised, bounded sessions shared by Flea hosts.
mod process;
pub mod protocol;
mod session;
mod stop;
pub use session::{Config, Reply, Runtime};

#[cfg(test)]
mod idle_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod vulkan_tests;
