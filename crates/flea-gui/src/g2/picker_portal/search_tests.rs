use super::{
    process::Line,
    tests::fixture::{fixture, Fixture},
};
use gpui::TestAppContext;

fn reply(f: &mut Fixture, line: &str) {
    f.listing.say(Line::Reply(line.into()));
    f.cx.run_until_parked();
}

fn start(f: &mut Fixture) -> u64 {
    reply(f, r#"{"t":"listed","n":0,"path":"/d","listing":1}"#);
    reply(f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
    assert_eq!(f.read(|picker| picker.listing.state), "empty");
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| window.focus(&picker.focus, cx));
    });
    f.cx.simulate_keystrokes("ctrl-f");
    f.cx.run_until_parked();
    assert!(
        f.read(|picker| picker.search.owner.typing()),
        "{:?}",
        f.listing.sent()
    );
    f.cx.simulate_input("name");
    f.cx.run_until_parked();
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line.contains(r#""query":"name""#)));
    f.read(|picker| picker.search.owner.session.r#gen)
}

#[gpui::test]
fn enter_uses_the_result_base_only_after_its_rows(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let generation = start(&mut f);
    f.cx.simulate_keystrokes("enter");
    reply(
        &mut f,
        &format!(r#"{{"t":"listed","n":1,"path":"/d","gen":{generation},"listing":2}}"#),
    );
    reply(
        &mut f,
        &format!(
            r#"{{"t":"rows","start":0,"rows":[{{"n":"wrong.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}}],"gen":{generation},"listing":1}}"#
        ),
    );
    assert!(f.checks.sent().is_empty());
    reply(
        &mut f,
        &format!(
            r#"{{"t":"rows","start":0,"rows":[{{"n":"nested/name.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}}],"gen":{generation},"listing":2}}"#
        ),
    );
    assert!(f
        .checks
        .sent()
        .iter()
        .any(|line| line.contains("/d/nested/name.txt")));
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
}

#[gpui::test]
fn escape_rejects_late_results_and_reloads_the_folder(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    let generation = start(&mut f);
    f.cx.simulate_keystrokes("escape");
    reply(
        &mut f,
        &format!(r#"{{"t":"listed","n":1,"path":"/d","gen":{generation},"listing":2}}"#),
    );
    reply(
        &mut f,
        &format!(
            r#"{{"t":"rows","start":0,"rows":[{{"n":"old.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}}],"gen":{generation},"listing":2}}"#
        ),
    );
    assert!(!f.read(|picker| picker.search.owner.active()));
    assert!(f.read(|picker| picker.listing.names.is_empty()));
    let commands = f.listing.sent();
    assert!(commands
        .iter()
        .any(|line| line.contains(r#""c":"searchclose""#)));
    assert!(commands
        .last()
        .is_some_and(|line| line.contains(r#""c":"list""#)));
}

#[gpui::test]
fn save_filename_focus_routes_search_and_keeps_the_save_folder(cx: &mut TestAppContext) {
    let mut f = fixture(
        cx,
        r#"{"mode":"save","folder":"/d","name":"original.txt"}"#,
        None,
    );
    reply(&mut f, r#"{"t":"listed","n":0,"path":"/d","listing":1}"#);
    reply(&mut f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
    f.cx.run_until_parked();
    let field = f
        .read(|picker| picker.browse.filename.clone())
        .expect("save field");
    f.cx.update(|window, cx| {
        let focus = field.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    f.cx.simulate_keystrokes("ctrl-f");
    f.cx.run_until_parked();
    assert!(f.read(|picker| picker.search.owner.typing()));
    f.cx.simulate_input("name");
    f.cx.simulate_keystrokes("enter");
    let generation = f.read(|picker| picker.search.owner.session.r#gen);
    reply(
        &mut f,
        &format!(r#"{{"t":"listed","n":1,"path":"/d","gen":{generation},"listing":2}}"#),
    );
    reply(
        &mut f,
        &format!(
            r#"{{"t":"rows","start":0,"rows":[{{"n":"nested/name.txt","d":false,"s":1,"m":0,"p":33188,"i":"text-x-generic"}}],"gen":{generation},"listing":2}}"#
        ),
    );
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
    assert_eq!(
        f.read(|picker| picker.listing.save_name.clone()),
        "name.txt"
    );
}

#[gpui::test]
fn contents_search_restores_grid_when_it_closes(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    reply(&mut f, r#"{"t":"listed","n":0,"path":"/d","listing":1}"#);
    reply(&mut f, r#"{"t":"rows","start":0,"rows":[],"listing":1}"#);
    let picker = f.picker.clone();
    f.cx.update(|window, cx| {
        picker.update(cx, |picker, cx| {
            picker.set_view("grid", cx);
            window.focus(&picker.focus, cx);
        })
    });
    f.cx.simulate_keystrokes("ctrl-shift-f");
    f.cx.run_until_parked();
    f.update(|picker, cx| assert_eq!(picker.browse.listing.read(cx).view_mode(), "list"));
    f.cx.simulate_input("needle");
    assert!(f
        .listing
        .sent()
        .iter()
        .any(|line| line.contains(r#""c":"searchcontents""#)));
    f.cx.simulate_keystrokes("escape");
    f.cx.run_until_parked();
    f.update(|picker, cx| assert_eq!(picker.browse.listing.read(cx).view_mode(), "grid"));
}
