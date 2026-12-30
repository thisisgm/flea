use super::super::{preview_tests::*, test_shell::land, vf5_tests::opened};
use crate::backend::Event as BackendEvent;
use crate::state::Shell;
use flea::jsondoc::Json;
use gpui::{Entity, TestAppContext, VisualTestContext};

fn of<'a>(asks: &'a [Json], command: &str) -> Vec<&'a Json> {
    asks.iter()
        .filter(|ask| ask.get("c").and_then(Json::as_str) == Some(command))
        .collect()
}

fn id(ask: &Json) -> usize {
    ask.get("id").and_then(Json::as_f64).unwrap() as usize
}

fn mark(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<char> {
    shell.read_with(cx, |shell, _| {
        let git = &shell.panes[0].as_ref().unwrap().git.paint;
        git.marks.get("modified.txt").map(|mark| mark.letter)
    })
}

fn status(id: usize, label: &str) -> String {
    format!(
        r#"{{"t":"gitstatus","id":{id},"path":"/files","ok":true,"root":"/files","label":"{label}"}}"#
    )
}

// The folder open with Git status on, its status and rows answered, and modified.txt drawn M.
fn marked(cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext, Lines) {
    let (shell, mut cx, mut requests) = opened(cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.change_settings(
                Json::Obj(vec![("showGitStatus".into(), Json::Bool(true))]),
                window,
                cx,
            )
        })
    });
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("modified.txt", "text-plain")],
        1,
    );
    draw(&mut cx);
    let first = id(of(&drain(&mut requests), "gitstatus").last().unwrap());
    answer(&shell, &mut cx, status(first, "main · 1 changed"));
    let rows = id(of(&drain(&mut requests), "gitrows").last().unwrap());
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"gitrows","id":{rows},"path":"/files","ok":true,"marks":[{{"path":"/files/modified.txt","status":"M","folder":false}}]}}"#
        ),
    );
    assert_eq!(mark(&shell, &mut cx), Some('M'));
    (shell, cx, requests)
}

#[gpui::test]
fn vf5_git_repository_change_refreshes_the_same_folder_without_a_blink(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = marked(cx);

    answer(
        &shell,
        &mut cx,
        r#"{"t":"gitchanged","path":"/elsewhere"}"#.into(),
    );
    assert!(
        of(&drain(&mut requests), "gitstatus").is_empty(),
        "a repository change for another folder asks nothing"
    );

    // A commit from a terminal: the backend's repository watch says so, and the folder did not change.
    answer(
        &shell,
        &mut cx,
        r#"{"t":"gitchanged","path":"/files"}"#.into(),
    );
    let asks = drain(&mut requests);
    let refresh = of(&asks, "gitstatus");
    assert_eq!(
        refresh.len(),
        1,
        "one repository change asks the status once: {asks:?}"
    );
    assert_eq!(
        refresh[0].get("refresh").and_then(Json::as_bool),
        Some(true)
    );
    assert_eq!(
        refresh[0].get("path").and_then(Json::as_str),
        Some("/files")
    );
    let second = id(refresh[0]);
    assert_eq!(
        mark(&shell, &mut cx),
        Some('M'),
        "the old mark stays drawn until the new snapshot lands"
    );

    // A second change while that status is out is kept as debt, not sent at once.
    answer(
        &shell,
        &mut cx,
        r#"{"t":"gitchanged","path":"/files"}"#.into(),
    );
    assert!(
        of(&drain(&mut requests), "gitstatus").is_empty(),
        "one status in flight at a time"
    );
    answer(&shell, &mut cx, status(second, "main · 0 changed"));
    assert_eq!(
        mark(&shell, &mut cx),
        Some('M'),
        "the status reply alone keeps the drawn marks"
    );
    let asks = drain(&mut requests);
    let debt = of(&asks, "gitstatus");
    assert_eq!(
        debt.len(),
        1,
        "the change seen meanwhile is paid once: {asks:?}"
    );
    let third = id(debt[0]);
    answer(&shell, &mut cx, status(third, "main · 0 changed"));
    let rows = id(of(&drain(&mut requests), "gitrows")
        .last()
        .expect("the refreshed snapshot reads the rows again"));
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"gitrows","id":{rows},"path":"/files","ok":true,"marks":[{{"path":"/files/modified.txt","status":"","folder":false}}]}}"#
        ),
    );
    shell.read_with(&cx, |shell, _| {
        let git = &shell.panes[0].as_ref().unwrap().git.paint;
        assert_eq!(git.label, "main · 0 changed");
        assert_eq!(
            git.marks.get("modified.txt").map(|mark| mark.letter),
            Some('\0'),
            "the committed file is clean"
        );
    });
    assert!(
        of(&drain(&mut requests), "gitstatus").is_empty(),
        "a settled repository asks nothing more"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn vf5_git_repository_change_with_git_status_off_asks_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("modified.txt", "text-plain")],
        1,
    );
    draw(&mut cx);
    drain(&mut requests);
    answer(
        &shell,
        &mut cx,
        r#"{"t":"gitchanged","path":"/files"}"#.into(),
    );
    assert!(of(&drain(&mut requests), "gitstatus").is_empty());
    close(&shell, &mut cx);
}

#[gpui::test]
fn vf5_git_change_inside_the_open_folder_costs_one_status_with_its_reread(cx: &mut TestAppContext) {
    let (shell, mut cx, mut requests) = marked(cx);
    // A stash rewrites a file in the open folder and the index: the folder's watch and the repository's both fire.
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.receive(
                0,
                BackendEvent::Changed {
                    path: "/files".into(),
                },
                window,
                cx,
            )
        })
    });
    answer(
        &shell,
        &mut cx,
        r#"{"t":"gitchanged","path":"/files"}"#.into(),
    );
    assert!(
        of(&drain(&mut requests), "gitstatus").is_empty(),
        "the re-read owed asks the status itself"
    );
    shell.update(&mut cx, |shell, _| {
        let host = shell.panes[0].as_mut().unwrap();
        assert!(host
            .nav
            .fire_watch(&mut host.pane, &host.selected, u64::MAX));
    });
    draw(&mut cx);
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("modified.txt", "text-plain")],
        2,
    );
    draw(&mut cx);
    let asks = drain(&mut requests);
    let refresh = of(&asks, "gitstatus");
    assert_eq!(refresh.len(), 1, "one command, one status: {asks:?}");
    assert_eq!(
        mark(&shell, &mut cx),
        Some('M'),
        "the re-read keeps the drawn marks until the new snapshot lands"
    );
    answer(&shell, &mut cx, status(id(refresh[0]), "main · 0 changed"));
    assert!(
        of(&drain(&mut requests), "gitstatus").is_empty(),
        "the line held behind the re-read was paid by it"
    );
    close(&shell, &mut cx);
}
