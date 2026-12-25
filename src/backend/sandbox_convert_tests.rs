use super::*;
use std::path::Path;

#[test]
fn only_the_convert_jail_binds_numa_node_shrinks_stacks_and_scales_cpu() {
    let inner = vec![
        "magick".into(),
        "/work/in.jpg".into(),
        "heic:/work/out.heic".into(),
    ];
    let input = Path::new("/in/photo.jpg");
    let output = Path::new("/work");
    let numa_bind = ["--ro-bind-try", NUMA_NODE, NUMA_NODE];

    for (cores, expected_cpu) in [
        (1, 120),
        (2, 120),
        (4, 120),
        (8, 240),
        (16, 480),
        (32, 480),
        (1000, 480),
    ] {
        let argv = wrap_convert_for_cores(&inner, &[], output, cores);
        assert_eq!(
            &argv[..5],
            [
                "prlimit",
                &format!("--cpu={expected_cpu}"),
                "--as=2147483648",
                "--stack=1048576",
                "bwrap"
            ],
            "cores={cores}: {argv:?}"
        );
        assert_eq!(
            argv.windows(3).filter(|w| *w == numa_bind).count(),
            1,
            "convert jail must bind NUMA node once: {argv:?}"
        );
        let bwrap_at = argv.iter().position(|a| a == BWRAP).unwrap();
        let bind_at = argv.windows(3).position(|w| w == numa_bind).unwrap();
        assert!(
            bwrap_at < bind_at && bind_at + 3 <= argv.len() - inner.len(),
            "{argv:?}"
        );
        assert_eq!(&argv[argv.len() - inner.len()..], inner.as_slice());
    }

    let live = wrap_convert(&inner, &[], output);
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    assert_eq!(live[1], format!("--cpu={}", convert_cpu_seconds(cores)));
    assert_eq!(live.windows(3).filter(|w| *w == numa_bind).count(), 1);

    for other in [
        wrap(&inner, input, output),
        wrap_archive(&inner, input, output),
        wrap_office(&inner, input, output),
        wrap_with(
            &inner,
            input,
            output,
            Some(CPU_SECONDS),
            ADDRESS_SPACE_BYTES,
        ),
        wrap_worker(&inner, input),
        wrap_readonly(&inner, input),
        wrap_readonly_extra(&inner, &[input]),
        wrap_compile(&inner, &[input], output),
        wrap_stream(&inner, Some(input)),
        wrap_html(&inner, input, output, &[]),
    ] {
        assert!(
            !other.iter().any(|a| a == NUMA_NODE),
            "non-multi-core jail must not bind NUMA node: {other:?}"
        );
        assert!(
            !other.iter().any(|a| a.starts_with("--stack=")),
            "only the convert jail changes the stack: {other:?}"
        );
    }
    assert!(wrap(&inner, input, output).iter().any(|a| a == "--cpu=30"));
    assert!(wrap_compile(&inner, &[input], output)
        .iter()
        .any(|a| a == "--cpu=30"));
}

#[test]
fn the_convert_jail_exposes_numa_node_read_only_while_thumbnail_and_compile_hide_it() {
    if crate::backend::sandboxprobe::skipped() || !Path::new(NUMA_NODE).is_dir() {
        return;
    }
    let dir = crate::backend::testdir::TestDir::new("sandbox-numa");
    let input = Path::new("/etc/hostname");
    let probe = r#"
import errno, os, resource
node = "/sys/devices/system/node"
exists = os.path.isdir(node)
ro = "na"
if exists:
    try:
        open(os.path.join(node, ".probe"), "wb").close()
        ro = "no"
    except OSError as e:
        ro = "yes" if e.errno in (errno.EROFS, errno.EACCES, errno.EPERM) else str(e.errno)
print(f"exists={exists} ro={ro} cpu={resource.getrlimit(resource.RLIMIT_CPU)[0]}")
"#;
    let inner = vec!["/usr/bin/python3".into(), "-c".into(), probe.into()];
    let run_probe = |argv: Vec<String>| {
        let out = std::process::Command::new(&argv[0])
            .args(&argv[1..])
            .output()
            .expect("spawn sandbox probe");
        assert!(
            out.status.success(),
            "probe failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).expect("utf8")
    };

    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let cvt = run_probe(wrap_convert(&inner, &[], dir.path()));
    assert_eq!(
        cvt.trim(),
        format!("exists=True ro=yes cpu={}", convert_cpu_seconds(cores)),
        "{cvt}"
    );
    let thumb = run_probe(wrap(&inner, input, dir.path()));
    assert_eq!(thumb.trim(), "exists=False ro=na cpu=30", "{thumb}");
    let compile = run_probe(wrap_compile(&inner, &[], dir.path()));
    assert_eq!(compile.trim(), "exists=False ro=na cpu=30", "{compile}");
}

// 64 cores and transparency are about 140 threads; 300 default stacks of 8 MiB would pass the 2 GiB cap on their own.
#[test]
fn the_convert_jail_has_room_for_the_threads_of_a_large_desktop() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let dir = crate::backend::testdir::TestDir::new("sandbox-threads");
    let probe = r#"
import resource, threading
gate = threading.Event()
threads = [threading.Thread(target=gate.wait) for _ in range(300)]
started = 0
try:
    for t in threads:
        t.start()
        started += 1
except RuntimeError:
    pass
gate.set()
print(f"started={started} stack={resource.getrlimit(resource.RLIMIT_STACK)}")
"#;
    let inner = vec!["/usr/bin/python3".into(), "-c".into(), probe.into()];
    let argv = wrap_convert_for_cores(&inner, &[], dir.path(), 64);
    let out = std::process::Command::new(&argv[0]).args(&argv[1..]).output().expect("spawn sandbox probe");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "started=300 stack=(1048576, 1048576)",
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}
