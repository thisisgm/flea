// The system clipboard for files, backend half.
pub mod cli;
pub mod control;
mod end;
pub mod format;
pub mod own;
pub mod owner;
pub(crate) mod protocol;
mod receive;
pub mod reply;
pub mod watch;
pub mod wire;
pub(crate) mod x11;

pub(crate) fn use_x11(socket: Option<&std::path::Path>) -> bool {
    socket.is_none()
        && std::env::var_os("WAYLAND_DISPLAY").is_none_or(|value| value.is_empty())
        && std::env::var_os("DISPLAY").is_some_and(|value| !value.is_empty())
}

pub(crate) fn set(op: &str, paths: &[String]) -> Result<String, String> {
    if use_x11(None) {
        x11::set(op, paths)
    } else {
        own::spawn_owner(op, paths)
    }
}

pub(crate) fn get() -> Result<control::OfferFiles, String> {
    if use_x11(None) {
        x11::get()
    } else {
        control::get()
    }
}

#[cfg(test)]
pub(crate) mod testutil;
