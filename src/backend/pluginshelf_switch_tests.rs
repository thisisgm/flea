use super::super::pluginadd_tests::revisions::{run_hook, AFTER_SETTINGS_FIND};
use super::super::plugins_tests::{ask, code, env, get};
use super::super::testdir::TestDir;
use super::super::{pluginruntime, plugins};
use flea::jsondoc::{self, Json};
use std::cell::RefCell;
use std::sync::mpsc;
use std::time::Duration;

const SYNC_ERROR: &str = "test shelf sync failed";

thread_local! {
    static DURING_SHELF_SYNC: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

fn fail_sync(on: bool) -> Result<(), String> {
    assert!(on);
    run_hook(&DURING_SHELF_SYNC);
    Err(SYNC_ERROR.into())
}

#[test]
fn plugin_shelf_cancel_preserves_the_idle_epoch() {
    let dir = TestDir::new("plugin-shelf-idle-cancel");
    let env = env(&dir);
    let epoch = pluginruntime::epoch(&env, "flea.shelf");
    let lines = plugins::handle(
        r#"{"c":"plugins","op":"runtime","id":1,"plugin":"flea.shelf","request":{"op":"cancel"}}"#,
        &env,
    );
    let reply = jsondoc::parse(&lines[0]).unwrap();
    assert_eq!(reply.get("ok").and_then(Json::as_bool), Some(true));
    assert_eq!(pluginruntime::epoch(&env, "flea.shelf"), epoch);
}

#[test]
fn plugin_shelf_enable_reports_sync_failure_after_stale_settings_resumes() {
    let dir = TestDir::new("plugin-shelf-enable-race");
    let mut env = env(&dir);
    env.shelf_sync = fail_sync;

    let (found, after_find) = mpsc::channel();
    let (resume, before_resume) = mpsc::channel();
    let (finished, after_finish) = mpsc::channel();
    let timeout = Duration::from_secs(10);
    let (outcome, listing) = std::thread::scope(|scope| {
        let env = &env;
        scope.spawn(move || {
            AFTER_SETTINGS_FIND.set(Some(Box::new(move || {
                found.send(()).unwrap();
                before_resume.recv_timeout(timeout).unwrap();
            })));
            let (outcome, _) = ask(
                env,
                r#"{"c":"plugins","op":"set","id":1,"plugin":"flea.shelf","key":"rail","value":"left"}"#,
            );
            assert_eq!(code(outcome), "");
            finished.send(()).unwrap();
        });
        after_find.recv_timeout(timeout).unwrap();
        DURING_SHELF_SYNC.set(Some(Box::new(move || {
            resume.send(()).unwrap();
            after_finish.recv_timeout(timeout).unwrap();
        })));
        ask(
            env,
            r#"{"c":"plugins","op":"enable","id":2,"plugin":"flea.shelf"}"#,
        )
    });

    assert_eq!(code(outcome), "");
    let shelf = get(&listing, "flea.shelf");
    assert!(shelf.enabled);
    assert_eq!(
        shelf.failure.as_ref().map(|e| (e.code, e.detail.as_str())),
        Some(("start", SYNC_ERROR))
    );
}
