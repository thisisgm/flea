use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[path = "packaging/windows/rc_embed.rs"]
mod rc_embed;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("crate directory")?);
    let output = PathBuf::from(env::var_os("OUT_DIR").ok_or("build output directory")?);
    rc_embed::emit_build_metadata(&manifest_dir);
    rc_embed::embed_windows_resources(
        &manifest_dir,
        &output,
        "flea",
        "Flea File Manager Launcher & Backend",
    )?;
    startup_order(&output)?;
    packed_relocations(&output)?;
    Ok(())
}

// Lay backend startup functions together before .text so launches avoid fault-around TUI and CLI pages.
fn startup_order(output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let list = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("missing crate directory")?)
        .join("src/startup-order.txt");
    println!("cargo:rerun-if-changed={}", list.display());
    let linux_x86 = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
        && env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64");
    if !linux_x86 || env::var("PROFILE").as_deref() != Ok("release") || !list.is_file() {
        return Ok(());
    }
    let names = fs::read_to_string(&list)
        .map_err(|error| format!("startup order list {}: {error}", list.display()))?;
    let mut script = String::from("SECTIONS\n{\n  .text.flea.startup :\n  {\n");
    for name in names
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        script.push_str(&format!("    *(.text.{name} .text.unlikely.{name})\n"));
    }
    script.push_str("  }\n}\nINSERT BEFORE .text;\n");
    let path = output.join("startup-order.ld");
    fs::write(&path, script)
        .map_err(|error| format!("startup order script {}: {error}", path.display()))?;
    let target = env::var("TARGET")?;
    let argument = format!("-Wl,-T,{}", path.display());
    if links_with(&argument, &output.join("startup-order-probe"), &target) {
        println!("cargo:rustc-link-arg-bin=flea={argument}");
    } else {
        println!("cargo:warning=flea: this linker refused the startup order script, so the code keeps its default layout");
    }
    Ok(())
}

fn packed_relocations(output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    const PACK: &str = "-z,pack-relative-relocs";
    let target = env::var("TARGET")?;
    if target != "x86_64-unknown-linux-gnu"
        || env::var("HOST").as_deref() != Ok(target.as_str())
        || env::var("PROFILE").as_deref() != Ok("release")
    {
        return Ok(());
    }
    let probe = output.join("relr-probe");
    // Older linkers may warn and ignore the flag, and older loaders may refuse the resulting ELF.
    if links_with(&format!("-Wl,--fatal-warnings,{PACK}"), &probe, &target)
        && Command::new(&probe)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    {
        println!("cargo:rustc-link-arg-bin=flea=-Wl,{PACK}");
    }
    Ok(())
}

// Link a one-line program before passing an optional argument to the real link.
fn links_with(argument: &str, probe: &Path, target: &str) -> bool {
    let mut command = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    command
        .args([
            "--crate-name",
            "flea_startup_order_probe",
            "--crate-type",
            "bin",
            "--edition",
            "2024",
            "-o",
        ])
        .arg(probe)
        .arg(format!("--target={target}"))
        .arg(format!("-Clink-arg={argument}"));
    if let Ok(linker) = env::var("RUSTC_LINKER") {
        command.arg(format!("-Clinker={linker}"));
    }
    if let Ok(flags) = env::var("CARGO_ENCODED_RUSTFLAGS") {
        command.args(flags.split('\x1f').filter(|flag| !flag.is_empty()));
    }
    let Ok(mut child) = command
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let fed = child
        .stdin
        .take()
        .is_some_and(|mut stdin| stdin.write_all(b"fn main() {}\n").is_ok());
    child.wait().is_ok_and(|status| status.success()) && fed
}
