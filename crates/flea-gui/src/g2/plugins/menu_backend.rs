//! Compile or pin the production plugin host in a process-owned directory cleaned up on exit.
use std::{
    ffi::c_int,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

use crate::g2::context_menus::foldhash;

static BINARY: OnceLock<PathBuf> = OnceLock::new();

unsafe extern "C" {
    fn atexit(cb: extern "C" fn()) -> c_int;
}

extern "C" fn cleanup_host_binary() {
    if let Some(path) = BINARY.get() {
        let _ = std::fs::remove_file(path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

// Each test process owns its cached executable outside Cargo's output directory and removes it on exit.
pub(super) fn binary() -> &'static Path {
    BINARY.get_or_init(|| {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let executable = std::env::current_exe().unwrap();
        let library = foldhash::core_library(&executable);
        let dir = std::env::temp_dir().join(format!("flea-plugin-host-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let binary = dir.join("flea-plugin-host");
        // SAFETY: cleanup_host_binary only removes this process's own temp file and directory at exit.
        unsafe {
            atexit(cleanup_host_binary);
        }
        if let Some(pinned) =
            crate::cargo_artifacts::pin_fresh_binary(&workspace, "flea", &library, &binary)
        {
            return pinned.into_path();
        }
        let output = Command::new("rustc")
            .arg("--edition=2024")
            .arg("--crate-name=flea")
            .arg(workspace.join("src/main.rs"))
            .arg("--extern")
            .arg(format!("flea={}", library.display()))
            .args(foldhash::backend_extern_args(&workspace, &executable))
            .arg("-o")
            .arg(&binary)
            .env("CARGO_MANIFEST_DIR", &workspace)
            .env("CARGO_PKG_VERSION", env!("CARGO_PKG_VERSION"))
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "production plugin host compile: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        binary
    })
}

#[path = "menu_backend_process_tests.rs"]
mod process_tests;
