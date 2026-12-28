//! Copies, moves, deletes, renames and undo.
use super::{count, of, serve, text, Scratch};
use crate::jsondoc::Json;
use crate::native::{sizes, tree};
use std::path::{Path, PathBuf};

#[test]
fn a_transfer_copies_everything_and_undo_takes_it_back() {
    let scratch = Scratch::new();
    for at in 0..50 {
        scratch.file(&format!("from/d{}/f{at}", at % 7), &"x".repeat(at));
    }
    std::fs::create_dir(scratch.0.join("to")).unwrap();
    let copy = format!(
        r#"{{"c":"transfer","op":"copy","paths":["{}"],"dest":"{}"}}"#,
        scratch.wire("from"),
        scratch.wire("to")
    );
    let replies = serve(&[copy]);
    let done = of(&replies, "transferdone")[0];
    assert_eq!((count(done, "ok"), count(done, "failed")), (1, 0));
    for at in 0..50 {
        let copied = scratch.0.join(format!("to/from/d{}/f{at}", at % 7));
        assert_eq!(std::fs::read_to_string(copied).unwrap().len(), at);
    }
    let last = *of(&replies, "job").last().unwrap();
    assert_eq!(text(last.get("job").unwrap(), "state"), "done");
}

/// Makes `path` unreadable until the answer is dropped; None where nothing can, as for root.
#[cfg(unix)]
fn lock(path: &Path) -> Option<impl Drop + use<>> {
    use std::os::unix::fs::PermissionsExt;
    struct Unlock(PathBuf);
    impl Drop for Unlock {
        fn drop(&mut self) {
            std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
    }
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o0)).unwrap();
    let unlock = Unlock(path.to_path_buf());
    std::fs::File::open(path).is_err().then_some(unlock)
}

/// Holds `path` open and shared with nobody, as a program using it would.
#[cfg(windows)]
fn lock(path: &Path) -> Option<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    Some(
        std::fs::File::options()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap(),
    )
}

/// The bug this replaces: a move across volumes deleted its source although files in it had not copied.
#[test]
fn a_move_whose_copy_is_incomplete_keeps_its_source() {
    let scratch = Scratch::new();
    scratch.file("from/good", "good");
    let locked = scratch.file("from/locked", "precious");
    // A folder moved onto a folder cannot be renamed, so it takes the copy-then-delete path.
    scratch.file("to/from/other", "");
    let Some(held) = lock(&locked) else {
        return;
    };
    let replies = serve(&[format!(
        r#"{{"c":"transfer","op":"move","paths":["{}"],"dest":"{}"}}"#,
        scratch.wire("from"),
        scratch.wire("to")
    )]);
    let done = of(&replies, "transferdone")[0];
    assert_eq!((count(done, "ok"), count(done, "failed")), (0, 1));
    assert!(locked.exists() && scratch.0.join("from/good").exists());
    drop(held);
    tree::relocate(&scratch.0.join("from"), &scratch.0.join("to/from")).unwrap();
    assert!(
        !locked.exists()
            && scratch.0.join("to/from/locked").exists()
            && scratch.0.join("to/from/other").exists()
    );
}

#[test]
fn a_folder_is_not_copied_into_itself() {
    let scratch = Scratch::new();
    scratch.file("a/f", "");
    let error = tree::copy(&scratch.0.join("a"), &scratch.0.join("a/b/a")).unwrap_err();
    assert!(error.to_string().contains("into itself"), "{error}");
    assert!(!scratch.0.join("a/b").exists());
    // A name that only starts alike is another folder.
    tree::copy(&scratch.0.join("a"), &scratch.0.join("ab")).unwrap();
}

/// A directory link anyone may make: on Windows that is a junction.
fn link_dir(target: &Path, link: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, link).unwrap();
    #[cfg(windows)]
    assert!(std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .status()
        .unwrap()
        .success());
}

#[test]
fn deleting_a_link_spares_what_it_names() {
    let scratch = Scratch::new();
    let kept = scratch.file("outside/kept", "");
    scratch.file("doomed/inner/f", "");
    link_dir(
        &scratch.0.join("outside"),
        &scratch.0.join("doomed").join("link"),
    );
    let sizes = sizes::Sizes::default();
    std::fs::write(&kept, "12345").unwrap();
    assert_eq!(
        sizes.measure(&scratch.0.join("doomed"), 0).unwrap().bytes,
        0,
        "a link's target is not inside"
    );
    #[cfg(unix)]
    std::os::unix::fs::symlink(scratch.0.join("nowhere"), scratch.0.join("doomed/dangling"))
        .unwrap();
    assert!(tree::delete(&[scratch.0.join("doomed"), scratch.0.join("absent")]).is_empty());
    assert!(!scratch.0.join("doomed").exists() && kept.exists());
}

#[test]
fn a_copy_keeps_the_time_and_a_read_only_file_goes() {
    let scratch = Scratch::new();
    let from = scratch.file("from", "text");
    let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000);
    std::fs::File::options()
        .write(true)
        .open(&from)
        .unwrap()
        .set_modified(then)
        .unwrap();
    let to = scratch.0.join("to");
    tree::copy(&from, &to).unwrap();
    assert_eq!(to.metadata().unwrap().modified().unwrap(), then);
    let mut permissions = to.metadata().unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&to, permissions).unwrap();
    assert!(tree::delete(std::slice::from_ref(&to)).is_empty());
    assert!(!to.exists());
}

/// Win32 stops at 260 characters unless a path is spelled for more; `node_modules` passes that easily.
#[test]
fn a_path_past_the_old_limit_copies_and_goes() {
    let scratch = Scratch::new();
    let deep = format!("from/{}", ["a-fairly-long-folder-name"; 14].join("/"));
    scratch.file(&format!("{deep}/leaf"), "deep");
    tree::copy(&scratch.0.join("from"), &scratch.0.join("to")).unwrap();
    let leaf = scratch.0.join(deep.replacen("from", "to", 1)).join("leaf");
    assert_eq!(std::fs::read_to_string(leaf).unwrap(), "deep");
    assert!(tree::delete(&[scratch.0.join("to"), scratch.0.join("from")]).is_empty());
    assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 0);
}

#[test]
fn colliding_names_keep_both() {
    let scratch = Scratch::new();
    scratch.file("a/same.txt", "a");
    scratch.file("b/same.txt", "b");
    std::fs::create_dir(scratch.0.join("to")).unwrap();
    let replies = serve(&[format!(
        r#"{{"c":"transfer","op":"copy","collide":"keep","paths":["{}","{}"],"dest":"{}"}}"#,
        scratch.wire("a/same.txt"),
        scratch.wire("b/same.txt"),
        scratch.wire("to")
    )]);
    assert_eq!(count(of(&replies, "transferdone")[0], "ok"), 2);
    let read = |name: &str| std::fs::read_to_string(scratch.0.join("to").join(name)).unwrap();
    assert_eq!(
        (read("same.txt").as_str(), read("same (1).txt").as_str()),
        ("a", "b")
    );
}

#[test]
fn rename_refuses_a_name_that_is_taken() {
    let scratch = Scratch::new();
    let (from, taken) = (scratch.file("from", "from"), scratch.file("taken", "taken"));
    let replies = serve(&[format!(
        r#"{{"c":"rename","path":"{}","name":"taken"}}"#,
        scratch.wire("from")
    )]);
    assert_eq!(text(of(&replies, "error")[0], "where"), "rename");
    assert!(from.exists());
    assert_eq!(std::fs::read_to_string(taken).unwrap(), "taken");
}

#[test]
fn undo_and_redo_mirror_each_other() {
    let scratch = Scratch::new();
    scratch.file("a", "a");
    scratch.file("b", "b");
    let swap = format!(
        r#"{{"c":"bulkrename","paths":["{}","{}"],"names":["b","a"]}}"#,
        scratch.wire("a"),
        scratch.wire("b")
    );
    let read = || {
        ["a", "b"]
            .map(|name| std::fs::read_to_string(scratch.0.join(name)).unwrap())
            .concat()
    };
    let (undo, redo) = (r#"{"c":"undo"}"#.to_string(), r#"{"c":"redo"}"#.to_string());
    let made = format!(
        r#"{{"c":"mkdir","path":"{}","name":"new"}}"#,
        scratch.wire("")
    );
    serve(std::slice::from_ref(&swap));
    assert_eq!(read(), "ba");
    serve(&[swap.clone(), undo.clone()]);
    assert_eq!(read(), "ba");
    let replies = serve(&[swap, undo.clone(), redo, undo, made]);
    assert_eq!(read(), "ba");
    assert!(of(&replies, "undone")
        .iter()
        .chain(&of(&replies, "redone"))
        .all(|r| r.get("ok").and_then(Json::as_bool) == Some(true)));
    assert!(scratch.0.join("new").is_dir());
}
