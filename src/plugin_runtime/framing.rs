//! Read each byte once, bounding the line before it enters the JSON parser.
use super::{check, protocol, Json, Process, Stop};
use crate::forkjail::POLLIN;
use std::io::BufRead;
use std::os::fd::AsRawFd;
use std::time::Instant;

impl Process {
    pub(in crate::plugin_runtime) fn read(
        &mut self,
        expected: &str,
        deadline: Instant,
        stop: &Stop,
    ) -> Result<(Json, usize), String> {
        let listing = expected == "list";
        let limit = if listing {
            protocol::MAX_LIST_MESSAGE
        } else {
            protocol::MAX_MESSAGE
        };
        let mut line = Vec::new();
        loop {
            check(deadline, stop)?;
            match self.output.fill_buf() {
                Ok([]) => return Err("plugin closed stdout".into()),
                Ok(chunk) => {
                    let end = chunk.iter().position(|&b| b == b'\n');
                    let n = end.unwrap_or(chunk.len());
                    if line.len() + n > limit {
                        return Err(format!("plugin message exceeds {limit} bytes"));
                    }
                    line.extend_from_slice(&chunk[..n]);
                    self.output.consume(n + usize::from(end.is_some()));
                    if end.is_some() {
                        let message = if line.len() > protocol::MAX_MESSAGE {
                            parse_large_list(&line)?
                        } else {
                            protocol::parse(&line)?
                        };
                        return Ok((message, line.len()));
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    stop.wait(self.output.get_ref().as_raw_fd(), POLLIN, deadline)
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e.to_string()),
            }
        }
    }
}

// Bound allocations for dense arrays or objects before materializing a large listing.
fn parse_large_list(line: &[u8]) -> Result<Json, String> {
    let mut quoted = false;
    let mut bytes = line.iter();
    let mut nodes = 0;
    while let Some(&byte) = bytes.next() {
        match byte {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            b'[' | b'{' | b',' if !quoted => {
                nodes += 1;
                if nodes > protocol::MAX_LIST_NODES {
                    return Err("plugin listing is too complex".into());
                }
            }
            _ => {}
        }
    }
    let value = protocol::parse_object(line)?;
    if protocol::text(&value, "op")? != "list" {
        return Err("plugin message exceeds 64 KiB".into());
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_list_frames_bound_json_growth_and_refuse_oversized_errors() {
        let dense = format!(
            r#"{{"op":"list","entries":[{}0]}}"#,
            "0,".repeat(protocol::MAX_LIST_NODES)
        );
        assert_eq!(
            parse_large_list(dense.as_bytes()).unwrap_err(),
            "plugin listing is too complex"
        );
        let padding = r#"\",["#.repeat(protocol::MAX_LIST_NODES);
        let listing = format!(r#"{{"op":"list","entries":[],"extra":"{padding}"}}"#);
        assert!(parse_large_list(listing.as_bytes()).is_ok());
        let error = format!(r#"{{"op":"error","message":"bad","extra":"{padding}"}}"#);
        assert!(parse_large_list(error.as_bytes()).is_err());
    }
}
