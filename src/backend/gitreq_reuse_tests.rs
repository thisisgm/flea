use super::*;
use crate::backend::gitfixture::Fixture;
use crate::backend::gitstatus;
use std::time::Duration;

const EVENT_WAIT: Duration = Duration::from_secs(10);

fn ask(id: usize, path: &std::path::Path, refresh: bool) -> String {
    let path = quote(&path.to_string_lossy());
    format!("{{\"c\":\"gitstatus\",\"id\":{id},\"path\":{path},\"enabled\":true,\"refresh\":{refresh}}}")
}

// A snapshot no real status would give, so an answer that carries it was reused and never read again.
fn planted() -> Snapshot {
    gitstatus::parse(b"# branch.head planted\0? src/new.rs\0").unwrap()
}

struct Shown {
    fixture: Fixture,
    session: Session,
    watch: RepoWatch,
    _replies: std::sync::mpsc::Receiver<Event>,
}

// Sample input: a session showing the repository root, its status read and its watch armed.
fn shown() -> Shown {
    let fixture = Fixture::new();
    fixture.write(".git/HEAD", b"ref: refs/heads/main\n");
    fixture.write(".git/refs/heads/.keep", b"");
    fixture.write("src/lib.rs", b"body\n");
    fixture.write("docs/a.md", b"body\n");
    let repo = gitprobe::discover(&fixture.0).unwrap().unwrap();
    let (tx, rx) = crate::backend::events::channel();
    let mut watch = RepoWatch::new(tx);
    let path = fixture.0.to_string_lossy().into_owned();
    watch.follow(repo.metadata_dirs(), &path);
    watch.mark_read(watch.changes());
    let session = Session {
        path,
        enabled: true,
        repo: Some(repo),
        snapshot: Some(planted()),
        error: None,
    };
    Shown {
        fixture,
        session,
        watch,
        _replies: rx,
    }
}

fn is_planted(reply: &str) -> bool {
    field_str(reply, "branch").as_deref() == Some("planted")
}

impl Shown {
    fn answer(&mut self, line: &str) -> String {
        self.session.answer_with(line, &|| false, &mut self.watch)
    }
}

fn rows(id: usize, folder: &std::path::Path, name: &str) -> String {
    let row = quote(&folder.join(name).to_string_lossy());
    let folder = quote(&folder.to_string_lossy());
    format!("{{\"c\":\"gitrows\",\"id\":{id},\"path\":{folder},\"paths\":[{row}]}}")
}

#[test]
fn without_refresh_another_folder_of_the_worktree_answers_from_the_status_already_read() {
    let mut at = shown();
    let (src, docs) = (at.fixture.path("src"), at.fixture.path("docs"));
    let reply = at.answer(&ask(1, &src, false));
    assert!(is_planted(&reply), "{reply}");
    // Rows are read against the new folder.
    let marks = at.answer(&rows(2, &src, "new.rs"));
    assert!(marks.contains("\"status\":\"?\""), "{marks}");
    // The epoch a navigation starts keeps the status and answers for no folder until one is asked for.
    at.session.leave();
    let left = at.answer(&rows(3, &src, "new.rs"));
    assert!(left.contains("\"ok\":false"), "{left}");
    assert!(is_planted(&at.answer(&ask(4, &docs, false))));
}

// The fixture is no real repository, so its status fails, and nothing of the held one may stand in for it.
#[test]
fn a_refresh_that_fails_answers_the_failure_and_drops_the_marks() {
    for folder in ["", "src"] {
        let mut at = shown();
        let path = at.fixture.path(folder);
        let reply = at.answer(&ask(1, &path, true));
        assert!(reply.contains("\"ok\":false,\"error\":\""), "{reply}");
        let marks = at.answer(&rows(2, &path, "new.rs"));
        assert!(marks.contains("\"ok\":false"), "{marks}");
        let later = at.answer(&ask(3, &at.fixture.path("docs"), false));
        assert!(!is_planted(&later), "a failure is never reused: {later}");
    }
}

#[test]
fn a_change_another_worktree_a_failure_and_a_blind_watch_each_read_their_own_status() {
    let mut at = shown();
    at.fixture.write(".git/index.lock", b"staged\n");
    std::fs::rename(
        at.fixture.path(".git/index.lock"),
        at.fixture.path(".git/index"),
    )
    .unwrap();
    let dirs = at.session.repo.as_ref().unwrap().metadata_dirs();
    let started = std::time::Instant::now();
    while at.watch.is_unchanged(&dirs) {
        assert!(
            started.elapsed() < EVENT_WAIT,
            "the watch never counted the stage"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let src = at.fixture.path("src");
    assert!(
        !is_planted(&at.answer(&ask(1, &src, false))),
        "the index moved"
    );

    let mut at = shown();
    at.fixture
        .write("docs/.git/HEAD", b"ref: refs/heads/inner\n");
    let docs = at.fixture.path("docs");
    assert!(
        !is_planted(&at.answer(&ask(2, &docs, false))),
        "a repository inside the first"
    );

    let mut at = shown();
    at.session.error = Some("Git status timed out.".into());
    let src = at.fixture.path("src");
    assert!(
        !is_planted(&at.answer(&ask(3, &src, false))),
        "the last status failed"
    );

    // With no watch to say what moved, as on a network mount, every folder reads its own.
    let mut at = shown();
    at.watch = RepoWatch::default();
    let src = at.fixture.path("src");
    assert!(!is_planted(&at.answer(&ask(4, &src, false))));

    // A VM share arms a watch that misses the host's writes.
    let mut at = shown();
    let src = at.fixture.path("src");
    let body = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - virtiofs host rw\n",
        at.fixture.0.display()
    );
    let _mounted = crate::backend::iomount::test_hold_body(body);
    assert!(!is_planted(&at.answer(&ask(5, &src, false))));
}

#[test]
fn a_refresh_after_an_edit_the_watch_cannot_see_answers_right_the_first_time() {
    if !Fixture::available() || crate::backend::sandboxprobe::skipped() {
        return;
    }
    let d = Fixture::new();
    d.repo();
    d.write("src/lib.rs", b"body\n");
    d.write("docs/a.md", b"body\n");
    d.git(&["add", "-A"]);
    d.git(&["commit", "-qm", "first"]);
    let (tx, rx) = crate::backend::events::channel();
    let mut worker = Worker::new(tx);
    let mut next = |line: String| {
        worker.request(line);
        match rx.recv_timeout(EVENT_WAIT) {
            Ok(Event::Git(line)) => line,
            _ => panic!("no Git line"),
        }
    };
    let clean = next(ask(1, &d.0, true));
    assert!(clean.contains("\"changed\":0"), "{clean}");
    let docs = d.path("docs");
    d.write("docs/a.md", b"edited\n");
    let edited = next(ask(2, &docs, true));
    assert_eq!(field_usize(&edited, "id"), Some(2), "{edited}");
    assert!(edited.contains("\"changed\":1"), "{edited}");
    let marks = next(rows(3, &docs, "a.md"));
    assert!(marks.contains("\"status\":\"M\""), "{marks}");
    // One right answer, so no later line repaints it.
    assert!(rx.recv_timeout(Duration::from_millis(1500)).is_err());
}
