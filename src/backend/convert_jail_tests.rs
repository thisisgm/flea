// Which jail each conversion tool gets, read from the argv the production protocol spawns.
use super::*;

const NODE_BIND: [&str; 3] = ["--ro-bind-try", "/sys/devices/system/node", "/sys/devices/system/node"];

// Every jail a request built: the tool it runs and the whole argv.
fn jails(rig: &mut Rig, request: &str, done: &str) -> Vec<(String, Vec<String>)> {
    let before = rig.calls().lines().count();
    let replies = rig.ask(request, done);
    assert!(field_bool(replies.last().unwrap(), "ok"), "{request}: {replies:?}");
    rig.calls()
        .lines()
        .skip(before)
        .filter(|line| line.starts_with("prlimit\0"))
        .map(|line| {
            let argv: Vec<String> = line.split('\0').map(str::to_owned).collect();
            let tool = argv.iter().position(|a| a == "--json-status-fd").expect("a status fd before the tool") + 2;
            let name = argv[tool].rsplit('/').next().unwrap().to_owned();
            (name, argv)
        })
        .collect()
}

// The limits prlimit sets, up to the bwrap it starts.
fn limits(argv: &[String]) -> &[String] {
    let bwrap = argv.iter().position(|a| a.ends_with("bwrap")).expect("prlimit starts bwrap");
    &argv[1..bwrap]
}

fn assert_tight(tool: &str, argv: &[String]) {
    assert_eq!(limits(argv), ["--cpu=30", "--as=2147483648"], "{tool} keeps the 30 s jail and the default stack");
    assert!(!argv.iter().any(|a| a == NODE_BIND[1]), "{tool} does not see the processor list: {argv:?}");
}

fn assert_encoder(argv: &[String]) {
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
    let cpu = format!("--cpu={}", (30 * cores.clamp(1, 16)).max(120));
    assert_eq!(limits(argv), [&cpu, "--as=2147483648", "--stack=1048576"]);
    assert!(argv.windows(3).any(|w| w == NODE_BIND), "the encoder needs the processor list: {argv:?}");
    let one = ["--setenv", "MAGICK_THREAD_LIMIT", "1"];
    assert!(argv.windows(3).any(|w| w == one), "only the encoder is threaded, not magick: {argv:?}");
}

fn tools(made: &[(String, Vec<String>)]) -> Vec<&str> {
    let mut names: Vec<&str> = made.iter().map(|(name, _)| name.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    names
}

#[test]
fn only_a_threaded_heic_encode_leaves_the_thirty_second_jail() {
    let mut rig = Rig::new(true);
    let photos: Vec<_> = ["a.jpg", "b.jpg", "c.jpg"].iter().map(|n| format!(r#""{}""#, rig.dir.file(n, "pixels\n").display())).collect();
    // An 8 pixel wide JPEG header, so the batch counts as small photos.
    let header: &[u8] = &[0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 8, 0, 8, 1, 1, 0x11, 0, 0xFF, 0xD9];
    let small: Vec<_> = (0..8)
        .map(|n| {
            let path = rig.dir.join(&format!("small-{n}.jpg"));
            std::fs::write(&path, header).unwrap();
            format!(r#""{}""#, path.display())
        })
        .collect();
    let small = small.join(",");
    let pdf = rig.dir.file("report.pdf", "%PDF");
    let (one, all) = (&photos[0], photos.join(","));
    let images = |paths: &str, format: &str, combine: bool| {
        format!(r#"{{"c":"convertbatch","requestId":77,"paths":[{paths}],"format":"{format}","combine":{combine}}}"#)
    };

    for (paths, count) in [(one, 1), (&all, 3)] {
        let made = jails(&mut rig, &images(paths, "heic", false), "convertdone");
        assert_eq!(made.len(), count);
        for (tool, argv) in &made {
            assert_eq!(tool, "magick");
            assert_encoder(argv);
        }
    }

    let pages = format!(r#"{{"c":"convertbatch","requestId":77,"path":"{}","format":"webp","pages":"1-2"}}"#, pdf.display());
    let combine = format!(r#"{{"c":"combine","requestId":77,"paths":[{all}],"format":"png","name":"joined.png","layout":"Row"}}"#);
    for (request, done, expected) in [
        (images(one, "png", false), "convertdone", &["magick"][..]),
        (images(one, "avif", false), "convertdone", &["magick"]),
        (images(&all, "png", false), "convertdone", &["magick"]),
        (images(&small, "heic", false), "convertdone", &["magick"]),
        (images(&all, "pdf", true), "convertdone", &["magick", "pdfinfo", "pdfunite"]),
        (pages, "convertdone", &["magick", "pdfinfo", "pdftoppm"]),
        (combine, "combinedone", &["magick"]),
    ] {
        let made = jails(&mut rig, &request, done);
        assert_eq!(tools(&made), expected, "{request}");
        for (tool, argv) in &made {
            assert_tight(tool, argv);
        }
    }
}

// Transparency starts the most threads: one encoder for the colours and one for the alpha.
#[test]
fn a_transparent_photo_converts_to_heic_in_the_real_encoder_jail() {
    if crate::backend::sandboxprobe::skipped() || !ready(&["magick", "bwrap", "prlimit"]) {
        return;
    }
    let mut rig = Rig::new(false);
    let formats = tool(&rig.dir, ["magick", "-list", "format"].map(String::from).to_vec());
    if !codecs::has_encoder(&formats, "HEIC") {
        return;
    }
    let source = rig.dir.join("glass.png");
    let made = ["magick", "-size", "1600x1200", "gradient:#ff000080-#0000ff20"].map(String::from);
    tool(&rig.dir, [&made[..], &[source.display().to_string()]].concat());
    let request = format!(r#"{{"c":"convertbatch","requestId":78,"path":"{}","format":"heic"}}"#, source.display());
    let replies = rig.ask(&request, "convertdone");
    assert!(field_bool(replies.last().unwrap(), "ok"), "{replies:?}");
    let output = rig.dir.join(&printconvert::converted_name(&source, "heic"));
    let facts = ["magick", "identify", "-format", "%m %w %h %[opaque]"].map(String::from);
    let facts = tool(&rig.dir, [&facts[..], &[output.display().to_string()]].concat());
    assert_eq!(facts.trim().to_ascii_lowercase(), "heic 1600 1200 false");
}
