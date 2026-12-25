//! Favorites writes stay off argv, use the locked store in process, and report binary start errors.
use super::write;
use crate::window::settings::store::Update;
use flea::{jsondoc::Json, uistore::Store};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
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
            "flea-fav-many-{tag}-{}-{nanos}",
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

fn favs(doc: &Json) -> &[Json] {
    doc.get("places")
        .and_then(|p| p.get("favourites"))
        .and_then(Json::as_array)
        .unwrap_or(&[])
}

fn seed(store: &Store, list: Vec<Json>) {
    let patch = Json::Obj(vec![(
        "places".into(),
        Json::Obj(vec![("favourites".into(), Json::Arr(list))]),
    )]);
    store.update(&patch).unwrap();
}

fn op_remove(index: usize, expected: Vec<Json>) -> Json {
    Json::Obj(vec![
        ("op".into(), Json::Str("remove".into())),
        ("index".into(), Json::Num(index.to_string())),
        ("expected".into(), Json::Arr(expected)),
    ])
}

fn op_move(index: usize, to: usize, expected: Vec<Json>) -> Json {
    Json::Obj(vec![
        ("op".into(), Json::Str("move".into())),
        ("index".into(), Json::Num(index.to_string())),
        ("to".into(), Json::Num(to.to_string())),
        ("expected".into(), Json::Arr(expected)),
    ])
}

fn op_rename(index: usize, label: &str, expected: Vec<Json>) -> Json {
    Json::Obj(vec![
        ("op".into(), Json::Str("rename".into())),
        ("index".into(), Json::Num(index.to_string())),
        ("label".into(), Json::Str(label.into())),
        ("expected".into(), Json::Arr(expected)),
    ])
}

fn op_add(label: &str, path: &str) -> Json {
    Json::Obj(vec![
        ("op".into(), Json::Str("add".into())),
        (
            "record".into(),
            Json::Obj(vec![
                ("label".into(), Json::Str(label.into())),
                ("path".into(), Json::Str(path.into())),
            ]),
        ),
    ])
}

#[test]
fn settings_writer_edits_many_favourites_in_process_without_spawning() {
    let sandbox = Sandbox::new("scales");
    let store = sandbox.store();
    let missing_bin = sandbox.root.join("must-not-spawn-flea");
    let mut established = false;

    for n in [10, 1400, 1500, 2100, 10000] {
        seed(&store, records(n));

        let added = write(
            Some(&store),
            &missing_bin,
            store.file(),
            &mut established,
            1,
            Json::Obj(Vec::new()),
            Some(op_add("Extra", "/home/user/Documents/extra")),
        );
        let Update::Loaded {
            document, saved, ..
        } = added
        else {
            panic!("add failed at n={n}");
        };
        assert!(!saved);
        assert_eq!(favs(&document).len(), n + 1);

        let moved = write(
            Some(&store),
            &missing_bin,
            store.file(),
            &mut established,
            2,
            Json::Obj(Vec::new()),
            Some(op_move(0, 1, favs(&document).to_vec())),
        );
        let Update::Loaded { document, .. } = moved else {
            panic!("move failed at n={n}");
        };
        assert_eq!(
            favs(&document)[1].get("label").and_then(Json::as_str),
            Some("folder-0000")
        );

        let renamed = write(
            Some(&store),
            &missing_bin,
            store.file(),
            &mut established,
            3,
            Json::Obj(Vec::new()),
            Some(op_rename(1, "Renamed", favs(&document).to_vec())),
        );
        let Update::Loaded { document, .. } = renamed else {
            panic!("rename failed at n={n}");
        };
        assert_eq!(
            favs(&document)[1].get("label").and_then(Json::as_str),
            Some("Renamed")
        );

        let removed = write(
            Some(&store),
            &missing_bin,
            store.file(),
            &mut established,
            4,
            Json::Obj(Vec::new()),
            Some(op_remove(1, favs(&document).to_vec())),
        );
        let Update::Loaded { document, .. } = removed else {
            panic!("remove failed at n={n}");
        };
        assert_eq!(favs(&document).len(), n);
        assert_eq!(favs(&store.read()).len(), n);
    }
}

#[test]
fn settings_writer_refuses_stale_expected_and_readonly_state() {
    let mut sandbox = Sandbox::new("races");
    let store = sandbox.store();
    let missing_bin = sandbox.root.join("must-not-spawn-flea");
    let seen = records(2100);
    seed(&store, seen.clone());
    let mut established = true;

    let first = write(
        Some(&store),
        &missing_bin,
        store.file(),
        &mut established,
        1,
        Json::Obj(Vec::new()),
        Some(op_remove(0, seen.clone())),
    );
    assert!(matches!(first, Update::Loaded { .. }));

    let second = write(
        Some(&store),
        &missing_bin,
        store.file(),
        &mut established,
        2,
        Json::Obj(Vec::new()),
        Some(op_move(0, 1, seen)),
    );
    match second {
        Update::FavouriteFailed { detail, .. } => {
            assert_eq!(detail, "Favorites changed in another window; try again.");
        }
        _ => panic!("stale second window edit must be refused"),
    }
    assert_eq!(favs(&store.read()).len(), 2099);

    let after_first = favs(&store.read()).to_vec();
    sandbox.set_readonly(&sandbox.root.join("state/flea"));
    let ro = write(
        Some(&store),
        &missing_bin,
        store.file(),
        &mut established,
        3,
        Json::Obj(Vec::new()),
        Some(op_remove(0, after_first)),
    );
    match ro {
        Update::FavouriteFailed { detail, .. } => {
            assert!(!detail.is_empty(), "read-only failure must report detail");
        }
        _ => panic!("read-only state folder must fail"),
    }
    assert_eq!(favs(&store.read()).len(), 2099);
}

#[test]
fn settings_writer_reports_binary_start_error_and_pipes_large_ops() {
    let sandbox = Sandbox::new("start-err");
    let missing_bin = sandbox.root.join("no-such-flea");
    let mut established = false;
    let update = write(
        None,
        &missing_bin,
        &sandbox.root.join("ui.json"),
        &mut established,
        1,
        Json::Obj(Vec::new()),
        Some(op_add("Docs", "/docs")),
    );
    match update {
        Update::FavouriteFailed { detail, .. } => {
            assert!(
                detail.contains("could not start"),
                "start error must be reported, got {detail:?}"
            );
        }
        _ => panic!("missing binary must return FavouriteFailed"),
    }

    let script = sandbox.root.join("fake-flea");
    let got_bytes = sandbox.root.join("got-bytes");
    let body = format!(
        "#!/bin/sh\n[ \"$1\" = --favourites ] && [ \"$2\" = - ] || exit 9\nwc -c > '{}'\nprintf '%s' '{{\"places\":{{\"favourites\":[]}}}}'\n",
        got_bytes.display()
    );
    flea::executable_file::write(&script, body.as_bytes(), 0o700).unwrap();
    let large = write(
        None,
        &script,
        &sandbox.root.join("ui.json"),
        &mut established,
        2,
        Json::Obj(Vec::new()),
        Some(op_remove(0, records(1500))),
    );
    assert!(matches!(large, Update::Loaded { .. }));
    let bytes: usize = fs::read_to_string(&got_bytes)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(
        bytes > 131_072,
        "stdin payload must exceed 128 KiB, got {bytes}"
    );
}
