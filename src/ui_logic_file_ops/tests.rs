// Ported oracle checks; each carries the oracle file and line it answers, so the row ledger can name it.
mod arm;
mod boards;
mod card;
mod collide;
mod collide_done;
mod collide_more;
mod confirm;
mod extract_job;
mod heads;
mod jobs;
mod jobs_retry;
mod lines;
mod lines_claim;
mod lines_more;
mod lines_sample;
mod transfer;
mod transfer_held;
mod trash;
mod units;

#[test]
fn perf_list_grid_file_ops_ignores_non_operation_frames() {
    use super::{parse, wire::fast_ignore, Event};

    for line in [
        r#"{"t":"thumbed","id":7}"#,
        r#"{"t":"thumbed"}"#,
        r#"{"t":"fsinfo","id":7}"#,
        r#"{"t":"fsinfo"}"#,
        r#"{"t":"thumbed","#,
    ] {
        assert!(fast_ignore(line), "{line}");
        assert!(parse(line).is_none(), "{line}");
    }
    for line in [r#"{"t":"thumbed_extra","id":7}"#, r#"{"t":"fsinfo_extra"}"#] {
        assert!(!fast_ignore(line), "{line}");
        assert!(parse(line).is_none(), "{line}");
    }
    for kind in [
        "collisions",
        "mergecollisions",
        "fatnames",
        "transferstarted",
        "extractstarted",
        "transferprogress",
        "transferitem",
        "transferdone",
        "trashed",
        "trashstarted",
        "trashdeletestarted",
        "jobs",
        "job",
        "joberror",
        "undone",
        "redone",
        "trashbrowse",
        "menuaction",
    ] {
        let line = format!(r#"{{"t":"{kind}"}}"#);
        assert!(!fast_ignore(&line), "{line}");
    }
    assert!(matches!(
        parse(r#"{"t":"transferstarted","id":7,"n":2}"#),
        Some(Event::TransferStarted {
            id: 7,
            n: 2,
            moving: false,
            extract: false
        })
    ));
    assert!(matches!(
        parse(r#"{"t":"undone","ok":true,"op":"thumbed"}"#),
        Some(Event::Undone { op, ok: true }) if op == "thumbed"
    ));
    assert!(matches!(
        parse(r#"{"t":"redone","ok":true,"op":"link","note":"kept"}"#),
        Some(Event::Redone { ok: true, note, .. }) if note == "kept"
    ));
}
