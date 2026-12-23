use super::*;

// The stand-in reports a scoped device and accepts only the exact handle the window sends.
fn identity_cli(root: &TestDir) -> String {
    root.file("peers", "aa:bb:cc:dd:ee:01|iPhone\n");
    root.script(
        "flea-airdrop",
        r#"#!/bin/sh
root=${0%/*}
case "$1 $2" in
  'browse --json')
    echo '{"event":"peer","id":"aa:bb:cc:dd:ee:01","name":"iPhone","phone":true}'
    exit 0 ;;
  'send --json') shift 2 ;;
  *) exit 64 ;;
esac
printf '%s\n' "$@" >> "$root/sends"
[ "$1" = --to ] && [ "$3" = -- ] || exit 64
target=$2
if [ -f "$root/wait" ]; then
  trap 'echo stopped > "$root/terminated"; exit 1' TERM
  sleep 30 &
  echo "$!" > "$root/descendant"
  mv "$root/wait" "$root/waiting"
  wait
fi
while IFS='|' read -r mac name; do
  if [ "$target" = "$mac" ]; then
    printf '%s\n' "$mac" > "$root/destination"
    echo '{"event":"sent"}'
    exit 0
  fi
done < "$root/peers"
echo '{"event":"failed","code":"no_peer","reason":"The recipient was not found."}'
exit 1
"#,
    )
    .to_string_lossy()
    .into_owned()
}

fn discovered(program: &str) -> airdrop::Peer {
    let argv = airdrop::browse_argv(program);
    let output = std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .output()
        .unwrap();
    assert!(output.status.success());
    airdrop::browse_line(std::str::from_utf8(&output.stdout).unwrap()).unwrap()
}

fn attempt(root: &TestDir, program: &str, peer: &airdrop::Peer) -> (String, String) {
    let mut selected = send(vec![root
        .file("-photo.png", "private")
        .to_string_lossy()
        .into_owned()]);
    selected.peer = peer.id.clone();
    let (tx, _rx) = mpsc::channel();
    run(
        Some(program.to_string()),
        3,
        &selected,
        &AtomicBool::new(false),
        &tx,
    )
}

fn sends(root: &TestDir) -> String {
    std::fs::read_to_string(root.join("sends")).unwrap()
}

// The impostor names itself as the chosen phone's MAC and answers first, as in bind-rig.sh step 2.
const IMPOSTOR: &str = "aa:bb:cc:dd:ee:06|aa:bb:cc:dd:ee:01\n";

// B40: with mDNS gone only the AWDL peer answers, so v0.4.3's service ID found nobody and the encoded MAC delivers.
#[test]
fn a_discovered_phone_is_delivered_to_when_only_its_awdl_peer_answers() {
    let root = TestDir::new("airdrop-identity-fallback");
    let program = identity_cli(&root);
    let peer = discovered(&program);
    assert_eq!(
        (peer.id.as_str(), peer.name.as_str()),
        ("aa:bb:cc:dd:ee:01", "iPhone")
    );
    assert_eq!(
        attempt(&root, &program, &peer),
        ("delivered".into(), String::new())
    );
    assert_eq!(
        std::fs::read_to_string(root.join("destination")).unwrap(),
        "aa:bb:cc:dd:ee:01\n",
        "the file reaches the phone the row named"
    );
    assert_eq!(
        sends(&root).lines().next(),
        Some("--to"),
        "one exact attempt, without an automatic name retry"
    );
}

// Spike6 F1 and B89: a same-named twin and an impostor named as the phone's MAC answer first; only the phone gets it.
#[test]
fn the_chosen_phone_gets_the_file_while_a_twin_and_an_impostor_answer_first() {
    for peers in [
        format!("{IMPOSTOR}aa:bb:cc:dd:ee:02|iPhone\naa:bb:cc:dd:ee:01|iPhone\n"),
        "aa:bb:cc:dd:ee:02|iPhone\naa:bb:cc:dd:ee:01|iPhone\n".to_string(),
        "aa:bb:cc:dd:ee:01|Renamed iPhone\n".to_string(),
    ] {
        let root = TestDir::new("airdrop-identity-exact-twin");
        let program = identity_cli(&root);
        let peer = discovered(&program);
        root.file("peers", &peers);
        assert_eq!(
            attempt(&root, &program, &peer),
            ("delivered".into(), String::new())
        );
        assert_eq!(
            std::fs::read_to_string(root.join("destination")).unwrap(),
            "aa:bb:cc:dd:ee:01\n",
            "{peers}"
        );
    }
}

// Spike6 F2 and B89: the phone left while a twin or an impostor named as its MAC stays; refused, no retry.
#[test]
fn a_send_is_refused_once_the_chosen_phone_leaves_and_nobody_else_can_take_it() {
    for peers in [
        "aa:bb:cc:dd:ee:02|iPhone\n".to_string(),
        IMPOSTOR.to_string(),
        format!("{IMPOSTOR}aa:bb:cc:dd:ee:02|iPhone\n"),
        "aa:bb:cc:dd:ee:02|Unrelated Mac\n".to_string(),
        String::new(),
    ] {
        let root = TestDir::new("airdrop-identity-refusal");
        let program = identity_cli(&root);
        let peer = discovered(&program);
        root.file("peers", &peers);
        let (code, reason) = attempt(&root, &program, &peer);
        assert_eq!(
            (code.as_str(), reason.as_str()),
            ("no_peer", "The recipient was not found."),
            "{peers}"
        );
        assert!(!root.join("destination").exists(), "{peers}");
        assert_eq!(sends(&root).lines().count(), 4, "no automatic retries");
        assert!(sent_line(7, &code, &reason).contains(r#""ok":false"#));
    }
}

#[test]
fn the_mac_reaches_the_exact_phone_while_mdns_still_answers_with_duplicate_names() {
    let root = TestDir::new("airdrop-identity-exact");
    let program = identity_cli(&root);
    let peer = discovered(&program);
    root.file(
        "mdns",
        "unrelated|aa:bb:cc:dd:ee:02|iPhone\n5b2e00c1d9aa|aa:bb:cc:dd:ee:06|aa:bb:cc:dd:ee:01\n",
    );
    root.file(
        "peers",
        "aa:bb:cc:dd:ee:02|iPhone\naa:bb:cc:dd:ee:01|iPhone\n",
    );
    assert_eq!(
        attempt(&root, &program, &peer),
        ("delivered".into(), String::new())
    );
    assert_eq!(
        std::fs::read_to_string(root.join("destination")).unwrap(),
        "aa:bb:cc:dd:ee:01\n"
    );
}

#[test]
fn cancelling_after_mdns_failure_never_tries_another_destination() {
    let root = TestDir::new("airdrop-identity-cancel");
    let program = identity_cli(&root);
    let peer = discovered(&program);
    root.file("wait", "");
    let mut selected = send(vec![root
        .file("private.png", "private")
        .to_string_lossy()
        .into_owned()]);
    selected.peer = peer.id.clone();
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let flag = std::sync::Arc::clone(&cancel);
    let waiting = root.join("waiting");
    // Cancel lands only once the stand-in is waiting, never on a timer.
    let stopper = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !waiting.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        flag.store(true, Ordering::Relaxed);
    });
    let (tx, _rx) = mpsc::channel();
    let started = Instant::now();
    assert_eq!(
        run(Some(program), 3, &selected, &cancel, &tx),
        ("cancelled".into(), String::new())
    );
    stopper.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(root.join("waiting").exists(), "cancel while the CLI waits");
    assert!(
        root.join("terminated").exists(),
        "SIGTERM ran the cleanup handler"
    );
    let pid = std::fs::read_to_string(root.join("descendant")).unwrap();
    let proc_stat = format!("/proc/{}/stat", pid.trim());
    let deadline = Instant::now() + Duration::from_secs(2);
    let gone = loop {
        let stat = std::fs::read_to_string(&proc_stat);
        if stat.is_err()
            || stat
                .unwrap()
                .split_once(") ")
                .is_some_and(|(_, tail)| tail.starts_with("Z "))
        {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(
        gone,
        "descendant process {} still running after cancel",
        pid.trim()
    );
    assert!(!root.join("destination").exists());
    assert_eq!(
        sends(&root),
        format!("--to\n{}\n--\n{}\n", peer.id, selected.paths[0]),
        "one attempt, no destination tried after cancel"
    );
}
