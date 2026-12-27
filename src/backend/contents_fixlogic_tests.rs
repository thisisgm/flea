// EY-484: contents results rank by distance from the searched folder, then by name, as CHANGES.md search-ranked says.
use super::Fixture;

#[test]
fn contentsreq_reports_oversized_match_and_keeps_unreadable_precedence() {
    use super::super::super::contents::{Ask, Done, Outcome, Snapshot};
    use super::Event;
    use flea::ui_logic_file_search::ContentsMatch;
    use std::time::Duration;

    for (partial, reason) in [(false, "path-length"), (true, "unreadable")] {
        let mut f = Fixture::new();
        f.st.contents.program = Some(f.root.join("missing-rg"));
        f.search(false, 1, 10);
        let Event::Contents(Done { ticket, .. }) =
            f.rx.recv_timeout(Duration::from_secs(5)).unwrap()
        else {
            panic!("expected contents completion");
        };
        let path = "a".repeat(usize::from(u16::MAX) + 1);
        let matches = [path, "kept.txt".into()]
            .into_iter()
            .enumerate()
            .map(|(row, path)| ContentsMatch {
                row,
                path_bytes: path.as_bytes().to_vec(),
                path,
                line_no: 1,
                line: "needle".into(),
                operable: true,
            })
            .collect();
        f.event(Event::Contents(Done {
            ticket,
            armed: None,
            result: Outcome::Ready(Snapshot {
                ask: Ask {
                    path: f.root.to_string_lossy().into_owned(),
                    query: "needle".into(),
                    hidden: false,
                    r#gen: 1,
                    count: 10,
                    picker_filter: None,
                },
                matches,
                rule_hidden: Default::default(),
                scanned: 2,
                dev: 0,
                root_inode: None,
                writable: true,
                ms: 0.,
                partial,
            }),
        }));
        let out = f.text();
        let searched = out
            .lines()
            .find(|line| line.contains(r#""t":"searched""#))
            .unwrap();
        assert!(searched.contains(r#""n":1"#), "{searched}");
        assert!(
            searched.contains(&format!(r#""partial":true,"partial_reason":"{reason}""#)),
            "{searched}"
        );
        assert_eq!(f.st.listing.name(0), "kept.txt");
        assert_eq!(f.st.contents.held.as_ref().unwrap().matches[0].row, 0);
    }
}

#[test]
fn fixlogic_ey484_the_searched_folders_own_hit_leads_then_nearer_then_by_name() {
    use std::os::unix::fs::PermissionsExt;

    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let mut f = Fixture::new();
    for folder in ["Code", "Docs", "Media", "Code/deep"] {
        std::fs::create_dir_all(f.root.join(folder)).unwrap();
    }
    for path in [
        "notes.txt",
        "Code/main.rs",
        "Docs/notes.txt",
        "Media/main.rs",
        "Code/deep/a.txt",
    ] {
        std::fs::write(f.root.join(path), "needle\n").unwrap();
    }
    f.search(false, 1, 10);
    f.finish();
    let order: Vec<String> = (0..f.st.listing.len())
        .map(|row| f.st.listing.name(row).to_owned())
        .collect();
    assert_eq!(
        order,
        [
            "notes.txt",
            "Code/main.rs",
            "Media/main.rs",
            "Docs/notes.txt",
            "Code/deep/a.txt"
        ]
    );

    let expected = f.st.contents.held.as_ref().unwrap().matches.clone();
    let tool = f.root.join(".rg-with-thread-count");
    for (r#gen, threads) in [(2, 1), (3, 4)] {
        // Replace only the worker's thread flag before running real rg in the jail.
        let script = format!(
            r#"#!/bin/sh
for arg do
    shift
    case "$arg" in --threads=*) arg=--threads={threads} ;; esac
    set -- "$@" "$arg"
done
exec rg "$@"
"#
        );
        std::fs::write(&tool, script).unwrap();
        std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
        f.st.contents.program = Some(tool.clone());
        f.out.clear();
        f.search(false, r#gen, 10);
        f.finish();
        assert_eq!(f.st.contents.held.as_ref().unwrap().matches, expected);
    }
}
