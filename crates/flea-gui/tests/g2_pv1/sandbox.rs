use std::io::Write;
use std::process::Command;
use std::sync::OnceLock;

pub(super) fn require_sandbox() -> bool {
    static FAILURE: OnceLock<Option<String>> = OnceLock::new();
    let Some(reason) = FAILURE.get_or_init(probe) else {
        return true;
    };
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("sandbox integration test");
    let _ = writeln!(
        std::io::stderr(),
        "SKIP {name}: the bwrap sandbox cannot run here: {reason}"
    );
    false
}

// Match the namespace probe in g2_pv1_jail/sandbox.rs and retain its failure reason.
fn probe() -> Option<String> {
    match Command::new("bwrap")
        .args([
            "--unshare-all",
            "--die-with-parent",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
        ])
        .args(["--ro-bind-try", "/lib64", "/lib64", "--", "/usr/bin/true"])
        .output()
    {
        Ok(output) if output.status.success() => None,
        Ok(output) => Some(
            String::from_utf8_lossy(&output.stderr)
                .lines()
                .next()
                .unwrap_or("it exited non-zero and said nothing")
                .to_owned(),
        ),
        Err(error) => Some(error.to_string()),
    }
}
