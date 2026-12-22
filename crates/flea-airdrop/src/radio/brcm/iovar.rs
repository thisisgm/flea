//! The firmware behind `awdl0`: its iovars over the brcmfmac vendor command,
//! and the kernel's neighbour table beside them. [`Firmware`] is the seam the
//! peer registry is tested through.

use std::io;

use super::{wire, BROADCOM, DCMD, IFINDEX, REPLY_DATA, VENDOR, VENDOR_DATA, VENDOR_ID};
use super::{Rtnl, VENDOR_SUBCMD};
use crate::radio::netlink::{attr, attrs, Attrs, Genl};
use crate::radio::types::MacAddr;

pub trait Firmware: Send + 'static {
    /// Reads an iovar, at most about `len` bytes of it.
    fn get(&mut self, name: &str, len: usize) -> io::Result<Vec<u8>>;
    fn set(&mut self, name: &str, data: &[u8]) -> io::Result<()>;
    /// Has the kernel map a peer's EUI-64 address to it for as long as it
    /// likes, unless it has a mapping already. This is for a radio others use:
    /// nothing has to take it out, and it's asked for again on every read.
    fn offer(&mut self, mac: MacAddr) -> io::Result<()>;
    /// Pins a neighbour entry for a peer's EUI-64 address, unless there is
    /// one already, and says whether it did. This and
    /// [`unpin`](Firmware::unpin) are for a radio only this process uses.
    fn pin(&mut self, mac: MacAddr) -> io::Result<bool>;
    /// Whether [`pin`](Firmware::pin) would find no entry there.
    fn unpinned(&mut self, mac: MacAddr) -> io::Result<bool>;
    /// Takes out an entry [`pin`](Firmware::pin) made, in this process or one
    /// before it. An error means it may still be there; one that was gone
    /// already, or is somebody else's, is no error.
    fn unpin(&mut self, mac: MacAddr) -> io::Result<()>;
}

/// The real one, for the interface with this index.
pub struct Kernel {
    index: u32,
    nl80211: Genl,
    route: Rtnl,
}

impl Kernel {
    pub fn open(index: u32) -> io::Result<Kernel> {
        Ok(Kernel {
            index,
            nl80211: Genl::open("nl80211")?,
            route: Rtnl::open()?,
        })
    }

    fn command(&mut self, data: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        let mut args = Attrs::new();
        args.u32(IFINDEX, self.index)
            .u32(VENDOR_ID, BROADCOM)
            .u32(VENDOR_SUBCMD, DCMD)
            .bytes(VENDOR_DATA, data);
        self.nl80211.request(VENDOR, 0, &args)
    }
}

impl Firmware for Kernel {
    fn get(&mut self, name: &str, len: usize) -> io::Result<Vec<u8>> {
        let replies = self.command(&wire::get(name, len))?;
        reply(&replies, name)
    }

    fn set(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
        self.command(&wire::set(name, data)).map(drop)
    }

    fn offer(&mut self, mac: MacAddr) -> io::Result<()> {
        self.route
            .offer_neighbour(self.index, mac.link_local(), mac)
    }

    fn pin(&mut self, mac: MacAddr) -> io::Result<bool> {
        self.route
            .claim_neighbour(self.index, mac.link_local(), mac)
    }

    fn unpinned(&mut self, mac: MacAddr) -> io::Result<bool> {
        self.route.neighbour_free(self.index, mac.link_local())
    }

    fn unpin(&mut self, mac: MacAddr) -> io::Result<()> {
        self.route
            .release_neighbour(self.index, mac.link_local(), mac)
    }
}

/// The buffer a read filled, which the driver splits over several messages.
/// A buffer still holding the request is one the firmware never answered.
fn reply(replies: &[Vec<u8>], name: &str) -> io::Result<Vec<u8>> {
    let buffer: Vec<u8> = replies
        .iter()
        .filter_map(|message| attr(message, VENDOR_DATA))
        .flat_map(attrs)
        .filter(|(kind, _)| *kind == REPLY_DATA)
        .flat_map(|(_, piece)| piece.iter().copied())
        .collect();
    if buffer.is_empty() || buffer.starts_with(name.as_bytes()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("The firmware did not answer {name}."),
        ));
    }
    Ok(buffer)
}

/// Whether AWDL is on in the firmware. An error says nothing either way.
pub fn running(firmware: &mut impl Firmware) -> io::Result<bool> {
    let value = firmware.get(wire::AWDL, 4)?;
    let Some((value, _)) = value.split_first_chunk() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "The firmware's answer for awdl was cut short.",
        ));
    };
    Ok(u32::from_le_bytes(*value) != 0)
}

/// Turns AWDL on in the firmware, which is what gives `awdl0` its carrier and
/// link-local address. One that refuses the settings runs on its own.
pub fn enable(firmware: &mut impl Firmware) -> io::Result<()> {
    if let Err(error) = firmware.set(wire::AWDL_CONFIG, &wire::CONFIG_SETTLED.to_le_bytes()) {
        tracing::warn!("native AWDL: {}: {error}", wire::AWDL_CONFIG);
    }
    firmware.set(wire::AWDL, &1_u32.to_le_bytes())
}

/// Turns AWDL off in the firmware again.
pub fn disable(firmware: &mut impl Firmware) -> io::Result<()> {
    firmware.set(wire::AWDL, &0_u32.to_le_bytes())
}

#[cfg(test)]
pub mod fake {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::radio::rundir::RunDir;

    /// What a fake firmware holds and was asked, shared with the test.
    #[derive(Default)]
    pub struct State {
        pub gets: usize,
        pub nearby: Vec<(MacAddr, i8)>,
        pub registered: Vec<MacAddr>,
        pub neighbours: Vec<MacAddr>,
        /// The neighbours that carry our mark.
        pub pinned: Vec<MacAddr>,
        /// The ones offered, which the kernel drops by itself.
        pub offered: Vec<MacAddr>,
        /// Every write, by name.
        pub sets: Vec<(String, Vec<u8>)>,
        /// Variables that fail, reads and writes alike.
        pub broken: Vec<&'static str>,
        /// Variables that fail to read, and still take writes.
        pub unreadable: Vec<&'static str>,
        /// Variables that refuse writes, and still read.
        pub unwritable: Vec<&'static str>,
        /// What those answer, if not `EOPNOTSUPP`.
        pub refusal: Option<i32>,
        /// A variable that takes writes, and answers them with this error.
        pub lost: Option<(&'static str, i32)>,
        /// Registered peers it refuses to remove.
        pub kept: Vec<MacAddr>,
        /// Take a service payload only with a header, instead of only without.
        pub wants_header: bool,
        /// The service payload it carries, as it was written.
        pub payload: Vec<u8>,
        /// The next answers to a read of `awdl_peer_op`, before the real one.
        pub peer_ops: Vec<Vec<u8>>,
        /// How many calls to take a neighbour out fail before one works.
        pub stuck: usize,
        pub awdl: u32,
        /// The daemon's run directory, made when it's first asked for.
        run: Option<tempfile::TempDir>,
    }

    #[derive(Clone, Default)]
    pub struct Fake(pub Arc<Mutex<State>>);

    impl Fake {
        pub fn with<T>(&self, use_state: impl FnOnce(&mut State) -> T) -> T {
            use_state(&mut self.0.lock().unwrap())
        }

        pub fn run(&self) -> RunDir {
            self.with(|state| {
                let make = || tempfile::tempdir().unwrap();
                RunDir::new(state.run.get_or_insert_with(make).path())
            })
        }
    }

    /// An `awdl_advertisers` reply, its length in bytes.
    pub fn table(nodes: &[(MacAddr, i8)]) -> Vec<u8> {
        let mut out = vec![1, 0];
        out.extend_from_slice(&((nodes.len() * 60) as u16).to_le_bytes());
        for (mac, rssi) in nodes {
            let mut node = [0; 60];
            node[6] = *rssi as u8;
            node[28..34].copy_from_slice(&mac.0);
            out.extend_from_slice(&node);
        }
        out
    }

    /// An `awdl_peer_op` reply, with a channel sequence on every other node.
    pub fn operations(macs: &[MacAddr]) -> Vec<u8> {
        let mut nodes = Vec::new();
        for (i, mac) in macs.iter().enumerate() {
            let sequence = i % 2 * 3;
            nodes.extend_from_slice(&mac.0);
            nodes.extend_from_slice(&0x21_u32.to_le_bytes());
            nodes.extend_from_slice(&(sequence as u16).to_le_bytes());
            nodes.resize(nodes.len() + sequence, 44);
        }
        let mut out = (nodes.len() as u16).to_le_bytes().to_vec();
        out.extend_from_slice(&nodes);
        out
    }

    impl Firmware for Fake {
        fn get(&mut self, name: &str, _: usize) -> io::Result<Vec<u8>> {
            self.with(|state| {
                state.gets += 1;
                if state.broken.contains(&name) || state.unreadable.contains(&name) {
                    return Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP));
                }
                Ok(match name {
                    wire::ADVERTISERS => table(&state.nearby),
                    wire::PEER_OP if !state.peer_ops.is_empty() => state.peer_ops.remove(0),
                    wire::PEER_OP => operations(&state.registered),
                    wire::AWDL => state.awdl.to_le_bytes().to_vec(),
                    _ => return Err(io::Error::from_raw_os_error(libc::EOPNOTSUPP)),
                })
            })
        }

        fn set(&mut self, name: &str, data: &[u8]) -> io::Result<()> {
            self.with(|state| {
                state.sets.push((name.into(), data.to_vec()));
                if state.broken.contains(&name) || state.unwritable.contains(&name) {
                    let code = state.refusal.unwrap_or(libc::EOPNOTSUPP);
                    return Err(io::Error::from_raw_os_error(code));
                }
                match name {
                    wire::PEER_OP => {
                        let mac = MacAddr(data[2..8].try_into().unwrap());
                        if data[1] != 0 && state.kept.contains(&mac) {
                            return Err(io::Error::from_raw_os_error(libc::EBADE));
                        }
                        state.registered.retain(|held| *held != mac);
                        if data[1] == 0 {
                            if state.registered.len() == wire::MAX_PEERS {
                                return Err(io::Error::from_raw_os_error(libc::EBADE));
                            }
                            state.registered.push(mac);
                        }
                    }
                    wire::SERVICE_PAYLOAD => {
                        if state.wants_header != data.starts_with(&[4, 0]) {
                            return Err(io::Error::from_raw_os_error(libc::EBADE));
                        }
                        state.payload = data.to_vec();
                    }
                    wire::AWDL => state.awdl = u32::from_le_bytes(data.try_into().unwrap()),
                    _ => {}
                }
                match state.lost {
                    Some((lost, code)) if lost == name => Err(io::Error::from_raw_os_error(code)),
                    _ => Ok(()),
                }
            })
        }

        fn offer(&mut self, mac: MacAddr) -> io::Result<()> {
            self.with(|state| {
                if !state.neighbours.contains(&mac) && !state.offered.contains(&mac) {
                    state.offered.push(mac);
                }
                Ok(())
            })
        }

        fn pin(&mut self, mac: MacAddr) -> io::Result<bool> {
            self.with(|state| {
                let free = !state.neighbours.contains(&mac) && !state.offered.contains(&mac);
                if free {
                    state.neighbours.push(mac);
                    state.pinned.push(mac);
                }
                Ok(free)
            })
        }

        fn unpinned(&mut self, mac: MacAddr) -> io::Result<bool> {
            self.with(|state| Ok(!state.neighbours.contains(&mac) && !state.offered.contains(&mac)))
        }

        fn unpin(&mut self, mac: MacAddr) -> io::Result<()> {
            self.with(|state| {
                if state.stuck > 0 {
                    state.stuck -= 1;
                    return Err(io::Error::from_raw_os_error(libc::ENOBUFS));
                }
                if state.pinned.contains(&mac) {
                    state.pinned.retain(|held| *held != mac);
                    state.neighbours.retain(|held| *held != mac);
                }
                Ok(())
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    fn message(pieces: &[&[u8]]) -> Vec<u8> {
        let mut inner = Attrs::new();
        for piece in pieces {
            inner.bytes(REPLY_DATA, piece).u16(1, piece.len() as u16);
        }
        let mut out = Attrs::new();
        out.u32(VENDOR_ID, BROADCOM).nested(VENDOR_DATA, &inner);
        out.0
    }

    #[test]
    fn a_reply_split_over_messages_reads_as_one_buffer() {
        let replies = [message(&[&[1, 2, 3]]), message(&[&[4, 5]])];
        assert_eq!(reply(&replies, "awdl").unwrap(), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn an_empty_or_echoed_reply_is_an_error() {
        assert!(reply(&[], "awdl").is_err());
        assert!(reply(&[message(&[b"awdl\0"])], "awdl").is_err());
    }

    #[test]
    fn the_settings_go_in_before_awdl_goes_on_and_off_again() {
        let mut firmware = Fake::default();
        assert!(!running(&mut firmware).unwrap());
        enable(&mut firmware).unwrap();
        assert!(running(&mut firmware).unwrap());
        assert_eq!(
            firmware.with(|state| state.sets[0].clone()),
            ("awdl_config".into(), vec![0x73, 0, 0, 0])
        );
        disable(&mut firmware).unwrap();
        assert!(!running(&mut firmware).unwrap());
    }

    #[test]
    fn only_the_switch_itself_has_to_be_taken() {
        let mut firmware = Fake::default();
        firmware.with(|state| state.broken = vec![wire::AWDL_CONFIG]);
        enable(&mut firmware).unwrap();
        assert!(running(&mut firmware).unwrap());
        firmware.with(|state| state.broken = vec![wire::AWDL]);
        assert!(enable(&mut firmware).is_err() && running(&mut firmware).is_err());
    }

    #[test]
    fn a_short_answer_is_not_awdl_off() {
        struct Short;
        impl Firmware for Short {
            fn get(&mut self, _: &str, _: usize) -> io::Result<Vec<u8>> {
                Ok(vec![0, 0])
            }
            fn set(&mut self, _: &str, _: &[u8]) -> io::Result<()> {
                Ok(())
            }
            fn offer(&mut self, _: MacAddr) -> io::Result<()> {
                Ok(())
            }
            fn pin(&mut self, _: MacAddr) -> io::Result<bool> {
                Ok(true)
            }
            fn unpinned(&mut self, _: MacAddr) -> io::Result<bool> {
                Ok(true)
            }
            fn unpin(&mut self, _: MacAddr) -> io::Result<()> {
                Ok(())
            }
        }
        assert!(running(&mut Short).is_err());
    }
}
