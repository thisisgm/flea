use super::mount::{self, Mounts, Phase, Request};
use crate::g2::device_rail::{process::Outcome, secret::Secret};

#[test]
fn failed_smb_peek_repairs_at_the_session_bridge_root() {
    const CHILD: &str = "FLEA_TEST_SHARE_SESSION_RUNTIME";
    const RUNTIME: &str = "/session/gvfs/runtime";
    if std::env::var_os(CHILD).is_none() {
        let module = module_path!().split_once("::").unwrap().1;
        let test = format!("{module}::failed_smb_peek_repairs_at_the_session_bridge_root");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test])
            .env(CHILD, "1")
            .env("XDG_RUNTIME_DIR", RUNTIME)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}"
        );
        return;
    }

    let mut mounts = Mounts::default();
    mounts.open_share(
        Request {
            id: 0,
            uri: "smb://dan@nas/test".into(),
            label: "Share".into(),
            origin: 7,
            mounted: true,
            authenticated: false,
            password: Secret::default(),
            remember: false,
        },
        0,
    );
    let generation = mounts.generation;
    let root = format!("{RUNTIME}/gvfs");
    let wrong = format!("{root}/smb-share:server=nas,share=test");
    let out = Outcome {
        stdout: format!("local path: {wrong}\n"),
        ..Outcome::default()
    };
    assert!(matches!(
        mounts.exited(generation, Phase::Info, &out, 1).as_slice(),
        [mount::Effect::Peek { count: 1, .. }]
    ));
    assert!(matches!(
        mounts.peeked(generation, &wrong, &[], true, "gm", 2).as_slice(),
        [mount::Effect::Peek { path, count: 512, .. }] if path == &root
    ));
    let share = "smb-share:server=nas,share=test,user=dan";
    let correct = format!("{root}/{share}");
    let effects = mounts.peeked(generation, &root, &[share.into()], false, "gm", 3);
    assert!(effects.iter().any(|effect| {
        matches!(effect, mount::Effect::Open { path, origin: 7, .. } if path == &correct)
    }));
}
