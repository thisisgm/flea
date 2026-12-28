//! Dependency-free window IPC shared by the command client and native frontend.

pub mod action;
pub mod agent_wire;
pub mod client;
#[cfg(unix)]
pub mod connect;
#[cfg(not(unix))]
#[path = "../platform/windows/ipc_connect.rs"]
pub mod connect;
#[cfg(unix)]
pub mod endpoint;
#[cfg(not(unix))]
#[path = "../platform/windows/ipc_endpoint.rs"]
pub mod endpoint;
pub mod registry;
pub mod wire;
