//! The private folder: closed to others, gone once empty, and publishing only onto a free name.
use super::*;
use crate::backend::renamecompat::{test_fail_hard_link, test_fail_renameat2};
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;

const EIO: i32 = 5;
const EACCES: i32 = 13;
const ENOSPC: i32 = 28;
const EMLINK: i32 = 31;
const EDQUOT: i32 = 122;

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

// A private folder in `dir` whose item holds "made", and the identity that item was given.
fn holding(dir: &Path) -> (PrivateDir, ItemIdentity) {
    let private = PrivateDir::within(dir, OsStr::new("a")).unwrap();
    std::fs::write(private.item(), "made").unwrap();
    let made = ItemIdentity::record(&private.item().symlink_metadata().unwrap());
    (private, made)
}

#[test]
fn the_folder_is_its_owner_s_alone_and_goes_once_it_is_empty() {
    let d = TestDir::new("privatedir-mode");
    let dir = d.dir("in");
    let (private, made) = holding(&dir);
    let at = dir.join(&private.name);
    let meta = at.symlink_metadata().unwrap();
    assert!(meta.is_dir());
    assert_eq!(meta.permissions().mode() & 0o777, OWNER_ONLY);
    let kept = private.place();
    assert_eq!(kept.0, Some(at.join("a")));
    assert_eq!(
        kept.to_string(),
        format!("kept as {}", at.join("a").display())
    );
    private.discard(&made).unwrap();
    drop(private);
    assert!(names(&dir).is_empty());
}

#[test]
fn a_folder_others_can_write_to_or_that_already_holds_something_is_refused() {
    let d = TestDir::new("privatedir-verify");
    let dir = d.dir("in");
    let private = PrivateDir::within(&dir, OsStr::new("a")).unwrap();
    verify(&private.dir).unwrap();
    let at = dir.join(&private.name);
    for mode in [0o720, 0o702, 0o777] {
        std::fs::set_permissions(&at, std::fs::Permissions::from_mode(mode)).unwrap();
        assert_eq!(
            verify(&private.dir).unwrap_err().kind(),
            ErrorKind::Unsupported,
            "{mode:o}"
        );
    }
    std::fs::set_permissions(&at, std::fs::Permissions::from_mode(OWNER_ONLY)).unwrap();
    std::fs::write(at.join("theirs"), "sentinel").unwrap();
    assert!(verify(&private.dir).is_err());
    drop(private);
    assert_eq!(
        std::fs::read_to_string(at.join("theirs")).unwrap(),
        "sentinel"
    );
}

// A mount without the rename flag publishes through link(2), which refuses a taken name just the same.
#[test]
fn publishing_never_replaces_what_holds_the_name() {
    for no_flag in [None, Some(EINVAL), Some(EOPNOTSUPP), Some(ENOSYS)] {
        let d = TestDir::new("privatedir-publish");
        let dir = d.dir("in");
        let (private, made) = holding(&dir);
        let (taken, free) = (d.file("in/taken", "sentinel"), dir.join("free"));
        if let Some(code) = no_flag {
            test_fail_renameat2(code);
        }
        let refused = private.publish(&taken).unwrap_err();
        assert_eq!(refused.kind(), ErrorKind::AlreadyExists, "{no_flag:?}");
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), "sentinel");
        if let Some(code) = no_flag {
            test_fail_renameat2(code);
        }
        assert_eq!(private.publish(&free).unwrap(), None);
        assert!(made.unedited(&ItemIdentity::inspect(&free).unwrap()));
        drop(private);
        assert_eq!(names(&dir), ["free", "taken"], "{no_flag:?}");
    }
}

#[test]
fn a_mount_with_neither_exclusive_step_publishes_nothing() {
    let d = TestDir::new("privatedir-neither");
    let dir = d.dir("in");
    let (private, made) = holding(&dir);
    test_fail_renameat2(EINVAL);
    test_fail_hard_link(Some(EPERM));
    let refused = private.publish(&dir.join("free")).unwrap_err();
    assert_eq!(refused.kind(), ErrorKind::Unsupported);
    assert_eq!(names(&dir), [private.name.as_str()]);
    private.discard(&made).unwrap();
    drop(private);
    assert!(names(&dir).is_empty());
}

// The parent is shared, so the folder's own name can be given to something else at any moment.
#[test]
fn a_folder_that_took_the_name_is_neither_published_nor_removed() {
    for publish in [true, false] {
        let d = TestDir::new("privatedir-swapped");
        let dir = d.dir("in");
        let (private, made) = holding(&dir);
        let at = dir.join(&private.name);
        std::fs::rename(&at, dir.join("aside")).unwrap();
        std::fs::create_dir(&at).unwrap();
        if publish {
            private.publish(&dir.join("free")).unwrap();
            assert_eq!(std::fs::read_to_string(dir.join("free")).unwrap(), "made");
        } else {
            private.discard(&made).unwrap();
        }
        drop(private);
        assert!(at.is_dir(), "an empty folder of someone else's stays");
        assert!(names(&dir.join("aside")).is_empty());
    }
}

// The folder is made, and before it is opened another one takes its name: that one is refused, and never removed.
#[test]
fn a_folder_swapped_in_before_it_is_checked_is_refused_and_stays() {
    let d = TestDir::new("privatedir-unwind");
    let dir = d.dir("in");
    let aside = dir.join("aside");
    let (tell, told) = std::sync::mpsc::channel();
    faults::after_mkdir(move |at| {
        std::fs::rename(at, &aside).unwrap();
        std::fs::create_dir(at).unwrap();
        std::fs::set_permissions(at, std::fs::Permissions::from_mode(0o777)).unwrap();
        tell.send(at.file_name().unwrap().to_owned()).unwrap();
    });
    let refused = PrivateDir::within(&dir, OsStr::new("a")).err().unwrap();
    assert_eq!(refused.kind(), ErrorKind::Unsupported);
    let theirs = told.recv().unwrap().into_string().unwrap();
    assert_eq!(names(&dir), [theirs, "aside".into()]);
}

// Where others can write, the name can change hands between any look at it and rmdir, so the empty folder stays. A sticky
// folder lets only the owner of a name or of the folder take it, so there it goes.
#[test]
fn a_folder_in_a_shared_parent_stays_and_one_in_an_owned_parent_goes() {
    for (mode, stays) in [
        (0o700, false),
        (0o755, false),
        (0o775, true),
        (0o757, true),
        (0o1777, false),
    ] {
        let d = TestDir::new("privatedir-shared");
        let dir = d.dir("in");
        let (private, made) = holding(&dir);
        // Set late, because what counts is who can write at the moment the name would be removed.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(mode)).unwrap();
        let name = private.name.clone();
        private.discard(&made).unwrap();
        drop(private);
        let left = if stays { vec![name] } else { Vec::new() };
        assert_eq!(names(&dir), left, "{mode:o}");
        if let [name] = &left[..] {
            assert!(names(&dir.join(name)).is_empty(), "nothing is in it");
        }
    }
}

// The link took its public name and the private one would not go: the item is published, and the text says where the other is.
#[test]
fn a_published_item_whose_private_name_stays_is_published_with_a_warning() {
    let d = TestDir::new("privatedir-twin");
    let dir = d.dir("in");
    let (private, _) = holding(&dir);
    test_fail_renameat2(EOPNOTSUPP);
    faults::UNLINK.set(Some(EIO));
    let left = private.publish(&dir.join("free")).unwrap().unwrap();
    let twin = dir.join(&private.name).join("a");
    assert!(left.contains("could not read or write"), "{left}");
    assert!(
        left.ends_with(&format!("kept as {}", twin.display())),
        "{left}"
    );
    drop(private);
    let id = |path: &Path| ItemIdentity::inspect(path).unwrap();
    assert!(id(&twin).same_item(&id(&dir.join("free"))));
}

#[test]
fn a_link_that_fails_for_a_reason_of_its_own_keeps_that_reason() {
    for code in [EACCES, ENOSPC, EMLINK, EDQUOT, EIO] {
        let d = TestDir::new("privatedir-reason");
        let dir = d.dir("in");
        let (private, made) = holding(&dir);
        test_fail_renameat2(EOPNOTSUPP);
        test_fail_hard_link(Some(code));
        let refused = private.publish(&dir.join("free")).unwrap_err();
        assert_eq!(refused.raw_os_error(), Some(code));
        assert_eq!(names(&dir), [private.name.as_str()]);
        private.discard(&made).unwrap();
    }
}

// What could not be read is not known to be ours, so it stays, and the error says where even when the folder was renamed.
#[test]
fn an_item_that_cannot_be_identified_or_taken_back_is_named_where_it_is() {
    for moved in [false, true] {
        let d = TestDir::new("privatedir-live");
        let dir = d.dir("in");
        let (private, made) = holding(&dir);
        let mut at = dir.join(&private.name);
        if moved {
            let aside = dir.join("aside");
            std::fs::rename(&at, &aside).unwrap();
            std::fs::create_dir(&at).unwrap();
            std::fs::write(at.join("a"), "sentinel").unwrap();
            at = aside;
        }
        faults::IDENTIFY.set(Some(EIO));
        let (error, kept) = private
            .identify(private.item().symlink_metadata())
            .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(EIO));
        assert_eq!(kept.0, Some(at.join("a")), "{moved}");
        faults::UNLINK.set(Some(EIO));
        assert_eq!(private.discard(&made).unwrap_err().0, Some(at.join("a")));
        assert_eq!(std::fs::read_to_string(at.join("a")).unwrap(), "made");
    }
}

// The folder is gone and others hold both names it could be told by, so no path is offered.
#[test]
fn a_place_that_leads_elsewhere_is_never_named() {
    let d = TestDir::new("privatedir-gone");
    let dir = d.dir("in");
    let (private, made) = holding(&dir);
    private.discard(&made).unwrap();
    std::fs::remove_dir(dir.join(&private.name)).unwrap();
    for name in [private.name.clone(), format!("{} (deleted)", private.name)] {
        d.dir(&format!("in/{name}"));
        d.file(&format!("in/{name}/a"), "sentinel");
    }
    let kept = private.place();
    assert_eq!(kept.0, None);
    assert!(kept.to_string().ends_with("could not be confirmed"));
}
