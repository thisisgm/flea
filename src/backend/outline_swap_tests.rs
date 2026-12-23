//! A folder swapped after its check passed: nothing reaches what took its name, by copy, move, link or image.
use super::*;
use crate::backend::collide::{Ask, Policy, Question};
use crate::backend::menu_actions::Selected;
use crate::backend::opsreq::destdir::{test_hook, DEST_REPLACED};
use crate::backend::opsreq::{run_transfer_checked, OpMsg, TransferChecks};
use crate::backend::undo::{ItemIdentity, Journal, Step};
use crate::backend::{hometrash, movebatch, pasteimage, trash};

#[path = "outline_link_kept_tests.rs"]
mod outline_link_kept_tests;
#[path = "outline_link_replace_tests.rs"]
mod outline_link_replace_tests;
#[path = "outline_link_swap_tests.rs"]
mod outline_link_swap_tests;

const MINE: &str = "mine.txt";

// The folder A as the listing read it, and where it stands once another item takes its name.
struct Shown {
    root: TestDir,
    path: PathBuf,
    held: (u64, u64),
    link: bool,
}

fn shown(name: &str, link: bool) -> Shown {
    let root = TestDir::new(name);
    let path = root.dir("A");
    let held = identity(&path);
    Shown {
        root,
        path,
        held,
        link,
    }
}

impl Shown {
    fn selected(&self) -> Selected {
        Selected::opened(&text(&self.path), self.held)
    }

    fn moved(&self) -> PathBuf {
        self.root.join("was-A")
    }

    fn sources(&self) -> Vec<String> {
        ["one", "two"]
            .iter()
            .map(|name| text(&self.root.file(name, name)))
            .collect()
    }

    // Takes A away and gives its name to another folder, or to a link to one, that holds a file of its own.
    fn swap(&self) -> impl FnOnce() + Send + 'static {
        self.root.assert_contains(&self.path);
        let (path, moved, link) = (self.path.clone(), self.moved(), self.link);
        let other = self.root.join("other");
        move || {
            std::fs::rename(&path, &moved).unwrap();
            let real = if link { &other } else { &path };
            std::fs::create_dir(real).unwrap();
            std::fs::write(real.join(MINE), "mine").unwrap();
            if link {
                symlink(&other, &path).unwrap();
            }
        }
    }

    #[track_caller]
    fn replacement_untouched(&self, what: &str) {
        assert_eq!(names(&self.path), [MINE], "{what} reached the replacement");
        assert_eq!(
            std::fs::read_to_string(self.path.join(MINE)).unwrap(),
            "mine",
            "{what}"
        );
    }

    // The answer a Replace card gave for sources whose names A already holds.
    fn replacing(&self, sources: &[String]) -> Policy {
        let seen = sources.iter().map(|raw| {
            let src = PathBuf::from(raw);
            let there = ItemIdentity::inspect(&self.path.join(src.file_name().unwrap())).unwrap();
            (src, there)
        });
        let question = Question {
            id: 1,
            dest: self.path.clone(),
            seen: seen.collect(),
            twins: Default::default(),
            menu: None,
            fat: None,
        };
        let ask = Ask {
            word: Some("replace".into()),
            id: 1,
            ..Ask::default()
        };
        ask.policy(Some(question), &self.path)
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

// The home Trash of this test thread, forgotten on the way out.
struct Trashed;

fn trash_root(root: &TestDir) -> Trashed {
    hometrash::set_test_trash_root(Some(root.dir("Trash")));
    // No gio may run for a held folder: it would look the name up again in its own process.
    trash::STAND_IN.with(|slot| {
        *slot.borrow_mut() = Some(std::rc::Rc::new(|args: &[&str]| {
            panic!("gio ran: {args:?}")
        }));
    });
    Trashed
}

impl Drop for Trashed {
    fn drop(&mut self) {
        hometrash::set_test_trash_root(None);
        trash::STAND_IN.with(|slot| *slot.borrow_mut() = None);
    }
}

type Done = (usize, usize, Vec<Step>, Vec<String>);

fn transfer(shown: &Shown, moving: bool, sources: Vec<String>, collision: Policy) -> Done {
    let (tx, rx) = channel();
    let checks = TransferChecks {
        selection: None,
        destination: Some(shown.selected()),
        collision,
    };
    let dest = shown.path.clone();
    run_transfer_checked(1, moving, sources, dest, Default::default(), tx, checks);
    let mut errors = Vec::new();
    for answer in rx {
        match answer {
            OpMsg::Item { ok: false, err, .. } => errors.push(err),
            OpMsg::TransferDone {
                ok, failed, entry, ..
            } => return (ok, failed, entry.steps, errors),
            _ => {}
        }
    }
    panic!("the transfer answers its done line");
}

#[test]
fn outline_transfer_swapped_after_its_check_never_reaches_the_replacement() {
    for link in [false, true] {
        for (moving, staged) in [(false, false), (true, false), (true, true)] {
            let what = format!("link {link}, moving {moving}, staged {staged}");
            let shown = shown("outline-transfer-swap", link);
            let sources = shown.sources();
            test_hook::after_check(&shown.path, 1, shown.swap());
            movebatch::test_set_force_copy(staged);
            let (ok, failed, steps, errors) =
                transfer(&shown, moving, sources.clone(), Policy::default());
            movebatch::test_set_force_copy(false);
            shown.replacement_untouched(&what);
            // The checked item lands in the folder that was shown, wherever that went; the next one is refused.
            assert_eq!(
                (ok, failed, errors),
                (1, 1, vec![DEST_REPLACED.to_string()]),
                "{what}"
            );
            assert_eq!(names(&shown.moved()), ["one"], "{what}");
            assert_eq!(
                std::fs::read_to_string(&sources[1]).unwrap(),
                "two",
                "{what} lost its source"
            );
            assert_eq!(Path::new(&sources[0]).exists(), !moving, "{what}");
            let landed = shown.path.join("one");
            assert!(
                matches!(&steps[..], [Step::Moved { to, .. } | Step::Copied { to, .. }] if *to == landed),
                "{what}: {steps:?}"
            );
        }
    }
}

#[test]
fn outline_transfer_of_a_folder_swapped_after_its_check_never_reaches_the_replacement() {
    for moving in [false, true] {
        let shown = shown("outline-transfer-tree", false);
        shown.root.dir("tree");
        shown.root.dir("tree/sub");
        shown.root.file("tree/sub/deep.txt", "deep");
        test_hook::after_check(&shown.path, 1, shown.swap());
        crate::backend::copyfile::test_force_exdev(moving);
        let source = text(&shown.root.join("tree"));
        let (ok, failed, _, errors) = transfer(&shown, moving, vec![source], Policy::default());
        crate::backend::copyfile::test_force_exdev(false);
        shown.replacement_untouched("a tree");
        assert_eq!((ok, failed), (1, 0), "{errors:?}");
        assert_eq!(names(&shown.moved()), ["tree"]);
        let deep = shown.moved().join("tree/sub/deep.txt");
        assert_eq!(std::fs::read_to_string(deep).unwrap(), "deep");
    }
}

// The held path spells the folder another way, and it is still the folder itself.
#[test]
fn outline_transfer_of_a_folder_into_itself_is_refused_through_the_held_path() {
    for moving in [false, true] {
        let shown = shown("outline-transfer-itself", false);
        shown.root.file("A/one", "one");
        let itself = vec![text(&shown.path)];
        let (ok, failed, steps, errors) = transfer(&shown, moving, itself, Policy::default());
        assert_eq!((ok, failed, steps), (0, 1, Vec::new()), "{errors:?}");
        assert_eq!(names(&shown.path), ["one"]);
        // A move onto the item itself keeps it where it is.
        if moving {
            let there = vec![text(&shown.path.join("one"))];
            let (.., steps, _) = transfer(&shown, moving, there, Policy::default());
            assert!(steps.is_empty(), "{steps:?}");
            assert_eq!(names(&shown.path), ["one"]);
        }
    }
}

#[test]
fn outline_transfer_replace_never_trashes_from_the_folder_that_took_the_name() {
    for moving in [false, true] {
        let shown = shown("outline-transfer-replace", false);
        let _trash = trash_root(&shown.root);
        let source = text(&shown.root.file(MINE, "incoming"));
        shown.root.file(&format!("A/{MINE}"), "old");
        let policy = shown.replacing(std::slice::from_ref(&source));
        test_hook::after_check(&shown.path, 1, shown.swap());
        let (ok, failed, _, errors) = transfer(&shown, moving, vec![source], policy);
        shown.replacement_untouched("replace");
        assert_eq!((ok, failed), (1, 0), "{errors:?}");
        assert_eq!(
            std::fs::read_to_string(shown.moved().join(MINE)).unwrap(),
            "incoming"
        );
        assert_eq!(
            std::fs::read_to_string(shown.root.join("Trash/files").join(MINE)).unwrap(),
            "old"
        );
    }
}

#[test]
fn outline_transfer_replace_undoes_by_the_name_that_was_shown() {
    for moving in [false, true] {
        let shown = shown("outline-transfer-undo", false);
        let _trash = trash_root(&shown.root);
        let source = shown.root.file(MINE, "incoming");
        shown.root.file(&format!("A/{MINE}"), "old");
        shown.root.dir("tree");
        shown.root.file("tree/leaf", "leaf");
        let sources = vec![text(&source), text(&shown.root.join("tree"))];
        let policy = shown.replacing(&sources[..1]);
        let (ok, failed, steps, errors) = transfer(&shown, moving, sources, policy);
        assert_eq!((ok, failed), (2, 0), "{errors:?}");
        assert_eq!(names(&shown.path), [MINE, "tree"]);
        assert!(!format!("{steps:?}").contains("/proc/self/fd"), "{steps:?}");
        let mut journal = Journal::new();
        journal.push(crate::backend::undo::Entry {
            op: "copy".into(),
            steps,
        });
        journal.undo().unwrap();
        assert_eq!(names(&shown.path), [MINE], "moving {moving}");
        assert_eq!(
            std::fs::read_to_string(shown.path.join(MINE)).unwrap(),
            "old"
        );
        assert_eq!(std::fs::read_to_string(&source).unwrap(), "incoming");
        assert!(shown.root.join("tree/leaf").is_file());
    }
}

#[test]
fn outline_pasteimage_swapped_after_its_check_never_reaches_the_replacement() {
    for link in [false, true] {
        let shown = shown("outline-image-swap", link);
        test_hook::after_check(&shown.path, 1, shown.swap());
        let read = || Ok(b"PNGDATA".to_vec());
        let (line, entry) =
            pasteimage::execute_with_reader(&shown.path, Some(shown.selected()), "i.png", read);
        shown.replacement_untouched("pasteimage");
        assert_eq!(
            names(&shown.moved()),
            ["i.png"],
            "one image and no temp: {line}"
        );
        assert!(line.contains(&text(&shown.path.join("i.png"))), "{line}");
        let steps = entry.unwrap().steps;
        assert!(
            matches!(&steps[..], [Step::MadeFile { path, .. }] if *path == shown.path.join("i.png"))
        );
    }
}

#[test]
fn outline_pasteimage_swapped_while_the_clipboard_is_read_is_refused() {
    for link in [false, true] {
        let shown = shown("outline-image-read", link);
        let swap = shown.swap();
        let read = || {
            swap();
            Ok(b"PNGDATA".to_vec())
        };
        let (line, entry) =
            pasteimage::execute_with_reader(&shown.path, Some(shown.selected()), "i.png", read);
        assert!(line.contains(DEST_REPLACED) && entry.is_none(), "{line}");
        shown.replacement_untouched("pasteimage");
        assert!(empty(&shown.moved()));
    }
}

#[test]
fn outline_pasteimage_refuses_a_partial_or_malformed_identity() {
    let shown = shown("outline-image-malformed", false);
    let (dev, ino) = shown.held;
    let pairs = [
        format!(r#""destDev":{dev}"#),
        format!(r#""destIno":{ino}"#),
        format!(r#""destDev":-1,"destIno":{ino}"#),
        format!(r#""destDev":{dev}.5,"destIno":{ino}"#),
        format!(r#""destDev":{dev},"destIno":"{ino}""#),
        format!(r#""destDev":{dev},"destIno":null"#),
    ];
    let (tx, rx) = channel();
    let mut ops = opsdispatch::Ops::new(tx);
    for pair in pairs {
        let dest = text(&shown.path);
        let line = format!(r#"{{"c":"pasteimage","dest":"{dest}","name":"i.png",{pair}}}"#);
        let mut out = Vec::new();
        pasteimage::start(&mut out, &mut ops, pasteimage::Ask::parse(&line));
        let reply = String::from_utf8(out).unwrap();
        assert!(
            reply.contains(r#""t":"error""#) && reply.contains("nothing was written"),
            "{pair}: {reply}"
        );
        assert!(rx.try_recv().is_err() && empty(&shown.path), "{pair}");
    }
}
