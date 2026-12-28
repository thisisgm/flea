//! Windows loopback TCP connector matching `ipc::connect`.
use std::io;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

fn port_for(path: &Path) -> io::Result<u16> {
    let text = std::fs::read_to_string(path)?;
    text.trim()
        .parse::<u16>()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid ipc port file"))
}

pub(crate) fn once_nonblocking(path: &Path) -> io::Result<TcpStream> {
    let port = port_for(path)?;
    let stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_nonblocking(true)?;
    Ok(stream)
}

pub fn with_timeout(path: &Path, timeout: Duration) -> io::Result<TcpStream> {
    let port = port_for(path)?;
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let stream = TcpStream::connect_timeout(&addr, timeout)?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    Ok(stream)
}
