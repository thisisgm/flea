use super::super::errors;
use super::*;

#[test]
fn a_refused_undo_says_what_is_back_and_whether_it_can_be_retried() {
    let en = crate::ui_logic_status_feedback::tests::english();
    let cause = errors::sentence("rename", "already exists", "20").render(&en);
    for (retry, completed, ending) in [
        (true, 1_019, " Restored 1,019 of 1,040 items · Undo can be tried again."),
        (false, 1_019, " Restored 1,019 of 1,040 items"),
        (true, 0, " Undo can be tried again."),
        (false, 0, ""),
    ] {
        let progress = UndoProgress { retry, completed, total: 1_040 };
        assert_eq!(append(cause.clone(), progress, &en), format!("{cause}{ending}"));
    }
}

#[test]
fn a_filename_cannot_impersonate_undo_progress() {
    let en = crate::ui_logic_status_feedback::tests::english();
    let name = "x; restored 1 of 2 items; Undo can be tried again";
    let line = format!(
        r#"{{"t":"error","where":"move","path":"/files/{name}","msg":"could not verify {name}"}}"#
    );
    let crate::protocol::Reply::Error { message, .. } = crate::protocol::parse_reply(&line).unwrap() else {
        panic!("expected error");
    };
    assert_eq!(super::super::errors::clause(&message, &en), message);
}
