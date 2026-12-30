use super::*;

#[test]
fn landed_writes_map_to_their_touched_paths() {
    use crate::backend::opsreq::OpMsg;
    use crate::backend::undo::{Entry, Step};
    fn identity() -> crate::backend::undo::ItemIdentity {
        crate::backend::undo::ItemIdentity::from_parts(1, 2, 0o100000, 3, (4, 5), (6, 7), None)
    }
    let moved = OpMsg::TransferDone {
        id: 1,
        ok: 1,
        failed: 0,
        skipped: 0,
        cancelled: false,
        entry: Entry {
            op: "move".to_string(),
            steps: vec![Step::Moved {
                from: PathBuf::from("/scope/a.txt"),
                to: PathBuf::from("/scope/sub/b.txt"),
                before: identity(),
                after: identity(),
                rename_fat: false,
            }],
        },
        retry: Vec::new(),
        durable: false,
        note: String::new(),
        refused: Vec::new(),
    };
    let dirs = op_write_paths(&moved);
    assert_eq!(
        dirs,
        vec![
            PathBuf::from("/scope/a.txt"),
            PathBuf::from("/scope/sub/b.txt")
        ],
        "both touched paths patch"
    );
    let progress: OpMsg = OpMsg::SlotDone {
        line: String::new(),
    };
    assert!(
        op_write_paths(&progress).is_empty(),
        "a terminal line with no paths patches nothing"
    );
    let redone: OpMsg = OpMsg::RedoDone {
        journal: Box::new(crate::backend::undo::Journal::new()),
        result: Ok("rename".to_string()),
        touched: crate::backend::undo::Reached {
            dirs: vec![PathBuf::from("/scope/back.txt")],
            ..Default::default()
        },
    };
    assert_eq!(
        op_write_paths(&redone),
        vec![PathBuf::from("/scope/back.txt")],
        "a redo patches its snapshot"
    );
    let undone: OpMsg = OpMsg::UndoDone {
        id: 2,
        journal: Box::new(crate::backend::undo::Journal::new()),
        result: Ok("rename".to_string()),
        touched: crate::backend::undo::Reached {
            dirs: vec![PathBuf::from("/scope/old.txt")],
            tags: vec![PathBuf::from("/scope/tagged.txt")],
            ..Default::default()
        },
        invalidate_jobs: false,
    };
    assert_eq!(op_write_paths(&undone), vec![PathBuf::from("/scope/old.txt")]);
    assert_eq!(op_tag_paths(&undone), vec![PathBuf::from("/scope/tagged.txt")]);
}

#[test]
fn a_merge_a_paste_and_a_bulk_rename_patch_the_session_like_a_transfer() {
    use crate::backend::opsreq::OpMsg;
    use crate::backend::undo::{Entry, Step};
    let identity =
        || crate::backend::undo::ItemIdentity::from_parts(1, 2, 0o100000, 3, (4, 5), (6, 7), None);
    let moved = || Step::Moved {
        from: PathBuf::from("/scope/a.txt"),
        to: PathBuf::from("/scope/sub/b.txt"),
        before: identity(),
        after: identity(),
        rename_fat: false,
    };
    let both = vec![
        PathBuf::from("/scope/a.txt"),
        PathBuf::from("/scope/sub/b.txt"),
    ];
    let merged = OpMsg::MergeDone {
        id: 1,
        ok: 1,
        failed: 0,
        skipped: 0,
        cancelled: false,
        entry: Entry {
            op: "merge".to_string(),
            steps: vec![moved()],
        },
        retry: Vec::new(),
        durable: false,
        note: String::new(),
        merged: 1,
        kept_both: 0,
        into: "sub".to_string(),
        refused: Vec::new(),
    };
    assert_eq!(
        op_write_paths(&merged),
        both,
        "a merge patches the folders it moved and filled"
    );
    let pasted = OpMsg::Pasted {
        line: String::new(),
        entry: Some(Entry {
            op: "paste".to_string(),
            steps: vec![moved()],
        }),
    };
    assert_eq!(
        op_write_paths(&pasted),
        both,
        "a pasted image patches the folder it landed in"
    );
    assert!(
        op_write_paths(&OpMsg::Pasted {
            line: String::new(),
            entry: None
        })
        .is_empty(),
        "a refused paste patches nothing"
    );
    let renamed = OpMsg::BulkRenameDone {
        id: 2,
        result: Ok((vec![moved()], Ok((1, 0)))),
    };
    assert_eq!(
        op_write_paths(&renamed),
        both,
        "a late bulk rename patches what it renamed"
    );
    let partial = OpMsg::BulkRenameDone {
        id: 3,
        result: Ok((
            vec![moved()],
            Err(crate::error::FleaError {
                where_: "bulkrename".into(),
                path: String::new(),
                msg: "x".into(),
            }),
        )),
    };
    assert_eq!(
        op_write_paths(&partial),
        both,
        "a batch that failed part way patches what landed"
    );
}

#[test]
fn a_recovered_undo_patches_every_item_it_put_back() {
    use crate::backend::undo::leafclaim::recovery::Recovered;
    let restored = vec![PathBuf::from("/scope/a.txt"), PathBuf::from("/scope/sub/b.txt")];
    let found = Recovered { restored: restored.clone(), ..Default::default() };
    let said = found.report().unwrap();
    assert_eq!((said.path.as_str(), said.msg.as_str()), ("/scope/a.txt", "restored 2 items from interrupted copy undos"));
    let silent = crate::backend::iomount::not_responding("undo", std::path::Path::new("/scope"), std::path::Path::new("/net"));
    let both = Recovered { restored: restored.clone(), stopped: Some(silent), ..Default::default() };
    assert!(both.report().unwrap().msg.ends_with("undos; /net is not responding."), "one line says both");
    assert!(Recovered::default().report().is_none(), "nothing found lets the undo go on");
    // An item that went back after its undo had answered reaches the index the same way.
    for late in [false, true] {
        let msg = OpMsg::UndoRecovered { id: 1, token: None, found: Recovered { restored: restored.clone(), late, ..Default::default() } };
        assert_eq!(op_write_paths(&msg), restored);
    }
}
