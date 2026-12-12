use super::{stdio, Options, INIT};
use std::io::{self, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::Duration;

const TOOL: &[u8] =
    b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"flea_act\"}}\n";

struct FailToolReply(std::cell::Cell<i32>);

impl Write for FailToolReply {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes
            .windows(b"\"protocolVersion\"".len())
            .any(|part| part == b"\"protocolVersion\"")
        {
            Ok(bytes.len())
        } else {
            Err(io::Error::from_raw_os_error(self.0.replace(libc::EIO)))
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn disconnected_queue_preserves_worker_write_error() {
    let (input, mut client) = UnixStream::pair().unwrap();
    let (mut wake, worker_lifetime) = UnixStream::pair().unwrap();
    let timeout = Some(Duration::from_secs(2));
    input.set_read_timeout(timeout).unwrap();
    wake.set_read_timeout(timeout).unwrap();

    thread::scope(|scope| {
        let server = scope.spawn(move || {
            stdio::serve(
                BufReader::new(input),
                FailToolReply(std::cell::Cell::new(libc::ENOSPC)),
                Options::default(),
                Some(worker_lifetime),
            )
        });
        client.write_all(INIT).unwrap();
        client.write_all(TOOL).unwrap();
        assert_eq!(wake.read(&mut [0]).unwrap(), 0);
        client.write_all(TOOL).unwrap();

        let error = server.join().unwrap().unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ENOSPC));
        drop(client);
    });
}
