use super::*;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;

const TIMEOUT: Duration = Duration::from_secs(5);

struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("flea-glass-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn listen(&self) -> (PathBuf, UnixListener) {
        let path = self.0.join("s.sock");
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        (path, listener)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0.join("s.sock"));
        let _ = std::fs::remove_dir(&self.0);
    }
}

#[test]
fn each_question_is_the_request_hyprctl_sends() {
    let wire = |args: &[&str]| wire_command(args);
    assert_eq!(wire(&["clients", "-j"]).as_deref(), Some("j/clients"));
    assert_eq!(
        wire(&["getprop", "address:0x1", "opacity"]).as_deref(),
        Some("/getprop address:0x1 opacity")
    );
    assert_eq!(
        wire(&["eval", "--", "-- a comment\nreturn 1"]).as_deref(),
        Some("/eval -- a comment\nreturn 1")
    );
    assert_eq!(
        wire(&["dispatch", "tagwindow", "+flea", "address:0x1"]).as_deref(),
        Some("/dispatch tagwindow +flea address:0x1")
    );
    for unknown in [&["dispatch"][..], &["monitors"], &[]] {
        assert_eq!(wire(unknown), None);
    }
}

#[test]
fn a_reply_is_read_whole_and_an_empty_one_is_an_error() {
    let root = Root::new("reply");
    let (path, listener) = root.listen();
    let served = std::thread::spawn(move || {
        let mut asked = Vec::new();
        for reply in ["ok", ""] {
            let (mut stream, _) = listener.accept().unwrap();
            let mut command = String::new();
            stream.read_to_string(&mut command).unwrap();
            asked.push(command);
            stream.write_all(reply.as_bytes()).unwrap();
        }
        asked
    });
    let ask = || request(&path, &["clients", "-j"], TIMEOUT).unwrap();
    assert_eq!(ask().unwrap(), "ok");
    let error = ask().unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    assert!(!stalled(&error), "hyprctl may still answer");
    assert_eq!(served.join().unwrap(), ["j/clients", "j/clients"]);
}

#[test]
fn a_compositor_that_never_answers_ends_at_the_deadline() {
    let root = Root::new("stall");
    let (path, _listener) = root.listen();
    let begun = Instant::now();
    let error = request(&path, &["clients", "-j"], Duration::from_millis(80))
        .unwrap()
        .unwrap_err();
    assert!(stalled(&error), "{error:?}");
    assert!(begun.elapsed() < TIMEOUT);
}

#[test]
fn a_missing_socket_leaves_the_question_to_hyprctl() {
    let root = Root::new("missing");
    let error = request(&root.0.join("s.sock"), &["clients", "-j"], TIMEOUT)
        .unwrap()
        .unwrap_err();
    assert!(!stalled(&error), "{error:?}");
}
