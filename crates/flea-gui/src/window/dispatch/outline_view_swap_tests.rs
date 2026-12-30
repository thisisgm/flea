//! A view switch while a folder is on its way: each swap takes one pair, so the mode follows the landing.
use super::*;
use crate::window::startup::View;

const LIST: &str = r#"{"c":"outline","enabled":true,"#;
const GRID: &str = r#"{"c":"outline","enabled":false,"#;

/// Every key that lists a folder again when it changes, at its default, so saving the view adds no list of its own.
const SETTLED: &str = r#""keys":"default","view":"list","hidden":false,"foldersFirst":true,"hiddenLast":false,"groupByKind":false,"rememberSort":true,"sort":{"key":"name","reverse":false},"folderSorts":{}"#;

/// The backend's side of the pipe: one folder A at "/", and a listing for every list and outline line.
#[derive(Default)]
struct Served {
    base: String,
    listing: usize,
    open: bool,
    flat: bool,
    paths: bool,
    /// A search session stands, and whether its results replaced the folder's rows.
    session: bool,
    walk: bool,
    /// Plain files after the folder's own rows, which make it longer than the first window.
    more: usize,
}

impl Served {
    /// Every answer to `lines` in order, as the backend writes it.
    fn answers(&mut self, lines: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for line in lines {
            let mut drew = None;
            let mut generation = None;
            match command(line).as_str() {
                "list" => {
                    self.base = flea::json::field_str(line, "path").unwrap();
                    self.paths = false;
                }
                "listpaths" => {
                    self.base = "/".into();
                    self.paths = true;
                }
                "outline" if line.contains(r#""settle":"#) => continue,
                "outline" if line.contains(r#""enabled":"#) => {
                    self.flat = line.starts_with(GRID);
                    // A history or a walk has no folder to list again, so the mode is only kept.
                    if self.paths || self.walk {
                        continue;
                    }
                }
                "outline" if line.contains(r#""defer":true"#) => {
                    self.open = line.contains(r#""open":true"#);
                    continue;
                }
                "outline" => {
                    self.open = line.contains(r#""open":true"#);
                    drew = self.open.then_some(self.listing + 1);
                }
                "searchopen" => {
                    self.session = true;
                    continue;
                }
                // No session, no answer: the strip that asked waits for good.
                "searchquery" if self.session => {
                    generation = flea::json::field_usize(line, "gen");
                }
                _ => continue,
            }
            // Every list ends the session, one that answers a mode or a mark among them.
            self.walk = generation.is_some();
            self.session = self.walk;
            self.listing += 1;
            let listing = self.listing;
            if drew.is_some() {
                out.push(format!(
                    r#"{{"t":"outlinedrew","listing":{listing},"drawn":[1],"left":[]}}"#
                ));
            }
            let mut rows = self.rows();
            let total = rows.len();
            rows.truncate(flea::json::field_usize(line, "first").unwrap_or(total));
            let (base, rows) = (&self.base, rows.join(","));
            let request = flea::json::field_usize(line, "pickerGen");
            let echo = |line: String| match (request, generation) {
                (Some(request), _) => numbered(&line, request),
                (_, Some(raw)) => format!(r#"{},"gen":{raw}}}"#, &line[..line.len() - 1]),
                _ => line,
            };
            out.push(echo(format!(
                r#"{{"t":"listed","n":{total},"path":"{base}"}}"#
            )));
            out.push(echo(format!(
                r#"{{"t":"rows","start":0,"listing":{listing},"rows":[{rows}]}}"#
            )));
            if generation.is_some() {
                out.push(echo(format!(
                    r#"{{"t":"searched","n":{total},"scanned":2,"ms":1,"cancelled":false,"walking":false}}"#
                )));
            }
        }
        out
    }

    fn rows(&self) -> Vec<String> {
        if self.walk {
            return vec![facts("A/inside.txt", false, "")];
        }
        if self.paths || self.base != "/" {
            return vec![facts("seen.txt", false, "")];
        }
        let mut rows = if self.flat || !self.open {
            vec![facts("A", true, "")]
        } else {
            vec![
                facts("A", true, r#","depth":0,"open":true"#),
                facts("A/inside.txt", false, r#","depth":1,"open":false"#),
            ]
        };
        rows.extend((0..self.more).map(|at| facts(&format!("z{at}.txt"), false, "")));
        rows
    }

    /// Answers `lines`, then whatever each landing asks for, and returns every line the pane sent after `lines`.
    fn serve(
        &mut self,
        shell: &Entity<Shell>,
        cx: &mut VisualTestContext,
        lines: &[String],
    ) -> Vec<String> {
        let mut answers = self.answers(lines);
        let mut later = Vec::new();
        while !answers.is_empty() {
            wire(shell, cx, &answers);
            let asked = sent();
            answers = self.answers(&asked);
            later.extend(asked);
        }
        later
    }

    fn visit(&mut self, shell: &Entity<Shell>, cx: &mut VisualTestContext, path: &str) {
        go(shell, cx, path);
        let lines = sent();
        self.serve(shell, cx, &lines);
        assert_eq!(at(shell, cx), (path.into(), self.listing, false));
    }

    fn press(&mut self, shell: &Entity<Shell>, cx: &mut VisualTestContext, chord: &str) {
        key(cx, chord);
        let lines = sent();
        self.serve(shell, cx, &lines);
        assert_eq!(at(shell, cx).1, self.listing, "{chord}: {lines:?}");
    }
}

/// The folder drawn, its listing, and whether another is on its way.
fn at(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, usize, bool) {
    shell.read_with(cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        (pane.path().into(), pane.held.listing, pane.busy())
    })
}

fn view(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> View {
    shell.read_with(cx, |shell, _| shell.view)
}

/// Every answer to `lines` in one batch, behind a loading mark whose minimum time holds the first pair back.
fn serve_behind_mark(
    served: &mut Served,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    lines: &[String],
) -> Vec<String> {
    let answers = served.answers(lines);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let pane = &mut shell.panes[0].as_mut().unwrap().pane;
            assert!(pane.busy());
            let now = pane.now();
            pane.swap.mark_shown(true, now);
            for line in &answers {
                shell.receive(0, Backend::test_wire_line(line), window, cx);
            }
            let pane = &shell.panes[0].as_ref().unwrap().pane;
            assert!(pane.busy() && pane.swap.has_ready(), "the mark holds it");
        })
    });
    wire(shell, cx, &[]);
    let mut later = sent();
    let more = served.serve(shell, cx, &later);
    later.extend(more);
    later
}

/// A opened at "/" and settled, then the setting off.
fn settled_then_off(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext, Served) {
    let (shell, mut cx) = open_root_with(cx, SETTLED, None);
    land(&shell, &mut cx, "/files", opened(), 1);
    sent();
    let mut served = Served {
        listing: 1,
        ..Served::default()
    };
    served.visit(&shell, &mut cx, "/");
    click_mark(&shell, &mut cx, 0);
    let lines = sent();
    let later = served.serve(&shell, &mut cx, &lines);
    assert_eq!(outlines(&later), [r#"{"c":"outline","settle":[1]}"#]);
    stands(&shell, &mut cx, &["A", "A/inside.txt"], &["A"]);
    set_in_place(&shell, &mut cx, false);
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "A settled: {lines:?}");
    (shell, cx, served)
}

/// The same, then Grid, then "/" asked for again from /files and still out.
fn root_out_in_grid(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext, Served) {
    let (shell, mut cx, mut served) = settled_then_off(cx);
    served.press(&shell, &mut cx, "ctrl-3");
    assert_eq!(view(&shell, &mut cx), View::Grid);
    stands(&shell, &mut cx, &["A"], &[]);
    served.visit(&shell, &mut cx, "/files");
    go(&shell, &mut cx, "/");
    (shell, cx, served)
}

#[gpui::test]
fn outline_list_chosen_while_the_root_is_out_lands_the_newest_listing(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = root_out_in_grid(cx);
    key(&mut cx, "ctrl-1");
    assert_eq!(view(&shell, &mut cx), View::List);
    let lines = sent();
    serve_behind_mark(&mut served, &shell, &mut cx, &lines);
    assert_eq!(at(&shell, &mut cx), ("/".into(), served.listing, false));
    stands(&shell, &mut cx, &["A", "A/inside.txt"], &["A"]);

    click_mark(&shell, &mut cx, 0);
    let lines = sent();
    let (line, _) = asked_once(&lines, "outline");
    let listing = format!(r#""listing":{}"#, served.listing);
    assert!(line.contains(r#""rows":[0],"open":false"#), "{line}");
    assert!(line.contains(&listing), "{line}");
    served.serve(&shell, &mut cx, &lines);
    stands(&shell, &mut cx, &["A"], &[]);
}

#[gpui::test]
fn outline_grid_chosen_while_the_root_is_out_ends_flat(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = settled_then_off(cx);
    served.visit(&shell, &mut cx, "/files");
    go(&shell, &mut cx, "/");
    key(&mut cx, "ctrl-3");
    assert_eq!(view(&shell, &mut cx), View::Grid);
    let lines = sent();
    let later = serve_behind_mark(&mut served, &shell, &mut cx, &lines);
    assert_eq!(at(&shell, &mut cx), ("/".into(), served.listing, false));
    stands(&shell, &mut cx, &["A"], &[]);
    assert!(asked_once(&later, "outline").0.starts_with(GRID));
}

#[gpui::test]
fn outline_a_view_chosen_and_left_before_the_landing_asks_for_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = root_out_in_grid(cx);
    key(&mut cx, "ctrl-1");
    key(&mut cx, "ctrl-3");
    assert_eq!(view(&shell, &mut cx), View::Grid);
    let lines = sent();
    asked_once(&lines, "list");
    let later = serve_behind_mark(&mut served, &shell, &mut cx, &lines);
    assert!(undo_then_list(&later).is_empty(), "{later:?}");
    assert_eq!(at(&shell, &mut cx), ("/".into(), served.listing, false));
    stands(&shell, &mut cx, &["A"], &[]);
}

#[gpui::test]
fn outline_a_view_chosen_before_another_folder_follows_that_folder(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = root_out_in_grid(cx);
    key(&mut cx, "ctrl-1");
    go(&shell, &mut cx, "/other");
    let lines = sent();
    assert!(outlines(&lines).is_empty(), "{lines:?}");
    let later = serve_behind_mark(&mut served, &shell, &mut cx, &lines);
    let asked = undo_then_list(&later);
    assert_eq!(asked.len(), 1, "{later:?}");
    assert!(asked[0].starts_with(LIST), "{later:?}");
    assert_eq!(
        at(&shell, &mut cx),
        ("/other".into(), served.listing, false)
    );

    go(&shell, &mut cx, "/");
    let lines = sent();
    asked_once(&lines, "list");
    let later = served.serve(&shell, &mut cx, &lines);
    assert!(undo_then_list(&later).is_empty(), "{later:?}");
    stands(&shell, &mut cx, &["A", "A/inside.txt"], &["A"]);
}

#[gpui::test]
fn outline_a_view_chosen_before_a_failed_listing_follows_the_next_one(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = root_out_in_grid(cx);
    key(&mut cx, "ctrl-1");
    let (_, request) = asked_once(&sent(), "list");
    let error = r#"{"t":"error","where":"scan","path":"/","msg":"Permission denied"}"#;
    wire(&shell, &mut cx, &[numbered(error, request)]);
    shell.read_with(&cx, |shell, _| {
        let pane = &shell.panes[0].as_ref().unwrap().pane;
        assert!(!pane.busy() && pane.state.kind == crate::pane::Kind::Locked);
    });
    let lines = sent();
    assert!(undo_then_list(&lines).is_empty(), "{lines:?}");

    go(&shell, &mut cx, "/");
    let lines = sent();
    asked_once(&lines, "list");
    let later = served.serve(&shell, &mut cx, &lines);
    assert!(asked_once(&later, "outline").0.starts_with(LIST));
    assert_eq!(at(&shell, &mut cx), ("/".into(), served.listing, false));
    stands(&shell, &mut cx, &["A", "A/inside.txt"], &["A"]);
}

// Recent is no folder: the backend keeps the mode and answers nothing, so nothing may wait for it.
#[gpui::test]
fn outline_a_view_chosen_in_recent_lists_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx, mut served) = root_out_in_grid(cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| shell.recent_open(0, Vec::new(), window, cx))
    });
    let lines = sent();
    served.serve(&shell, &mut cx, &lines);
    let landed = at(&shell, &mut cx);
    assert_eq!(landed, ("/".into(), served.listing, false));
    key(&mut cx, "ctrl-1");
    let lines = sent();
    let asked = undo_then_list(&lines);
    assert_eq!(asked.len(), 1, "{lines:?}");
    assert!(asked[0].starts_with(LIST), "{lines:?}");
    assert!(served.serve(&shell, &mut cx, &lines).is_empty());
    assert_eq!(at(&shell, &mut cx), landed);

    go(&shell, &mut cx, "/");
    let lines = sent();
    asked_once(&lines, "list");
    let later = served.serve(&shell, &mut cx, &lines);
    assert!(undo_then_list(&later).is_empty(), "{later:?}");
    stands(&shell, &mut cx, &["A", "A/inside.txt"], &["A"]);
}

#[path = "outline_view_real_tests.rs"]
mod real;
#[path = "outline_view_strip_tests.rs"]
mod strip;
