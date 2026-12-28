//! Shared build-script helper for build metadata and Windows Win32 icon/version resources.
//! Discovers the Windows SDK resource compiler dynamically from toolchain environment variables
//! (`PATH`, `WindowsSdkDir`, `WindowsSDKVersion`, `ProgramFiles(x86)`, `ProgramFiles`) and
//! `CARGO_CFG_TARGET_ARCH` with zero hardcoded install paths.

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub fn emit_build_metadata(repo_root: &Path) {
    let git = |args: &[&str]| -> Option<String> {
        Command::new("git")
            .args(args)
            .current_dir(repo_root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    let commit = git(&["rev-parse", "--short=9", "HEAD"]).unwrap_or_else(|| "unknown".into());
    let date = git(&["show", "-s", "--format=%cs", "HEAD"]).unwrap_or_else(|| "2026".into());
    println!("cargo:rustc-env=FLEA_BUILD_COMMIT={commit}");
    println!("cargo:rustc-env=FLEA_BUILD_DATE={date}");
    if let Ok(target) = env::var("TARGET") {
        println!("cargo:rustc-env=FLEA_BUILD_TARGET={target}");
    }
}

fn sdk_arch_dir() -> &'static str {
    match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86") => "x86",
        _ => "x64",
    }
}

fn find_rc() -> Option<PathBuf> {
    for candidate in ["rc.exe", "llvm-rc", "windres"] {
        if Command::new(candidate)
            .arg("/?")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
        {
            return Some(PathBuf::from(candidate));
        }
    }

    let arch = sdk_arch_dir();

    // Standard Visual Studio / vcvarsall / GitHub Actions environment variables.
    if let Some(sdk_dir) = env::var_os("WindowsSdkDir").map(PathBuf::from) {
        let bin = sdk_dir.join("bin");
        if let Some(ver) = env::var_os("WindowsSDKVersion") {
            let ver = ver.to_string_lossy().trim_matches(['\\', '/']).to_owned();
            let direct = bin.join(&ver).join(arch).join("rc.exe");
            if direct.is_file() {
                return Some(direct);
            }
        }
        if let Some(found) = newest_rc_in_kits_bin(&bin, arch) {
            return Some(found);
        }
    }

    // Dynamic ProgramFiles lookup via environment variables (no hardcoded drive/path literals).
    for var in ["ProgramFiles(x86)", "ProgramFiles"] {
        if let Some(pf) = env::var_os(var).map(PathBuf::from) {
            let bin = pf.join("Windows Kits").join("10").join("bin");
            if let Some(found) = newest_rc_in_kits_bin(&bin, arch) {
                return Some(found);
            }
        }
    }
    None
}

fn newest_rc_in_kits_bin(bin_root: &Path, arch: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(bin_root).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    versions.sort();
    versions.reverse();
    versions
        .into_iter()
        .map(|ver| ver.join(arch).join("rc.exe"))
        .find(|p| p.is_file())
}

pub fn embed_windows_resources(
    repo_root: &Path,
    output: &Path,
    bin_name: &str,
    description: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let ico = repo_root.join("packaging/windows/com.thisisgm.flea.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    if !ico.is_file() {
        return Ok(());
    }
    let ico_canonical = fs::canonicalize(&ico).unwrap_or(ico);
    let ico_rc_path = ico_canonical
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "\\\\");
    let pkg_ver = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.6.1".into());
    let nums: Vec<u16> = pkg_ver
        .split('.')
        .take(3)
        .map(|s| s.parse::<u16>().unwrap_or(0))
        .collect();
    let (maj, min, pat) = (
        nums.first().copied().unwrap_or(0),
        nums.get(1).copied().unwrap_or(6),
        nums.get(2).copied().unwrap_or(1),
    );
    let rc_content = format!(
        r#"1 ICON "{ico_rc_path}"

1 VERSIONINFO
FILEVERSION {maj},{min},{pat},0
PRODUCTVERSION {maj},{min},{pat},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "GM / Obuntu"
            VALUE "FileDescription", "{description}"
            VALUE "FileVersion", "{pkg_ver}"
            VALUE "InternalName", "{bin_name}"
            VALUE "LegalCopyright", "MIT, (c) 2026 GM"
            VALUE "OriginalFilename", "{bin_name}.exe"
            VALUE "ProductName", "Flea"
            VALUE "ProductVersion", "{pkg_ver}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    let rc_path = output.join(format!("{bin_name}.rc"));
    let res_path = output.join(format!("{bin_name}.res"));
    fs::write(&rc_path, rc_content)?;
    let Some(rc_bin) = find_rc() else {
        return Ok(());
    };
    let status = Command::new(&rc_bin)
        .args(["/nologo", "/fo"])
        .arg(&res_path)
        .arg(&rc_path)
        .status()?;
    if !status.success() {
        return Err(format!("resource compiler failed on {}", rc_path.display()).into());
    }
    println!("cargo:rustc-link-arg-bin={bin_name}={}", res_path.display());
    Ok(())
}
