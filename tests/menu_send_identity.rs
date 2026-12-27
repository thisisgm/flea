use flea::json::{escape, field_bool, field_str};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

struct Sandbox(std::path::PathBuf);

impl Sandbox {
    fn new() -> Self {
        let temp = std::env::temp_dir().canonicalize().unwrap();
        let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap())
            .canonicalize()
            .unwrap();
        assert!(temp.is_absolute() && !temp.starts_with(home));
        let made = Command::new("mktemp")
            .arg("-d")
            .arg(temp.join("flea-menu-send.XXXXXXXX"))
            .output()
            .unwrap();
        assert!(made.status.success());
        let root = std::path::PathBuf::from(String::from_utf8(made.stdout).unwrap().trim());
        assert!(root.is_absolute() && root.parent() == Some(temp.as_path()));
        std::fs::write(root.join(".flea-test-sandbox"), "menu send test\n").unwrap();
        Self(root)
    }

    fn script(&self, name: &str, body: &str) {
        flea::executable_file::write(&self.0.join(name), body.as_bytes(), 0o700).unwrap();
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if self.0.is_absolute() && self.0.join(".flea-test-sandbox").is_file() {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }
}

struct Backend {
    child: Child,
    input: ChildStdin,
    output: Receiver<String>,
}

impl Backend {
    fn start(root: &Sandbox) -> Self {
        let binary = root.0.join("flea");
        // Run beside the fixture AirDrop helper, which takes precedence over PATH.
        let source = env!("CARGO_BIN_EXE_flea");
        // Keep writable executable descriptors out of sibling tests that may be forking.
        std::fs::hard_link(source, &binary)
            .or_else(|_| {
                let mut source = std::fs::File::open(source)?;
                let length = source.metadata()?.len();
                flea::executable_file::copy_new(&binary, &mut source, length, 0o755).map(|_| ())
            })
            .unwrap();
        let path =
            std::env::join_paths([root.0.as_path(), "/usr/bin".as_ref(), "/bin".as_ref()]).unwrap();
        let mut child = Command::new(binary)
            .arg("--backend")
            .env_clear()
            .env("PATH", path)
            .env("HOME", root.0.as_path())
            .env("RECEIPT", root.0.join("receipt"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = child.stdin.take().unwrap();
        let stream = BufReader::new(child.stdout.take().unwrap());
        let (sender, output) = mpsc::channel();
        std::thread::spawn(move || {
            for line in stream.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            input,
            output,
        }
    }

    fn send(&mut self, message: &str) {
        self.input
            .write_all(format!("{message}\n").as_bytes())
            .unwrap();
    }

    fn reply(&self, kind: &str, op: Option<&str>) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let line = self
                .output
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .expect("backend reply");
            if field_str(&line, "t").as_deref() == Some(kind)
                && op.is_none_or(|op| field_str(&line, "op").as_deref() == Some(op))
            {
                return line;
            }
        }
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn send_after_validation(transport: &str, peer: &str, action: &str, replaced: bool) {
    let root = Sandbox::new();
    root.script(
        "omarchy-tailscale-send",
        "#!/bin/sh\ncat \"$2\" > \"$RECEIPT\"\n",
    );
    root.script(
        "flea-airdrop",
        r#"#!/bin/sh
while [ "$#" -gt 0 ] && [ "$1" != "--" ]; do shift; done
shift
cat "$1" > "$RECEIPT"
printf '%s\n' '{"event":"sent"}'
"#,
    );
    let source = root.0.join("chosen.txt");
    std::fs::write(&source, "chosen").unwrap();
    let path = escape(source.to_str().unwrap());
    let mut backend = Backend::start(&root);
    backend.send(&format!(
        r#"{{"c":"menuaction","op":"snapshot","id":41,"paths":["{path}"],"cursorPath":"{path}"}}"#
    ));
    let snapshot = backend.reply("menuaction", Some("snapshot"));
    assert!(field_bool(&snapshot, "ok"), "{snapshot}");
    backend.send(&format!(
        r#"{{"c":"menuaction","op":"validate","id":41,"action":"{action}"}}"#
    ));
    let validation = backend.reply("menuaction", Some("validate"));
    assert!(field_bool(&validation, "ok"), "{validation}");
    assert!(
        validation.contains(&format!(r#""paths":["{path}"]"#)),
        "{validation}"
    );

    if replaced {
        std::fs::rename(&source, root.0.join("original.txt")).unwrap();
        std::fs::write(&source, "replacement").unwrap();
    }
    backend.send(&format!(
        r#"{{"c":"{transport}","op":"send","id":9,"menuId":41,"peer":"{peer}","name":"Fixture","paths":["{path}"]}}"#
    ));
    backend.send(r#"{"c":"menuaction","op":"close","id":41}"#);
    let sent = backend.reply(&format!("{transport}sent"), None);
    let content = std::fs::read_to_string(root.0.join("receipt")).ok();
    println!("{transport}, replaced={replaced}: {sent}, helper read {content:?}");
    if replaced {
        assert!(
            !field_bool(&sent, "ok") && content.is_none(),
            "{sent}, helper read {content:?}"
        );
        assert!(sent.contains("Selected item changed; reopen the menu."), "{sent}");
    } else {
        assert!(field_bool(&sent, "ok"), "{sent}");
        assert_eq!(content.as_deref(), Some("chosen"));
    }
}

#[test]
fn taildrop_send_keeps_the_validated_file_identity() {
    for replaced in [false, true] {
        send_after_validation(
            "taildrop",
            "peer.invalid",
            "plugin-send:flea.tailscale:old",
            replaced,
        );
    }
}

#[test]
fn airdrop_send_keeps_the_validated_file_identity() {
    let peer = "02:00:00:00:00:11";
    for replaced in [false, true] {
        send_after_validation("airdrop", peer, &format!("airdrop:{peer}"), replaced);
    }
}
