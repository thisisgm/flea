// Many pictures into one PDF: each picture becomes its own page, several at once, and pdfunite joins them in order.
use super::*;
use crate::backend::sandbox::programs;
use std::ffi::OsStr;

const PDFUNITE: &str = "pdfunite";
const PDFINFO: &str = "pdfinfo";
// Staged inputs, per-page PDFs and the joined PDF coexist in work.dir until drop.
const STAGE_FACTOR: u64 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Tools {
    pub(super) pdfunite: String,
    pub(super) pdfinfo: String,
}

// Without both sandbox-visible tools, one magick process makes the whole PDF.
pub(super) fn resolve() -> Option<Tools> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    #[cfg(test)]
    if let Some(root) = std::env::var_os("FLEA_PRINT_TEST_ROOT").map(PathBuf::from)
        && crate::backend::testdir::removable(&root)
        && crate::backend::jail::executable_file(&root.join("bin/bwrap"))
    {
        return resolve_in(&path, |candidate| {
            programs::visible_under(candidate, [root.as_path()])
        });
    }
    resolve_in(&path, programs::visible)
}

fn resolve_in(
    path: &OsStr,
    check: impl Fn(PathBuf) -> Option<PathBuf>,
) -> Option<Tools> {
    let pdfunite = programs::candidates(path, PDFUNITE).find_map(&check)?;
    let pdfinfo = programs::candidates(path, PDFINFO).find_map(&check)?;
    Some(Tools {
        pdfunite: pdfunite.exact_text().into_owned(),
        pdfinfo: pdfinfo.exact_text().into_owned(),
    })
}

pub(super) fn stage_bytes(paths: &[PathBuf], joined: bool, cancel: &AtomicBool) -> u64 {
    let factor = if joined { STAGE_FACTOR } else { 2 };
    let sum = |sum: u64, path: &PathBuf| sum.saturating_add(printtool::size(path, cancel));
    paths.iter().fold(0, sum).saturating_mul(factor)
}

fn argv(pdfunite: &str, pages: &[PathBuf], output: &Path) -> Vec<String> {
    let mut args = Vec::with_capacity(pages.len() + 3);
    args.push(pdfunite.into());
    args.push("--".into());
    args.extend(pages.iter().map(|page| page.exact_text().into_owned()));
    args.push(output.exact_text().into_owned());
    args
}

fn pdfinfo_argv(pdfinfo: &str, output: &Path) -> Vec<String> {
    vec![pdfinfo.into(), "--".into(), output.exact_text().into_owned()]
}

// pdfunite ignores write errors (ENOSPC, /dev/full) and exits 0 with a truncated PDF, so verify before publishing.
fn verify_joined(
    pdfinfo: &str,
    output: &Path,
    expected: usize,
    work_dir: &Path,
    cancel: &AtomicBool,
    lingering: &AtomicBool,
) -> Result<(), String> {
    let info = printtool::boxed_slot(
        pdfinfo_argv(pdfinfo, output),
        work_dir,
        &|| cancel.load(Ordering::Relaxed),
        printtool::Threads::ToolDefault,
        lingering,
    )?;
    let pages = pdf_pages(&info).ok_or("the joined PDF page count could not be read")?;
    if usize::try_from(pages) != Ok(expected) {
        return Err(format!("the joined PDF has {pages} pages instead of {expected}"));
    }
    Ok(())
}

pub(super) fn convert(
    ask: &Ask,
    dest: &Path,
    tools: &Tools,
    work: &mut Work,
    cancel: &AtomicBool,
    id: usize,
    tx: &Sender<OpMsg>,
) -> Result<Vec<Staged>, String> {
    let (inputs, per_item) = pool::stage_many(&ask.paths, &work.dir, cancel)?;
    let count = inputs.len();
    let workers = pool::workers_for(count, per_item);
    let threads = printtool::Threads::beside(workers);
    let prog = pool::Progress::new(tx, id, ask.request_id, count + 1);
    prog.start(dest);
    let lingering = AtomicBool::new(false);
    let pages = pool::run_all(count, workers, cancel, |n, stop| {
        let page = work.dir.join(format!("page-{n}.pdf"));
        printtool::boxed_slot(image_argv(&inputs[n..n + 1], &page, false), &work.dir, stop, threads, &lingering)?;
        prog.step(dest);
        Ok(page)
    });
    let output = work.dir.join("output-0.pdf");
    let joined = pages.and_then(|pages| {
        printtool::boxed_slot(argv(&tools.pdfunite, &pages, &output), &work.dir, &|| cancel.load(Ordering::Relaxed), printtool::Threads::ToolDefault, &lingering)?;
        verify_joined(&tools.pdfinfo, &output, pages.len(), &work.dir, cancel, &lingering)?;
        prog.step(dest);
        Ok(vec![(output, dest.to_path_buf(), ask.paths[0].clone())])
    });
    if lingering.load(Ordering::Relaxed) { work.keep(); }
    joined
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{archivework::workhome, fsinfo, testdir::TestDir};
    use std::os::unix::fs::symlink;

    const EXIT_OK: &str = "#!/bin/sh\nexit 0\n";

    struct WorkHomeReset;
    impl Drop for WorkHomeReset {
        fn drop(&mut self) {
            workhome::test_force_off_mount(None);
            workhome::test_local_roots(None);
        }
    }

    #[test]
    fn pdfunite_argv_pdf_pages_and_sandbox_tool_lookup_work() {
        let args = argv(
            "/usr/local/bin/pdfunite",
            &[PathBuf::from("/w/page-0.pdf"), PathBuf::from("/w/page-1.pdf")],
            Path::new("/w/output-0.pdf"),
        );
        assert_eq!(args, ["/usr/local/bin/pdfunite", "--", "/w/page-0.pdf", "/w/page-1.pdf", "/w/output-0.pdf"]);
        assert_eq!(
            pdfinfo_argv("/usr/local/bin/pdfinfo", Path::new("/w/output-0.pdf")),
            ["/usr/local/bin/pdfinfo", "--", "/w/output-0.pdf"]
        );
        assert_eq!(pdf_pages("Title: x\nPages:           4\n"), Some(4));
        assert_eq!(pdf_pages("Title: x\n"), None);
        assert_eq!(pdf_pages("Pages: nope\n"), None);

        // Tools outside bwrap's mounted roots (like ~/.local/bin) are rejected by production visible().
        let d = TestDir::new("pdfunite-lookup");
        let outside = d.dir("home-local/bin");
        d.script("home-local/bin/pdfunite", EXIT_OK);
        d.script("home-local/bin/pdfinfo", EXIT_OK);
        assert_eq!(resolve_in(outside.as_os_str(), programs::visible), None);
        assert_eq!(resolve_in(OsStr::new("relative/bin"), programs::visible), None);

        // Both pdfunite and pdfinfo must be reachable under mounted roots (/usr/local/bin, NixOS).
        let usr = d.dir("usr");
        let local_bin = d.dir("usr/local/bin");
        let check_usr = |p: PathBuf| programs::visible_under(p, [usr.as_path()]);
        let unite_usr = d.script("usr/local/bin/pdfunite", EXIT_OK);
        assert_eq!(resolve_in(local_bin.as_os_str(), check_usr), None, "missing pdfinfo must return None");
        let info_usr = d.script("usr/local/bin/pdfinfo", EXIT_OK);
        assert_eq!(
            resolve_in(local_bin.as_os_str(), check_usr),
            Some(Tools {
                pdfunite: unite_usr.exact_text().into_owned(),
                pdfinfo: info_usr.exact_text().into_owned(),
            })
        );

        let store = d.dir("nix/store");
        d.dir("nix/store/abc-poppler/bin");
        let store_unite = d.script("nix/store/abc-poppler/bin/pdfunite", EXIT_OK);
        let store_info = d.script("nix/store/abc-poppler/bin/pdfinfo", EXIT_OK);
        let sys_root = d.dir("run/current-system");
        let sys_bin = d.dir("run/current-system/sw/bin");
        symlink(&store_unite, sys_bin.join("pdfunite")).unwrap();
        symlink(&store_info, sys_bin.join("pdfinfo")).unwrap();
        let check_nix = |p: PathBuf| programs::visible_under(p, [store.as_path(), sys_root.as_path()]);
        assert_eq!(
            resolve_in(sys_bin.as_os_str(), check_nix),
            Some(Tools {
                pdfunite: sys_bin.join("pdfunite").exact_text().into_owned(),
                pdfinfo: sys_bin.join("pdfinfo").exact_text().into_owned(),
            })
        );
        let profile = d.dir("profile/bin");
        symlink(&store_unite, profile.join("pdfunite")).unwrap();
        symlink(&store_info, profile.join("pdfinfo")).unwrap();
        assert_eq!(
            resolve_in(profile.as_os_str(), check_nix),
            Some(Tools {
                pdfunite: store_unite.exact_text().into_owned(),
                pdfinfo: store_info.exact_text().into_owned(),
            })
        );
    }

    #[test]
    fn a_server_known_to_be_silent_is_not_asked_for_the_stage_size() {
        use crate::backend::iomount;
        let d = TestDir::new("joined-silent-size");
        let photo = d.file("a.jpg", "pixels");
        let row = format!("2 1 0:2 / {} rw - fuse.sshfs u@h:/ rw", d.path().display());
        let _held = iomount::test_hold_body(format!("1 0 8:1 / / rw - ext4 /dev/a rw\n{row}\n"));
        let need = || stage_bytes(std::slice::from_ref(&photo), false, &AtomicBool::new(false));
        assert_eq!(need(), 12);
        let _stuck = iomount::test_hold_stuck(d.path().to_path_buf());
        assert_eq!(need(), 0);
    }

    #[test]
    fn joined_stage_bytes_requires_three_times_input_and_rejects_short_space() {
        let drive = TestDir::new("joined-space-drive");
        let local = TestDir::new("joined-space-local");
        let free = fsinfo::read(local.path()).expect("local fs free").free;
        assert!(free >= 4096, "need room on test fs: {free}");
        // Two sparse files totaling 0.4 * free: 2x (0.8 * free) fits, 3x (1.2 * free) does not.
        let each = (free / 5).max(1);
        let paths: Vec<PathBuf> = ["a.jpg", "b.jpg"]
            .into_iter()
            .map(|name| {
                let path = drive.join(name);
                let file = std::fs::File::create(&path).unwrap();
                file.set_len(each).unwrap();
                path
            })
            .collect();
        let total = each * 2;
        assert_eq!(stage_bytes(&paths, false, &AtomicBool::new(false)), total * 2);
        assert_eq!(stage_bytes(&paths, true, &AtomicBool::new(false)), total * 3);

        let _reset = WorkHomeReset;
        workhome::test_force_off_mount(Some(drive.path()));
        workhome::test_local_roots(Some(vec![local.path().to_path_buf()]));
        assert!(workhome::work_for(drive.path(), "convert", "convert", "a.jpg", || stage_bytes(&paths, false, &AtomicBool::new(false))).is_ok());
        let err = workhome::work_for(drive.path(), "convert", "convert", "a.jpg", || stage_bytes(&paths, true, &AtomicBool::new(false)))
            .err()
            .expect("3x stage estimate must reject insufficient free space");
        assert!(err.msg.contains("free on this computer"), "unexpected error: {}", err.msg);
    }
}
