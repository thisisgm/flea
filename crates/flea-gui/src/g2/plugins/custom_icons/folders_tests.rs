use super::*;
use gpui::{div, Context, IntoElement, Render, TestAppContext, Window};

struct Owner;

impl Render for Owner {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn paths(start: usize, end: usize) -> Vec<(String, i64)> {
    (start..end).map(|i| (format!("/folder/{i}"), 1)).collect()
}

#[gpui::test]
fn visible_folder_overflow_quiesces_across_two_owners(cx: &mut TestAppContext) {
    let a = cx.add_window(|_, _| Owner).into();
    let b = cx.add_window(|_, _| Owner).into();
    let mut folders = Folders::default();
    let mut probes = 0;
    let mut repaints = 0;
    for _ in 0..=HELD {
        folders.begin(a, paths(0, 130));
        folders.finish(a);
        folders.begin(b, paths(130, 261));
        folders.finish(b);
        for path in folders.schedule() {
            probes += 1;
            repaints += usize::from(folders.complete(path, Some(Some("star".into()))));
        }
    }
    assert_eq!((probes, repaints), (HELD, HELD));
    assert_eq!(folders.held.len(), HELD);
    assert!(folders.pending.is_empty());
    assert!(folders.schedule().is_empty());

    let b_has_miss = (130..261).any(|i| !folders.held.contains_key(&format!("/folder/{i}")));
    let cleared = if b_has_miss { a } else { b };
    folders.begin(cleared, Vec::new());
    folders.finish(cleared);
    assert!(
        !folders.schedule().is_empty(),
        "new capacity admits visible overflow"
    );
}

#[gpui::test]
fn stale_folder_completion_wakes_owners_and_rearms_the_probe(cx: &mut TestAppContext) {
    let a = cx.add_window(|_, _| Owner).into();
    let mut folders = Folders::default();
    folders.begin(a, paths(0, 1));
    folders.finish(a);
    let path = folders.schedule().pop().unwrap();
    folders.invalidate();
    assert!(folders.complete(path.clone(), Some(None)));
    assert!(folders.held.is_empty());
    assert_eq!(folders.schedule(), [path]);
}

#[gpui::test]
fn refresh_discards_in_flight_icons_for_the_folder_and_its_children(cx: &mut TestAppContext) {
    let owner = cx.add_window(|_, _| Owner).into();
    let mut folders = Folders::default();
    let paths = ["/base", "/base/child", "/base/child/grandchild"];
    folders.begin(owner, paths.map(|path| (path.to_owned(), 1)).into());
    folders.finish(owner);
    let jobs = folders.schedule();
    assert_eq!(jobs.len(), 3);

    folders.refresh("/base");
    for path in jobs {
        assert!(folders.complete(path, Some(Some("star".into()))));
    }
    assert!(!folders.held.contains_key(paths[0]));
    assert!(!folders.held.contains_key(paths[1]));
    assert!(folders.held.contains_key(paths[2]));
    let mut retried = folders.schedule();
    retried.sort_unstable();
    assert_eq!(retried, paths[..2]);
}

#[gpui::test]
fn folder_refresh_reloads_a_directory_icon_edited_in_place(cx: &mut TestAppContext) {
    let a = cx.add_window(|_, _| Owner).into();
    let root = crate::g2::change_icon::tests::Fixture::new();
    let path = root.0.to_str().unwrap();
    let parent = root.0.parent().unwrap().to_str().unwrap();
    let metadata = root.0.join(".directory");
    std::fs::write(&metadata, "[Desktop Entry]\nIcon=star\n").unwrap();
    let mut folders = Folders::default();
    folders.begin(a, vec![(path.into(), 1)]);
    folders.finish(a);
    let job = folders.schedule().pop().unwrap();
    let read =
        || flea::custom_icons::probe_folder_icon(&root.0).map(|icon| icon.map(SharedString::from));
    assert!(folders.complete(job, read()));
    assert_eq!(folders.held[path].icon.as_deref(), Some("star"));

    std::fs::write(metadata, "[Desktop Entry]\nIcon=bookmark\n").unwrap();
    assert!(folders.schedule().is_empty());
    folders.refresh(parent);
    let job = folders.schedule().pop().unwrap();
    assert!(folders.complete(job, read()));
    assert_eq!(folders.held[path].icon.as_deref(), Some("bookmark"));
}

#[gpui::test]
fn a_returning_in_flight_folder_cannot_overfill_the_cache(cx: &mut TestAppContext) {
    let a = cx.add_window(|_, _| Owner).into();
    let b = cx.add_window(|_, _| Owner).into();
    let mut folders = Folders::default();
    folders.begin(b, paths(HELD, HELD + 1));
    folders.finish(b);
    let overflow = folders.schedule().pop().unwrap();

    folders.begin(b, Vec::new());
    folders.finish(b);
    folders.begin(a, paths(0, HELD));
    folders.finish(a);
    for _ in 0..HELD {
        for path in folders.schedule() {
            folders.complete(path, Some(None));
        }
    }
    assert_eq!(folders.held.len(), HELD);
    folders.begin(b, paths(HELD, HELD + 1));
    folders.finish(b);
    assert!(!folders.complete(overflow.clone(), Some(Some("star".into()))));
    assert!(!folders.held.contains_key(&overflow));
    assert_eq!(folders.held.len(), HELD);
}

#[gpui::test]
fn deferred_folder_probe_does_not_cache_negative_or_spin_and_retries_on_refresh(
    cx: &mut TestAppContext,
) {
    let owner = cx.add_window(|_, _| Owner).into();
    let mut folders = Folders::default();
    folders.begin(owner, vec![("/mount/folder".into(), 1)]);
    folders.finish(owner);
    let path = folders.schedule().pop().unwrap();
    assert!(!folders.complete(path.clone(), None));
    assert!(!folders.held.contains_key(&path));
    assert!(folders.schedule().is_empty());

    folders.refresh("/mount");
    assert_eq!(folders.schedule(), [path.as_str()]);
    assert!(folders.complete(path.clone(), Some(Some("star".into()))));
    assert_eq!(folders.held[&path].icon.as_deref(), Some("star"));

    folders.begin(
        owner,
        vec![
            ("/mount/folder".into(), 1),
            ("/mount/deferred".into(), 1),
            ("/mount/sibling".into(), 1),
        ],
    );
    folders.finish(owner);
    let jobs = folders.schedule();
    assert_eq!(jobs.len(), 2);
    assert!(!folders.complete("/mount/deferred".into(), None));
    assert!(folders.schedule().is_empty());
    assert!(folders.complete("/mount/sibling".into(), Some(Some("moon".into()))));
    assert_eq!(folders.schedule(), ["/mount/deferred"]);
}
