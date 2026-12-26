//! Sidebar Places::write handles large favourite lists in process or via stdin and reports start errors.
use super::service::Places;
use flea::{
    i18n::{I18n, Paths},
    jsondoc::Json,
    ui_logic_rail_places::favourites::Operation,
    uistore::Store,
};
use gpui::{AppContext, TestAppContext};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::Arc,
};

struct Sandbox {
    root: PathBuf,
    readonly: Vec<PathBuf>,
}

impl Sandbox {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "flea-rail-many-{tag}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        fs::write(root.join(".flea-test-sandbox"), "favourites-many\n").unwrap();
        Self {
            root,
            readonly: Vec::new(),
        }
    }

    fn store(&self) -> Store {
        Store::at(&self.root.join("state"), &self.root.join("config"))
    }

    fn set_readonly(&mut self, dir: &Path) {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o500)).unwrap();
        self.readonly.push(dir.to_path_buf());
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        for dir in self.readonly.iter().rev() {
            let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
        }
        let parent = std::env::temp_dir().canonicalize().ok();
        if self.root.is_absolute()
            && self.root.join(".flea-test-sandbox").is_file()
            && self.root.parent().and_then(|p| p.canonicalize().ok()) == parent
        {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

fn english() -> I18n {
    I18n::load(Paths {
        omarchy: PathBuf::from("/nonexistent"),
        language_file: PathBuf::from("/nonexistent"),
        catalogs: vec![crate::test_catalogs::english_only()],
    })
}

fn records(n: usize) -> Vec<Json> {
    (0..n)
        .map(|i| {
            Json::Obj(vec![
                ("label".into(), Json::Str(format!("folder-{i:04}"))),
                (
                    "path".into(),
                    Json::Str(format!("/home/user/Documents/folder-{i:04}")),
                ),
            ])
        })
        .collect()
}

fn seed(store: &Store, list: Vec<Json>) {
    let patch = Json::Obj(vec![(
        "places".into(),
        Json::Obj(vec![("favourites".into(), Json::Arr(list))]),
    )]);
    store.update(&patch).unwrap();
}

#[gpui::test]
fn rail_places_edits_many_favourites_in_process_without_spawning(cx: &mut TestAppContext) {
    let sandbox = Sandbox::new("scales");
    let store = sandbox.store();
    let catalog = Arc::new(english());
    let places = cx.new(|_| {
        let mut p = Places::new(catalog, PathBuf::from("/nonexistent-must-not-spawn"));
        p.store = Some(store.clone());
        p
    });

    for n in [10, 1400, 1500, 2100, 10000] {
        seed(&store, records(n));
        let state = store.read();
        places.update(cx, |p, cx| p.adopt_state(&state, cx));

        places.update(cx, |p, cx| {
            p.write(
                &Operation::Add {
                    label: "Extra".into(),
                    path: "/home/user/Documents/extra".into(),
                },
                cx,
            )
        });
        cx.run_until_parked();
        places.read_with(cx, |p, _| {
            assert_eq!(p.said, None, "add failed at n={n}");
            assert_eq!(p.favourites.records.len(), n + 1);
        });

        places.update(cx, |p, cx| {
            p.write(&Operation::Move { index: 0, to: 1 }, cx)
        });
        cx.run_until_parked();
        places.read_with(cx, |p, _| {
            assert_eq!(p.said, None, "move failed at n={n}");
            assert_eq!(
                p.favourites.records[1].get("label").and_then(Json::as_str),
                Some("folder-0000")
            );
        });

        places.update(cx, |p, cx| {
            p.write(
                &Operation::Rename {
                    index: 1,
                    label: "Renamed".into(),
                },
                cx,
            )
        });
        cx.run_until_parked();
        places.read_with(cx, |p, _| {
            assert_eq!(p.said, None, "rename failed at n={n}");
            assert_eq!(
                p.favourites.records[1].get("label").and_then(Json::as_str),
                Some("Renamed")
            );
        });

        places.update(cx, |p, cx| p.write(&Operation::Remove { index: 1 }, cx));
        cx.run_until_parked();
        places.read_with(cx, |p, _| {
            assert_eq!(p.said, None, "remove failed at n={n}");
            assert_eq!(p.favourites.records.len(), n);
        });
    }
}

#[gpui::test]
fn rail_places_refuses_concurrent_edit_and_readonly_state(cx: &mut TestAppContext) {
    let mut sandbox = Sandbox::new("races");
    let store = sandbox.store();
    seed(&store, records(2100));
    let state = store.read();
    let catalog = Arc::new(english());

    let win_a = cx.new(|_| {
        let mut p = Places::new(Arc::clone(&catalog), PathBuf::from("/nonexistent-a"));
        p.store = Some(store.clone());
        p
    });
    let win_b = cx.new(|_| {
        let mut p = Places::new(Arc::clone(&catalog), PathBuf::from("/nonexistent-b"));
        p.store = Some(store.clone());
        p
    });
    win_a.update(cx, |p, cx| p.adopt_state(&state, cx));
    win_b.update(cx, |p, cx| p.adopt_state(&state, cx));

    win_a.update(cx, |p, cx| p.write(&Operation::Remove { index: 0 }, cx));
    cx.run_until_parked();
    win_a.read_with(cx, |p, _| {
        assert_eq!(p.said, None);
        assert_eq!(p.favourites.records.len(), 2099);
    });

    win_b.update(cx, |p, cx| {
        p.write(&Operation::Move { index: 0, to: 1 }, cx)
    });
    cx.run_until_parked();
    win_b.read_with(cx, |p, _| {
        let said = p.said.clone().unwrap_or_default();
        assert!(
            said.contains("Favorites changed in another window; try again."),
            "stale window must be refused, got {said:?}"
        );
        assert_eq!(p.favourites.records.len(), 2099);
    });

    sandbox.set_readonly(&sandbox.root.join("state/flea"));
    win_a.update(cx, |p, cx| p.write(&Operation::Remove { index: 0 }, cx));
    cx.run_until_parked();
    win_a.read_with(cx, |p, _| {
        let said = p.said.clone().unwrap_or_default();
        assert!(
            said.contains("Favorites could not be saved") && said.contains("PermissionDenied"),
            "read-only failure must say why, got {said:?}"
        );
        assert_eq!(p.favourites.records.len(), 2099);
    });
}

#[gpui::test]
fn rail_places_reports_binary_start_error_instead_of_dropping_it(cx: &mut TestAppContext) {
    let catalog = Arc::new(english());
    let missing = PathBuf::from("/nonexistent-flea-rail-start-check");
    let places = cx.new(|_| Places::new(catalog, missing));
    places.update(cx, |p, cx| {
        p.write(
            &Operation::Add {
                label: "Docs".into(),
                path: "/docs".into(),
            },
            cx,
        )
    });
    cx.run_until_parked();
    let said = places
        .read_with(cx, |p, _| p.said.clone())
        .unwrap_or_default();
    assert!(
        said.contains("could not start"),
        "start error must be reported, got {said:?}"
    );
}

#[gpui::test]
fn rail_places_subprocess_passes_large_list_on_stdin_not_argv(cx: &mut TestAppContext) {
    let sandbox = Sandbox::new("stdin");
    let script = sandbox.root.join("fake-flea");
    let got_bytes = sandbox.root.join("got-bytes");
    let body = format!(
        "#!/bin/sh\n[ \"$1\" = --favourites ] && [ \"$2\" = - ] || exit 9\nwc -c > '{}'\nprintf '%s' '{{\"places\":{{\"favourites\":[]}}}}'\n",
        got_bytes.display()
    );
    flea::executable_file::write(&script, body.as_bytes(), 0o700).unwrap();
    let catalog = Arc::new(english());
    let places = cx.new(|_| Places::new(catalog, script));
    places.update(cx, |p, _| p.favourites.records = records(2100));
    places.update(cx, |p, cx| p.write(&Operation::Remove { index: 0 }, cx));
    cx.run_until_parked();
    let said = places.read_with(cx, |p, _| p.said.clone());
    let bytes: usize = fs::read_to_string(&got_bytes)
        .unwrap_or_default()
        .trim()
        .parse()
        .unwrap_or(0);
    assert_eq!(said, None, "2,100-item remove must not fail with E2BIG");
    assert!(
        bytes > 131_072,
        "stdin payload must carry the >128 KiB operation, got {bytes}"
    );
}
