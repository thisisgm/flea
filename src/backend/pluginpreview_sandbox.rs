//! The preview jail's existing fixed binds and resource limits, assembled in one place.
use flea::bytename::ExactText as _;
use super::super::sandbox;
use super::{ADDRESS_SPACE_BYTES, CPU_SECONDS, FILE_BYTES, INPUT, OPEN_FILES, OUTPUT};
use std::path::Path;

// Every bind is named here: the plugin folder and the input read-only, /out writable, nothing else from the host.
pub(in crate::backend) fn argv(
    folder: &Path,
    entry: &Path,
    folder_fd: i32,
    input: Option<i32>,
    out: &Path,
) -> Vec<String> {
    let mut a: Vec<String> = vec![
        sandbox::PRLIMIT.into(),
        format!("--cpu={CPU_SECONDS}"),
        format!("--as={ADDRESS_SPACE_BYTES}"),
        format!("--fsize={FILE_BYTES}"),
        format!("--nofile={OPEN_FILES}"),
        sandbox::BWRAP.into(),
    ];
    a.extend(sandbox::bwrap_flags().into_iter().map(|f| f.to_string()));
    a.extend(sandbox::programs::path_flags());
    a.extend(["--setenv", "HOME", "/tmp"].map(String::from));
    let folder = folder.exact_text().into_owned();
    a.extend(["--ro-bind-fd".into(), folder_fd.to_string(), folder.clone()]);
    if let Some(input) = input {
        a.extend(["--ro-bind-fd".into(), input.to_string(), INPUT.into()]);
    }
    a.extend([
        "--bind".into(),
        out.exact_text().into_owned(),
        OUTPUT.into(),
    ]);
    a.extend(["--chdir".into(), folder]);
    a.push(entry.exact_text().into_owned());
    sandbox::add_status(&mut a, 1);
    a
}
