//! Shared compilation and publication of live backend test helpers.
use super::{marked_root, rustc, scratch, workspace};
use crate::cargo_artifacts::freshness::is_fresh;
use std::fs::{self, File};
#[cfg(test)]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

// Reuse the published helpers without accumulating each process's build outputs.
pub(crate) fn build_dir() -> PathBuf {
    let dir = scratch().join("build");
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn build_artifact(dir: &Path, name: &str, build: impl FnOnce(&Path, &Path)) -> PathBuf {
    build_if_needed(dir, name, |_| false, build)
}

fn build_if_needed(
    dir: &Path,
    name: &str,
    fresh: impl FnOnce(&Path) -> bool,
    build: impl FnOnce(&Path, &Path),
) -> PathBuf {
    let lock = File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(".lock"))
        .expect("open live backend build lock");
    lock.lock().expect("lock live backend builds");
    let artifact = dir.join(name);
    if fresh(&artifact) {
        return artifact;
    }

    // Existing readers and executions can keep the previous inode while rustc writes a new one.
    let stage = marked_root("build-stage");
    let pending = stage.join(name);
    build(&stage, &pending);
    fs::rename(pending, &artifact).expect("publish live backend artifact");
    artifact
}

const BACKEND_DEPS: [&str; 2] = ["flea-backend-lib.d", "flea-backend-bin.d"];

pub(super) fn backend() -> PathBuf {
    let dir = build_dir();
    let workspace = workspace();
    let test = std::env::current_exe().unwrap();
    let test_built = test.metadata().unwrap().modified().unwrap();
    build_if_needed(
        &dir,
        "flea-backend",
        |binary| {
            let Ok(built) = binary.metadata().and_then(|meta| meta.modified()) else {
                return false;
            };
            built >= test_built
                && BACKEND_DEPS.iter().all(|name| {
                    let depfile = dir.join(name);
                    depfile.metadata().and_then(|meta| meta.modified()).ok() == Some(built)
                        && fs::read_to_string(depfile)
                            .is_ok_and(|list| is_fresh(&workspace, binary, &list))
                })
        },
        |stage, binary| {
            let started = SystemTime::now();
            let library = stage.join("libflea.rlib");
            let [lib_deps, bin_deps] = BACKEND_DEPS.map(|name| stage.join(name));
            let lib_emit = format!("--emit=link,dep-info={}", lib_deps.display());
            let bin_emit = format!("--emit=link,dep-info={}", bin_deps.display());
            rustc(&[
                "--edition=2024".as_ref(),
                "--crate-type=rlib".as_ref(),
                "--crate-name=flea".as_ref(),
                workspace.join("src/lib.rs").as_os_str(),
                lib_emit.as_ref(),
                "-o".as_ref(),
                library.as_os_str(),
            ]);
            let external = format!("flea={}", library.display());
            rustc(&[
                "--edition=2024".as_ref(),
                "--crate-name=flea".as_ref(),
                workspace.join("src/main.rs").as_os_str(),
                "--extern".as_ref(),
                external.as_ref(),
                bin_emit.as_ref(),
                "-o".as_ref(),
                binary.as_os_str(),
            ]);
            // A common build start rejects edits during compilation and partial publication.
            File::open(binary).unwrap().set_modified(started).unwrap();
            for (pending, name) in [lib_deps, bin_deps].into_iter().zip(BACKEND_DEPS) {
                File::open(&pending).unwrap().set_modified(started).unwrap();
                fs::rename(pending, dir.join(name)).expect("publish live backend dependency list");
            }
        },
    )
}

#[test]
fn shared_build_preserves_the_published_artifact_until_compilation_finishes() {
    let root = marked_root("build-publication");
    let published = root.join("helper");
    fs::write(&published, b"previous build").unwrap();
    let mut previous = File::open(&published).unwrap();

    let artifact = build_artifact(&root, "helper", |_, pending| {
        fs::write(pending, b"next build").unwrap();
        assert_eq!(fs::read(&published).unwrap(), b"previous build");

        let contender = File::open(root.join(".lock")).unwrap();
        assert!(matches!(
            contender.try_lock(),
            Err(fs::TryLockError::WouldBlock)
        ));
    });

    assert_eq!(artifact, published);
    assert_eq!(fs::read(&artifact).unwrap(), b"next build");
    let mut bytes = Vec::new();
    previous.read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"previous build");
}
