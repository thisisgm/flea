//! Per-open About read generation and pending-click guard tests through the mounted Settings window.
use super::*;
use crate::{backend::Backend, g2::settings_pages::claim::DESKTOP};
use flea::update_local::workdir::{make_tree, WorkDir};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const MODULE: &str = "window::settings::claim::read_gen_tests";
const RELEASE_FILES: [&str; 5] = [
    "dock-a-release",
    "dock-b-release",
    "pacman-release",
    "flea-release",
    "systemctl-release",
];

pub(super) struct GateGuard {
    root: PathBuf,
}

impl GateGuard {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
        }
    }
}

impl Drop for GateGuard {
    fn drop(&mut self) {
        release_all_gates(&self.root);
    }
}

pub(super) fn release_all_gates(root: &Path) {
    if !root.is_dir() {
        return;
    }
    for name in RELEASE_FILES {
        let _ = fs::write(root.join(name), "");
    }
}

pub(super) fn script(root: &Path, name: &str, body: &str) {
    let path = root.join("bin").join(name);
    let text = format!("#!/bin/sh\n{body}\n");
    flea::executable_file::write(&path, text.as_bytes(), 0o700).unwrap();
}

pub(super) fn sandbox(case: &str) -> Option<(PathBuf, GateGuard)> {
    if std::env::var("READGEN_CASE").ok()? != case {
        return None;
    }
    let root = PathBuf::from(std::env::var_os("READGEN_ROOT").unwrap());
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    let guard = GateGuard::new(&root);
    Some((root, guard))
}

pub(super) fn open_about_window(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    claim_probe::enable_threaded_probes();
    cx.scheduler().allow_parking();
    let (backend, _requests) = Backend::test_channel();
    let (shell, mut cx) = cx.add_window_view(|window, cx| {
        let mut shell = crate::state::tests::shell_with(backend, cx);
        shell.open_settings(window, cx);
        shell
    });
    shell.update_in(&mut cx, |shell, window, cx| {
        let panel = shell.settings.panel.clone().unwrap();
        panel.update(cx, |view, _| view.panel.show_section("about"));
        shell.settings.about_open = false;
        shell.ensure_settings_claim(window, cx);
    });
    (shell, cx)
}

pub(super) fn reopen_about(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        shell.settings.about_open = false;
        shell.ensure_settings_claim(window, cx);
    });
}

fn drain_ready(cx: &VisualTestContext) {
    while cx.scheduler().tick() {}
}

pub(super) fn wait_until(
    cx: &mut VisualTestContext,
    label: &str,
    mut cond: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let start = Instant::now();
    loop {
        drain_ready(cx);
        if cond(cx) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "timed out waiting for {label}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

pub(super) fn make_default_row(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (bool, bool) {
    shell.read_with(cx, |shell, cx| {
        let panel = &shell.settings.panel.as_ref().unwrap().read(cx).panel;
        let row = panel
            .rows
            .iter()
            .find(|r| r.id == "makeDefault")
            .expect("makeDefault row must stay visible");
        (row.on, row.inert)
    })
}

pub(super) const WAIT_GATE_SH: &str = r#"wait_gate() {
    n=0
    while [ -d "$READGEN_ROOT" ] && [ ! -e "$1" ] && [ "$n" -lt 1500 ]; do
        n=$((n + 1))
        /bin/sleep 0.01
    done
    [ -d "$READGEN_ROOT" ] && [ -e "$1" ] || exit 0
}"#;

pub(super) fn run_child_in(module: &str, case: &str, test: &str) {
    let fixture = WorkDir::new(Path::new("/tmp")).unwrap();
    let root = fixture.path();
    make_tree(&root.join("bin"), 0o700).unwrap();
    make_tree(&root.join("data/applications"), 0o700).unwrap();
    make_tree(&root.join("run"), 0o700).unwrap();
    fs::write(root.join(".flea-test-sandbox"), "readgen test\n").unwrap();
    fs::write(
        root.join("data/applications/com.thisisgm.flea.desktop"),
        "[Desktop Entry]\nType=Application\nName=Flea\nExec=/usr/bin/true %u\n",
    )
    .unwrap();
    let initial_pins = match case {
        "running-reopen"
        | "portal-reopen"
        | "desktop-removed-reopen"
        | "desktop-removed-same-open"
        | "hung-pacman" => "folio\nchrome\ncom.thisisgm.flea\n",
        _ => "com.thisisgm.flea\nchrome\n",
    };
    fs::write(root.join("dock.pins"), initial_pins).unwrap();

    script(root, "xdg-mime", "printf 'com.thisisgm.flea.desktop\\n'");
    script(
        root,
        "omarchy-dock",
        &format!(
            r#"{WAIT_GATE_SH}
if [ "$1" = pinned ]; then
    snap=$(/bin/cat "$READGEN_ROOT/dock.pins")
    if [ "$READGEN_CASE" = stale-a-after-b ] && [ ! -e "$READGEN_ROOT/dock-a-entered" ]; then
        : > "$READGEN_ROOT/dock-a-entered"
        wait_gate "$READGEN_ROOT/dock-a-release"
        : > "$READGEN_ROOT/dock-a-done"
    fi
    if [ -e "$READGEN_ROOT/gate-next-dock" ]; then
        /bin/rm -f "$READGEN_ROOT/gate-next-dock"
        : > "$READGEN_ROOT/dock-b-entered"
        wait_gate "$READGEN_ROOT/dock-b-release"
    fi
    printf '%s\n' "$snap"
    if [ -e "$READGEN_ROOT/watch-post-action-dock" ] && [ "$snap" = "$(printf 'com.thisisgm.flea\nchrome')" ]; then
        : > "$READGEN_ROOT/post-action-dock-done"
    fi
fi"#
        ),
    );
    script(
        root,
        "pacman",
        &format!(
            r#"{WAIT_GATE_SH}
if [ "$1" = -Qqo ]; then
    if [ "$READGEN_CASE" = hung-pacman ] && [ ! -e "$READGEN_ROOT/pacman-entered" ]; then
        printf '%s\n' "$$" > "$READGEN_ROOT/pacman.pid.tmp" && /bin/mv "$READGEN_ROOT/pacman.pid.tmp" "$READGEN_ROOT/pacman.pid"
        : > "$READGEN_ROOT/pacman-entered"
        wait_gate "$READGEN_ROOT/pacman-release"
    fi
    printf 'flea\n'
    exit 0
fi
exit 1"#
        ),
    );
    script(
        root,
        "flea",
        &format!(
            r#"{WAIT_GATE_SH}
if [ "${{1:-}}" != "--default" ]; then
    exit 0
fi
printf '%s\n' "$@" > "$READGEN_ROOT/flea.args"
printf '%s\n' "$*" >> "$READGEN_ROOT/flea.history"
if [ "$READGEN_CASE" = running-reopen ]; then
    : > "$READGEN_ROOT/flea-started"
    wait_gate "$READGEN_ROOT/flea-release"
fi
if [ "${{2:-}}" = "off" ]; then
    printf 'folio\nchrome\n' > "$READGEN_ROOT/dock.pins"
else
    printf 'com.thisisgm.flea\nchrome\n' > "$READGEN_ROOT/dock.pins"
fi"#
        ),
    );
    script(
        root,
        "systemctl",
        &format!(
            r#"{WAIT_GATE_SH}
if [ -e "$READGEN_ROOT/gate-next-systemctl" ]; then
    /bin/rm -f "$READGEN_ROOT/gate-next-systemctl"
    : > "$READGEN_ROOT/systemctl-entered"
    wait_gate "$READGEN_ROOT/systemctl-release"
fi
[ ! -e "$READGEN_ROOT/fail-systemctl" ]"#
        ),
    );
    script(root, "busctl", "printf 'u 4\\n'");

    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{test}"), "--nocapture"])
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", root.join("bin").display()),
        )
        .env("HOME", root)
        .env("XDG_DATA_HOME", root.join("data"))
        .env("XDG_DATA_DIRS", root.join("sysdata"))
        .env("XDG_RUNTIME_DIR", root.join("run"))
        .env("FLEA_BIN", root.join("bin/flea"))
        .env("READGEN_ROOT", root)
        .env("READGEN_CASE", case)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(20) {
            release_all_gates(root);
            let _ = child.kill();
            let _ = child.wait();
            panic!("{case}: child test timed out");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().unwrap();
    release_all_gates(root);
    assert!(
        output.status.success(),
        "{case}:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("1 passed"),
        "{case}: child did not execute"
    );
}

#[gpui::test]
fn isolated_stale_a_after_b(cx: &mut TestAppContext) {
    let Some((root, _guard)) = sandbox("stale-a-after-b") else {
        return;
    };
    let (shell, mut cx) = open_about_window(cx);
    // A captured [Flea, chrome] (dock_default_unclaimed=false) and stalls inside omarchy-dock.
    wait_until(&mut cx, "dock-a-entered", |_| {
        root.join("dock-a-entered").exists()
    });
    // Externally add folio and reopen About as B.
    fs::write(root.join("dock.pins"), "folio\nchrome\ncom.thisisgm.flea\n").unwrap();
    reopen_about(&shell, &mut cx);
    let (_, inert_pending) = make_default_row(&shell, &mut cx);
    assert!(inert_pending, "row must stay inert while B read is pending");
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
    });
    assert!(!root.join("flea.args").exists());

    // Release A's stale dock read; A returns stale false, B reads true and settles.
    fs::write(root.join("dock-a-release"), "").unwrap();
    wait_until(&mut cx, "dock-a-done", |_| {
        root.join("dock-a-done").exists()
    });
    wait_until(&mut cx, "B read settled", |cx| {
        shell.read_with(cx, |s, _| {
            !s.settings.claim.read_pending() && s.settings.claim.dock_default_unclaimed
        }) && make_default_row(&shell, cx) == (false, false)
    });
    cx.run_until_parked();
    assert_eq!(make_default_row(&shell, &mut cx), (false, false));
    shell.read_with(&cx, |s, _| {
        assert_eq!(s.settings.claim.handler, DESKTOP);
        assert_eq!(s.settings.claim.trash_handler, DESKTOP);
        assert!(s.settings.claim.dock_default_unclaimed);
    });

    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
    });
    wait_until(&mut cx, "repair completed", |cx| {
        shell.read_with(cx, |s, _| {
            !s.settings.claim.running && s.settings.claim.claimed()
        })
    });
    assert_eq!(
        fs::read_to_string(root.join("flea.args")).unwrap(),
        "--default\n--no-udiskie\n"
    );
    assert_eq!(make_default_row(&shell, &mut cx), (true, false));
}

#[gpui::test]
fn isolated_cached_reopen_blocks_pending_click(cx: &mut TestAppContext) {
    let Some((root, _guard)) = sandbox("cached-reopen") else {
        return;
    };
    let (shell, mut cx) = open_about_window(cx);
    wait_until(&mut cx, "A settled", |cx| {
        make_default_row(&shell, cx) == (true, false)
    });
    fs::write(root.join("dock.pins"), "folio\nchrome\ncom.thisisgm.flea\n").unwrap();
    fs::write(root.join("gate-next-dock"), "").unwrap();
    reopen_about(&shell, &mut cx);
    wait_until(&mut cx, "dock-b-entered", |_| {
        root.join("dock-b-entered").exists()
    });
    wait_until(&mut cx, "B packaged probe applied", |cx| {
        shell.read_with(cx, |s, _| !s.settings.claim.packaged_pending())
    });
    let (_, inert) = make_default_row(&shell, &mut cx);
    assert!(inert, "packaged probe alone must not enable row");
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
        assert!(!shell.settings.claim.running);
    });
    assert!(!root.join("flea.args").exists());

    fs::write(root.join("dock-b-release"), "").unwrap();
    wait_until(&mut cx, "B settled", |cx| {
        make_default_row(&shell, cx) == (false, false)
    });
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.toggle_settings_claim(window, cx);
    });
    wait_until(&mut cx, "repair finished", |cx| {
        shell.read_with(cx, |s, _| {
            !s.settings.claim.running && s.settings.claim.claimed()
        })
    });
    assert_eq!(
        fs::read_to_string(root.join("flea.args")).unwrap(),
        "--default\n--no-udiskie\n"
    );
    assert_eq!(make_default_row(&shell, &mut cx), (true, false));
}

#[test]
fn stale_about_open_a_finishing_after_b_never_overwrites_dock_flag_and_click_repairs() {
    run_child_in(MODULE, "stale-a-after-b", "isolated_stale_a_after_b");
}

#[test]
fn reopen_while_cached_on_blocks_click_until_current_read_lands_and_then_repairs() {
    run_child_in(
        MODULE,
        "cached-reopen",
        "isolated_cached_reopen_blocks_pending_click",
    );
}
