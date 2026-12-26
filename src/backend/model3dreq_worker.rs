use super::*;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;

const TOO_LARGE_EXIT: i32 = 3;
const SIDECAR_ID_PREFIX: &str = "id:";
const SIDECAR_ERR_PREFIX: &str = "err:";

pub(super) enum SidecarProbe {
    Absent,
    Ready {
        path: PathBuf,
        meta: std::fs::Metadata,
        id: String,
    },
    Refused(String),
}

pub(super) fn sidecar_id(meta: &std::fs::Metadata) -> String {
    format!(
        "{}:{}:{}:{}:{}",
        meta.dev(),
        meta.ino(),
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec()
    )
}

// Sample input: input="/tmp/scene.gltf", format="gltf" -> checks exact-stem "/tmp/scene.bin" with O_NOFOLLOW.
pub(super) fn probe_sidecar(
    input: &Path,
    primary_meta: &std::fs::Metadata,
    format: &str,
) -> SidecarProbe {
    if format != "gltf" {
        return SidecarProbe::Absent;
    }
    let bin = input.with_extension("bin");
    let sym = match std::fs::symlink_metadata(&bin) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return SidecarProbe::Absent,
        Err(_) => return SidecarProbe::Refused("glTF sidecar .bin cannot be read".into()),
    };
    if sym.file_type().is_symlink() {
        return SidecarProbe::Refused("glTF sidecar .bin is a symlink".into());
    }
    if !sym.file_type().is_file() {
        return SidecarProbe::Refused("glTF sidecar .bin is not a regular file".into());
    }
    match regfile::open_if_regular_with_meta(&bin, crate::oflags::O_NOFOLLOW) {
        Ok((_, sm)) => {
            if primary_meta.len().saturating_add(sm.len()) > model3d::MAX_INPUT as u64 {
                SidecarProbe::Refused("glTF sidecar .bin exceeds 128 MiB limit".into())
            } else {
                let id = sidecar_id(&sm);
                SidecarProbe::Ready {
                    path: bin,
                    meta: sm,
                    id,
                }
            }
        }
        Err(_) => SidecarProbe::Refused("glTF sidecar .bin cannot be opened safely".into()),
    }
}

pub(super) fn failure(status: std::process::ExitStatus, reason: String) -> Failure {
    let too_large = status.code() == Some(TOO_LARGE_EXIT)
        || crate::backend::child::out_of_memory(status, &reason);
    Failure {
        reason,
        refusal: too_large.then_some(Refusal::TooLarge),
    }
}

fn result_code(result: &Result<(), Failure>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(failure) if failure.refusal == Some(Refusal::TooLarge) => TOO_LARGE_EXIT,
        Err(_) => 1,
    }
}

// The model path arrives as raw bytes, which args() would panic on, so preserve its exact text.
pub(super) fn args(raw: impl IntoIterator<Item = std::ffi::OsString>) -> Vec<String> {
    raw.into_iter()
        .map(|arg| arg.exact_text().into_owned())
        .collect()
}

// Sample input: path="/tmp/scene.bin", expected_id="2050:12345:96:1764547200:0", remain=134217728.
pub(super) fn read_verified_sidecar(
    path: &Path,
    expected_id: &str,
    remain: u64,
) -> Result<(Vec<u8>, Box<[u8]>), Failure> {
    let name = path
        .file_name()
        .map(|n| n.as_bytes().to_vec())
        .filter(|n| !n.is_empty())
        .ok_or("invalid 3D sidecar name")?;
    let (sf, meta) = regfile::open_if_regular_with_meta(path, crate::oflags::O_NOFOLLOW)
        .map_err(|e| e.to_string())?;
    if sidecar_id(&meta) != expected_id {
        return Err("3D sidecar changed during preview".into());
    }
    let mut sbytes = Vec::new();
    sf.take(remain + 1)
        .read_to_end(&mut sbytes)
        .map_err(|e| e.to_string())?;
    if sbytes.len() as u64 > remain {
        return Err("3D input exceeds 128 MiB".into());
    }
    Ok((name, sbytes.into_boxed_slice()))
}

// Sample input: ["flea", "--backend", "--3d-worker", "gltf", "--", "/in/a.gltf", "id:1:2:3:4:5", "/in/a.bin"].
fn valid_args(args: &[String]) -> bool {
    let valid_len = args.len() == 6 || (matches!(args.len(), 7 | 8) && args[3] == "gltf");
    valid_len && args[1] == "--backend" && args[2] == "--3d-worker" && args[4] == "--"
}

// run.rs selects this before backend tables (one file, no nested tools); sample: --backend --3d-worker gltf -- /in/a.gltf [err:<msg> | id:<dev:ino:len:s:ns> /in/a.bin].
pub(super) fn entry() -> Option<i32> {
    let args = args(std::env::args_os());
    if !args.iter().any(|s| s == "--3d-worker") {
        return None;
    }
    // A file that is too large ends this process by abort, which is no crash to keep a core of.
    flea::forkjail::forbid_dumping();
    let result = (|| -> Result<(), Failure> {
        if !valid_args(&args) {
            return Err("invalid 3D helper arguments".into());
        }
        let file = regfile::open_if_regular(&flea::bytename::view(&args[5]), 0)
            .map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        file.take(model3d::MAX_INPUT as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        // The XML budget charges the input by its length, so read_to_end's spare capacity is released first.
        let bytes = bytes.into_boxed_slice();
        let owned_sidecar;
        let sidecar = if args.len() == 7 {
            let reason = args[6]
                .strip_prefix(SIDECAR_ERR_PREFIX)
                .ok_or("invalid 3D sidecar refusal")?;
            Some(model3d::Sidecar::Refused(reason))
        } else if args.len() == 8 {
            let expected_id = args[6]
                .strip_prefix(SIDECAR_ID_PREFIX)
                .ok_or("invalid 3D sidecar identity")?;
            let sp = flea::bytename::view(&args[7]);
            let remain = model3d::MAX_INPUT.saturating_sub(bytes.len()) as u64;
            owned_sidecar = read_verified_sidecar(&sp, expected_id, remain)?;
            Some(model3d::Sidecar::Bytes {
                name: owned_sidecar.0.as_slice(),
                data: owned_sidecar.1.as_ref(),
            })
        } else {
            None
        };
        let model = model3d::parse_classified_with_sidecar(&args[3], &bytes, sidecar)?;
        model3d::wire::write(&model, std::io::BufWriter::new(std::io::stdout())).map_err(Into::into)
    })();
    if let Err(failure) = &result {
        eprintln!("flea: {}", failure.reason);
    }
    Some(result_code(&result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    use std::os::unix::process::ExitStatusExt;

    #[test]
    fn worker_result_codes_round_trip_the_typed_refusal() {
        assert_eq!(result_code(&Ok(())), 0);
        for refusal in [None, Some(Refusal::TooLarge)] {
            let expected = if refusal.is_some() { 3 } else { 1 };
            let result = Err(Failure {
                reason: "diagnostic may change".into(),
                refusal,
            });
            let code = result_code(&result);
            assert_eq!(code, expected);
            let decoded = failure(
                std::process::ExitStatus::from_raw(code << 8),
                "other wording".into(),
            );
            assert_eq!(decoded.refusal, refusal);
        }
    }

    #[test]
    fn a_worker_that_ran_out_of_memory_is_the_typed_refusal() {
        let refusal = |code: i32, reason: &str| {
            failure(std::process::ExitStatus::from_raw(code << 8), reason.into()).refusal
        };
        let words =
            drain(&b"memory allocation of 8 bytes failed\nnote: run with `RUST_BACKTRACE=1`\n"[..]);
        assert_eq!(refusal(134, &words), Some(Refusal::TooLarge));
        assert_eq!(refusal(1, &words), None);
        assert_eq!(refusal(134, "double free or corruption (out)"), None);
    }

    #[test]
    fn worker_valid_args_rejects_short_and_malformed_invocations_without_panicking() {
        let mk = |xs: &[&str]| xs.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(!valid_args(&mk(&["flea", "--backend", "--3d-worker"])));
        assert!(!valid_args(&mk(&[
            "flea",
            "--backend",
            "--3d-worker",
            "gltf",
            "--"
        ])));
        assert!(!valid_args(&mk(&[
            "flea",
            "--backend",
            "--3d-worker",
            "stl",
            "--",
            "/a.stl",
            "err:x"
        ])));
        assert!(valid_args(&mk(&[
            "flea",
            "--backend",
            "--3d-worker",
            "glb",
            "--",
            "/a.glb"
        ])));
        assert!(valid_args(&mk(&[
            "flea",
            "--backend",
            "--3d-worker",
            "gltf",
            "--",
            "/a.gltf",
            "err:symlink"
        ])));
        assert!(valid_args(&mk(&[
            "flea",
            "--backend",
            "--3d-worker",
            "gltf",
            "--",
            "/a.gltf",
            "id:1:2:3:4:5",
            "/a.bin"
        ])));
    }

    #[test]
    fn sidecar_probe_distinguishes_ready_symlink_and_identity_swap() {
        let dir = crate::backend::testdir::TestDir::new("gltf-sidecar-probe");
        let gltf = dir.join("scene.gltf");
        let bin = dir.join("scene.bin");
        let alt = dir.join("alt.bin");
        std::fs::write(&gltf, b"{}").unwrap();
        std::fs::write(&bin, b"AAAA").unwrap();
        std::fs::write(&alt, b"BBBB").unwrap();
        let pmeta = std::fs::metadata(&gltf).unwrap();

        let (id, data) = match probe_sidecar(&gltf, &pmeta, "gltf") {
            SidecarProbe::Ready { path, id, .. } => {
                let (name, buf) = read_verified_sidecar(&path, &id, 1024).unwrap();
                assert_eq!(name, b"scene.bin");
                (id, buf)
            }
            _ => panic!("expected Ready"),
        };
        assert_eq!(&*data, b"AAAA");

        // Swapping another file into the path before worker read fails the identity check.
        std::fs::rename(&alt, &bin).unwrap();
        let err = read_verified_sidecar(&bin, &id, 1024).unwrap_err();
        assert!(err.reason.contains("changed during preview"));

        // Static symlink sidecar yields an explicit symlink refusal reason.
        std::fs::remove_file(&bin).unwrap();
        std::os::unix::fs::symlink(&gltf, &bin).unwrap();
        match probe_sidecar(&gltf, &pmeta, "gltf") {
            SidecarProbe::Refused(reason) => assert!(reason.contains("symlink")),
            _ => panic!("expected Refused for symlink"),
        }

        // Non-UTF-8 sibling filename succeeds as raw bytes without UTF-8 rejection.
        let raw_bin = dir
            .path()
            .join(OsString::from_vec(b"part-\xff.bin".to_vec()));
        std::fs::write(&raw_bin, b"RAW!").unwrap();
        let raw_meta = std::fs::metadata(&raw_bin).unwrap();
        let (raw_name, raw_buf) =
            read_verified_sidecar(&raw_bin, &sidecar_id(&raw_meta), 1024).unwrap();
        assert_eq!(raw_name, b"part-\xff.bin");
        assert_eq!(&*raw_buf, b"RAW!");
    }
}
