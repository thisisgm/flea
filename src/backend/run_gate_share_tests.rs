// What ends the figures a share's sort keeps without a watch, driven through the same Loop as run_gate_tests.rs.
use super::*;

const BY_SIZE: &str = r#"{"c":"sort","by":"size","desc":true}"#;

fn is_rows(event: &Event) -> bool {
    matches!(event, Event::Rows(_))
}

fn sort(l: &mut Loop) {
    assert!(l.request(BY_SIZE) == Control::Continue);
    land_rows(l);
}

fn land_rows(l: &mut Loop) {
    let landed = l.wait(is_rows);
    assert!(l.feed(landed) == Control::Continue);
}

// A share sorted by size, so its figures are held: a.txt is 3 bytes, b.txt 1.
fn sorted_share(l: &mut Loop) -> PathBuf {
    let share = l.dir.dir("share");
    l.dir.file("share/a.txt", "aaa");
    l.dir.file("share/b.txt", "b");
    assert!(l.request(&list(&share)) == Control::Continue);
    let landed = l.wait(is_list);
    assert!(l.feed(landed) == Control::Continue);
    // The fake mount table is this thread's own, so the figures are read here and not on the sort's worker.
    let by = crate::backend::sort::SortBy::Size;
    crate::backend::sort::sort_listing(&mut l.st.listing, &share, by, true, false, &Default::default());
    assert_eq!(l.st.listing.name(0), "a.txt");
    assert!(l.st.listing.sort_stats.as_ref().is_some_and(|held| !held.watched()), "a share holds unwatched figures");
    share
}

fn wrote(path: &Path) -> Event {
    let entry = crate::backend::undo::Entry { op: "duplicate".into(), steps: Vec::new() };
    Event::Op(OpMsg::Duplicated { ok: true, path: text(path), err: String::new(), entry })
}

#[test]
fn an_own_write_ends_a_shares_figures_before_the_folder_is_listed_again() {
    let mut l = Loop::new("rungate-share-write");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    let share = sorted_share(&mut l);
    let b = l.dir.file("share/b.txt", "bbbbbbbbb");
    // An operation that wrote nothing keeps them, so the order on screen is still the one before the write.
    let progress = OpMsg::Progress { id: 1, index: 0, name: "b.txt".into(), bytes: 1, total: 9, scanned: 9 };
    assert!(l.feed(Event::Op(progress)) == Control::Continue);
    sort(&mut l);
    assert_eq!(l.st.listing.name(0), "a.txt", "held figures answered");
    assert!(l.feed(wrote(&b)) == Control::Continue);
    assert!(l.st.listing.sort_stats.is_none(), "the write in {} ended them", share.display());
    sort(&mut l);
    assert_eq!(l.st.listing.name(0), "b.txt", "the sort read the new size");
}

// These name no path for the search index, so only their kind says that files may have changed.
fn ends_the_figures(tag: &str, ended: OpMsg) {
    let mut l = Loop::new(tag);
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    let share = sorted_share(&mut l);
    l.dir.file("share/b.txt", "bbbbbbbbb");
    assert!(crate::backend::searchreq::op_write_paths(&ended).is_empty(), "the search index is patched by path only");
    assert!(l.feed(Event::Op(ended)) == Control::Continue);
    assert!(l.st.listing.sort_stats.is_none(), "the write in {} ended them", share.display());
    sort(&mut l);
    assert_eq!(l.st.listing.name(0), "b.txt", "the sort read the new size");
}

#[test]
fn a_finished_job_ends_a_shares_figures() {
    ends_the_figures("rungate-share-job", OpMsg::JobDone { id: 1, failed: Vec::new(), error: String::new(), line: "{}".into() });
}

#[test]
fn a_finished_combine_ends_a_shares_figures() {
    ends_the_figures("rungate-share-combine", OpMsg::DetachedDone { id: 1, line: "{}".into() });
}

#[test]
fn a_finished_convert_ends_a_shares_figures() {
    ends_the_figures("rungate-share-convert", OpMsg::Converted { id: 1, line: "{}".into(), steps: Vec::new() });
}

#[test]
fn a_permanent_delete_ends_a_shares_figures() {
    ends_the_figures("rungate-share-delete", OpMsg::MenuDeleteDone { line: "{}".into() });
}

fn mkdir(parent: &Path) -> String {
    format!(r#"{{"c":"mkdir","path":"{}","name":"made"}}"#, crate::json::escape(&text(parent)))
}

// A new folder on a share is made on a worker, so the figures end when its Event::Op lands and not inside the request.
#[test]
fn a_new_folder_on_a_share_ends_its_figures_when_it_lands() {
    let mut l = Loop::new("rungate-share-mkdir");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    let share = sorted_share(&mut l);
    l.said();
    assert!(l.request(&mkdir(&share)) == Control::Continue);
    assert!(l.said().is_empty() && l.st.listing.sort_stats.is_some(), "the request leaves the folder to the worker");
    let landed = std::iter::from_fn(|| l._ops.recv_timeout(EVENT_DEADLINE).ok()).find(|m| matches!(m, OpMsg::MkdirDone { .. }));
    assert!(l.feed(Event::Op(landed.expect("the worker reports the new folder"))) == Control::Continue);
    assert!(share.join("made").is_dir() && l.said().contains(r#""t":"made","ok":true"#));
    assert!(l.st.listing.sort_stats.is_none(), "the new folder ended them");
}

// A new folder on a local disk answers inside its request and raises no Event::Op.
#[test]
fn an_own_write_answered_at_once_ends_a_shares_figures_too() {
    let mut l = Loop::new("rungate-share-inline");
    let local = TestDir::new("rungate-share-inline-local");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    sorted_share(&mut l);
    assert!(l.request(&mkdir(local.path())) == Control::Continue);
    assert!(local.join("made").is_dir() && l.said().contains(r#""t":"made","ok":true"#));
    assert!(l._ops.try_recv().is_err(), "no worker took the new folder");
    assert!(l.st.listing.sort_stats.is_none(), "the new folder ended them");
}

#[test]
fn a_polled_change_ends_a_shares_figures_and_another_folders_does_not() {
    let mut l = Loop::new("rungate-share-poll");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    let share = sorted_share(&mut l);
    l.dir.file("share/b.txt", "bbbbbbbbb");
    assert!(l.feed(Event::PollChanged(l.dir.path().join("other"))) == Control::Continue);
    assert!(l.st.listing.sort_stats.is_some(), "another folder's change says nothing about this one");
    assert!(l.feed(Event::PollChanged(share)) == Control::Continue);
    assert!(l.st.listing.sort_stats.is_none(), "the change ended them");
    sort(&mut l);
    assert_eq!(l.st.listing.name(0), "b.txt", "the sort read the new size");
}

#[test]
fn a_sort_out_over_an_own_write_lands_without_its_figures() {
    let mut l = Loop::new("rungate-share-over");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    let share = sorted_share(&mut l);
    let hold = scanhold::hold(&text(&share), Stage::Rows);
    assert!(l.request(BY_SIZE) == Control::Continue);
    hold.entered.recv_timeout(EVENT_DEADLINE).expect("the sort is out and held");
    assert!(l.feed(wrote(&share.join("b.txt"))) == Control::Continue);
    hold.release();
    land_rows(&mut l);
    assert!(l.st.listing.sort_stats.is_none(), "figures from before the write do not land");
}

// A list in size order whose scan has answered but not landed; its figures are read here for sorted_share's reason.
fn size_list_out(l: &mut Loop) -> Event {
    let share = l.dir.dir("share");
    l.dir.file("share/a.txt", "aaa");
    l.dir.file("share/b.txt", "b");
    let line = format!(r#"{{"c":"list","path":"{}","first":10,"by":"size","desc":true}}"#, crate::json::escape(&text(&share)));
    assert!(l.request(&line) == Control::Continue);
    let mut landed = l.wait(is_list);
    let Event::List(done) = &mut landed else { panic!("the scan answers a list") };
    let listing = &mut done.result.as_mut().expect("the share lists").listing;
    listing.sort_stats = None;
    let by = crate::backend::sort::SortBy::Size;
    crate::backend::sort::sort_listing(listing, &share, by, true, false, &Default::default());
    assert!(listing.sort_stats.as_ref().is_some_and(|held| !held.watched()), "the list brings unwatched figures");
    landed
}

#[test]
fn a_list_out_over_an_own_write_lands_without_its_figures() {
    let mut l = Loop::new("rungate-share-list-over");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    let landed = size_list_out(&mut l);
    let b = l.dir.file("share/b.txt", "bbbbbbbbb");
    assert!(l.gate.holds() && l.feed(wrote(&b)) == Control::Continue);
    assert!(l.feed(landed) == Control::Continue);
    assert_eq!(l.st.listing.name(0), "a.txt", "the list landed in the order it read");
    assert!(l.st.listing.sort_stats.is_none(), "figures from before the write do not land");
    sort(&mut l);
    assert_eq!(l.st.listing.name(0), "b.txt", "the sort read the new size");
}

#[test]
fn a_list_out_over_no_write_lands_with_its_figures() {
    let mut l = Loop::new("rungate-share-list-kept");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    // A write that landed before the list started is in its figures already.
    l.st.own_writes = 3;
    let landed = size_list_out(&mut l);
    assert!(l.feed(landed) == Control::Continue);
    assert!(l.st.listing.sort_stats.is_some(), "nothing was written while it was out");
}

// Finding a plain search's root asks its server, so a list of another folder passes it as it passes a window.
#[test]
fn a_list_of_a_local_folder_passes_a_plain_search_of_a_share() {
    let mut l = Loop::new("rungate-share-search");
    let local = TestDir::new("rungate-share-search-local");
    let _body = crate::backend::iomount::test_hold_body(remote_body(l.dir.path()));
    let search = format!(r#"{{"c":"search","path":"{}","query":"a"}}"#, crate::json::escape(&text(l.dir.path())));
    assert!(l.request(&search) == Control::Continue);
    assert!(l.gate.holds() && l.said().is_empty(), "the root is out on its own thread");
    assert!(l.request(&list(local.path())) == Control::Continue);
    let said = l.said();
    assert!(said.contains(&text(local.path())) && !l.gate.holds(), "the folder is listed at once: {said}");
    land_rows(&mut l);
    assert!(l.said().is_empty() && l.st.search.is_none(), "the root that was passed starts no walk");
    // Nothing passed it this time: the same listed line as before, then the walk.
    assert!(l.request(&search) == Control::Continue);
    land_rows(&mut l);
    let said = l.said();
    assert!(said.starts_with(r#"{"t":"listed","n":0"#) && l.st.search.is_some(), "{said}");
    let reserved = crate::backend::listing::Listing::new();
    assert_eq!(l.st.listing.names.capacity(), reserved.names.capacity());
    assert_eq!(l.st.listing.spans.capacity(), reserved.spans.capacity());
}
