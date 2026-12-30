// Whatever happens after the second name was asked for, it is removed or the reply names it.
use super::*;

#[test]
fn a_timeout_before_the_link_keeps_undo_but_a_leftover_link_does_not() {
    let d = TestDir::new("fresh-look-stalls");
    let _mount = mounted(d.path(), "fuse.sshfs");
    let path = d.file("new.txt", "");
    let identity = ItemIdentity::inspect(&path).unwrap();
    let mut journal = journal("mkfile", Step::MadeFile { path: path.clone(), identity });
    let offline = serve(d.path(), Quirk::TimedOut);
    for _ in 0..2 {
        let refused = journal.undo().unwrap_err();
        assert!(!refused.msg.contains(".flea-asked-"));
        assert!(!journal.is_empty());
    }
    drop(offline);
    let _keeps = serve(d.path(), Quirk::Keeps);
    let refused = journal.undo().unwrap_err();
    assert!(journal.is_empty(), "a retry could leave another second name");
    let left: Vec<_> = names(d.path()).into_iter().filter(|name| name.starts_with(".flea-asked-")).collect();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(refused.msg.ends_with(&left[0]), "{}", refused.msg);
    assert_eq!(refused.where_, "undo");
}

// A server can make the name and answer a general failure, or be gone before it answers. After no answer the name is in doubt
// even where nobody can see it.
#[test]
fn a_second_name_is_removed_or_named_whatever_the_server_answers() {
    let failure = [Quirk::Broken, Quirk::NoLinks, Quirk::Keeps];
    for (quirks, stays) in [(&failure[..2], false), (&failure, true), (&[Quirk::Cut], true), (&[Quirk::Fails], false)] {
        for (link, mode) in [(false, 0o700), (true, 0o700), (false, 0o300), (true, 0o300)] {
            let d = TestDir::new("fresh-look-answers");
            let (from, folder) = (d.join("from"), d.dir("folder"));
            if link { symlink("nowhere", &from).unwrap() } else { std::fs::write(&from, "mine").unwrap() }
            let _mount = mounted(d.path(), "fuse.sshfs");
            let mut journal = copied(&from, &folder.join("copy"), false);
            let _server: Vec<_> = quirks.iter().map(|quirk| serve(&folder, *quirk)).collect();
            let set = |mode| std::fs::set_permissions(&folder, std::os::unix::fs::PermissionsExt::from_mode(mode)).unwrap();
            set(mode);
            let undone = journal.undo();
            set(0o700);
            let now = names(&folder);
            let left: Vec<_> = now.iter().filter(|name| name.starts_with(".flea-asked-")).collect();
            assert_eq!(left.len(), usize::from(stays), "{quirks:?} {link}: {now:?}");
            let unanswered = quirks == [Quirk::Fails];
            assert_eq!(undone.is_ok(), link && !stays && !unanswered, "{quirks:?} {link}: {undone:?}");
            assert_eq!(now.len(), if undone.is_ok() { 0 } else { 1 + left.len() }, "{quirks:?} {link}: {now:?}");
            assert!(undone.as_ref().err().is_none_or(|refused| refused.where_ == "undo"), "{quirks:?} {link}: {undone:?}");
            let said = undone.map_or_else(|refused| refused.msg, |_| String::new());
            assert!(left.first().is_none_or(|name| said.contains(name.as_str())), "{quirks:?} {link}: {said}");
            assert!(!unanswered || said.contains(".flea-asked-"), "{link}: {said}");
        }
    }
}
