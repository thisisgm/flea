use crate::ipc::agent_wire::{Fault, ReadError};
use std::io::{self, BufRead};

pub(super) fn line_too_long() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "IPC line is too long")
}

pub fn is_long_line(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::InvalidData && error.to_string() == "IPC line is too long"
}

// Sample input: {"jsonrpc":"2.0","method":"agent.ping"} and a newline, read up to limit bytes.
pub(in crate::ipc) fn read_agent_frame(
    input: &mut impl BufRead,
    limit: usize,
) -> Result<Vec<u8>, ReadError> {
    let mut bytes = Vec::new();
    read_frame(input, &mut bytes, limit)
        .map_err(|error| agent_frame_error(error, !bytes.is_empty(), "Line is too long"))?;
    Ok(bytes)
}

pub(super) fn agent_frame_error(error: io::Error, partial: bool, too_long: &str) -> ReadError {
    match error.kind() {
        io::ErrorKind::UnexpectedEof if !partial => ReadError::Closed,
        io::ErrorKind::UnexpectedEof => ReadError::Protocol(Fault::parse()),
        io::ErrorKind::InvalidData => ReadError::Protocol(Fault::invalid(too_long)),
        _ => ReadError::Io(error),
    }
}

// Sample input: {"call":["flea","path"]} and a newline; the frame keeps its newline.
pub(super) fn read_frame(
    input: &mut impl BufRead,
    bytes: &mut Vec<u8>,
    limit: usize,
) -> io::Result<()> {
    loop {
        let chunk = match input.fill_buf() {
            Ok(chunk) => chunk,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if chunk.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "IPC line was incomplete",
            ));
        }
        let used = chunk
            .iter()
            .position(|&b| b == b'\n')
            .map_or(chunk.len(), |i| i + 1);
        let remaining = limit - bytes.len();
        if used > remaining {
            bytes.extend_from_slice(&chunk[..remaining]);
            input.consume(remaining);
            return Err(line_too_long());
        }
        let complete = chunk[used - 1] == b'\n';
        bytes.extend_from_slice(&chunk[..used]);
        input.consume(used);
        if complete {
            return Ok(());
        }
    }
}
