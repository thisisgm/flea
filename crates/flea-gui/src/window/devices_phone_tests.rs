use super::on_phone;

#[test]
fn a_phone_path_is_its_scheme_and_host_under_any_session_gvfs() {
    let pixel = "mtp://pixel/";
    assert!(on_phone("/run/user/1000/gvfs/mtp:host=pixel", pixel));
    assert!(on_phone(
        "/run/user/1000/gvfs/mtp:host=pixel/DCIM/a.jpg",
        pixel
    ));
    assert!(on_phone(
        "/run/user/1001/gvfs/mtp:host=pixel,port=1/a",
        pixel
    ));
    assert!(!on_phone("/run/user/1000/gvfs/mtp:host=pixel2/a", pixel));
    assert!(!on_phone("/run/user/1000/gvfs/gphoto2:host=pixel/a", pixel));
    assert!(!on_phone("/home/u/gvfs/mtp:host=pixel/a", pixel));
    assert!(!on_phone("/run/user/1000/gvfs/mtp:host=pixel/a", "mtp:///"));
    let camera = "gphoto2://usb%3A001%2C014/";
    assert!(on_phone(
        "/run/user/1000/gvfs/gphoto2:host=usb%3A001%2C014/store",
        camera
    ));
    assert!(on_phone(
        "/run/user/1000/gvfs/afc:host=abc,port=3/Documents",
        "afc://abc:3/"
    ));
}

#[test]
fn an_alternate_session_bridge_matches_only_transfers_on_the_phone() {
    const CHILD: &str = "FLEA_TEST_PHONE_SESSION_RUNTIME";
    if std::env::var_os(CHILD).is_none() {
        let module = module_path!().split_once("::").unwrap().1;
        let test =
            format!("{module}::an_alternate_session_bridge_matches_only_transfers_on_the_phone",);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test])
            .env(CHILD, "1")
            .env("XDG_RUNTIME_DIR", "/session/runtime")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}"
        );
        return;
    }

    let phone = "mtp://pixel/";
    assert!(on_phone(
        "/session/runtime/gvfs/mtp:host=pixel/DCIM/a.jpg",
        phone
    ));
    assert!(!on_phone(
        "/session/runtime/gvfs/mtp:host=pixel2/DCIM/a.jpg",
        phone
    ));
    assert!(!on_phone(
        "/session/runtime/gvfs/gphoto2:host=pixel/DCIM/a.jpg",
        phone
    ));
    assert!(!on_phone(
        "/session/runtime/gvfs-other/mtp:host=pixel/a.jpg",
        phone
    ));
}
