// The shelf's LocalSend verbs: availability matches Flea's own localsend-cli detection, the peer
// list is LocalSend's own discovery, and a send is the same headless CLI the window drives.
use super::{discovery, interfaces, DEFAULT_PORT};
use flea::ui_logic_send_share::localsend::NO_PEERS;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

pub(crate) fn available() -> Result<(), String> {
    super::super::providers::localsend_command().map(|_| ())
}

// Each device as its address and its name: two devices can share a name, and only the address says which.
pub(crate) fn peers() -> Result<Vec<(String, String)>, String> {
    let program = super::super::providers::localsend_command()?;
    let local = interfaces::local_ips()
        .map_err(|error| format!("LocalSend could not read local addresses: {error}."))?;
    listed(discovery::discover(
        &program,
        DEFAULT_PORT,
        &local,
        Duration::from_secs(4),
    )?)
}

// A scan that ran and heard nobody is an empty list; one that could not run says why.
fn listed(found: discovery::Peers) -> Result<Vec<(String, String)>, String> {
    if found.devices.is_empty() && !found.code.is_empty() && found.code != NO_PEERS {
        return Err(found.reason);
    }
    Ok(found
        .devices
        .into_iter()
        .map(|(ip, name)| (ip.to_string(), name))
        .collect())
}

pub(crate) fn send(name: &str, address: &str, paths: &[String], cancel: &AtomicBool) -> Result<(), String> {
    super::send_cancelled(name, address, paths, cancel)
}

#[cfg(test)]
#[path = "localsend_shelf_tests.rs"]
mod tests;
