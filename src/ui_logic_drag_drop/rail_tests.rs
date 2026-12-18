use super::{rail_destination, RailKind};

#[test]
fn a_phone_root_under_the_session_bridge_refuses_rail_drops() {
    const CHILD: &str = "FLEA_TEST_RAIL_SESSION_RUNTIME";
    if std::env::var_os(CHILD).is_none() {
        let module = module_path!().split_once("::").unwrap().1;
        let test = format!("{module}::a_phone_root_under_the_session_bridge_refuses_rail_drops");
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test])
            .env(CHILD, "1")
            .env("XDG_RUNTIME_DIR", "/session/runtime")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && stdout.contains("1 passed"), "{stdout}");
        return;
    }

    let urls = ["file:///home/u/x".to_owned()];
    let drop_at = |path| rail_destination(RailKind::Folder, path, true, &urls, None, false);
    let phone = "/session/runtime/gvfs/mtp:host=pixel";
    assert_eq!(drop_at(phone), "");
    let storage = "/session/runtime/gvfs/mtp:host=pixel/Storage";
    assert_eq!(drop_at(storage), storage);
    let local = "/home/u/gvfs/mtp:host=pixel";
    assert_eq!(drop_at(local), local);
}
