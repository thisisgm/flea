// What a stopped remote Undo batch says about the items it cannot answer for.
use super::*;
use crate::backend::homerestore::RESTORE_TAKEN;
use crate::backend::testdir::TestDir;
use crate::backend::topdirtrash::test_set_mount_body;
use crate::backend::trash::trash_checked;

const LOST: &str = "The connection is gone";
const ENOTCONN: i32 = 107;

type Outcome = Result<(), RestoreError>;

fn plain() -> Outcome {
    Err(RESTORE_TAKEN.into())
}

fn unknown(msg: &str) -> Outcome {
    Err(RestoreError::unknown(msg))
}

fn said(outcomes: Vec<Outcome>, timed_out: bool, started: bool) -> String {
    let mut tally = Tally::default();
    for outcome in outcomes {
        tally.take(outcome);
    }
    tally.stopped_msg(0, 9, timed_out, started)
}

#[test]
fn a_stopped_batch_says_once_what_is_known() {
    let slow = RESTORE_TIMED_OUT;
    let four = |then: Vec<Outcome>| [vec![Ok(()); 4], then].concat();
    let rest = "whether the rest were restored is unknown";
    assert_eq!(
        said(vec![Ok(())], true, true),
        format!("{slow}; 1 item was restored, {rest}")
    );
    assert_eq!(
        said(four(vec![]), true, true),
        format!("{slow}; 4 items were restored, {rest}")
    );
    assert_eq!(
        said(four(vec![plain()]), true, true),
        format!("{RESTORE_TAKEN}; 4 items were restored, {rest}")
    );
    assert_eq!(
        said(four(vec![plain(), plain()]), false, true),
        format!("{RESTORE_TAKEN}; 4 items were restored, 5 left in the Trash")
    );
    let none = "whether any item was restored is unknown";
    assert_eq!(said(vec![], true, true), format!("{slow}; {none}"));
    assert_eq!(
        said(vec![plain()], true, true),
        format!("{RESTORE_TAKEN}; {none}")
    );
    assert_eq!(said(vec![], true, false), slow);
    assert_eq!(said(vec![plain()], false, true), RESTORE_TAKEN);
}

#[test]
fn an_unknown_item_is_named_once_whichever_error_came_first() {
    for reason in [LOST, RESTORE_TIMED_OUT] {
        for (first, one, two) in [
            (RESTORE_TAKEN, plain(), unknown(reason)),
            (reason, unknown(reason), plain()),
            (reason, unknown(reason), unknown(LOST)),
        ] {
            let none = said(vec![one.clone(), two.clone()], false, true);
            assert_eq!(
                none,
                format!("{first}; whether any item was restored is unknown")
            );
            let some = said(vec![Ok(()), one, Ok(()), two, Ok(())], false, true);
            assert_eq!(
                some,
                format!(
                    "{first}; 3 items were restored, whether the rest were restored is unknown"
                )
            );
            for text in [none, some] {
                assert_eq!(text.matches("unknown").count(), 1, "{text}");
                assert!(!text.contains("left in the Trash"), "{text}");
            }
        }
    }
}

struct Lost(Vec<PathBuf>);
impl Drop for Lost {
    fn drop(&mut self) {
        test_set_mount_body(None);
        for path in &self.0 {
            locations::test_fail_at(path, None);
        }
    }
}

// The server takes the Trash name away and the reply is lost, so the item is back although its restore failed.
#[test]
fn a_reply_lost_after_the_item_is_back_never_counts_it_as_in_the_trash() {
    for prior in [0, 2] {
        let d = TestDir::new("remote-undo-lost-reply");
        // Mounts are undone in name order, so all of `a` is back before `b` starts.
        let body = ["a", "b"].map(|top| {
            let at = d.dir(top);
            format!("51 22 0:92 / {} rw - nfs4 srv:/x rw\n", at.display())
        });
        let make = |top: &str, count: usize| -> Vec<PathBuf> {
            (0..count)
                .map(|i| d.file(&format!("{top}/f{i}.txt"), "kept"))
                .collect()
        };
        let (settled, lost) = (make("a", prior), make("b", 2));
        let _clean = Lost(lost.clone());
        test_set_mount_body(Some(body.concat()));
        let all = [settled.clone(), lost.clone()].concat();
        let (ok, failed, _) = trash_checked(&all, None).unwrap();
        assert_eq!((ok.len(), failed), (prior + 2, 0));
        for path in &lost {
            locations::test_fail_at(path, Some(ENOTCONN));
        }
        let steps: Vec<Step> = ok.into_iter().map(Step::Trashed).collect();
        let msg = try_restore_remote_batch(&steps).unwrap().unwrap_err().msg;
        assert!(settled.iter().all(|file| file.is_file()));
        assert!(lost.iter().any(|file| file.is_file()), "one is back");
        let reason = transport_message(&std::io::Error::from_raw_os_error(ENOTCONN), false);
        let known = if prior == 0 {
            "whether any item was restored is unknown"
        } else {
            "2 items were restored, whether the rest were restored is unknown"
        };
        assert_eq!(msg, format!("{reason}; {known}"));
    }
}
