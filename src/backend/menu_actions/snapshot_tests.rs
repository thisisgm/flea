use super::*;
use crate::backend::{fifotest::BOUND, testdir::TestDir};
use crate::jsondoc::{parse, Json};
use std::sync::LazyLock;
use std::time::Duration;

pub(super) type ReadHidden = Box<dyn FnOnce(&Path) -> Option<HashSet<Vec<u8>>> + Send>;

pub(super) struct CompareHook {
    pub(super) mounts: String,
    pub(super) deadline: Duration,
    pub(super) read: ReadHidden,
}

static COMPARE_HOOKS: LazyLock<Mutex<HashMap<PathBuf, CompareHook>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub(super) fn take_compare_hook(parent: &Path) -> Option<CompareHook> {
    COMPARE_HOOKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(parent)
}

struct HookGuard {
    parent: PathBuf,
    release: Option<std::sync::mpsc::Sender<()>>,
}

impl Drop for HookGuard {
    fn drop(&mut self) {
        COMPARE_HOOKS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&self.parent);
        if let Some(release) = self.release.take() {
            let _ = release.send(());
        }
        crate::backend::iomount::clear_stuck(&self.parent);
    }
}

fn next_reply(rx: &std::sync::mpsc::Receiver<OpMsg>) -> Json {
    let OpMsg::Meta { line } = rx.recv_timeout(BOUND).unwrap() else {
        panic!("expected a menu reply");
    };
    let doc = parse(&line).unwrap();
    assert_eq!(doc.get("ok").and_then(Json::as_bool), Some(true), "{line}");
    doc
}

#[test]
fn menu_actions_compare_reports_only_the_first_items_hidden_rule() {
    let dir = TestDir::new("menu-compare-hidden");
    dir.file(".hidden", "quiet.txt\n");
    let quiet = dir.file("quiet.txt", "quiet").exact_text().into_owned();
    let plain = dir.file("plain.txt", "plain").exact_text().into_owned();
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    for (id, first, second, expected) in
        [(1, &quiet, &plain, Some(true)), (2, &plain, &quiet, None)]
    {
        assert!(menu.request(
            format!(r#"{{"c":"menuaction","op":"snapshot","id":{id}}}"#),
            vec![first.clone(), second.clone()],
            None,
        ));
        assert!(next_reply(&rx).get("ruleHidden").is_none());
        for op in ["validate", "activate"] {
            assert!(menu.request(
                format!(r#"{{"c":"menuaction","op":"{op}","id":{id},"action":"compare"}}"#),
                Vec::new(),
                None,
            ));
            assert_eq!(
                next_reply(&rx).get("ruleHidden").and_then(Json::as_bool),
                expected,
                "{op} {first}"
            );
        }
        assert!(menu.request(
            format!(r#"{{"c":"menuaction","op":"validate","id":{id},"action":"copy"}}"#),
            Vec::new(),
            None,
        ));
        assert!(next_reply(&rx).get("ruleHidden").is_none());
    }
}

#[test]
fn menu_actions_compare_stalled_hidden_lookup_releases_worker() {
    let dir = TestDir::new("menu-compare-stalled");
    dir.file(".hidden", "quiet.txt\n");
    let quiet = dir.file("quiet.txt", "quiet").exact_text().into_owned();
    let plain = dir.file("plain.txt", "plain").exact_text().into_owned();
    let mounts = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - nfs n:/s rw\n",
        dir.path().display()
    );
    let (started_tx, started_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    COMPARE_HOOKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(
            dir.path().to_path_buf(),
            CompareHook {
                mounts,
                deadline: Duration::from_millis(100),
                read: Box::new(move |parent| {
                    let _ = started_tx.send(());
                    let _ = release_rx.recv();
                    crate::backend::scan::dot_hidden::read(parent)
                }),
            },
        );
    let _guard = HookGuard {
        parent: dir.path().to_path_buf(),
        release: Some(release_tx),
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let menu = MenuActions::new(tx);

    assert!(menu.request(
        r#"{"c":"menuaction","op":"snapshot","id":1}"#.into(),
        vec![quiet, plain],
        None,
    ));
    assert!(next_reply(&rx).get("ruleHidden").is_none());
    assert!(menu.request(
        r#"{"c":"menuaction","op":"validate","id":1,"action":"compare"}"#.into(),
        Vec::new(),
        None,
    ));
    assert!(started_rx.recv_timeout(BOUND).is_ok());
    assert!(next_reply(&rx).get("ruleHidden").is_none());
    assert!(menu.request(
        r#"{"c":"menuaction","op":"validate","id":1,"action":"copy"}"#.into(),
        Vec::new(),
        None,
    ));
    assert!(next_reply(&rx).get("ruleHidden").is_none());
}
