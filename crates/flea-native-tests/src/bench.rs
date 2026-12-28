//! Times one `flea --backend` against another over the wire, as the window drives it.
//! `flea-native-bench <scratch folder> <flea> [<flea> ...]` makes its own files under the scratch folder
//! and removes them again.
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::{Duration, Instant};

const ROUNDS: usize = 9;
const FLAT: usize = 20_000;
const DIRS: usize = 400;
const EACH: usize = 25;
const LARGE: usize = 1 << 30;

struct Backend {
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    /// Transfers that have ended so far.
    ended: usize,
}

impl Backend {
    fn start(program: &Path) -> Self {
        let mut child = Command::new(program)
            .arg("--backend")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("the backend starts");
        let (input, output) = (
            child.stdin.take().unwrap(),
            BufReader::new(child.stdout.take().unwrap()),
        );
        Self {
            child,
            input,
            output,
            ended: 0,
        }
    }

    fn send(&mut self, line: &str) {
        self.input
            .write_all(format!("{line}\n").as_bytes())
            .unwrap();
        self.input.flush().unwrap();
    }

    /// Reads until a line of this type, and answers it.
    fn until(&mut self, kind: &str) -> String {
        let wanted = format!(r#"{{"t":"{kind}""#);
        loop {
            let mut line = String::new();
            assert!(
                self.output.read_line(&mut line).unwrap() > 0,
                "the backend ended before {kind}"
            );
            self.ended += usize::from(line.starts_with(r#"{"t":"transferdone""#));
            if line.starts_with(&wanted) {
                return line;
            }
        }
    }

    fn time(&mut self, line: &str, reply: &str) -> Duration {
        let started = Instant::now();
        self.send(line);
        self.until(reply);
        started.elapsed()
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.input.write_all(b"{\"c\":\"quit\"}\n");
        let _ = self.child.wait();
    }
}

fn wire(path: &Path) -> String {
    flea::bytename::path_text(path).into_owned()
}

fn median(mut times: Vec<Duration>) -> f64 {
    times.sort();
    times[times.len() / 2].as_secs_f64() * 1000.0
}

fn rounds(mut one: impl FnMut() -> Duration) -> f64 {
    one();
    median((0..ROUNDS).map(|_| one()).collect())
}

fn fill(root: &Path) {
    let flat = root.join("flat");
    std::fs::create_dir_all(&flat).unwrap();
    for at in 0..FLAT {
        std::fs::write(
            flat.join(format!(
                "File {:05} report.{}",
                at * 7919 % FLAT,
                ["txt", "png", "rs"][at % 3]
            )),
            "",
        )
        .unwrap();
    }
    for dir in 0..DIRS {
        let dir = root
            .join("tree/inner")
            .join(format!("g{}", dir % 20))
            .join(format!("d{dir}"));
        std::fs::create_dir_all(&dir).unwrap();
        for at in 0..EACH {
            std::fs::write(dir.join(format!("f{at}.txt")), vec![b'x'; 4096]).unwrap();
        }
    }
    std::fs::create_dir_all(root.join("out")).unwrap();
    std::fs::write(root.join("large.bin"), vec![7u8; LARGE]).unwrap();
}

fn measure(program: &Path, root: &Path) {
    println!("== {}", program.display());
    let mut backend = Backend::start(program);
    let (flat, tree, out) = (
        wire(&root.join("flat")),
        wire(&root.join("tree")),
        wire(&root.join("out")),
    );
    let list = |dir: &str| format!(r#"{{"c":"list","path":"{dir}","first":120}}"#);
    let show = |name: &str, ms: f64| println!("{name:<44} {ms:>10.3} ms");

    show(
        "list 20,000 files",
        rounds(|| backend.time(&list(&flat), "rows")),
    );
    show(
        "sort by size",
        rounds(|| {
            backend.time(r#"{"c":"sort","by":"size"}"#, "rows");
            backend.time(r#"{"c":"sort","by":"name"}"#, "rows")
        }),
    );
    show(
        "scroll one window",
        rounds(|| backend.time(r#"{"c":"window","start":9000,"count":350}"#, "rows")),
    );
    // Another folder in between, so no backend answers from what it already measured.
    let mut fresh = 0;
    show(
        "folder size, 10,000 files",
        rounds(|| {
            fresh += 1;
            let moved = root.join(format!("tree{fresh}"));
            std::fs::rename(root.join("tree"), &moved).unwrap();
            std::fs::create_dir(root.join("holder")).unwrap();
            std::fs::rename(&moved, root.join("holder").join(format!("t{fresh}"))).unwrap();
            backend.time(&list(&wire(&root.join("holder"))), "rows");
            let took = backend.time(r#"{"c":"dirsize","rows":[0]}"#, "dirsized");
            backend.time(&list(&out), "rows");
            std::fs::rename(
                root.join("holder").join(format!("t{fresh}")),
                root.join("tree"),
            )
            .unwrap();
            std::fs::remove_dir(root.join("holder")).unwrap();
            took
        }),
    );
    show(
        "search 10,000 files, cold",
        rounds(|| {
            backend.time(
                &format!(r#"{{"c":"search","path":"{tree}","query":"f24"}}"#),
                "searched",
            )
        }),
    );

    let copy = |name: &str| {
        format!(
            r#"{{"c":"transfer","op":"copy","paths":["{}"],"dest":"{out}"}}"#,
            wire(&root.join(name))
        )
    };
    let clean = |name: &str| {
        let made = root.join("out").join(name);
        let _ = if made.is_dir() {
            std::fs::remove_dir_all(made)
        } else {
            std::fs::remove_file(made)
        };
    };
    let few = |backend: &mut Backend, name: &str, times: usize| {
        median(
            (0..times)
                .map(|_| {
                    backend.time(&list(&flat), "rows");
                    let took = backend.time(&copy(name), "transferdone");
                    clean(name);
                    took
                })
                .collect(),
        )
    };
    show("copy 10,000 small files", few(&mut backend, "tree", 3));
    show("copy one 1 GiB file", few(&mut backend, "large.bin", 3));

    // What the window feels: a listing asked for while a copy runs.
    let blocked = median(
        (0..3)
            .map(|_| {
                backend.time(&list(&flat), "rows");
                let before = backend.ended;
                backend.send(&copy("tree"));
                backend.until("transferstarted");
                let took = backend.time(&list(&flat), "rows");
                if backend.ended == before {
                    backend.until("transferdone");
                }
                clean("tree");
                took
            })
            .collect(),
    );
    show("list 20,000 files during a copy", blocked);
}

fn main() {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let scratch = args.next().expect("a scratch folder");
    let root = scratch.join(format!("flea-bench-{}", std::process::id()));
    fill(&root);
    let programs: Vec<PathBuf> = args.collect();
    // Forward, then back, so neither always runs on the warmer cache.
    for program in programs.iter().chain(programs.iter().rev()) {
        measure(program, &root);
    }
    std::fs::remove_dir_all(&root).expect("the bench removes its own files");
}
