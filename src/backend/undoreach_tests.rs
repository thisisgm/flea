use super::*;

fn scope(items: &[&str], mounts: &[&str]) -> Scope {
    let mut scope = Scope::default();
    items.iter().for_each(|item| scope.record(Path::new(item)));
    scope.mounts = mounts.iter().map(PathBuf::from).collect();
    scope
}

#[test]
fn writes_meet_on_one_server_on_one_file_or_when_a_path_is_unknown() {
    let copy = scope(&["/home/a/one", "/nas/in/one"], &["/nas"]);
    assert!(
        copy.meets(&scope(&["/nas/elsewhere/x"], &["/nas"])),
        "one server keeps its order"
    );
    assert!(
        copy.meets(&scope(&["/home/a/one"], &[])) && copy.meets(&scope(&["/home/a/one/deep"], &[]))
    );
    assert!(
        copy.meets(&scope(&["/home/a"], &[])),
        "a change to the folder moves the file too"
    );
    assert!(
        !copy.meets(&scope(&["/home/a/two"], &[])),
        "a neighbour in the same folder is free"
    );
    assert!(!copy.meets(&scope(&["/other/x"], &["/other"])));
    assert!(copy.meets(&Scope::default()) && Scope::default().meets(&copy));
}

#[test]
fn past_the_item_cap_the_folders_decide() {
    let names: Vec<String> = (0..MAX_SCOPE_ITEMS + 4)
        .map(|n| format!("/home/a/{n}"))
        .collect();
    let many = scope(&names.iter().map(String::as_str).collect::<Vec<_>>(), &[]);
    let last = scope(&[names.last().unwrap()], &[]);
    assert!(
        many.meets(&last) && last.meets(&many),
        "an item left out still counts"
    );
    assert!(many.touches(Path::new(names.last().unwrap())));
    assert!(!many.meets(&scope(&["/home/b/x"], &[])));
}

#[test]
fn a_read_waits_for_the_folder_a_new_item_lands_in() {
    let making = Scope::into_folder(Path::new("/nas"), Path::new("/nas/in"));
    let ahead = Ahead(vec![&making]);
    assert!(ahead.touches(Path::new("/nas/in")) && ahead.touches(Path::new("/nas/in/new")));
    assert!(ahead.touches_search(Path::new("/nas")) && !ahead.touches_search(Path::new("/home")));
    assert!(
        !ahead.touches(Path::new("/nas/out")),
        "another folder on the server is read at once"
    );
    assert!(!Ahead(Vec::new()).touches(Path::new("/nas/in")));
}

#[test]
fn a_batch_across_two_servers_keeps_its_place_on_both() {
    let body = "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / /one rw - nfs n:/s rw\n31 1 0:46 / /two rw - nfs n:/t rw\n";
    let _body = crate::backend::iomount::test_hold_body(body.to_string());
    let paths = ["/one/a", "/two/b"].map(PathBuf::from);
    let batch = Scope::on_server(Path::new("/one"), &paths);
    assert!(
        batch.meets(&scope(&["/two/other"], &["/two"])),
        "a later write on the second server waits too"
    );
    assert!(!batch.meets(&scope(&["/three/x"], &["/three"])));
}
