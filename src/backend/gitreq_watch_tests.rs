use super::*;
use crate::backend::gitfixture::Fixture;
use std::time::Duration;

// Bounds the wait for a kernel event; the test asserts what arrived, never how long it took.
const EVENT_WAIT: Duration = Duration::from_secs(10);
// Past the repository watch's settle and gap, so a line that was coming has come.
const SILENCE: Duration = Duration::from_millis(1500);

fn changed(rx: &std::sync::mpsc::Receiver<Event>, wait: Duration) -> Option<String> {
    match rx.recv_timeout(wait) {
        Ok(Event::Git(line)) => Some(line),
        Ok(_) => panic!("not a Git line"),
        Err(_) => None,
    }
}

// The protocol path: a status for a repository arms the watch, and a rename over its index answers a line.
#[test]
fn a_stage_from_a_terminal_answers_gitchanged_for_the_shown_folder() {
    let d = Fixture::new();
    d.write(".git/HEAD", b"ref: refs/heads/main\n");
    d.write(".git/refs/heads/.keep", b"");
    d.write("src/lib.rs", b"body\n");
    let shown = d.path("src");
    let (tx, rx) = crate::backend::events::channel();
    let mut worker = Worker::new(tx);
    worker.request(format!(
        "{{\"c\":\"gitstatus\",\"id\":1,\"path\":{},\"enabled\":true}}",
        quote(&shown.to_string_lossy())
    ));
    let reply = changed(&rx, EVENT_WAIT).expect("the status answers");
    assert_eq!(field_str(&reply, "t").as_deref(), Some("gitstatus"));
    assert!(
        changed(&rx, SILENCE).is_none(),
        "an idle repository says nothing"
    );
    d.write(".git/index.lock", b"staged\n");
    std::fs::rename(d.path(".git/index.lock"), d.path(".git/index")).unwrap();
    let line = changed(&rx, EVENT_WAIT).expect("a stage from a terminal answers a line");
    assert_eq!(field_str(&line, "t").as_deref(), Some("gitchanged"));
    assert_eq!(
        field_str(&line, "path").as_deref(),
        Some(&*shown.to_string_lossy())
    );
    d.write(".git/index.lock", b"prompt\n");
    std::fs::remove_file(d.path(".git/index.lock")).unwrap();
    assert!(
        changed(&rx, SILENCE).is_none(),
        "a lock taken and dropped changes nothing"
    );
    worker.request(format!(
        "{{\"c\":\"gitstatus\",\"id\":2,\"path\":{},\"enabled\":false}}",
        quote(&shown.to_string_lossy())
    ));
    assert_eq!(
        field_str(&changed(&rx, EVENT_WAIT).unwrap(), "t").as_deref(),
        Some("gitstatus")
    );
    d.write(".git/index.lock", b"again\n");
    std::fs::rename(d.path(".git/index.lock"), d.path(".git/index")).unwrap();
    assert!(
        changed(&rx, SILENCE).is_none(),
        "with Git status off nothing is watched"
    );
}

#[test]
fn a_checkout_before_arming_follows_the_new_branch_ref() {
    if !Fixture::available() || crate::backend::sandboxprobe::skipped() {
        return;
    }
    let d = Fixture::new();
    d.repo();
    d.git(&["commit", "-qm", "first", "--allow-empty"]);
    d.git(&["commit", "-qm", "second", "--allow-empty"]);
    d.git(&["branch", "topic/new"]);
    d.git(&["switch", "-qc", "team/old"]);

    let repo = gitprobe::discover(&d.0).unwrap().unwrap();
    let dirs = repo.metadata_dirs();
    assert!(dirs.contains(&d.path(".git/refs/heads/team")));
    assert!(!dirs.contains(&d.path(".git/refs/heads/topic")));
    d.git(&["switch", "-q", "topic/new"]);

    let shown = d.0.to_str().unwrap();
    let (tx, rx) = crate::backend::events::channel();
    let mut watch = RepoWatch::new(tx);
    let mut session = Session::default();
    session
        .load_repository(repo, dirs, shown, &|| false, &mut watch)
        .unwrap();
    assert_eq!(session.snapshot.unwrap().branch, "topic/new");

    d.git(&["update-ref", "refs/heads/topic/new", "HEAD~1"]);
    let line = changed(&rx, EVENT_WAIT).expect("moving the new branch ref answers a line");
    assert_eq!(field_str(&line, "t").as_deref(), Some("gitchanged"));
    assert_eq!(field_str(&line, "path").as_deref(), Some(shown));
}
