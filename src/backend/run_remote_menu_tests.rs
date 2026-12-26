// A menu's selection stays until every request sent from it has read it, also when a remote write holds that request.
use super::*;

fn shot(id: usize, path: &Path) -> String {
    format!(
        r#"{{"c":"menuaction","op":"snapshot","id":{id},"paths":["{0}"],"cursorPath":"{0}"}}"#,
        path.display()
    )
}

fn close(id: usize) -> String {
    format!(r#"{{"c":"menuaction","op":"close","id":{id}}}"#)
}

// Feeds what the workers report until the loop has said `wanted`, and gives back all of it.
fn until(s: &mut Held, wanted: &str) -> String {
    until_all(s, &[wanted])
}

// Workers answer in any order, so a test that needs several answers waits for each of them.
fn until_all(s: &mut Held, wanted: &[&str]) -> String {
    let mut said = s.h.said();
    while !wanted.iter().all(|line| said.contains(line)) {
        let msg =
            s.h._ops
                .recv_timeout(EVENT_DEADLINE)
                .unwrap_or_else(|_| panic!("no {wanted:?} in {said}"));
        s.h.feed(Event::Op(msg));
        said.push_str(&s.h.said());
    }
    said
}

// A menu open on the server's row, with the held write still out.
fn opened(tag: &str) -> (Held, PathBuf) {
    let mut s = held(tag);
    let row = s.remote.join("row.txt");
    s.silent(&shot(7, &row));
    let said = until(&mut s, r#""op":"snapshot""#);
    assert!(said.contains(r#""ok":true"#), "{said}");
    (s, row)
}

#[test]
fn copy_to_closes_its_menu_and_still_copies_what_it_captured() {
    let (mut s, _) = opened("remote-menu-copy");
    let dest = s.local.clone();
    s.h.dir.file("local/row.txt", "older");
    s.silent(&format!(
        r#"{{"c":"collisions","id":3,"menuId":7,"dest":"{}"}}"#,
        dest.display()
    ));
    s.silent(&close(7));
    assert!(s.land() == Control::Continue);
    let said = until_all(&mut s, &[r#""t":"collisions""#, r#""op":"close""#]);
    assert!(
        said.contains(r#""id":3,"total":1"#),
        "the question saw the selection before its menu closed: {said}"
    );
    assert!(said.contains(r#""op":"close","ok":true"#), "{said}");
    // The menu is closed by now, so only its question still knows that the transfer reads from the busy server.
    let remote = s.remote.clone();
    s.release = hold_mkdir(&mut s.h, &remote, "second", EVENT_DEADLINE * 3);
    s.silent(&format!(
        r#"{{"c":"transfer","op":"copy","menuId":7,"dest":"{}","collide":"keep","collideId":3}}"#,
        dest.display()
    ));
    assert!(s.land() == Control::Continue);
    let said = until(&mut s, r#""t":"transferdone""#);
    assert!(!said.contains("already running"), "{said}");
    assert!(!said.contains("reopen the menu"), "{said}");
    let copies = std::fs::read_dir(&dest).unwrap().count();
    assert_eq!(copies, 2, "the row was copied beside the older one: {said}");
}

#[test]
fn a_tag_change_from_a_menu_lands_though_its_menu_closed_meanwhile() {
    let _tags = crate::backend::tags::SEAM
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (mut s, row) = opened("remote-menu-tags");
    s.silent(r#"{"c":"menuaction","op":"settags","id":7,"change":"add","tag":"Red"}"#);
    s.silent(&close(7));
    assert!(s.land() == Control::Continue);
    settle(&mut s.h);
    let said = until(&mut s, r#""op":"close""#);
    assert!(!said.contains("reopen the menu"), "{said}");
    assert_eq!(crate::backend::tags::read(&row).unwrap(), ["Red"]);
    let at = |text: &str| {
        said.find(text)
            .unwrap_or_else(|| panic!("no {text}: {said}"))
    };
    assert!(at(r#""t":"made""#) < at(r#""op":"close""#), "{said}");
}

#[test]
fn a_newer_menu_waits_for_the_older_menus_write_and_then_owns_its_own_requests() {
    let _tags = crate::backend::tags::SEAM
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let (mut s, row) = opened("remote-menu-newer");
    let other = s.h.dir.file("local/other.txt", "o");
    let validate = r#"{"c":"menuaction","op":"validate","id":8,"action":"copypath"}"#;
    s.silent(r#"{"c":"menuaction","op":"settags","id":7,"change":"add","tag":"Red"}"#);
    s.silent(&shot(8, &other));
    s.silent(validate);
    let early = s.h._ops.recv_timeout(Duration::from_millis(100));
    assert!(early.is_err(), "a request of the newer menu ran first");
    assert!(s.land() == Control::Continue);
    settle(&mut s.h);
    // Replayed right behind its own menu's snapshot, the request waits for that snapshot and is not refused as busy.
    let said = until(&mut s, r#""op":"validate""#);
    assert!(
        said.contains("other.txt") && !said.contains(r#""ok":false"#),
        "{said}"
    );
    assert_eq!(crate::backend::tags::read(&row).unwrap(), ["Red"]);
    s.silent(validate);
    let said = until(&mut s, r#""op":"validate""#);
    assert!(
        said.contains("other.txt") && said.contains(r#""ok":true"#),
        "{said}"
    );
}

#[test]
fn a_menu_opens_at_once_while_no_waiting_request_needs_an_older_one() {
    let (mut s, _) = opened("remote-menu-free");
    let (remote, local) = (s.remote.clone(), s.h.dir.file("local/free.txt", "f"));
    s.silent(&made(&remote, "queued"));
    s.answers_later(&shot(9, &local), r#""op":"snapshot""#);
    assert!(
        !remote.join("held").exists(),
        "the first write is still out"
    );
}

#[test]
fn a_new_permissions_dialog_waits_for_the_apply_of_the_one_before_it() {
    let mut s = held("remote-menu-dialogs");
    assert!(s.land() == Control::Continue);
    let _ = s.h.said();
    let (remote, row) = (s.remote.clone(), s.remote.join("row.txt"));
    let free = s.h.dir.file("local/free.txt", "f");
    let ask = |id: usize, path: &Path| {
        format!(
            r#"{{"c":"permissions","op":"inspect","id":{id},"path":"{}"}}"#,
            path.display()
        )
    };
    s.silent(&ask(1, &row));
    until(&mut s, r#""id":1,"op":"inspect","ok":true"#);
    s.release = hold_mkdir(&mut s.h, &remote, "second", EVENT_DEADLINE * 3);
    s.silent(r#"{"c":"permissions","op":"apply","id":1,"mode":"640"}"#);
    s.silent(&ask(2, &free));
    assert!(s.land() == Control::Continue);
    settle(&mut s.h);
    let said = s.h.said();
    assert!(!said.contains("reopen Permissions"), "{said}");
    assert!(
        said.contains(r#""id":2,"op":"inspect","ok":true"#),
        "{said}"
    );
    assert_eq!(mode_of(&row), 0o640);
}

impl Held {
    // Sent without waiting behind the write that is out; a worker brings the answer.
    fn answers_later(&mut self, line: &str, wanted: &str) {
        self.silent(line);
        assert!(until(self, wanted).contains(r#""ok":true"#));
    }
}
