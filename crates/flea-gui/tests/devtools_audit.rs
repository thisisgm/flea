//! Display-less frame and accessibility checks on the production window.
use flea::i18n::{I18n, Paths};
use flea_gui::{
    list::Typeface,
    palette::Theme,
    state::Shell,
    window::{
        locale::Snapshot,
        root::Root,
        startup::{Arguments, Launch, Settings},
    },
};
use gpui::{
    div, prelude::*, px, size, AnyWindowHandle, AppContext, Context, Entity, Keystroke, Render,
    Window, WindowAppearance,
};
use gpui_devtools::{
    inspect::Session,
    lint::{LintConfig, Rule, Suppression},
    CountingAlloc, FractionalTextSystem, FrameTape, HeadlessBackend, Host, HostOptions, LintScope,
};
use std::{
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

#[path = "../../../src/i18n/test_catalogs.rs"]
mod test_catalogs;

#[global_allocator]
static ALLOCATOR: CountingAlloc = CountingAlloc::system();

const FIXTURE_FILE: &str = "audit.txt";
const CHILD: &str = "FLEA_DEVTOOLS_AUDIT_FIXTURE";
type TestResult<T = ()> = Result<T, Box<dyn Error>>;

#[path = "e2e_gui/child.rs"]
mod child;

#[test]
fn shell_frames_and_accessibility() -> TestResult {
    let fixture = Fixture::new()?;
    let executable = std::env::current_exe()?;
    let backend = executable
        .ancestors()
        .skip(1)
        .map(|dir| dir.join("flea"))
        .find(|path| path.is_file())
        .ok_or_else(|| {
            io::Error::other("build the flea backend with cargo build --locked -p flea")
        })?;
    child::run_child("isolated_shell_frames_and_accessibility", |command| {
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", fixture.0.join("files"))
            .env("XDG_CONFIG_HOME", fixture.0.join("config"))
            .env("XDG_CACHE_HOME", fixture.0.join("cache"))
            .env("XDG_DATA_HOME", fixture.0.join("data"))
            .env("XDG_STATE_HOME", fixture.0.join("state"))
            .env("XDG_RUNTIME_DIR", &fixture.0)
            .env("FLEA_BIN", backend)
            .env(CHILD, &fixture.0);
    })
    .map_err(io::Error::other)?;
    Ok(())
}

#[test]
#[ignore = "started by shell_frames_and_accessibility in an isolated process"]
fn isolated_shell_frames_and_accessibility() -> TestResult {
    let root = std::env::var_os(CHILD).expect("owned fixture");
    audit_shell_matrix(Path::new(&root))
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> TestResult<Self> {
        let output = Command::new("mktemp")
            .args(["-d", "flea-devtools.XXXXXXXX"])
            .current_dir(std::env::temp_dir().canonicalize()?)
            .output()?;
        assert!(output.status.success(), "mktemp: {}", output.status);
        let name = std::str::from_utf8(&output.stdout)?.trim_end();
        let root = std::env::temp_dir().join(name).canonicalize()?;
        fs::write(root.join(".flea-test-sandbox"), b"")?;
        let fixture = Self(root);
        fs::create_dir(fixture.0.join("files"))?;
        fs::write(fixture.0.join("files").join(FIXTURE_FILE), b"audit\n")?;
        Ok(fixture)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.0.is_absolute() && self.0.join(".flea-test-sandbox").is_file() {
            fs::remove_dir_all(&self.0).expect("remove the marked audit fixture");
        }
    }
}

fn host() -> Host {
    Host::new(HostOptions {
        text_system: Arc::new(FractionalTextSystem::new(7.375, 16.25)),
        assets: Arc::new(()),
        backend: HeadlessBackend::Noop,
    })
}

fn audit_shell_matrix(root: &Path) -> TestResult {
    assert!(std::env::var_os("DISPLAY").is_none());
    assert!(std::env::var_os("WAYLAND_DISPLAY").is_none());
    let fixture = flea::jsondoc::parse(include_str!("../../../tests/fixtures/theme-palettes.json"))
        .expect("stock palettes");
    let palettes = fixture.get("palettes").expect("stock palette map");
    for (name, appearance) in [
        ("tokyo-night", WindowAppearance::Dark),
        ("catppuccin-latte", WindowAppearance::Light),
    ] {
        let theme = Theme::from_text(
            palettes
                .get(name)
                .and_then(flea::jsondoc::Json::as_str)
                .expect(name),
        );
        let mut host = host();
        host.update(|cx| {
            cx.set_global(theme);
            cx.set_reduce_motion(true);
        })?;
        let (window, shell) = open_shell(&mut host, root)?;
        host.set_appearance(window, appearance)?;
        wait_for_listing(&mut host, window, &shell)?;
        for (width, height) in [(1080., 700.), (560., 720.)] {
            host.resize(window, size(px(width), px(height)))?;
            let case = format!("{name} {width}x{height}");
            audit_frame(&mut host, window, &case)?;
            for node in host.tree(window)?.nodes {
                if !node
                    .actions
                    .iter()
                    .any(|action| action == "Click" || action == "Focus")
                {
                    continue;
                }
                assert!(
                    node.bounds.is_some_and(|bounds| {
                        bounds.width > 0.
                            && bounds.height > 0.
                            && bounds.x >= 0.
                            && bounds.y >= 0.
                            && bounds.x + bounds.width <= width
                            && bounds.y + bounds.height <= height
                    }),
                    "{case}: interactive node outside the viewport: {node:?}"
                );
            }
        }
        record_shell_interaction(&mut host, window, &shell)?;
    }
    Ok(())
}

fn open_shell(host: &mut Host, root: &Path) -> TestResult<(AnyWindowHandle, Entity<Shell>)> {
    let home = root.join("files");
    let launch = Launch::resolve(
        Settings::from_json(flea::uistate::from_file(r#"{"view":"list"}"#)),
        Arguments::default(),
        home.to_str().unwrap(),
    );
    let locale = Snapshot {
        revision: 1,
        catalog: Arc::new(test_catalogs::english()),
    };
    let (_sender, events) = async_channel::bounded(1);
    let mut handle = None;
    let window = host.open(size(px(1080.), px(700.)), |window, cx| {
        window.set_rem_size(Typeface::omarchy_default().body);
        let shell = cx.new(|cx| Shell::new(launch, locale, events, window, cx));
        handle = Some(shell.clone());
        cx.new(|_| Root { shell })
    })?;
    Ok((window, handle.expect("opened shell entity")))
}

fn wait_for_listing(host: &mut Host, window: AnyWindowHandle, shell: &Entity<Shell>) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        host.settle()?;
        let painted = host
            .tree(window)?
            .nodes
            .iter()
            .any(|node| node.name.as_deref() == Some(FIXTURE_FILE));
        let settled = host.read(|cx| shell.read(cx).startup_settled(0, cx));
        if painted && settled {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other(
                "the Shell did not finish painting the fixture listing and filesystem facts",
            )
            .into());
        }
        thread::yield_now();
    }
}

fn audit_frame(host: &mut Host, window: AnyWindowHandle, case: &str) -> TestResult {
    let mut config = LintConfig::default();
    config.suppressions.push(Suppression {
        rule: Rule::SmallTarget,
        element_id: Some(r#"NamedInteger("breadcrumbs", 0)"#.into()),
        name: Some("~".into()),
        text: None,
        reason: "The existing home crumb uses the width of its single glyph".into(),
    });
    let frame = host.lint(window, &config, LintScope::Frame)?;
    let audit = Session::new(host).lint(config).call("a11y.audit", None)?;
    assert!(
        frame.passed && frame.findings.is_empty(),
        "{case}: {:#?}",
        frame.findings
    );
    assert!(
        frame.suppressed.len() <= 1
            && frame.suppressed.iter().all(|baseline| {
                baseline
                    .finding
                    .bounds
                    .is_some_and(|bounds| bounds.width >= 5.53125 && bounds.height >= 30.)
            }),
        "{case}: the home breadcrumb target shrank: {:#?}",
        frame.suppressed
    );
    assert_eq!(
        frame
            .skipped
            .iter()
            .map(|rule| rule.rule)
            .collect::<Vec<_>>(),
        [Rule::LowContrast],
        "{case}"
    );
    assert_eq!(frame.checked.len(), Rule::ALL.len() - 2, "{case}");
    let report = &audit["report"];
    assert_eq!(report["passed"].as_bool(), Some(true), "{case}: {audit}");
    assert_eq!(
        report["findings"].as_array().map(Vec::len),
        Some(0),
        "{case}: {audit}"
    );
    assert_eq!(
        report["checked"].as_array().map(Vec::len),
        Some(Rule::ACCESSIBILITY.len() - 1),
        "{case}: {audit}"
    );
    Ok(())
}

fn wait_for_path_queries(host: &mut Host, shell: &Entity<Shell>) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        host.settle()?;
        if host.read(|cx| shell.read(cx).path_queries_idle(0)) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other("address bar jump queries did not settle").into());
        }
        thread::yield_now();
    }
}

fn wait_for_startup_settled(host: &mut Host, shell: &Entity<Shell>) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        host.settle()?;
        if host.read(|cx| shell.read(cx).startup_settled(0, cx)) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(io::Error::other("startup services did not settle").into());
        }
        thread::yield_now();
    }
}

fn record_shell_interaction(
    host: &mut Host,
    window: AnyWindowHandle,
    shell: &Entity<Shell>,
) -> TestResult {
    wait_for_startup_settled(host, shell)?;
    host.set_inspected(false)?;
    let mut tape = FrameTape::with_capacity(3);
    let edit_path = Keystroke::parse("ctrl-l")?;
    host.record(window, &mut tape, |_, _| {})?;
    host.record(window, &mut tape, |window, cx| {
        window.dispatch_keystroke(edit_path, cx);
    })?;
    // Drain updates and backend jump replies scheduled by opening the address field.
    wait_for_path_queries(host, shell)?;
    host.record(window, &mut tape, |_, _| {})?;
    let [idle, dirty, settled] = tape.steps() else {
        panic!("expected three tape steps");
    };
    assert!(
        !idle.drew && dirty.drew && !settled.drew,
        "{:?}",
        tape.steps()
    );
    assert!(
        dirty.quads > 0 && dirty.sprites > 0 && dirty.allocs > 0,
        "{dirty:?}"
    );
    assert_eq!((idle.allocs, settled.allocs), (0, 0));
    // Verify a spurious dirty event injected after startup_settled is still detected by FrameTape.
    let mut probe = FrameTape::with_capacity(1);
    host.record(window, &mut probe, |_, cx| {
        shell.update(cx, |_, cx| cx.notify());
    })?;
    let [spurious] = probe.steps() else {
        panic!("expected one probe step");
    };
    assert!(
        spurious.drew,
        "injected spurious dirty after startup_settled must draw: {spurious:?}"
    );
    host.set_inspected(true)?;
    assert!(host
        .tree(window)?
        .nodes
        .iter()
        .any(|node| node.focused && node.role == "TextInput"));
    Ok(())
}

struct ClippedLabel(f32);

impl Render for ClippedLabel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(self.0)).h(px(32.)).overflow_hidden().child(
            div()
                .w(px(180.))
                .text_size(px(16.))
                .child("Clipped horizontal text"),
        )
    }
}

#[test]
fn frame_linter_rejects_clipped_text() -> TestResult {
    let mut host = host();
    for (width, clipped) in [(32., true), (180., false)] {
        let window = host.open(size(px(200.), px(80.)), |_, cx| {
            cx.new(|_| ClippedLabel(width))
        })?;
        let report = host.lint(window, &LintConfig::default(), LintScope::Frame)?;
        assert_eq!(report.passed, !clipped, "{:#?}", report.findings);
        assert_eq!(
            report.findings.iter().any(|finding| {
                finding.rule == Rule::ClipViolation
                    && finding.text.as_deref() == Some("Clipped horizontal text")
            }),
            clipped,
            "{:#?}",
            report.findings
        );
        host.close(window)?;
    }
    Ok(())
}
