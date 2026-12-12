use super::{stdio, Options, INIT};
use std::io::{self, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::thread;
use std::time::Duration;

const TOOL: &[u8] =
    b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{\"name\":\"flea_act\"}}\n";

struct FailToolReply {
    server_thread: thread::ThreadId,
    failed: bool,
}

impl Write for FailToolReply {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes
            .windows(b"\"protocolVersion\"".len())
            .any(|part| part == b"\"protocolVersion\"")
        {
            Ok(bytes.len())
        } else {
            let already_failed = std::mem::replace(&mut self.failed, true);
            let errno = if already_failed || thread::current().id() == self.server_thread {
                libc::EIO
            } else {
                libc::ENOSPC
            };
            Err(io::Error::from_raw_os_error(errno))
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
                FailToolReply {
                    server_thread: thread::current().id(),
                    failed: false,
                },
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
