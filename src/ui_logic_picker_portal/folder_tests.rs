// The caller's current_folder as portal callers spell it, up to the path a pick answers with.
use super::{join, request, start_folder};

#[test]
fn a_callers_folder_starts_without_the_separators_it_was_spelled_with() {
    for (folder, start) in [
        ("/srv/files/", "/srv/files"),
        ("/srv/files", "/srv/files"),
        ("//srv///files//", "/srv/files"),
        ("/srv/./files/.", "/srv/files"),
        ("/srv/link/../files/", "/srv/link/../files"),
        ("/", "/"),
        ("///", "/"),
        ("", "/home/u"),
        ("srv/files/", "/home/u"),
        ("flea:recent", "/home/u"),
    ] {
        let req = request(&format!(r#"{{"folder":"{folder}"}}"#));
        assert_eq!(start_folder(&req, "/home/u"), start, "{folder:?}");
    }
}

#[test]
fn a_pick_in_a_folder_named_with_a_trailing_slash_has_one_separator() {
    let req = request(r#"{"folder":"/home/u/Downloads/"}"#);
    assert_eq!(
        join(start_folder(&req, "/home/u"), "subtitle.ooona"),
        "/home/u/Downloads/subtitle.ooona"
    );
}
