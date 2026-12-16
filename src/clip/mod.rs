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

use std::ffi::OsStr;
use std::path::Path;

pub(crate) fn use_x11(socket: Option<&Path>) -> bool {
    use_x11_with_env(
        socket,
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        std::env::var_os("DISPLAY").as_deref(),
    )
}

fn use_x11_with_env(socket: Option<&Path>, wayland: Option<&OsStr>, x11: Option<&OsStr>) -> bool {
    socket.is_none()
        && wayland.is_none_or(OsStr::is_empty)
        && x11.is_some_and(|value| !value.is_empty())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn x11_requires_a_display_and_yields_to_wayland() {
        for (wayland, wayland_set) in [(None, false), (Some(""), false), (Some("wayland-1"), true)]
        {
            for (x11, x11_set) in [(None, false), (Some(""), false), (Some(":99"), true)] {
                let wayland = wayland.map(OsStr::new);
                let x11 = x11.map(OsStr::new);
                assert_eq!(
                    use_x11_with_env(None, wayland, x11),
                    !wayland_set && x11_set
                );
                assert!(!use_x11_with_env(
                    Some(Path::new("/tmp/custom-wayland")),
                    wayland,
                    x11
                ));
            }
        }
    }
}
