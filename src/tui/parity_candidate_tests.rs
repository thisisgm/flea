use super::{
    listing_checks::{listing_action, press},
    resolved_preset, sequence, Key, Map,
};
use crate::{
    jsondoc,
    tui::{
        action_key_tests::{drain, listing},
        cwd,
        graphics::Protocol,
        media::Player,
        model::{Model, Tab},
        pdf::Pdf,
        render::{
            menu_layout::{self, Sub},
            menu_run,
        },
        wire::{self, text},
    },
};
use std::path::{Path, PathBuf};

fn answer(m: &mut Model, w: &mut wire::Wire, line: &str) {
    m.receive(
        jsondoc::parse(&line.replace("ID", &m.action_id.to_string())).unwrap(),
        w,
    )
    .unwrap();
}
fn registry(m: &mut Model, w: &mut wire::Wire) {
    answer(
        m,
        w,
        r#"{"t":"menuaction","op":"snapshot","id":ID,"ok":true}"#,
    );
    answer(
        m,
        w,
        r#"{"t":"menuaction","op":"applications","id":ID,"ok":true,"applications":[{"id":"first.desktop","label":"First","default":true},{"id":"second.desktop","label":"Second"}]}"#,
    );
    drain(w);
}
pub(super) fn open_with(keys: &[Key], action: &str, from_listing: bool, map: &Map) {
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, "yazi");
    m.cursor = 1;
    if from_listing {
        press(&mut m, &keys[..1], map, &mut w);
        assert!(m.menu && !m.menu_ready);
        registry(&mut m, &mut w);
        press(&mut m, &keys[1..], map, &mut w);
    } else {
        menu_run::open(&mut m, &mut w).unwrap();
        registry(&mut m, &mut w);
        let rows = menu_layout::entries(&m, map);
        m.menu_cursor = rows
            .iter()
            .position(|row| row.as_ref().is_some_and(|row| row.id == "openwith"))
            .unwrap();
        press(&mut m, &[Key::named("Right", "")], map, &mut w);
        assert_eq!(m.menu_view.sub, Sub::OpenWith);
        if action == "cursorUp" {
            m.menu_cursor = 1;
        }
        press(&mut m, keys, map, &mut w);
    }
    let sent = drain(&mut w);
    match action {
        "openWith" => {
            let request = sent
                .iter()
                .find(|v| text(v, "op") == "openWith")
                .expect("no application launch request");
            assert_eq!(text(request, "application"), "first.desktop");
            assert_eq!(wire::count(request, "id"), m.action_id);
        }
        "cursorUp" => assert_eq!(m.menu_cursor, 0),
        "cursorDown" => assert_eq!(m.menu_cursor, 1),
        "close" => assert_eq!(m.menu_view.sub, Sub::Root),
        "ignored" => {
            assert_eq!(m.menu_view.sub, Sub::OpenWith);
            assert_eq!(m.menu_cursor, 0);
        }
        other => panic!("no Open With assertion for {other}"),
    }
    assert_eq!((m.path, m.cursor), (PathBuf::from("/listing"), 1));
    assert!(m.selected.is_empty() && m.clipboard.is_empty() && m.edit_file.is_none());
    assert!(m.launches.is_empty());
    if action != "openWith" {
        assert!(sent.is_empty());
    }
    wire::finish(w, reader);
}

fn preview_model(w: &mut wire::Wire, preset: &str, context: &str) -> Model {
    let mut m = listing(w, preset);
    m.preview_focus = true;
    if context == "pdf" || context == "office" {
        let mut pdf = Pdf::new(
            "/nonexistent/flea-parity.pdf".into(),
            Protocol::None,
            40,
            20,
            (0, 0),
            "#000000",
            false,
        );
        pdf.source = "/nonexistent/document.docx".into();
        pdf.pages = 3;
        m.pdf = Some(pdf);
    }
    if context == "media" {
        m.player = Some(Player::resting(
            Path::new("/nonexistent/flea-parity.mp4"),
            Protocol::None,
            false,
            (0, 0, 40, 20),
            (130, 31),
            (0, 0),
        ));
    }
    m
}
pub(super) fn appendix(row: &[&str], map: &Map) {
    let presets: &[&str] = if row[9] == "all five" {
        &["default", "vim", "mac", "windows", "yazi"]
    } else {
        &[row[9]]
    };
    for preset in presets {
        let keys = sequence(row[4]);
        match row[3] {
            "listing" => {
                if row[5] != "reserved" {
                    assert_eq!(
                        resolved_preset(map, &keys, preset, "listing"),
                        row[5],
                        "{} {preset}",
                        row[8]
                    );
                }
                if row[5] == "reserved" {
                    assert!(map.action(&keys[0], preset).is_empty());
                }
                listing_action(&keys, row[5], preset, map);
                if row[8] == "tab-number" {
                    tab_digits(preset, map);
                }
            }
            "preview" | "pdf" | "media" => {
                assert_eq!(resolved_preset(map, &keys, preset, row[3]), row[5]);
                let (mut w, reader) = wire::echo_wire();
                let mut m = preview_model(&mut w, preset, row[3]);
                for path in ["/second", "/third"] {
                    m.tabs.push(Tab {
                        path: path.into(),
                        cursor: 0,
                        back: Vec::new(),
                        forward: Vec::new(),
                    });
                }
                press(&mut m, &keys, map, &mut w);
                match row[5] {
                    "focusPreview" => assert!(!m.preview_focus),
                    "focusNext" if row[3] == "pdf" => {
                        assert_eq!(m.pdf.as_ref().unwrap().control, 1)
                    }
                    "focusNext" if row[3] == "media" => {
                        assert_eq!(m.player.as_ref().unwrap().control, 1)
                    }
                    "focusNext" => assert!(m.preview_focus),
                    "tabNext" | "tabPrevious" => {
                        let (tab, path) = if row[5] == "tabNext" {
                            (1, "/second")
                        } else {
                            (2, "/third")
                        };
                        assert_eq!(m.tab, tab, "{} {preset}", row[8]);
                        assert_eq!(m.pending.as_deref(), Some(Path::new(path)));
                    }
                    other => panic!("unverified preview action {other}"),
                }
                assert_eq!(m.cursor, 0);
                assert!(
                    m.selected.is_empty()
                        && m.clipboard.is_empty()
                        && m.launches.is_empty()
                        && m.edit_file.is_none()
                );
                assert!(drain(&mut w)
                    .iter()
                    .all(|v| matches!(text(v, "c"), "list" | "modelcancel")));
                wire::finish(w, reader);
            }
            "model3d" => {
                assert_eq!(row[5], "preview-3d", "unverified 3D action {}", row[8]);
                let (mut w, reader) = wire::echo_wire();
                let mut m = listing(&mut w, preset);
                m.rows.get_mut(&0).unwrap().name = "part.obj".into();
                m.rows.get_mut(&0).unwrap().directory = false;
                m.rows.get_mut(&0).unwrap().kind = "OBJ 3D model".into();
                m.quicklook = true;
                press(&mut m, &keys, map, &mut w);
                assert_eq!(m.model3d.controls.orbit, 1);
                assert_eq!(m.cursor, 0);
                assert!(drain(&mut w).is_empty());
                wire::finish(w, reader);
            }
            "office" => {
                assert_eq!(
                    row[5], "preview-office",
                    "unverified Office action {}",
                    row[8]
                );
                let (mut w, reader) = wire::echo_wire();
                let mut m = preview_model(&mut w, preset, "office");
                press(&mut m, &keys, map, &mut w);
                assert_eq!(m.pdf.as_ref().unwrap().page, 2);
                assert_eq!(
                    m.pdf.as_ref().unwrap().source,
                    PathBuf::from("/nonexistent/document.docx")
                );
                assert_eq!(m.cursor, 0);
                assert!(drain(&mut w).is_empty());
                wire::finish(w, reader);
            }
            "startup/exit" => {
                assert_eq!(row[4], "[]", "{} is a startup option, not a key", row[8]);
                routes::options(row[5], preset, map);
            }
            other => panic!("unverified appendix context {other}"),
        }
    }
}
// Every digit selects its own tab, and each digit past the last open tab switches nothing and lists nothing.
fn tab_digits(preset: &str, map: &Map) {
    for digit in 1..=9 {
        listing_action(
            &[super::key(&digit.to_string())],
            &format!("tab{digit}"),
            preset,
            map,
        );
    }
    let (mut w, reader) = wire::echo_wire();
    let mut m = listing(&mut w, preset);
    m.tabs.push(Tab {
        path: "/second".into(),
        cursor: 0,
        back: Vec::new(),
        forward: Vec::new(),
    });
    for digit in m.tabs.len() + 1..=9 {
        press(&mut m, &[super::key(&digit.to_string())], map, &mut w);
        assert_eq!(
            (m.tab, m.tabs.len(), m.path.clone()),
            (0, 2, PathBuf::from("/listing")),
            "{preset}: digit {digit} past the last tab switched"
        );
        assert!(
            m.error.is_empty() && m.pending.is_none(),
            "{preset}: digit {digit}: {}",
            m.error
        );
    }
    assert!(
        drain(&mut w).is_empty(),
        "{preset}: a digit past the last tab listed"
    );
    wire::finish(w, reader);
}
// A mktemp -d root under the temp dir with a marker file, removed on drop even when an assertion panics.
struct Sandbox(PathBuf);
impl Sandbox {
    fn new() -> Sandbox {
        let parent = std::env::temp_dir();
        let made = std::process::Command::new("mktemp")
            .arg("-d")
            .arg(parent.join("flea-tui15.XXXXXXXX"))
            .output()
            .unwrap();
        assert!(made.status.success());
        let root = PathBuf::from(String::from_utf8(made.stdout).unwrap().trim());
        assert!(root.is_absolute() && root.parent() == Some(parent.as_path()));
        std::fs::write(
            root.join(".flea-test-sandbox"),
            "owned TUI15 parity proof\n",
        )
        .unwrap();
        Sandbox(root)
    }
}
impl Drop for Sandbox {
    fn drop(&mut self) {
        let root = &self.0;
        if root.is_absolute()
            && !root.as_os_str().is_empty()
            && root.parent() == Some(std::env::temp_dir().as_path())
            && root.join(".flea-test-sandbox").is_file()
        {
            let _ = std::fs::remove_dir_all(root);
        }
    }
}
#[test]
fn tui_parity_sandbox_is_removed_when_a_check_panics() {
    let payload = std::panic::catch_unwind(|| {
        let sandbox = Sandbox::new();
        std::panic::panic_any(sandbox.0.clone());
    })
    .unwrap_err();
    let root = payload.downcast::<PathBuf>().unwrap();
    assert!(
        root.parent() == Some(std::env::temp_dir().as_path()) && !root.exists(),
        "{}",
        root.display()
    );
}
#[path = "parity_candidate_routes_tests.rs"]
mod routes;
