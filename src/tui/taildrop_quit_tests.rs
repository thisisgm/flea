use super::*;

#[test]
fn quitting_reaps_the_stock_send_and_reports_its_exit_status() {
    use crate::backend::testdir::TestDir;

    let fixture = TestDir::new("taildrop-quit");
    let peer = Peer {
        id: "alpha".into(),
        label: "Alpha".into(),
        address: "alpha.invalid".into(),
    };
    let mut model = crate::tui::render::frame_tests::model();
    model.i18n = crate::i18n::test_catalogs::english();
    let stock = fixture.script(
        taildrop_send::STOCK,
        r#"#!/bin/sh
attempt=0
while [ "$attempt" -lt 150 ]; do
    [ ! -f "$1" ] || exit 7
    /usr/bin/sleep 0.02
    attempt=$((attempt + 1))
done
exit 8
"#,
    );
    let gate = fixture.join("release");
    model
        .taildrop
        .send_using(&peer, &["/work/file".into()], || {
            let mut command = Command::new(stock);
            command.arg(&gate);
            Ok(command)
        })
        .unwrap();
    let pid = model.taildrop.child.as_ref().unwrap().id();
    // SAFETY: getpgid reads the process group of our live child.
    assert_eq!(unsafe { libc::getpgid(pid as i32) }, pid as i32);
    let (mut wire, reader) = crate::tui::wire::echo_wire();
    let map = crate::tui::keymap::Map::parse("[[text]]\nchar = \"q\"\naction = \"quit\"");
    let key = crate::tui::input::Key::character('q', "");
    crate::tui::actions::key(&mut model, &key, &map, &mut wire).unwrap();
    assert!(model.quit);
    let result = std::thread::scope(|scope| {
        let (send, receive) = std::sync::mpsc::channel();
        let release = scope.spawn(move || {
            let notice = receive.recv_timeout(Duration::from_secs(3));
            // Release even after an incorrect or missing notice, so a failed test can finish.
            std::fs::write(gate, b"go\n").unwrap();
            assert_eq!(notice.unwrap(), "Taildrop is already busy");
        });
        let mut report = QuitReport {
            lines: Vec::new(),
            ready: Some(send),
        };
        let code = finish_quit(
            model,
            &crate::tui::cwd::Options::default(),
            true,
            &mut report,
        )
        .unwrap();
        release.join().unwrap();
        assert_eq!(code, 0);
        String::from_utf8(report.lines).unwrap()
    });
    assert_eq!(
        result.lines().collect::<Vec<_>>(),
        [
            "Taildrop is already busy",
            "Could not send to Alpha (exit status: 7)"
        ]
    );
    assert!(!std::path::Path::new("/proc").join(pid.to_string()).exists());
    crate::tui::wire::finish(wire, reader);
}

struct QuitReport {
    lines: Vec<u8>,
    ready: Option<std::sync::mpsc::Sender<String>>,
}

impl io::Write for QuitReport {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.lines.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(ready) = self.ready.take() {
            ready
                .send(String::from_utf8_lossy(&self.lines).trim_end().to_owned())
                .unwrap();
        }
        Ok(())
    }
}
