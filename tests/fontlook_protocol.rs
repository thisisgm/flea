use flea::bytename::{exact, ExactText};
use flea::json::{escape, field_str, field_str_array, field_usize};
use flea::ui_logic_doc_preview::font::{CODE_LINES, INKED_SHEET_FILES, SPECIMEN_LINES};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{symlink, DirBuilderExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const MARK: &str = ".flea-test-sandbox";
const FONT: &[u8] = include_bytes!("../crates/flea-gui/tests/fonts/JetBrainsMono-Regular.ttf");
const INKS: &str = r##","inks":["#ff1122","#33ff44","#ffff55","#5566ff","#ff66ff","#66ffff"]"##;
const FOREGROUND: [u8; 3] = [0xc1, 0xc2, 0xc3];
type Shape = (usize, usize);
const PLAIN_SHEET: Shape = (SPECIMEN_LINES, SPECIMEN_LINES);
const INKED_SHEET: Shape = (INKED_SHEET_FILES, SPECIMEN_LINES);
const MODES: [(&str, &str, &str); 2] = [("look", "sheet", INKS), ("column", "sheet", INKS)];

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let parent = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .canonicalize()
            .unwrap();
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = parent.join(format!("fontlook-protocol.{}.{nonce}", std::process::id()));
        let mut private = fs::DirBuilder::new();
        private.mode(0o700);
        private.create(&root).unwrap();
        fs::write(root.join(MARK), b"fontlook protocol test\n").unwrap();
        let test = Self(root);
        for dir in [
            "cache", "home", "config", "state", "runtime", "tools", "data",
        ] {
            private.create(test.0.join(dir)).unwrap();
        }
        let mime = test.0.join("data/mime");
        fs::create_dir(&mime).unwrap();
        fs::write(
            mime.join("globs2"),
            "100:font/ttf:*.ttf\n100:text/plain:*.txt\n",
        )
        .unwrap();
        test
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        assert!(self.0.is_absolute() && self.0.join(MARK).is_file());
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn wait(child: &mut Child, limit: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    child.wait().unwrap();
    None
}

fn enable_sandbox(tools: &Path) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let find = |program| {
        std::env::split_paths(&path)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(program))
            .find(|path| path.is_file())
    };
    let (Some(bwrap), Some(prlimit)) = (find("bwrap"), find("prlimit")) else {
        return false;
    };
    // Probe namespace availability; the backend below must exercise the real worker mounts.
    let Ok(mut probe) = Command::new(&prlimit)
        .arg("--cpu=3")
        .arg(&bwrap)
        .args([
            "--unshare-all",
            "--die-with-parent",
            "--ro-bind",
            "/",
            "/",
            "--proc",
            "/proc",
            "--",
            "/bin/true",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    if !wait(&mut probe, Duration::from_secs(5)).is_some_and(|status| status.success()) {
        return false;
    }
    symlink(bwrap, tools.join("bwrap")).unwrap();
    symlink(prlimit, tools.join("prlimit")).unwrap();
    true
}

struct Backend {
    child: Child,
    replies: Receiver<String>,
}

impl Backend {
    fn start(root: &Path) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_flea"));
        command.env_clear().arg("--backend");
        for (key, dir) in [
            ("HOME", "home"),
            ("XDG_CACHE_HOME", "cache"),
            ("XDG_CONFIG_HOME", "config"),
            ("XDG_STATE_HOME", "state"),
            ("XDG_RUNTIME_DIR", "runtime"),
            ("XDG_DATA_HOME", "data"),
            ("XDG_DATA_DIRS", "data"),
            ("PATH", "tools"),
        ] {
            command.env(key, root.join(dir));
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if tx.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self { child, replies }
    }

    fn batch(&mut self, requests: &[String], ids: &[usize]) -> BTreeMap<usize, String> {
        let input = self.child.stdin.as_mut().unwrap();
        writeln!(input, "{}", requests.join("\n")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(25);
        let mut found = BTreeMap::new();
        while found.len() < ids.len() {
            let line = self
                .replies
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|error| panic!("{error} waiting for {ids:?}; received {found:?}"));
            match field_str(&line, "t").as_deref() {
                Some("error") => panic!("backend protocol error: {line}"),
                Some("fontlooked") => {
                    let id = field_usize(&line, "id").expect(&line);
                    assert!(
                        ids.contains(&id) && !found.contains_key(&id),
                        "unexpected reply: {line}"
                    );
                    found.insert(id, line);
                }
                _ => {}
            }
        }
        found
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn request(id: usize, path: &Path, (slot, kind, inks): (&str, &str, &str), fg: &str) -> String {
    format!(
        r##"{{"c":"fontlook","id":{id},"path":"{}","slot":"{slot}","specimen":"{kind}","fg":"{fg}","bg":"#121212","sizes":[22,15,12],"text":"The quick brown fox jumps over the lazy dog"{inks}}}"##,
        escape(&path.exact_text()),
    )
}

fn refuse(line: &str, reason: &str) {
    assert!(
        field_str(line, "err").is_some_and(|err| err.contains(reason)),
        "{line}"
    );
    assert!(field_str_array(line, "files").is_empty(), "{line}");
}

fn images(line: &str, cache: &Path, shape: Shape, all: &mut BTreeSet<PathBuf>) -> Vec<(u32, u32)> {
    let (count, packed_from) = shape;
    assert_eq!(field_str(line, "err"), None, "{line}");
    assert!(
        field_str(line, "family").is_some_and(|name| name.contains("JetBrains")),
        "{line}"
    );
    let files = field_str_array(line, "files");
    assert_eq!(files.len(), count, "{line}");
    let first = exact(&files[0]).canonicalize().unwrap();
    files
        .iter()
        .enumerate()
        .map(|(i, file)| {
            let path = exact(file).canonicalize().unwrap();
            assert!(path.ends_with(format!("{i}.png")), "{line}");
            assert_eq!(path.parent(), first.parent(), "{line}");
            assert!(
                path.starts_with(cache) && all.insert(path.clone()),
                "wrong or repeated path: {line}"
            );
            let mut decoder = png::Decoder::new(BufReader::new(File::open(path).unwrap()))
                .read_info()
                .unwrap();
            let mut bytes = vec![0; decoder.output_buffer_size().unwrap()];
            let info = decoder.next_frame(&mut bytes).unwrap();
            decoder.finish().unwrap();
            assert_eq!(
                (info.color_type, info.bit_depth),
                (png::ColorType::Rgba, png::BitDepth::Eight)
            );
            let pixels = bytes.as_chunks::<4>().0;
            if (info.width, info.height) == (1, 1) {
                assert_eq!(i, SPECIMEN_LINES - 1, "{line}");
                assert_eq!(pixels, &[[0; 4]], "{line}");
                return (1, 1);
            }
            assert!(pixels.iter().any(|p| p[3] == 0));
            assert!(pixels.iter().any(|p| (1..255).contains(&p[3])));
            let code = i >= packed_from;
            assert_eq!(
                pixels.iter().any(|p| p[3] != 0 && p[..3] != FOREGROUND),
                code
            );
            if code {
                let height = info.height as usize;
                assert_eq!(height % CODE_LINES, 0, "{line}");
                let cell = info.width as usize * (height / CODE_LINES);
                assert_eq!(pixels.chunks_exact(cell).len(), CODE_LINES);
                assert!(pixels[..cell]
                    .iter()
                    .any(|p| p[3] != 0 && p[..3] == [255, 102, 255]));
            }
            (info.width, info.height)
        })
        .collect()
}

fn cache_count(cache: &Path) -> usize {
    if cache.is_dir() {
        fs::read_dir(cache).unwrap().count()
    } else {
        0
    }
}

#[test]
fn fontlook_protocol_matches_both_surfaces_and_refuses_unsafe_requests() {
    let fixture = Fixture::new();
    let font = fixture.0.join("specimen.ttf");
    let plain = fixture.0.join("plain.txt");
    fs::write(&font, FONT).unwrap();
    fs::write(&plain, "not a font").unwrap();
    let tools = fixture.0.join("tools");
    let sandbox = enable_sandbox(&tools);
    let mut backend = Backend::start(&fixture.0);
    let cache = fixture.0.join("cache/flea/fonts");
    let batch = |first, code_size: Option<u32>| {
        MODES
            .iter()
            .enumerate()
            .map(|(offset, &(slot, kind, inks))| {
                let fields = code_size.map_or_else(
                    || inks.to_owned(),
                    |px| format!(r#"{inks},"codeSize":{px}"#),
                );
                request(first + offset, &font, (slot, kind, &fields), "#c1c2c3")
            })
            .collect::<Vec<_>>()
    };

    if sandbox {
        let mut paths = BTreeSet::new();
        let requests = batch(10, None);
        let first = backend.batch(&requests, &[10, 11]);
        let column = images(&first[&11], &cache, INKED_SHEET, &mut paths);
        let look = images(&first[&10], &cache, INKED_SHEET, &mut paths);
        let uninked = backend.batch(
            &[request(14, &font, ("look", "sheet", ""), "#c1c2c3")],
            &[14],
        );
        let plain_sheet = images(&uninked[&14], &cache, PLAIN_SHEET, &mut paths);
        assert_eq!(look[..SPECIMEN_LINES], plain_sheet);
        assert!(look[4..SPECIMEN_LINES]
            .windows(2)
            .all(|pair| pair[0].0 > pair[1].0));
        assert_eq!(column[4].1, column[5].1);
        assert_eq!(column[6], (1, 1));
        assert!(look[4].0 > column[4].0);
        assert_eq!(look[SPECIMEN_LINES], column[SPECIMEN_LINES]);
        // Replacing a font at the same path must invalidate the cached images.
        let replacement = fixture.0.join("next.ttf");
        fs::write(&replacement, FONT).unwrap();
        fs::rename(&replacement, &font).unwrap();
        let refreshed = backend.batch(&batch(15, None), &[15, 16]);
        for line in refreshed.values() {
            images(line, &cache, INKED_SHEET, &mut paths);
        }

        let mut rendered = vec![(15, None, refreshed)];
        for (id, px) in [(40, 15), (50, 54), (60, 400)] {
            let replies = backend.batch(&batch(id, Some(px)), &[id, id + 1]);
            for (offset, plain) in [&look, &column].into_iter().enumerate() {
                let line = &replies[&(id + offset)];
                let pngs = images(line, &cache, INKED_SHEET, &mut paths);
                assert_eq!(pngs[..SPECIMEN_LINES], plain[..SPECIMEN_LINES]);
                let (width, height) = pngs[SPECIMEN_LINES];
                assert!(width * height <= 1024 * 1024, "{line}");
                if px == 15 {
                    assert_eq!(pngs[SPECIMEN_LINES], plain[SPECIMEN_LINES]);
                }
                if px < 400 {
                    assert!(height >= (px + 2) * CODE_LINES as u32, "{line}");
                }
            }
            rendered.push((id, Some(px), replies));
        }
        // The same running backend must find each cache set with the jail now absent.
        fs::remove_file(tools.join("bwrap")).unwrap();
        fs::remove_file(tools.join("prlimit")).unwrap();
        for (id, px, cold) in rendered {
            assert_eq!(backend.batch(&batch(id, px), &[id, id + 1]), cold);
        }
    } else {
        eprintln!("SKIP real fontlook rendering: bwrap/prlimit cannot start a sandbox here");
    }

    let before = cache_count(&cache);
    let invalid_size = format!(r#"{INKS},"codeSize":401"#);
    let rejected = backend.batch(
        &[
            request(30, &font, ("look", "code", ""), "#c1c2c3"),
            request(31, &plain, MODES[1], "#c1c2c3"),
            request(32, &font, MODES[0], "#a1b2c3"),
            request(33, &font, ("look", "sheet", &invalid_size), "#c1c2c3"),
        ],
        &[30, 31, 32, 33],
    );
    refuse(&rejected[&30], "a font specimen is sheet");
    refuse(&rejected[&31], "only TrueType and OpenType");
    refuse(&rejected[&32], "the sandbox is unavailable");
    refuse(&rejected[&33], "codeSize must be an integer");
    assert_eq!(cache_count(&cache), before);
    writeln!(backend.child.stdin.as_mut().unwrap(), r#"{{"c":"quit"}}"#).unwrap();
    assert!(wait(&mut backend.child, Duration::from_secs(5)).is_some_and(|status| status.success()));
}
