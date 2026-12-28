// destDev and destIno at the request loop: a whole pair or none, and nothing written for anything else.
use super::*;
use crate::backend::{opsdispatch, opsreq::destdir};
use std::os::unix::fs::MetadataExt;

// One request through the loop: the lines it answered at once, and what its worker answered, if one started.
fn asked(cache_root: std::path::PathBuf, line: &str) -> (String, Option<OpMsg>) {
    with_request(cache_root, line, |out, ops, rx| {
        let refused = String::from_utf8_lossy(&*out).contains(r#""t":"error""#);
        let mut landed = None;
        if refused {
            assert!(
                rx.try_recv().is_err() && ops.jobs.unfinished() == 0,
                "{line} started a worker"
            );
        }
        while !refused && landed.is_none() {
            let answer = rx
                .recv_timeout(REPLY_DEADLINE)
                .expect("a started operation answers");
            if matches!(
                answer,
                OpMsg::TransferDone { .. } | OpMsg::Linked { .. } | OpMsg::Pasted { .. }
            ) {
                landed = Some(answer);
            } else {
                report_op(out, ops, answer);
            }
        }
        (String::from_utf8(std::mem::take(out)).unwrap(), landed)
    })
}

fn with_request<T>(
    cache_root: PathBuf,
    line: &str,
    check: impl FnOnce(&mut Vec<u8>, &mut Ops, &std::sync::mpsc::Receiver<OpMsg>) -> T,
) -> T {
    let tb = Tables::load();
    let (events, _events_rx) = crate::backend::events::channel();
    let mut st = State::new(crate::backend::dirsizeworker::Worker::new(events.clone()));
    let (results, _done) = channel();
    let (aliases, thumbs) = (Arc::clone(&tb.aliases), Arc::clone(&tb.thumbs));
    let pool = Pool::new(
        THUMB_TEST_WORKERS,
        results,
        cache_root.clone(),
        aliases,
        thumbs,
    );
    let cache = Cache::at(cache_root);
    let (tx, rx) = channel();
    let mut ops = Ops::new(tx);
    let (flash_tx, _flash_rx) = channel();
    let mut flash = flashslot::Ctx::new(flash_tx);
    let mut watch = Watch::start(events.clone());
    let mut peeks = PeekWatch::start(events.clone());
    let mut fsinfo = FsInfo::new(events.clone());
    let poller = crate::backend::watchpoll::Poller::new(events.clone());
    let mut out = Vec::new();
    let context = RequestContext {
        tb: &tb,
        pool: &pool,
        cache: &cache,
        ops: &mut ops,
        flash: &mut flash,
        watch: &mut watch,
        peeks: &mut peeks,
        fsinfo: &mut fsinfo,
        poller: &poller,
        loop_tx: &events,
        gate: &mut Gate::new(events.clone()),
    };
    assert!(handle_line(line, &mut out, &mut st, context) == Control::Continue);
    check(&mut out, &mut ops, &rx)
}

fn requests(source: &std::path::Path, dest: &std::path::Path, pair: &str) -> [String; 4] {
    let [source, dest] = [source, dest].map(|path| crate::json::escape(&path.to_string_lossy()));
    ["copy", "move", "link", "image"].map(|op| {
        if op == "image" {
            return format!(r#"{{"c":"pasteimage","name":"i.png","dest":"{dest}"{pair}}}"#);
        }
        let (command, op) = if op == "link" {
            ("link", "absolute")
        } else {
            ("transfer", op)
        };
        format!(r#"{{"c":"{command}","op":"{op}","paths":["{source}"],"dest":"{dest}"{pair}}}"#)
    })
}

#[test]
fn a_partial_or_malformed_destination_identity_is_refused_for_transfer_link_and_image() {
    let d = TestDir::new("destidentity-bad");
    let source = d.file("a.txt", "a");
    let dest = d.dir("dest");
    let meta = dest.metadata().unwrap();
    let (dev, ino) = (meta.dev(), meta.ino());
    let pairs = [
        format!(r#","destDev":{dev}"#),
        format!(r#","destIno":{ino}"#),
        format!(r#","destDev":-{dev},"destIno":{ino}"#),
        format!(r#","destDev":{dev}.0,"destIno":{ino}"#),
        format!(r#","destDev":{dev},"destIno":"{ino}""#),
        format!(r#","destDev":null,"destIno":{ino}"#),
        format!(r#","destDev":{dev},"destIno":99999999999999999999999"#),
        // The same faults in other spellings of valid JSON, and a whole pair that names no folder here.
        r#","destDev" :1"#.to_string(),
        r#","destDev" :0,"destIno" :0"#.to_string(),
        format!(",\"destIno\"\t: {ino} "),
        format!(r#","dest\u0044ev":{dev}"#),
        r#","dest\u0044ev":0,"\u0064estIno" : 0"#.to_string(),
        format!(r#","dest\u0044ev" :"{dev}","destIno":{ino}"#),
    ];
    for pair in &pairs {
        for line in requests(&source, &dest, pair) {
            let (reply, landed) = asked(d.join("cache"), &line);
            let command = crate::json::field_str(&line, "c").unwrap();
            assert!(landed.is_none(), "{line} started");
            assert_eq!(reply.lines().count(), 1, "{line}: {reply}");
            assert_eq!(
                crate::json::field_str(&reply, "t").as_deref(),
                Some("error"),
                "{line}: {reply}"
            );
            // A stale folder answers a paste image under the shared check's own name.
            let said = crate::json::field_str(&reply, "where").unwrap();
            assert!(
                said == command || (command == "pasteimage" && said == "transfer"),
                "{reply}"
            );
            assert!(
                std::fs::read_dir(&dest).unwrap().next().is_none(),
                "{line} wrote"
            );
            assert!(source.is_file(), "{line} took its source");
        }
    }
}

#[test]
fn a_whole_destination_identity_or_none_still_lands() {
    let d = TestDir::new("destidentity-good");
    let dev = d.path().metadata().unwrap().dev();
    for spelling in 0..3 {
        for at in 0..3 {
            let source = d.file(&format!("{spelling}-{at}.txt"), "a");
            let dest = d.dir(&format!("dest-{spelling}-{at}"));
            let ino = dest.metadata().unwrap().ino();
            let pair = match spelling {
                0 => String::new(),
                1 => format!(r#","destDev":{dev},"destIno":{ino}"#),
                _ => format!(r#" , "dest\u0044ev" : {dev} , "destIno" :{ino} "#),
            };
            let line = &requests(&source, &dest, &pair)[at];
            let (reply, landed) = asked(d.join("cache"), line);
            assert!(!reply.contains(r#""t":"error""#), "{line}: {reply}");
            let ok = match landed {
                Some(OpMsg::TransferDone { ok, .. } | OpMsg::Linked { ok, .. }) => ok,
                _ => panic!("{line} never landed: {reply}"),
            };
            assert_eq!(ok, 1, "{line}");
            assert!(
                dest.join(source.file_name().unwrap())
                    .symlink_metadata()
                    .is_ok(),
                "{line}"
            );
        }
    }
}

// A shelf or a menu capture names its own checks, so an identity there would be a promise nothing keeps.
#[test]
fn a_destination_identity_on_a_shelf_or_menu_transfer_is_refused() {
    let d = TestDir::new("destidentity-scope");
    let dest = d.dir("dest");
    let meta = dest.metadata().unwrap();
    for (by, why) in [
        (r#""shelf":"s1""#, "takes no destination identity"),
        (r#""menuId":4"#, "takes no destination identity"),
        (r#""shelf" : "s1""#, "takes no destination identity"),
        (r#""menu\u0049d" :4"#, "takes no destination identity"),
        (r#""shelf":7"#, "was not readable"),
        (r#""menuId":"4""#, "was not readable"),
    ] {
        let line = format!(
            r#"{{"c":"transfer","op":"copy",{by},"dest":"{}","destDev":{},"destIno":{}}}"#,
            crate::json::escape(&dest.to_string_lossy()),
            meta.dev(),
            meta.ino()
        );
        let (reply, landed) = asked(d.join("cache"), &line);
        assert!(landed.is_none() && reply.contains(why), "{line}: {reply}");
    }
}

// A null selector is there and unreadable, so it is never a direct move, with a pair or without one.
#[test]
fn an_explicit_null_shelf_or_menu_starts_no_transfer() {
    let d = TestDir::new("destidentity-null");
    let source = d.file("a.txt", "a");
    let dest = d.dir("dest");
    let meta = dest.metadata().unwrap();
    let pair = format!(r#","destDev":{},"destIno":{}"#, meta.dev(), meta.ino());
    for by in [
        r#","shelf":null"#,
        r#","menuId":null"#,
        r#","menu\u0049d" : null"#,
    ] {
        for pair in [pair.as_str(), ""] {
            let line = &requests(&source, &dest, &format!("{by}{pair}"))[1];
            assert!(line.contains(r#""op":"move""#));
            let (reply, landed) = asked(d.join("cache"), line);
            assert!(landed.is_none(), "{line} started");
            assert_eq!(reply.lines().count(), 1, "{line}: {reply}");
            assert!(reply.contains(r#""t":"error""#), "{line}: {reply}");
            assert!(reply.contains("was not readable"), "{line}: {reply}");
            assert_eq!(std::fs::read_to_string(&source).unwrap(), "a");
            assert!(std::fs::read_dir(&dest).unwrap().next().is_none());
        }
    }
}


// The client sends an identity from the listing it opened, including while a card or write waits.
fn creation_request(command: &str, dest: &std::path::Path, pair: &str) -> String {
    let path = crate::json::escape(&dest.to_string_lossy());
    format!(r#"{{"c":"{command}","id":41,"request":42,"path":"{path}","name":"made"{pair}}}"#)
}

fn pair_for(dest: &std::path::Path) -> String {
    let meta = dest.metadata().unwrap();
    format!(r#","destDev":{},"destIno":{}"#, meta.dev(), meta.ino())
}

fn refused_replacement(command: &str) {
    let d = TestDir::new("create-replaced");
    d.dir("A");
    let dest = d.dir("A/B");
    let line = creation_request(command, &dest, &pair_for(&dest));
    let old = d.join("A/B-old");
    std::fs::rename(&dest, &old).unwrap();
    std::fs::create_dir(&dest).unwrap();

    with_request(d.join("cache"), &line, |out, ops, rx| {
        let reply = std::str::from_utf8(out).unwrap();
        assert!(
            reply.contains(destdir::DEST_REPLACED),
            "changed-folder refusal for {command}: {reply}"
        );
        let (op, id) = if command == "mkdir" { ("creation", 42) } else { ("newFile", 41) };
        assert!(reply.lines().any(|line| {
            crate::json::field_str(line, "op").as_deref() == Some(op)
                && crate::json::field_usize(line, "id") == Some(id)
                && line.contains(r#""ok":false"#)
        }));
        assert!(rx.try_recv().is_err() && ops.jobs.unfinished() == 0);
        assert!(std::fs::read_dir(&dest).unwrap().next().is_none());
        assert!(std::fs::read_dir(&old).unwrap().next().is_none());
    });
}

#[test]
fn issue_1084_r2_new_file_refuses_a_replacement_folder() {
    refused_replacement("newfile");
}

#[test]
fn issue_1084_r2_delayed_mkdir_refuses_a_replacement_folder() {
    refused_replacement("mkdir");
}

#[test]
fn issue_1084_r2_guarded_creation_and_undo_keep_the_shown_path() {
    for command in ["newfile", "mkdir"] {
        let d = TestDir::new("create-same-folder");
        let dest = d.dir("B");
        let line = creation_request(command, &dest, &pair_for(&dest));
        d.file("B/earlier", "keep");
        let made = dest.join("made");
        with_request(d.join("cache"), &line, |out, ops, _| {
            let reply = std::str::from_utf8(out).unwrap();
            assert!(reply.lines().any(|line| {
                crate::json::field_str(line, "path").as_deref() == made.to_str()
                    && line.contains(r#""ok":true"#)
            }), "{reply}");
            assert_eq!(made.is_dir(), command == "mkdir");
            assert_eq!(made.is_file(), command == "newfile");
            opsdispatch::do_undo(out, ops);
            assert!(!made.exists(), "undo must remove the item at its displayed path");
            assert_eq!(std::fs::read_to_string(dest.join("earlier")).unwrap(), "keep");
        });
    }
}

#[test]
fn issue_1084_r2_creation_refuses_a_partial_identity() {
    for command in ["newfile", "mkdir"] {
        let d = TestDir::new("create-malformed-destination");
        let dest = d.dir("B");
        let line = creation_request(command, &dest, r#","destDev":7"#);
        with_request(d.join("cache"), &line, |out, _, _| {
            assert!(
                std::str::from_utf8(out).unwrap().contains(destdir::DEST_MALFORMED),
                "malformed-destination refusal for {command}: {out:?}"
            );
            assert!(std::fs::read_dir(&dest).unwrap().next().is_none());
        });
    }
}
