//! The held folder itself: what opens, how its paths are spelled, and that nothing outlives it.
use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::MetadataExt;

fn shown(path: &Path) -> Selected {
    let meta = path.metadata().unwrap();
    Selected::opened(&path.to_string_lossy(), (meta.dev(), meta.ino()))
}

#[test]
fn a_held_folder_spells_its_paths_by_the_shown_name_until_it_closes() {
    let d = TestDir::new("destdir-spelled");
    let path = d.dir("A");
    let folder = DestDir::open(shown(&path)).unwrap();
    let (at, leaf) = (folder.at().to_path_buf(), folder.at().join("sub/leaf"));
    assert!(is_held(&at) && is_held(&leaf) && !is_held(&path));
    assert_eq!(spelled(&at), path);
    assert_eq!(spelled(&leaf), path.join("sub/leaf"));
    assert_eq!(spelled(&path), path);
    let name = path.to_string_lossy();
    assert_eq!(
        folder.say(format!("{} failed", leaf.display())),
        format!("{name}/sub/leaf failed")
    );
    // Another descriptor whose number only starts with this one is not this folder.
    let longer = format!("{}7/leaf failed", at.display());
    assert_eq!(folder.say(longer.clone()), longer);
    drop(folder);
    assert!(!is_held(&leaf), "a closed folder's number means nothing");
}

#[test]
fn only_the_directory_that_was_shown_opens() {
    let d = TestDir::new("destdir-open");
    let path = d.dir("A");
    let held = shown(&path);
    d.assert_contains(&path);
    std::fs::rename(&path, d.join("moved")).unwrap();
    assert_eq!(
        DestDir::open(held.clone()).err(),
        Some(DEST_REPLACED),
        "a gone name"
    );
    // The very directory, reached through a link that took its name.
    std::os::unix::fs::symlink(d.join("moved"), &path).unwrap();
    assert_eq!(
        DestDir::open(held.clone()).err(),
        Some(DEST_REPLACED),
        "a link"
    );
    std::fs::remove_file(&path).unwrap();
    d.dir("A");
    assert_eq!(
        DestDir::open(held).err(),
        Some(DEST_REPLACED),
        "another folder"
    );
}

// Sample input: a device and inode pair, where a digit prefix of a longer token is not the number that was sent.
#[test]
fn an_identity_is_two_whole_unsigned_numbers_or_a_refusal() {
    let read = |line: &str| held_dest(&crate::jsondoc::parse(line).unwrap_or(Json::Null));
    let dev = |value: &str| read(&format!(r#"{{"destDev":{value},"destIno":7}}"#));
    assert_eq!(read(r#"{"c":"transfer"}"#), Ok(None));
    assert_eq!(read(r#"{"dest":"\"destDev\":5"}"#), Ok(None));
    assert_eq!(
        read(r#"{"other":{"destDev":5}}"#),
        Ok(None),
        "not this request's own field"
    );
    assert_eq!(dev("56"), Ok(Some((56, 7))));
    assert_eq!(dev(" 0 "), Ok(Some((0, 7))));
    assert_eq!(dev("18446744073709551615"), Ok(Some((u64::MAX, 7))));
    let spaced = "{ \"dest\\u0044ev\"\t: 5 , \"\\u0064estIno\" :7 }";
    assert_eq!(read(spaced), Ok(Some((5, 7))));
    for bad in [
        "18446744073709551616",
        "-1",
        "+1",
        "5.5",
        "5e3",
        "\"5\"",
        "null",
        "true",
        "[5]",
        "5 6",
        "",
    ] {
        assert_eq!(dev(bad), Err(DEST_MALFORMED), "{bad}");
    }
    for bad in [
        r#"{"destDev":5}"#,
        r#"{"destIno" :5}"#,
        r#"{"c":"transfer""#,
        "[]",
    ] {
        assert_eq!(read(bad), Err(DEST_MALFORMED), "{bad}");
    }
}
