// Recreating a node at the destination, which is how a copy carries a fifo, a socket or a device
// across without an open that could block on one.
use crate::backend::copyfile::At;
use crate::error::{from_io, FleaError};
use std::ffi::{c_char, CString};
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

// std has no wrapper for either call, so they are declared here as ops.rs declares renameat2.
unsafe extern "C" {
    fn mknod(path: *const c_char, mode: u32, dev: u64) -> i32;
    fn fchmodat(dirfd: i32, path: *const c_char, mode: u32, flags: i32) -> i32;
}

// Unlike the O_ flags copyfile.rs and regfile.rs pin per architecture, these two come from the
// architecture-independent uapi header and are the same value on every Linux flea is built for.
const AT_FDCWD: i32 = -100;
const AT_SYMLINK_NOFOLLOW: i32 = 0x100;

// A node is recreated, never read: a fifo's open waits for a writer, a socket's answers ENXIO, a device streams until the drive is full.
pub fn copy_node(src: &Metadata, src_path: &Path, dst: At, inside: Option<&Path>) -> Result<(), FleaError> {
    use crate::backend::unheld::{fault, refused, Kind};
    let named = dst.named;
    let c_dst = match CString::new(dst.at.as_os_str().as_encoded_bytes()) {
        Ok(c) => c,
        // corner: a path with an interior NUL cannot reach a syscall, and no listing can produce one.
        Err(_) => {
            return Err(FleaError {
                where_: "copy".to_string(),
                path: named.to_string_lossy().to_string(),
                msg: "path contains an interior NUL".to_string(),
            })
        }
    };
    fault(named, Kind::Node).map_err(|e| refused(Kind::Node, &e, dst, inside))?;
    // The source's own st_mode carries the kind mknod needs, and mknod refuses a taken name with
    // EEXIST as create_new does elsewhere; its mode argument is masked by the process umask, so a
    // 0666 fifo would land 0644 under the usual 022 and the mode is set again below.
    // corner: a device node needs CAP_MKNOD, so an unprivileged copy of one reports EPERM and streams nothing.
    if unsafe { mknod(c_dst.as_ptr(), src.mode(), src.rdev()) } != 0 {
        return Err(refused(Kind::Node, &std::io::Error::last_os_error(), dst, inside));
    }
    // AT_SYMLINK_NOFOLLOW: mknod cannot land on a symlink, but the name could be one by the time this runs.
    if unsafe { fchmodat(AT_FDCWD, c_dst.as_ptr(), src.mode() & 0o7777, AT_SYMLINK_NOFOLLOW) } != 0 {
        return Err(from_io("copy", &named.to_string_lossy(), &std::io::Error::last_os_error()));
    }
    // A node keeps its tags where the kernel lets it; a refusal keeps the node and stays quiet, as every copy_tags call.
    crate::backend::tags::copy_tags(src_path, dst.at);
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::backend::copyfile::{At, copy_any, copy_file, Progress};
    use crate::backend::fifotest::{mkfifo, peek, within, FifoWriter};
    use crate::backend::opsreq::{run_duplicate, OpMsg};
    use crate::backend::testdir::TestDir;
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};

    // The real path a duplicate takes: opsdispatch spawns this and reads back one OpMsg.
    fn duplicated(path: &Path) -> OpMsg {
        let (tx, rx) = std::sync::mpsc::channel();
        let owned = path.to_string_lossy().to_string();
        within("a duplicate", move || run_duplicate(owned, tx));
        rx.try_recv().expect("run_duplicate answers before it returns")
    }

    // Bounded too: before the fifo branch this call is the hang, and the suite must fail rather than stop.
    fn copied(src: PathBuf, dst: PathBuf) -> Result<(), String> {
        within("a copy", move || {
            let flag = AtomicBool::new(false);
            let mut sink = |_: u64, _: u64| {};
            let mut p = Progress { cancel: &flag, on_bytes: &mut sink, partial: None, tree: None, manifest: None, durability: None, for_move: false, copied_entries: 0 };
            copy_any(&src, &dst, &mut p).map_err(|e| e.msg)
        })
    }

    #[test]
    fn a_duplicated_tree_carries_a_fifo_across_instead_of_hanging_on_it() {
        let d = TestDir::new("copyfifotree");
        let tree = d.dir("tree");
        std::fs::write(tree.join("a.txt"), "a").expect("a.txt");
        mkfifo(&tree.join("pipe"));
        match duplicated(&tree) {
            OpMsg::Duplicated { ok, err, .. } => assert!(ok, "a fifo in the tree must not fail the copy: {}", err),
            _ => panic!("a duplicate answers with Duplicated and nothing else"),
        }
        let clone = d.join("tree copy");
        assert_eq!(std::fs::read_to_string(clone.join("a.txt")).expect("the file beside it"), "a");
        let kind = clone.join("pipe").symlink_metadata().expect("the fifo is in the clone").file_type();
        assert!(kind.is_fifo(), "a fifo is recreated as a fifo, the way cp -a and rsync -a carry one");
    }

    #[test]
    fn copying_a_fifo_never_reads_the_bytes_a_writer_left_in_it() {
        let d = TestDir::new("copyfifofed");
        let src = d.join("pipe");
        let dst = d.join("copied");
        mkfifo(&src);
        let mut writer = FifoWriter::feeding(&src, "a\nb\nc\n", &d.join("wrote"));
        let outcome = copied(src.clone(), dst.clone());
        let left = peek(src);
        let stopped = writer.stop();
        outcome.expect("a fifo with a writer is copied, not read");
        assert_eq!(left, b"a\nb\nc\n".to_vec(), "a copy must never eat a pipe someone else is reading");
        assert!(dst.symlink_metadata().expect("the copy").file_type().is_fifo());
        assert!(stopped, "the writer this test started is killed by its own pid");
    }

    #[test]
    fn a_fifo_copy_refuses_a_destination_that_is_already_taken() {
        let d = TestDir::new("copyfifoclobber");
        let src = d.join("pipe");
        mkfifo(&src);
        let taken = d.file("taken", "already here");
        let e = copied(src, taken.clone()).expect_err("mkfifo must refuse a name that is taken");
        assert_eq!(e, "already exists", "EEXIST is what refuses it");
        assert_eq!(std::fs::read_to_string(&taken).expect("untouched"), "already here");
    }

    // ~/.gnupg and every agent directory hold one, so an ordinary copy meets a socket; opening one
    // answers ENXIO, which before this failed the whole tree around it.
    #[test]
    fn a_socket_in_a_tree_is_carried_across_instead_of_failing_the_copy() {
        let d = TestDir::new("copysockettree");
        let tree = d.dir("tree");
        std::fs::write(tree.join("a.txt"), "a").expect("a.txt");
        let listener = std::os::unix::net::UnixListener::bind(tree.join("S.agent")).expect("a bound socket");
        let clone = d.join("tree copy");
        let outcome = copied(tree, clone.clone());
        drop(listener);
        outcome.expect("a socket must not fail the tree around it");
        assert_eq!(std::fs::read_to_string(clone.join("a.txt")).expect("the file beside it"), "a");
        let kind = clone.join("S.agent").symlink_metadata().expect("the socket is in the clone").file_type();
        assert!(kind.is_socket(), "a socket is recreated as a socket, the way cp -a carries one");
    }

    // A fifo copy runs copy_tags inside copy_node; with no writer, finishing proves the tag path never opens the pipe.
    #[test]
    fn a_fifo_copy_runs_the_tag_copy_inside_copy_node() {
        let d = TestDir::new("copyfifotags");
        let src = d.join("pipe");
        mkfifo(&src);
        let dst = d.join("copied");
        within("a node tag copy", move || {
            let meta = src.symlink_metadata().expect("the fifo");
            super::copy_node(&meta, &src, At { at: &dst, named: &dst }, None).expect("a fifo is recreated");
            assert!(dst.symlink_metadata().expect("the copy").file_type().is_fifo());
            assert_eq!(crate::backend::tags::test_take_copies(), 1, "the tag copy runs inside copy_node");
        });
    }

    // A tagged socket keeps its tags where the kernel lets a socket hold them, from Linux 7.1.
    #[test]
    fn a_tagged_socket_keeps_its_tags_when_copied() {
        let d = TestDir::new("copysockettags");
        let red = vec!["Red".to_string()];
        let src = d.join("S.tagged");
        let listener = std::os::unix::net::UnixListener::bind(&src).expect("a bound socket");
        if let Err(e) = crate::backend::tags::write_names(&src, &red) {
            if e.msg == "permission denied" || e.msg == "operation is not supported" {
                eprintln!("skip: sockets hold user xattrs from Linux 7.1, this kernel refuses them");
                return;
            }
            panic!("tagging the socket must work where the kernel allows it: {}", e.msg);
        }
        let one = d.join("one");
        copied(src.clone(), one.clone()).expect("a tagged socket is copied");
        assert_eq!(crate::backend::tags::read(&one).expect("tags of the copy"), red);
        assert!(one.symlink_metadata().expect("the copy").file_type().is_socket());
        let tree = d.dir("tree");
        std::fs::write(tree.join("a.txt"), "a").expect("a.txt");
        let inner = tree.join("S.tagged");
        let inner_listener = std::os::unix::net::UnixListener::bind(&inner).expect("a bound socket in the tree");
        crate::backend::tags::write_names(&inner, &red).expect("tagging the socket in the tree");
        let clone = d.join("tree copy");
        let outcome = copied(tree, clone.clone());
        drop(listener);
        drop(inner_listener);
        outcome.expect("a tagged socket must not fail the tree around it");
        assert_eq!(crate::backend::tags::read(&clone.join("S.tagged")).expect("tags in the clone"), red);
        assert!(clone.join("S.tagged").symlink_metadata().expect("the socket clone").file_type().is_socket());
    }

    // Bounded on purpose: /dev/zero never ends and its size reads 0, so streaming it fills the
    // destination filesystem. The cancel goes in on the first report, capping the run at one CHUNK.
    // corner: as root mknod recreates the device node instead of failing, and neither answer streams.
    #[test]
    fn a_character_device_is_never_streamed_into_the_destination() {
        let d = TestDir::new("copychardev");
        let dst = d.join("zero");
        let flag = AtomicBool::new(false);
        let mut chunks = 0u32;
        let mut sink = |_: u64, _: u64| {
            chunks += 1;
            flag.store(true, Ordering::Relaxed);
        };
        let mut p = Progress { cancel: &flag, on_bytes: &mut sink, partial: None, tree: None, manifest: None, durability: None, for_move: false, copied_entries: 0 };
        let _ = copy_any(Path::new("/dev/zero"), &dst, &mut p);
        assert_eq!(chunks, 0, "a device node is recreated, never read: it has no end and would fill the filesystem");
        assert!(
            !dst.symlink_metadata().map(|m| m.file_type().is_file()).unwrap_or(false),
            "and no regular file of zeroes is written in its place"
        );
    }

    // corner: the 0666 half needs a non-zero umask to redden, and every shell on this box reports 022.
    #[test]
    fn a_node_is_recreated_at_the_mode_its_source_had() {
        let d = TestDir::new("copyfifomode");
        // 0600 catches a constant wider than the source, 0666 catches mknod masking with the umask.
        for mode in [0o600u32, 0o666u32] {
            let src = d.join(&format!("pipe-{:o}", mode));
            mkfifo(&src);
            std::fs::set_permissions(&src, std::fs::Permissions::from_mode(mode)).expect("the source mode");
            let dst = d.join(&format!("copied-{:o}", mode));
            copied(src.clone(), dst.clone()).expect("copy");
            // Read back off the source rather than reused from the loop, so the two sides are measured alike.
            let want = src.symlink_metadata().expect("the source").permissions().mode() & 0o7777;
            let got = dst.symlink_metadata().expect("the copy").permissions().mode() & 0o7777;
            assert_eq!(got, want, "cp -a and rsync -a recreate a node at the mode its source had");
        }
    }

    // copy_any routes every kind it can name away from copy_file, so a fifo arriving there was
    // swapped in after that stat. A plain read-only open of one parks in open(2) until a writer appears.
    #[test]
    fn a_source_swapped_to_a_fifo_after_the_stat_is_refused_rather_than_waited_on() {
        let d = TestDir::new("copyfifoswap");
        let src = d.join("pipe");
        mkfifo(&src);
        let dst = d.join("dst.bin");
        let target = dst.clone();
        let e = within("copy_file on a fifo", move || {
            let flag = AtomicBool::new(false);
            let mut sink = |_: u64, _: u64| {};
            let mut p = Progress { cancel: &flag, on_bytes: &mut sink, partial: None, tree: None, manifest: None, durability: None, for_move: false, copied_entries: 0 };
            copy_file(&src, &target, 0, &mut p).map_err(|e| e.where_)
        })
        .expect_err("a fifo source is refused, not waited on");
        assert_eq!(e, "copy");
        assert!(!dst.exists(), "and the refusal lands before the destination is created");
    }
}
