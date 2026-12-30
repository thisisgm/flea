use super::*;

fn session_request(path: PathBuf) -> Request {
    Request {
        path,
        size: (80, 60),
        version: (1, 1),
        retention: Retention::Session,
        current: Arc::new(AtomicBool::new(true)),
        seed: Arc::new(Mutex::new(None)),
        after_render: None,
    }
}

fn load_session(request: Request) -> Loaded {
    futures_lite::future::block_on(decode(request, permits())).expect("the Session raster decoded")
}

#[test]
fn session_loader_keeps_its_identity_but_leaves_shared_reuse_empty() {
    let root = Root::new();
    let path = root.0.join("session.svg");
    svg(&path);
    let request = session_request(path.clone());
    let loaded = load_session(request.clone());
    assert_eq!(loaded.image.size(0).width.0, 80);
    assert!(loaded.identity.is_some());
    assert!(reuse::kept(&path, request.version).is_none());
}

#[test]
fn session_loader_drops_identity_when_rendered_file_is_replaced() {
    let root = Root::new();
    let path = root.0.join("session.svg");
    let replacement = root.0.join("replacement.svg");
    svg(&path);
    std::fs::write(&replacement, b"replacement without SVG pixels").unwrap();
    let before = reuse::file_identity(&path).expect("the original has an identity");
    let mut request = session_request(path.clone());
    let destination = path.clone();
    request.after_render = Some(Arc::new(move || {
        std::fs::rename(&replacement, &destination).unwrap();
    }));

    let loaded = load_session(request);
    assert_eq!(loaded.image.size(0).width.0, 80);
    let after = reuse::file_identity(&path).expect("the replacement has an identity");
    assert_ne!(before, after);
    assert!(
        loaded.identity.is_none(),
        "discard the old raster's identity"
    );
}

#[gpui::test]
fn session_refinement_leaves_a_matching_shared_raster_untouched(cx: &mut TestAppContext) {
    let root = Root::new();
    let path = root.0.join("session.svg");
    svg(&path);
    let (size, version) = ((80, 60), (1, 1));
    let cached = Arc::new(RenderImage::from_bgra(80, 60, vec![255; 80 * 60 * 4]).unwrap());
    reuse::keep(&path, version, size, &cached, reuse::file_identity(&path));
    let assert_cached = || {
        let (kept_size, kept) = reuse::kept(&path, version).expect("the shared raster is kept");
        assert_eq!(kept_size, size);
        assert!(
            Arc::ptr_eq(&kept, &cached),
            "Session replaced the shared raster"
        );
    };
    assert_cached();
    let (view, mut cx) = cx.add_window_view(|_, _| Probe {
        refinement: Refinement::session(),
        path: path.clone(),
        width: 80.,
        height: 60.,
        image: Arc::new(RenderImage::from_bgra(8, 8, vec![255; 256]).unwrap()),
        active: true,
        version,
        first: None,
    });
    cx.simulate_scale_factor_change(1.);
    wait(&view, &mut cx, size);
    view.update(&mut cx, |v, cx| {
        let request = v.refinement.requested.as_ref().unwrap();
        assert_eq!((request.size, request.version), (size, version));
        assert!(
            !Arc::ptr_eq(&v.image, &cached),
            "Session served a shared raster"
        );
        assert!(v.refinement.identity.is_some());
        v.active = false;
        v.refinement.clear(cx);
    });
    assert_cached();
}

#[test]
fn file_identity_restores_exact_path_bytes() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};

    let root = Root::new();
    let path = root.0.join(OsStr::from_bytes(b"image\xff.svg"));
    svg(&path);
    let encoded = flea::bytename::path_text(&path);
    let identity = reuse::file_identity(&path).expect("the byte path exists");
    assert_eq!(
        reuse::file_identity(Path::new(encoded.as_ref())),
        Some(identity)
    );
}
