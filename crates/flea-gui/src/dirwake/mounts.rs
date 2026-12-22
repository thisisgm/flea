//! The mount table subscription a wake thread polls beside its folders.
use super::PollFd;
#[cfg(test)]
use super::POLLIN;
use flea::mount_table::MountWatch;
#[cfg(test)]
use std::ffi::c_int;

#[derive(Default)]
pub(crate) enum MountEvents {
    #[default]
    Off,
    Kernel(MountWatch),
    #[cfg(test)]
    Simulated(std::os::unix::net::UnixDatagram),
    #[cfg(test)]
    Scripted(Box<dyn FnMut() -> (c_int, bool) + Send>),
}

impl MountEvents {
    pub(super) fn descriptor(&mut self) -> (PollFd, bool) {
        let (fd, events, renewed) = match self {
            Self::Off => (-1, 0, false),
            Self::Kernel(watch) => {
                let (fd, renewed) = watch.descriptor();
                (fd, MountWatch::EVENTS, renewed)
            }
            #[cfg(test)]
            Self::Simulated(socket) => {
                use std::os::fd::AsRawFd;
                (socket.as_raw_fd(), POLLIN, false)
            }
            #[cfg(test)]
            Self::Scripted(next) => {
                let (fd, renewed) = next();
                (fd, POLLIN, renewed)
            }
        };
        (
            PollFd {
                fd,
                events,
                revents: 0,
            },
            renewed,
        )
    }

    pub(super) fn changed(&mut self, events: i16) -> bool {
        match self {
            Self::Off => false,
            Self::Kernel(watch) => watch.changed(events),
            #[cfg(test)]
            Self::Simulated(socket) => events & POLLIN != 0 && socket.recv(&mut [0]).is_ok(),
            #[cfg(test)]
            Self::Scripted(_) => false,
        }
    }
}
