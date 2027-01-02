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
    build_if_needed(dir, name, "build-stage", |_| false, build)
}

fn build_if_needed(
    dir: &Path,
    name: &str,
    stage_tag: &str,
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
    let stage = marked_root(stage_tag);
    let pending = stage.join(name);
    build(&stage, &pending);
    fs::rename(pending, &artifact).expect("publish live backend artifact");
    artifact
}

const BACKEND_DEPS: [&str; 2] = ["flea-backend-lib.d", "flea-backend-bin.d"];

pub(super) fn backend() -> PathBuf {
    backend_in(&workspace(), &build_dir(), "build-stage")
}

fn backend_in(crate_root: &Path, dir: &Path, stage_tag: &str) -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let test_built = test.metadata().unwrap().modified().unwrap();
    build_if_needed(
        dir,
        "flea-backend",
        stage_tag,
        |binary| {
            let Ok(built) = binary.metadata().and_then(|meta| meta.modified()) else {
                return false;
            };
            built >= test_built
                && BACKEND_DEPS.iter().all(|name| {
                    let depfile = dir.join(name);
                    depfile.metadata().and_then(|meta| meta.modified()).ok() == Some(built)
                        && fs::read_to_string(depfile)
                            .is_ok_and(|list| is_fresh(crate_root, binary, &list))
                })
        },
        |stage, binary| {
            let started = SystemTime::now();
            let library = stage.join("libflea.rlib");
            rustc(&[
                "--edition=2024".as_ref(),
                "--crate-type=rlib".as_ref(),
                "--crate-name=flea".as_ref(),
                crate_root.join("src/lib.rs").as_os_str(),
                "--emit=link,dep-info".as_ref(),
                "-o".as_ref(),
                library.as_os_str(),
            ]);
            let external = format!("flea={}", library.display());
            rustc(&[
                "--edition=2024".as_ref(),
                "--crate-name=flea".as_ref(),
                crate_root.join("src/main.rs").as_os_str(),
                "--extern".as_ref(),
                external.as_ref(),
                "--emit=link,dep-info".as_ref(),
                "-o".as_ref(),
                binary.as_os_str(),
            ]);
            // A common build start rejects edits during compilation and partial publication.
            File::open(binary).unwrap().set_modified(started).unwrap();
            let lib_deps = library.with_extension("d");
            let bin_deps = binary.with_extension("d");
            for (pending, name) in [lib_deps, bin_deps].into_iter().zip(BACKEND_DEPS) {
                File::open(&pending).unwrap().set_modified(started).unwrap();
                fs::rename(pending, dir.join(name)).expect("publish live backend dependency list");
            }
        },
    )
}

#[test]
fn backend_build_accepts_a_comma_in_the_path_and_reuses_the_binary() {
    use std::os::unix::fs::MetadataExt;

    let root = marked_root("build,comma");
    let src = root.join("src");
    fs::create_dir(&src).unwrap();
    fs::write(src.join("lib.rs"), "pub fn run() {}\n").unwrap();
    fs::write(src.join("main.rs"), "fn main() { flea::run(); }\n").unwrap();
    // The freshness check also requires these workspace inputs to exist before the build.
    for input in [
        "Cargo.toml",
        "Cargo.lock",
        "build.rs",
        "src/startup-order.txt",
    ] {
        File::create(root.join(input)).unwrap();
    }

    let binary = backend_in(&root, &root, "build,comma");
    assert_eq!(binary, root.join("flea-backend"));
    let published = File::open(&binary).unwrap();
    let metadata = published.metadata().unwrap();
    let built = metadata.modified().unwrap();
    for name in BACKEND_DEPS {
        assert_eq!(
            root.join(name).metadata().unwrap().modified().unwrap(),
            built
        );
    }

    assert_eq!(backend_in(&root, &root, "build,comma"), binary);
    let reused = binary.metadata().unwrap();
    assert_eq!(reused.ino(), metadata.ino());
    assert_eq!(reused.modified().unwrap(), built);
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
