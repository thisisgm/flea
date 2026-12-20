use super::*;

#[test]
fn another_backend_cannot_update_until_the_plugin_is_ready() {
    let dir = TestDir::new("plugin-update-during-hello");
    let env = env(&dir);
    let release = dir.join("release-ready");
    install(
        &dir,
        &env,
        &format!(
            "while [ ! -f '{}' ]; do sleep 0.01; done",
            release.display()
        ),
    );
    plugins::write(&env, &store::enable_patch(ID, true)).unwrap();
    advance(&dir);

    let mut child = backend_child(&dir);
    let mut input = child.stdin.take().unwrap();
    let output = BufReader::new(child.stdout.take().unwrap());
    writeln!(input, "{}", action(ID)).unwrap();

    let hello = dir.join("v1.hellos");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !hello.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(hello.exists(), "the old worker must reach the ready gate");

    let (blocked, _) = ask(&env, &request("update", ID));
    let entry_while_waiting = env.dir.join(ID).join("bin/run").exists();
    dir.file("release-ready", "");

    let reply = output
        .lines()
        .find_map(|line| {
            let line = line.unwrap();
            let reply = jsondoc::parse(&line[line.find(r#"{"t":"#)?..]).ok()?;
            (reply.get("t").and_then(Json::as_str) == Some("pluginruntime")).then_some(reply)
        })
        .expect("backend answers after the ready gate opens");
    let (updated, listing) = ask(&env, &request("update", ID));

    writeln!(input, "{{\"c\":\"quit\"}}").unwrap();
    drop(input);
    let exited = child.wait().unwrap();
    pluginruntime::stop(&env, ID);

    assert_eq!(
        code(blocked),
        "busy",
        "update ran before the worker was ready"
    );
    assert!(entry_while_waiting, "the old entry must survive startup");
    assert_action(&reply, "v1");
    assert_eq!(code(updated), "");
    assert_eq!(get(&listing, ID).manifest.version, "2.0.0");
    assert!(!env.dir.join(ID).join("bin/run").exists());
    assert!(exited.success());
}
