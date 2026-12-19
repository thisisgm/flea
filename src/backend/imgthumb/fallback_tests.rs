use super::tests::runtime_for_test_in;
use super::*;
use crate::backend::imgthumb::Codecs;
use crate::backend::jail::{AtomicSandboxPid, Jailed};
use crate::fdpass;
use flea::bytename::ExactText as _;
use flea::forkjail::{NO_SPACE, SUCCEEDED};
use std::fs::File;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

#[test]
fn fallback_images_discard_queued_and_in_flight_replacements() {
    use crate::backend::{
        aliases::Aliases, thumbcache::Cache, thumbs::Pool, thumbspec::Thumbnailers,
    };
    use flea::forkjail::BAD_IMAGE;
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    let Some(runtime) = runtime_for_test_in(
        module_path!(),
        "fallback_images_discard_queued_and_in_flight_replacements",
    ) else {
        return;
    };
    let aliases = Arc::new(Aliases::from_str(""));
    let tables = Tables {
        specs: Arc::new(Thumbnailers::from_entries(&[], &aliases)),
        aliases,
        cache: Cache::at(runtime.join("cache")),
        worker: None,
    };
    let pool = Pool::idle();
    let pixels = [12, 34, 56, 255];
    let png = Codecs::load()
        .unwrap()
        .png
        .encode(&pixels, 1, 1, 4)
        .unwrap();
    let pak = rawthumb::pack_bgra_and_png(&pixels, 1, 1, 4, &png).unwrap();

    for (extension, format) in [("qoi", ImageFormat::Qoi), ("webp", ImageFormat::Webp)] {
        for (running, plain) in [(false, false), (true, false), (true, true)] {
            for refuses in [false, true] {
                let source = runtime.join(format!("{running}-{plain}-{refuses}.{extension}"));
                let replacement = runtime.join(format!("replacement.{extension}"));
                let old = SystemTime::UNIX_EPOCH + Duration::from_secs(600);
                let new = old + Duration::from_secs(1);
                fs::write(&source, b"A").unwrap();
                File::open(&source).unwrap().set_modified(old).unwrap();
                fs::write(&replacement, b"B").unwrap();
                File::open(&replacement).unwrap().set_modified(new).unwrap();
                assert!(pool
                    .submit(Job {
                        replies: None,
                        path: source.clone(),
                        mtime: source.metadata().unwrap().mtime(),
                        trash_identity: None,
                        mime: String::from(fallback_mime(&source.exact_text()).unwrap()),
                        trace: None,
                    })
                    .is_empty());
                if !running {
                    fs::rename(&replacement, &source).unwrap();
                }
                let mut job = pool.cancel_all().pop().unwrap();
                let (mine, theirs) = fdpass::pair().unwrap();
                let jailed = Jailed {
                    child: Command::new("sleep").arg("30").spawn().unwrap(),
                    sandbox_pid: Arc::new(AtomicSandboxPid::empty_status()),
                };
                let worker = ImageWorkerLink::with_running_and_spawner(jailed, mine, None);
                let worker_source = source.clone();
                let output = if plain { png.clone() } else { pak.clone() };
                let responder = std::thread::spawn(move || {
                    let first = fdpass::recv(theirs.as_raw_fd()).unwrap();
                    let Some(mut job) = first else { return false };
                    assert!(running, "a stale queued job reached the decoder");
                    assert_eq!(job.payload[4], format.as_byte() | RAW_PACK_FLAG);
                    if plain {
                        fdpass::send_byte(&job.fds[2], NO_SPACE).unwrap();
                        job = fdpass::recv(theirs.as_raw_fd()).unwrap().unwrap();
                        assert_eq!(job.payload[4], format.as_byte());
                    }
                    let mut fds = job.fds.into_iter();
                    let mut input = File::from(fds.next().unwrap());
                    fs::rename(&replacement, worker_source).unwrap();
                    let mut bytes = Vec::new();
                    input.read_to_end(&mut bytes).unwrap();
                    assert_eq!(bytes, b"A", "decode still reads the opened version");
                    let mut dest = File::from(fds.next().unwrap());
                    if !refuses {
                        dest.write_all(&output).unwrap();
                    }
                    fdpass::send_byte(
                        &fds.next().unwrap(),
                        if refuses { BAD_IMAGE } else { SUCCEEDED },
                    )
                    .unwrap();
                    true
                });
                assert!(matches!(
                    run_fallback_with(&tables, &mut job, &worker),
                    Outcome::Failed
                ));
                drop(worker);
                assert_eq!(responder.join().unwrap(), running);
                let uri = uri_for(&source);
                assert!(!tables.cache.large_path(&uri).exists());
                assert!(!tables.cache.fail_path(&uri).exists());
            }
        }
    }
}
