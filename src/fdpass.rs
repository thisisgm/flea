// Descriptors over a local socket, which is how the thumbnail worker gets one job's two files without seeing a path; see AGENTS.md "Thumbnail worker".
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::raw::{c_int, c_void};

// socket(2) and cmsg(3) constants on x86_64 Linux: SOCK_SEQPACKET keeps a message's bounds and SOCK_CLOEXEC keeps both ends out of every exec'd child.
const AF_UNIX: c_int = 1;
const SOCK_SEQPACKET: c_int = 5;
const SOCK_CLOEXEC: c_int = 0o2000000;
const SOL_SOCKET: c_int = 1;
const SCM_RIGHTS: c_int = 1;
// recvmsg(2): received descriptors arrive close-on-exec, and a peer gone is EPIPE and not SIGPIPE.
const MSG_CMSG_CLOEXEC: c_int = 0x4000_0000;
const MSG_NOSIGNAL: c_int = 0x4000;
// recvmsg(2) sets this when the control buffer was too small and descriptors were dropped.
const MSG_CTRUNC: c_int = 0x8;
// A job carries exactly three: the input, the output and the reply socket.
pub const MAX_FDS: usize = 3;
// A Wayland sendmsg carries up to 28 descriptors (libwayland's maximum); the worker's three still fit.
pub const STREAM_MAX_FDS: usize = 28;
// cmsghdr is 16 bytes on x86_64 and its payload is padded to 8, so 28 ints take CMSG_SPACE(112) = 128.
const CMSG_HEADER: usize = 16;
const CMSG_SPACE: usize = 128;
// Linux cmsghdr payloads align to eight bytes, so the padding mask is alignment minus one.
const CMSG_ALIGN_MASK: usize = 8 - 1;
// A stream read takes at most 8 KiB, bounding each receive buffer without limiting the message size.
const STREAM_READ_BYTES: usize = 8192;
// The largest request payload either side ever sends.
pub const MAX_PAYLOAD: usize = 16;

#[repr(C)]
struct IoVec {
    base: *mut c_void,
    len: usize,
}

// struct msghdr as glibc lays it out on x86_64; repr(C) supplies the padding after msg_namelen.
#[repr(C)]
struct MsgHdr {
    name: *mut c_void,
    namelen: u32,
    iov: *mut IoVec,
    iovlen: usize,
    control: *mut c_void,
    controllen: usize,
    flags: c_int,
}

// The control buffer has to sit on cmsghdr's own 8-byte alignment.
#[repr(C, align(8))]
struct Control([u8; CMSG_SPACE]);

// std already links the system libc, so the three symbols are declared here rather than taking a crate.
unsafe extern "C" {
    fn socketpair(domain: c_int, kind: c_int, protocol: c_int, sv: *mut [c_int; 2]) -> c_int;
    fn sendmsg(fd: c_int, msg: *const MsgHdr, flags: c_int) -> isize;
    fn recvmsg(fd: c_int, msg: *mut MsgHdr, flags: c_int) -> isize;
}

// Both ends close on exec, so the only process that ever holds the far end is the one it is handed to.
pub fn pair() -> std::io::Result<(OwnedFd, OwnedFd)> {
    let mut fds: [c_int; 2] = [-1, -1];
    if unsafe { socketpair(AF_UNIX, SOCK_SEQPACKET | SOCK_CLOEXEC, 0, &mut fds) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) })
}

// One message header carrying fds on the cmsg layout above; empty fds send data alone.
fn rights_msg<'a>(iov: &'a mut IoVec, control: &'a mut Control, fds: &[RawFd]) -> MsgHdr {
    let mut msg = MsgHdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        iov,
        iovlen: 1,
        control: std::ptr::null_mut(),
        controllen: 0,
        flags: 0,
    };
    if !fds.is_empty() {
        // cmsghdr: cmsg_len (size_t), cmsg_level (int), cmsg_type (int), then the ints themselves.
        let data_len = std::mem::size_of_val(fds);
        let buf = &mut control.0;
        buf[0..8].copy_from_slice(&((CMSG_HEADER + data_len) as u64).to_ne_bytes());
        buf[8..12].copy_from_slice(&SOL_SOCKET.to_ne_bytes());
        buf[12..16].copy_from_slice(&SCM_RIGHTS.to_ne_bytes());
        for (i, fd) in fds.iter().enumerate() {
            let at = CMSG_HEADER + i * 4;
            buf[at..at + 4].copy_from_slice(&fd.to_ne_bytes());
        }
        msg.control = control.0.as_mut_ptr() as *mut c_void;
        // The exact used length: the kernel reads a zeroed header after the first as cmsg_len 0.
        msg.controllen = (CMSG_HEADER + data_len + CMSG_ALIGN_MASK) & !CMSG_ALIGN_MASK;
    }
    msg
}

// One recvmsg with room for descriptors: the payload length, the descriptors taken, and whether any were dropped for want of control room.
fn recv_one(
    sock: RawFd,
    base: *mut c_void,
    len: usize,
    flags: c_int,
) -> std::io::Result<(usize, Vec<OwnedFd>, bool)> {
    let mut iov = IoVec { base, len };
    let mut control = Control([0; CMSG_SPACE]);
    let mut msg = MsgHdr {
        name: std::ptr::null_mut(),
        namelen: 0,
        iov: &mut iov,
        iovlen: 1,
        control: control.0.as_mut_ptr() as *mut c_void,
        controllen: CMSG_SPACE,
        flags: 0,
    };
    let got = unsafe { recvmsg(sock, &mut msg, MSG_CMSG_CLOEXEC | flags) };
    if got < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let fds = descriptors(&control.0, msg.controllen);
    Ok((got as usize, fds, msg.flags & MSG_CTRUNC != 0))
}

// One message: the payload bytes and up to MAX_FDS descriptors, which the kernel duplicates into the receiver.
pub fn send(sock: RawFd, payload: &[u8], fds: &[RawFd]) -> std::io::Result<()> {
    send_with_flags(sock, payload, fds, 0)
}

fn send_with_flags(
    sock: RawFd,
    payload: &[u8],
    fds: &[RawFd],
    flags: c_int,
) -> std::io::Result<()> {
    assert!(fds.len() <= MAX_FDS && !payload.is_empty() && payload.len() <= MAX_PAYLOAD);
    let mut iov = IoVec {
        base: payload.as_ptr() as *mut c_void,
        len: payload.len(),
    };
    let mut control = Control([0; CMSG_SPACE]);
    let msg = rights_msg(&mut iov, &mut control, fds);
    let sent = unsafe { sendmsg(sock, &msg, MSG_NOSIGNAL | flags) };
    if sent < 0 {
        return Err(std::io::Error::last_os_error());
    }
    if sent as usize != payload.len() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::WriteZero,
            "a short send on a packet socket",
        ));
    }
    Ok(())
}

// What one recvmsg returned: the payload and the descriptors, each already owned so none can leak.
pub struct Received {
    pub payload: Vec<u8>,
    pub fds: Vec<OwnedFd>,
}

// Ok(None) is an orderly end: the peer closed its side.
pub fn recv(sock: RawFd) -> std::io::Result<Option<Received>> {
    let mut bytes = [0u8; MAX_PAYLOAD];
    let (got, fds, truncated) = recv_one(sock, bytes.as_mut_ptr().cast(), bytes.len(), 0)?;
    if got == 0 {
        return Ok(None);
    }
    // Descriptors that did not fit were closed by the kernel, so the message is not the one that was sent.
    if truncated {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the descriptors did not fit",
        ));
    }
    Ok(Some(Received {
        payload: bytes[..got].to_vec(),
        fds,
    }))
}

// A stream socket moves an arbitrary payload with up to STREAM_MAX_FDS descriptors, on the cmsg layout above.
pub fn send_stream(sock: RawFd, mut payload: &[u8], fds: &[RawFd]) -> std::io::Result<()> {
    assert!(fds.len() <= STREAM_MAX_FDS && !payload.is_empty());
    let mut first = true;
    while !payload.is_empty() {
        let mut iov = IoVec {
            base: payload.as_ptr() as *mut c_void,
            len: payload.len(),
        };
        let mut control = Control([0; CMSG_SPACE]);
        // Only the first chunk carries the descriptors; the rest carry data alone.
        let msg = rights_msg(&mut iov, &mut control, if first { fds } else { &[] });
        let sent = unsafe { sendmsg(sock, &msg, MSG_NOSIGNAL) };
        if sent < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if sent == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "a short send on a stream socket",
            ));
        }
        payload = &payload[sent as usize..];
        first = false;
    }
    Ok(())
}

// One recvmsg off a stream socket: its bytes and owned descriptors; Ok(None) is an orderly end.
pub fn recv_stream(sock: RawFd) -> std::io::Result<Option<(Vec<u8>, Vec<OwnedFd>)>> {
    let mut bytes = [0u8; STREAM_READ_BYTES];
    let (got, fds, truncated) = recv_one(sock, bytes.as_mut_ptr().cast(), bytes.len(), 0)?;
    if got == 0 {
        return Ok(None);
    }
    if truncated {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the descriptors did not fit; the connection must close",
        ));
    }
    Ok(Some((bytes[..got].to_vec(), fds)))
}

// Sample input, three descriptors: cmsg_len 28, SOL_SOCKET, SCM_RIGHTS, then the ints 7, 8 and 9.
fn descriptors(buf: &[u8; CMSG_SPACE], filled: usize) -> Vec<OwnedFd> {
    let mut out = Vec::new();
    if filled < CMSG_HEADER {
        return out;
    }
    let len = u64::from_ne_bytes(buf[0..8].try_into().unwrap()) as usize;
    let level = c_int::from_ne_bytes(buf[8..12].try_into().unwrap());
    let kind = c_int::from_ne_bytes(buf[12..16].try_into().unwrap());
    if level != SOL_SOCKET || kind != SCM_RIGHTS || len < CMSG_HEADER || len > filled {
        return out;
    }
    // Every descriptor the kernel duplicated is taken, or it would leak.
    let count = (len - CMSG_HEADER) / 4;
    for i in 0..count {
        let at = CMSG_HEADER + i * 4;
        let fd = c_int::from_ne_bytes(buf[at..at + 4].try_into().unwrap());
        if fd >= 0 {
            out.push(unsafe { OwnedFd::from_raw_fd(fd) });
        }
    }
    out
}

// The one-byte answers both sides trade, written as plain packets with no descriptors.
pub fn send_byte(sock: &OwnedFd, byte: u8) -> std::io::Result<()> {
    send(sock.as_raw_fd(), &[byte], &[])
}

fn shutdown_and_drain(sock: RawFd) -> std::io::Result<()> {
    // SAFETY: The caller holds the socket open and SHUT_RD is a valid direction.
    if unsafe { libc::shutdown(sock, libc::SHUT_RD) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // Shutdown prevents new packets from extending the queue while we discard pending cancels.
    let mut byte = 0u8;
    loop {
        match recv_one(sock, (&mut byte as *mut u8).cast(), 1, libc::MSG_DONTWAIT) {
            Ok((0, _, _)) => break,
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    Ok(())
}

// Closing a packet socket with an unread cancel would reset its peer before the peer reads the verdict.
#[allow(dead_code, reason = "the binary uses forkjail from the library")]
pub(crate) fn send_final_byte(sock: OwnedFd, byte: u8) -> std::io::Result<()> {
    let raw = sock.as_raw_fd();
    shutdown_and_drain(raw)?;
    // Quick Look shares the outgoing queue with the child, whose packets can fill it.
    loop {
        match send_with_flags(raw, &[byte], &[], libc::MSG_DONTWAIT) {
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            result => return result,
        }
    }
}

#[cfg(test)]
#[path = "fdpass_tests.rs"]
mod tests;
