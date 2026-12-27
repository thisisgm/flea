use super::tests::{DEADLINE, fixture, names, opened, tagged};
use crate::backend::searchwalkhold::wait_landed;

#[test]
fn round5_added_tags_landing_before_the_next_query_is_consumed_once() {
    let dir = fixture("tags-patch-worker-first");
    let (mut session, events) = opened(&dir);
    tagged(&mut session, &events, 1, "tag:Red");

    let path = dir.file("red-new.txt", "");
    crate::backend::tags::write_names(&path, &["Red".to_string()]).expect("tagged");
    assert!(session.patch_after_write(&path));
    wait_landed(&events, DEADLINE);

    let answer = session.query(2, "tag:Red", 50).expect("new generation");
    assert!(!answer.walking && answer.total == 4, "worker finished before the query");
    assert!(session.poll_walked(), "the loop consumes the rewrite landing");
    let landed = session.re_answer_standing().expect("one standing query re-run");
    assert!(!landed.walking);
    assert_eq!(landed.r#gen, 2);
    assert_eq!(names(&landed), names(&answer));
    assert!(!session.poll_walked() && session.re_answer_standing().is_none(), "one landing, one re-run");
}
