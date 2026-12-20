// Image worker routing (including RAW-to-JPEG and IIQ exclusion) and FAILED fallback to exec in run_one_in.
use super::*;
use crate::backend::imgthumb::link::ImageWorkerLink;
use crate::backend::imgthumb::ImageFormat;
use crate::backend::thumbspec::IIQ_MIME;
use crate::backend::workerlink::WorkerLink;
use crate::fdpass;
use flea::forkjail::{BAD_IMAGE, FAILED};
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::process::Command;

fn dummy_jailed(child: std::process::Child) -> crate::backend::jail::Jailed {
    crate::backend::jail::Jailed {
        child,
        sandbox_pid: Arc::new(crate::backend::jail::AtomicSandboxPid::pending()),
    }
}

fn make_exec(path: &Path, body: &str) {
    std::fs::write(path, body).unwrap();
    let mut perms = std::fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).unwrap();
}

#[test]
fn image_route_maps_standard_images_and_non_iiq_raw_to_jpeg() {
    let dir = TestDir::new("thumbs-image-route");
    let glycin = dir.join("glycin-thumbnailer");
    let dcraw = dir.join("dcraw-thumb");
    make_exec(&glycin, "#!/bin/sh\nexit 0\n");
    make_exec(&dcraw, "#!/bin/sh\nexit 0\n");

    let body = format!(
        "[Thumbnailer Entry]\nTryExec={g}\nExec={g} --input %u --output %o --size %s\nMimeType=image/jpeg;image/png;image/webp;image/tiff;\n",
        g = glycin.display()
    );
    let aliases = Arc::new(Aliases::load());
    let specs = Arc::new(Thumbnailers::from_entries(
        &[("glycin.thumbnailer".to_string(), body.clone())],
        &aliases,
    ));
    let tables = Tables {
        aliases: Arc::clone(&aliases),
        specs: Arc::clone(&specs),
        cache: Cache::at(dir.path().to_path_buf()),
        worker: None,
    };
    let jpeg_spec = specs.for_mime("image/jpeg", &aliases).expect("jpeg spec");

    assert_eq!(
        image_route(&tables, jpeg_spec, "image/jpeg"),
        Some(ImageFormat::Jpeg)
    );
    assert_eq!(
        image_route(&tables, jpeg_spec, "image/png"),
        Some(ImageFormat::Png)
    );
    assert_eq!(
        image_route(&tables, jpeg_spec, "image/webp"),
        Some(ImageFormat::Webp)
    );
    assert_eq!(image_route(&tables, jpeg_spec, "image/gif"), None);

    // Camera RAW types routed through the JPEG thumbnailer map to ImageFormat::Jpeg, while IIQ stays excluded.
    let raw_spec = specs
        .for_mime("image/x-canon-cr2", &aliases)
        .expect("raw fallback to jpeg spec");
    assert_eq!(
        image_route(&tables, raw_spec, "image/x-canon-cr2"),
        Some(ImageFormat::Jpeg)
    );
    let iiq_spec = specs.for_mime(IIQ_MIME, &aliases).expect("iiq tiff spec");
    assert_eq!(image_route(&tables, iiq_spec, IIQ_MIME), None);

    // An explicit non-glycin RAW thumbnailer keeps its own program and is never routed to the image worker.
    let custom_raw = format!(
        "[Thumbnailer Entry]\nTryExec={d}\nExec={d} %i %o %s\nMimeType=image/x-canon-cr2;\n",
        d = dcraw.display()
    );
    let specs_custom = Arc::new(Thumbnailers::from_entries(
        &[
            ("glycin.thumbnailer".to_string(), body),
            ("raw.thumbnailer".to_string(), custom_raw),
        ],
        &aliases,
    ));
    let tables_custom = Tables {
        aliases: Arc::clone(&aliases),
        specs: Arc::clone(&specs_custom),
        cache: Cache::at(dir.path().to_path_buf()),
        worker: None,
    };
    let cr2_spec = specs_custom
        .for_mime("image/x-canon-cr2", &aliases)
        .expect("explicit cr2 spec");
    assert_eq!(
        image_route(&tables_custom, cr2_spec, "image/x-canon-cr2"),
        None
    );
}

#[test]
fn failed_image_worker_reply_falls_back_to_exec_and_publishes_thumbnail() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let dir = TestDir::new("thumbs-image-fallback");
    // Executable stand-in named glycin-thumbnailer so image_route matches and bwrap can bind it.
    let prog = dir.join("glycin-thumbnailer");
    make_exec(&prog, "#!/bin/sh\n/usr/bin/cp \"$2\" \"$4\"\n");

    let src = dir.join("sample.png");
    write_marker(&src, "file:///source", 0, None).unwrap();

    let entry = format!(
        "[Thumbnailer Entry]\nTryExec={p}\nExec={p} --input %i --output %o --size %s\nMimeType=image/png;\n",
        p = prog.display()
    );
    let aliases = Arc::new(Aliases::load());
    let specs = Arc::new(Thumbnailers::from_entries(
        &[("glycin.thumbnailer".to_string(), entry)],
        &aliases,
    ));

    let (mine, theirs) = fdpass::pair().unwrap();
    let child = Command::new("sleep").arg("30").spawn().unwrap();
    let img_link = ImageWorkerLink::with_running_and_spawner(dummy_jailed(child), mine, None);
    let server = std::thread::spawn(move || {
        let req = fdpass::recv(theirs.as_raw_fd()).unwrap().expect("req");
        let mut fds = req.fds.into_iter();
        let _in_fd = fds.next().expect("in");
        let out_fd = fds.next().expect("out");
        let reply_fd = fds.next().expect("reply");
        // SAFETY: out_fd is a writable descriptor sent over SCM_RIGHTS; write junk to verify truncation before exec fallback.
        let mut out_file = unsafe { std::fs::File::from_raw_fd(out_fd.as_raw_fd()) };
        let _ = out_file.write_all(b"partial-worker-junk");
        std::mem::forget(out_file);
        fdpass::send_byte(&reply_fd, FAILED).unwrap();
    });

    let tables = Tables {
        aliases,
        specs,
        cache: Cache::at(dir.join("cache")),
        worker: Some(WorkerLink::with_image_for_test(img_link)),
    };
    let mut j = Job {
        replies: None,
        path: src.clone(),
        mtime: FIXTURE_MTIME,
        trash_identity: None,
        mime: "image/png".to_string(),
        trace: None,
    };
    let outcome = run_one_in(&tables, &mut j, &dir.join("raw"));
    server.join().unwrap();

    let published = match outcome {
        Outcome::Ready(p) => p,
        Outcome::Failed | Outcome::Cancelled => panic!("exec fallback after FAILED must publish"),
    };
    let bytes = std::fs::read(&published).unwrap();
    assert_eq!(png_text(&bytes, "Thumb::URI"), Some(uri_for(&src)));
    assert_eq!(
        png_text(&bytes, "Thumb::MTime"),
        Some(FIXTURE_MTIME.to_string())
    );
    assert!(
        tables.worker.as_ref().unwrap().image().is_running(),
        "FAILED reply must keep the image worker running"
    );
}

#[test]
fn dxf_routes_to_native_worker_even_with_external_thumbnailer() {
    let dir = TestDir::new("thumbs-dxf-native");
    let marker = dir.join("external-ran");
    let external = dir.join("dxf-thumbnailer");
    make_exec(
        &external,
        &format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    );
    let body = format!(
        "[Thumbnailer Entry]\nTryExec={p}\nExec={p} -i %i -o %o -s %s\nMimeType=image/vnd.dxf;application/dxf;\n",
        p = external.display()
    );
    let aliases = Arc::new(Aliases::load());
    let specs = Arc::new(Thumbnailers::from_entries(
        &[("dxf.thumbnailer".to_string(), body)],
        &aliases,
    ));
    assert!(specs.for_mime("image/vnd.dxf", &aliases).is_some());

    for (index, mime) in ["image/vnd.dxf", "application/dxf"].iter().enumerate() {
        let src = dir.join(&format!("plan-{index}.dxf"));
        std::fs::write(&src, b"0\nSECTION\n2\nENTITIES\n0\nEOF\n").unwrap();
        let (mine, theirs) = fdpass::pair().unwrap();
        let child = Command::new("sleep").arg("30").spawn().unwrap();
        let img_link = ImageWorkerLink::with_running_and_spawner(dummy_jailed(child), mine, None);
        let server = std::thread::spawn(move || {
            let req = fdpass::recv(theirs.as_raw_fd()).unwrap().expect("req");
            assert_eq!(req.payload[4] & 0x7F, ImageFormat::Dxf.as_byte());
            fdpass::send_byte(&req.fds[2], BAD_IMAGE).unwrap();
        });
        let tables = Tables {
            aliases: Arc::clone(&aliases),
            specs: Arc::clone(&specs),
            cache: Cache::at(dir.path().to_path_buf()),
            worker: Some(WorkerLink::with_image_for_test(img_link)),
        };
        let mut job = Job {
            replies: None,
            path: src.clone(),
            mtime: src.metadata().unwrap().mtime(),
            trash_identity: None,
            mime: mime.to_string(),
            trace: None,
        };
        assert!(matches!(
            run_one_in(&tables, &mut job, &dir.join("raw")),
            Outcome::Failed
        ));
        server.join().unwrap();
    }
    assert!(!marker.exists(), "the external DXF thumbnailer must never run");
}
