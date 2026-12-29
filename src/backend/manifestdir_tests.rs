use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::PermissionsExt;

fn owned_seven_hundred(path: &Path) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn a_candidate_on_the_copy_filesystem_is_skipped() {
    let d = TestDir::new("manifestdirskip");
    let same = d.dir("same");
    owned_seven_hundred(&same);
    let dev: u64 = same.symlink_metadata().unwrap().dev();
    assert!(
        pick(std::slice::from_ref(&same), &[dev], current_uid()).is_err(),
        "same-device candidate pins the drive being copied to"
    );
    assert_eq!(
        pick(std::slice::from_ref(&same), &[], current_uid()).unwrap(),
        same,
        "the same directory qualifies once no copy forbids its filesystem"
    );
}

#[test]
fn a_candidate_with_the_wrong_mode_is_never_reused() {
    let d = TestDir::new("manifestdirmode");
    let loose = d.dir("loose");
    std::fs::set_permissions(&loose, std::fs::Permissions::from_mode(0o755)).unwrap();
    let good = d.dir("good");
    owned_seven_hundred(&good);
    assert_eq!(
        pick(&[loose.clone(), good.clone()], &[], current_uid()).unwrap(),
        good,
        "a 0755 directory is skipped, never chmodded into service"
    );
    assert_eq!(
        loose.symlink_metadata().unwrap().permissions().mode() & 0o777,
        0o755,
        "the skipped directory keeps its own mode"
    );
}

#[test]
fn a_symlink_candidate_is_skipped() {
    let d = TestDir::new("manifestdirlink");
    let target = d.dir("target");
    let link = d.join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let good = d.dir("good");
    owned_seven_hundred(&good);
    assert_eq!(
        pick(&[link.clone(), good.clone()], &[], current_uid()).unwrap(),
        good,
        "a planted symlink never becomes the manifest directory"
    );
}

#[test]
fn no_qualifying_candidate_is_a_loud_error() {
    let d = TestDir::new("manifestdirnone");
    let only = d.dir("only");
    owned_seven_hundred(&only);
    let dev: u64 = only.symlink_metadata().unwrap().dev();
    assert!(
        pick(&[only], &[dev], current_uid()).is_err(),
        "no off-copy filesystem means no manifest, said out loud"
    );
}

#[test]
fn an_owned_0700_directory_is_reused() {
    let d = TestDir::new("manifestdirreuse");
    let good = d.dir("good");
    owned_seven_hundred(&good);
    assert_eq!(pick(std::slice::from_ref(&good), &[], current_uid()).unwrap(), good);
}

#[test]
fn a_missing_candidate_is_created_owner_only() {
    let d = TestDir::new("manifestdirmake");
    let fresh = d.join("fresh");
    let picked = pick(std::slice::from_ref(&fresh), &[], current_uid()).unwrap();
    assert_eq!(picked, fresh);
    assert_eq!(fresh.symlink_metadata().unwrap().permissions().mode() & 0o777, 0o700);
}

#[test]
fn a_machine_with_one_drive_keeps_records_beside_the_copy_and_never_inside_it() {
    let d = TestDir::new("manifestdirone");
    let (src, dst) = (d.dir("source"), d.join("dest/copy"));
    let link = d.join("link");
    std::os::unix::fs::symlink(&src, &link).unwrap();
    let candidates = [src.join("in-source"), link.join("by-link"), dst.join("in-copy"), d.join("beside"), d.join("later")];
    let found: Vec<_> = stores(&candidates, &src, &dst, current_uid()).take(1).collect();
    assert_eq!(found, [d.join("beside")]);
    assert!(!src.join("in-source").exists() && !src.join("by-link").exists() && !dst.exists());
    assert!(!d.join("later").exists(), "a folder nobody needs is not made");
    assert_eq!(found[0].symlink_metadata().unwrap().permissions().mode() & 0o777, 0o700);
}

#[test]
fn a_store_on_neither_drive_goes_before_one_beside_the_copy() {
    let d = TestDir::new("manifestdirorder");
    let shared = Path::new("/dev/shm");
    if existing_dev(shared) == existing_dev(d.path()) {
        return;
    }
    // A folder of its own there, which goes with the test, so the one a running Flea uses is never read or made.
    let other = TestDir::new_in("manifestdirapart", shared);
    let apart = other.dir("records");
    owned_seven_hundred(&apart);
    let (src, dst) = (d.dir("source"), d.join("copy"));
    let candidates = [d.join("beside"), apart.clone()];
    assert_eq!(stores(&candidates, &src, &dst, current_uid()).next(), Some(apart));
}

#[test]
fn a_store_path_that_climbs_out_of_a_missing_folder_is_never_made() {
    let d = TestDir::new("manifestdirclimb");
    let (src, dst) = (d.dir("source"), d.join("copy"));
    let candidates = [d.join("missing/../source/records"), d.join("missing/../copy/records"), d.join("beside")];
    let found: Vec<_> = stores(&candidates, &src, &dst, current_uid()).take(1).collect();
    assert_eq!(found, [d.join("beside")]);
    assert!(!src.join("records").exists() && !dst.exists() && !d.join("missing").exists());
}
