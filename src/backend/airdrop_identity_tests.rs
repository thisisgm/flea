use super::*;

// owly 0.4.3 stand-in: `--to` takes a name, an mDNS instance or a MAC, first match wins; `--mac` knocks only that MAC.
fn identity_cli(root: &TestDir) -> String {
    root.file(
        "browse",
        "55f6cafca1c6   \"iPhone\" ([fe80::a8bb:ccff:fedd:ee01%7]:8770)\n",
    );
    root.file("peers", "aa:bb:cc:dd:ee:01|iPhone\n");
    root.script(
        "owly",
        r#"#!/bin/sh
root=${0%/*}
case "$1" in
  browse) cat "$root/browse"; exit 0 ;;
  send) shift ;;
  *) exit 64 ;;
esac
printf '%s\n' "$@" >> "$root/sends"
case "$1" in
  --to=*) target=${1#--to=}; by=any ;;
  --mac=*) target=${1#--mac=}; by=address ;;
  *) exit 64 ;;
esac
shift
[ "$1" = -- ] || exit 64
if [ -f "$root/mdns" ] && [ "$by" = any ]; then
  while IFS='|' read -r id mac name; do
    if [ "$target" = "$id" ] || [ "$target" = "$name" ]; then
      printf '%s\n' "$mac" > "$root/destination"
      printf 'delivered\n'
      exit 0
    fi
  done < "$root/mdns"
fi
printf '%s\n' 'not browsing mDNS: simulated failure' >&2
[ ! -f "$root/wait" ] || { mv "$root/wait" "$root/waiting"; exec sleep 30; }
while IFS='|' read -r mac name; do
  if [ "$target" = "$mac" ] || { [ "$by" = any ] && [ "$target" = "$name" ]; }; then
    printf '%s\n' "$mac" > "$root/destination"
    printf 'delivered\n'
    exit 0
  fi
done < "$root/peers"
if [ "$by" = address ]; then
  printf '%s\n' "owly: the receiver didn't open its port within 30s" >&2
else
  printf 'owly: no AWDL peer answered as "%s"\n' "$target" >&2
fi
exit 2
"#,
    )
    .to_string_lossy()
    .into_owned()
}

fn owly(path: String) -> Option<Tool> {
    Some(Tool { stack: Stack::Owly, path })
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
        owly(program.to_owned()),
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
        Some("--mac=aa:bb:cc:dd:ee:01"),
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
            ("failed", "the receiver didn't open its port within 30s"),
            "{peers}"
        );
        assert!(!root.join("destination").exists(), "{peers}");
        assert_eq!(sends(&root).lines().count(), 3, "no automatic retries");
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

// Fixture check: these selectors miss or reach the wrong device here, so the tests above can go red.
#[test]
fn stand_in_misses_or_misdelivers_on_a_service_id_a_name_or_a_name_matching_mac() {
    for (selector, peers, destination) in [
        ("--to=55f6cafca1c6", "aa:bb:cc:dd:ee:01|iPhone\n", None),
        (
            "--to=iPhone",
            "aa:bb:cc:dd:ee:02|iPhone\naa:bb:cc:dd:ee:01|iPhone\n",
            Some("aa:bb:cc:dd:ee:02\n"),
        ),
        (
            "--to=aa:bb:cc:dd:ee:01",
            "aa:bb:cc:dd:ee:06|aa:bb:cc:dd:ee:01\naa:bb:cc:dd:ee:01|iPhone\n",
            Some("aa:bb:cc:dd:ee:06\n"),
        ),
        (
            "--to=aa:bb:cc:dd:ee:01",
            "aa:bb:cc:dd:ee:06|aa:bb:cc:dd:ee:01\n",
            Some("aa:bb:cc:dd:ee:06\n"),
        ),
    ] {
        let root = TestDir::new("airdrop-identity-unsafe-selector");
        let program = identity_cli(&root);
        assert_eq!(discovered(&program).name, "iPhone");
        root.file("peers", peers);
        let output = std::process::Command::new(program)
            .args(["send", selector, "--"])
            .arg(root.file("private.png", "private"))
            .output()
            .unwrap();
        assert_eq!(output.status.success(), destination.is_some(), "{selector}");
        assert_eq!(
            std::fs::read_to_string(root.join("destination"))
                .ok()
                .as_deref(),
            destination,
            "{selector}"
        );
    }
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
        run(owly(program), 3, &selected, &cancel, &tx),
        ("cancelled".into(), String::new())
    );
    stopper.join().unwrap();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(root.join("waiting").exists(), "cancel while owly waits");
    assert!(!root.join("destination").exists());
    assert_eq!(
        sends(&root),
        format!("--mac={}\n--\n{}\n", peer.id, selected.paths[0]),
        "one attempt, no destination tried after cancel"
    );
}

// A client holding a menu from before the MAC binding sends a service ID; owly is never run with it.
#[test]
fn a_peer_that_is_not_a_mac_is_stale_and_runs_nothing() {
    let root = TestDir::new("airdrop-service-id");
    let program = stand_in(&root, "echo delivered; exit 0");
    let (tx, _rx) = mpsc::channel();
    for peer in [
        "3a9f0c2be41d",
        "Jane's iPhone",
        "",
        "--to=86:08:04:8a:2b:f4",
    ] {
        let mut selected = send(vec![root.file("a.png", "x").to_string_lossy().into_owned()]);
        selected.peer = peer.into();
        assert_eq!(
            run(
                owly(program.clone()),
                3,
                &selected,
                &AtomicBool::new(false),
                &tx
            ),
            ("stale".into(), String::new()),
            "{peer}"
        );
    }
    assert!(!root.join("argv.log").exists(), "owly never ran");
}
