// A share over a local folder: a plain stat answers what this computer remembers, and only a question to the server ends that.
use crate::backend::opsreq::destdir::test_hook;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::{fs, io};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Quirk {
    // Refuses every hard link.
    NoLinks,
    // Refuses every hard link as a server does for a file of another user.
    Denies,
    // Answers an error to every hard link.
    Fails,
    // Refuses one of a symlink, as fs.protected_hardlinks does for one of another owner.
    NoLinkOfLinks,
    // Links what a symlink leads to, as macOS and FreeBSD do, and refuses that for a folder.
    Follows,
    // Somebody else has the first second name that is tried.
    Taken,
    // Makes the second name and still answers "not found", "permission denied" with Denies, or a general failure with NoLinks.
    Broken,
    // Makes the second name and is gone. The list of a folder is then an old one, here that of "/".
    Cut,
    // Removes no second name.
    Keeps,
    // Refuses to remove one, but only once this quirk is gone.
    Stalls,
    // Answers "not found" for a stat of a name that its folder shows.
    Hides,
}

const ASKED: &[u8] = b".flea-asked-";
// A target below this is on the server only, in the folder of the link.
pub(crate) const FAR: &str = "/only-on-the-server";

static QUIRKS: Mutex<Vec<(PathBuf, Quirk)>> = Mutex::new(Vec::new());
// The files that got a second name through a link that leads to them, each as it was before its first one, until their server goes.
static LED_TO: Mutex<Vec<(PathBuf, Metadata)>> = Mutex::new(Vec::new());
static REMEMBERED: Mutex<Vec<(PathBuf, Metadata)>> = Mutex::new(Vec::new());

// Holds for every thread below this folder until it drops.
pub(crate) struct Served(PathBuf);

impl Drop for Served {
    fn drop(&mut self) {
        QUIRKS.lock().unwrap().retain(|(mount, _)| *mount != self.0);
        LED_TO.lock().unwrap().retain(|(at, _)| !at.starts_with(&self.0));
    }
}

pub(crate) fn serve(mount: &Path, quirk: Quirk) -> Served {
    let mount = mount.canonicalize().unwrap();
    QUIRKS.lock().unwrap().push((mount.clone(), quirk));
    Served(mount)
}

fn has(at: &Path, quirk: Quirk) -> bool {
    let at = named(at);
    QUIRKS.lock().unwrap().iter().any(|(mount, has)| *has == quirk && at.starts_with(mount))
}

// A test knows an item by its plain name, also where a walk holds its folder by descriptor.
fn named(at: &Path) -> PathBuf {
    let folder = at.parent().unwrap();
    folder.canonicalize().unwrap_or(folder.to_path_buf()).join(at.file_name().unwrap())
}

// Another computer takes its step here, and this one goes on remembering what was there before.
pub(super) fn asked(at: &Path) {
    let (name, stamp) = (named(at), |meta: &Metadata| (meta.ino(), meta.ctime(), meta.ctime_nsec()));
    let was = fs::symlink_metadata(at);
    test_hook::passed(&name.with_extension("asked"));
    let now = fs::symlink_metadata(at);
    if let Ok(was) = was
        && now.map_or(true, |now| stamp(&now) != stamp(&was))
    {
        REMEMBERED.lock().unwrap().push((name, was));
    }
}

fn remembered(name: &Path) -> Option<Metadata> {
    let all = REMEMBERED.lock().unwrap();
    all.iter().find(|(at, _)| at == name).map(|(_, meta)| meta.clone())
}

fn gone(at: &Path) -> io::Result<()> {
    let second = at.file_name().unwrap().as_encoded_bytes().starts_with(ASKED);
    if second && has(at, Quirk::Cut) { Err(io::Error::from_raw_os_error(libc::ENOTCONN)) } else { Ok(()) }
}

pub(super) fn read_dir(at: &Path) -> io::Result<fs::ReadDir> {
    let entries = fs::read_dir(if has(&at.join("any"), Quirk::Cut) { Path::new("/") } else { at })?;
    if at.file_name().is_some() {
        asked(at);
    }
    Ok(entries)
}

pub(super) fn symlink_metadata(at: &Path) -> io::Result<Metadata> {
    gone(at)?;
    let name = named(at);
    if let Some(meta) = remembered(&name) {
        return Ok(meta);
    }
    let meta = fs::symlink_metadata(at)?;
    if has(at, Quirk::Hides) {
        return Err(io::ErrorKind::NotFound.into());
    }
    // A second name moves the ctime here, which sshfs never shows. The only other name of an untouched file still has the old one.
    if name.file_name().unwrap().as_encoded_bytes().starts_with(ASKED) {
        Ok(FIRST.with_borrow(Clone::clone).filter(|first| same(first, &meta)).unwrap_or(meta))
    } else {
        Ok(before(&name, meta))
    }
}

fn same(first: &Metadata, meta: &Metadata) -> bool {
    (first.ino(), first.len(), first.mtime(), first.mtime_nsec())
        == (meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec())
}

fn before(name: &Path, meta: Metadata) -> Metadata {
    let all = LED_TO.lock().unwrap();
    all.iter().find(|(at, first)| at == name && same(first, &meta)).map_or(meta, |(_, first)| first.clone())
}

thread_local! {
    // What the first name was just before its second one was made.
    static FIRST: std::cell::RefCell<Option<Metadata>> = const { std::cell::RefCell::new(None) };
}

pub(super) fn hard_link(from: impl AsRef<Path>, to: &Path) -> io::Result<()> {
    let from = from.as_ref();
    if from == Path::new("/") {
        let name = named(to);
        REMEMBERED.lock().unwrap().retain(|(at, _)| *at != name);
        return fs::hard_link(from, to);
    }
    for (quirk, code) in [(Quirk::Denies, libc::EACCES), (Quirk::Fails, libc::EIO)] {
        if has(to, quirk) && !has(to, Quirk::Broken) {
            return Err(io::Error::from_raw_os_error(code));
        }
    }
    if has(to, Quirk::NoLinks) && !has(to, Quirk::Broken) || has(to, Quirk::NoLinkOfLinks) && symlink_metadata(from)?.is_symlink() {
        return Err(io::Error::from_raw_os_error(libc::EPERM));
    }
    if has(to, Quirk::Taken) {
        let mount = named(to);
        QUIRKS.lock().unwrap().retain(|(at, quirk)| *quirk != Quirk::Taken || !mount.starts_with(at));
        fs::write(to, "somebody else's").unwrap();
    }
    let link = symlink_metadata(from).is_ok_and(|meta| meta.is_symlink());
    let from = if has(to, Quirk::Follows) { led_to(from)? } else { from.to_path_buf() };
    if has(to, Quirk::Follows) && from.is_dir() {
        return Err(io::Error::from_raw_os_error(libc::EACCES));
    }
    let first = fs::symlink_metadata(&from).ok().map(|meta| before(&named(&from), meta));
    if link && first.as_ref().is_some_and(Metadata::is_file) {
        LED_TO.lock().unwrap().extend(first.clone().map(|first| (named(&from), first)));
    }
    FIRST.set(first);
    fs::hard_link(&from, to)?;
    // Linux knows the first name as another kind of item than the second one turns out to be.
    if link && !to.is_symlink() {
        return Err(io::Error::from_raw_os_error(libc::EIO));
    }
    if has(to, Quirk::Broken) {
        let code = if has(to, Quirk::Denies) { libc::EACCES } else if has(to, Quirk::NoLinks) { libc::EPERM } else { libc::ENOENT };
        return Err(io::Error::from_raw_os_error(code));
    }
    gone(to)?;
    Ok(())
}

fn led_to(from: &Path) -> io::Result<PathBuf> {
    match fs::read_link(from).ok().and_then(|target| target.strip_prefix(FAR).map(Path::to_path_buf).ok()) {
        Some(inside) => fs::canonicalize(from.with_file_name(inside)),
        None => fs::canonicalize(from),
    }
}

pub(super) fn remove_file(at: &Path) -> io::Result<()> {
    gone(at)?;
    let stalls = has(at, Quirk::Stalls);
    while has(at, Quirk::Stalls) {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    if stalls || has(at, Quirk::Keeps) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    fs::remove_file(at)
}

#[test]
fn a_followed_target_edit_in_another_second_has_fresh_metadata() {
    use crate::backend::testdir::TestDir;
    use std::time::{Duration, UNIX_EPOCH};

    let dir = TestDir::new("fresh-look-followed-mtime");
    let target = dir.file("target", "old");
    let link = dir.join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let file = fs::OpenOptions::new().write(true).open(&target).unwrap();
    let changed = |second| file.set_modified(UNIX_EPOCH + Duration::new(second, 123_456_789)).unwrap();
    changed(100);
    let _server = serve(dir.path(), Quirk::Follows);
    let probe = dir.join(".flea-asked-edit");
    assert_eq!(hard_link(link, &probe).unwrap_err().raw_os_error(), Some(libc::EIO));
    assert!(probe.is_file());

    fs::write(&target, "new").unwrap();
    changed(110);
    let metadata = symlink_metadata(&target).unwrap();
    assert_eq!((metadata.len(), metadata.mtime(), metadata.mtime_nsec()), (3, 110, 123_456_789));
}
