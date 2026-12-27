use super::Server;
use std::process::Command;
use std::time::{Duration, Instant};

// The browser and the picker both end with this drop, so a wait here would keep a process without a window.
#[test]
fn a_server_stops_although_its_folder_was_renamed() {
    for bind in [Server::bind, Server::bind_picker] {
        let root = super::tests::root();
        let server = bind(&root).unwrap();
        std::fs::rename(root.join("flea-ipc"), root.join("saved")).unwrap();
        let (done, stopped) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            drop(server);
            done.send(()).unwrap();
        });
        stopped
            .recv_timeout(Duration::from_secs(5))
            .expect("the accept thread still waits");
    }
}

// The limit belongs to the whole process, so a child takes it.
#[test]
fn a_server_stops_without_a_free_descriptor() {
    const CHILD: &str = "FLEA_GUI_IPC_NO_DESCRIPTOR";
    if std::env::var_os(CHILD).is_some() {
        return stop_without_a_free_descriptor();
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "ipc::server::drop_tests::a_server_stops_without_a_free_descriptor",
        ])
        .env(CHILD, "1")
        .spawn()
        .unwrap();
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if start.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("the accept thread still waits");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(status.success());
}

fn stop_without_a_free_descriptor() {
    #[repr(C)]
    struct Limit {
        current: u64,
        maximum: u64,
    }
    unsafe extern "C" {
        fn getrlimit(resource: i32, limit: *mut Limit) -> i32;
        fn setrlimit(resource: i32, limit: *const Limit) -> i32;
    }
    const RLIMIT_NOFILE: i32 = 7;
    for bind in [Server::bind, Server::bind_picker] {
        let server = bind(&super::tests::root()).unwrap();
        // accept takes its descriptor before it waits, so the limit may only fall once the thread waits.
        while !accept_thread_waits() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let mut limit = Limit {
            current: 0,
            maximum: 0,
        };
        // SAFETY: The kernel reads or writes one initialized Limit, which outlives each call.
        unsafe {
            assert_eq!(getrlimit(RLIMIT_NOFILE, &mut limit), 0);
            let none = Limit {
                current: 0,
                maximum: limit.maximum,
            };
            assert_eq!(setrlimit(RLIMIT_NOFILE, &none), 0);
        }
        let refused = std::fs::File::open("/dev/null").is_err();
        drop(server);
        // SAFETY: As above.
        assert_eq!(unsafe { setrlimit(RLIMIT_NOFILE, &limit) }, 0);
        assert!(refused, "the process still had a free descriptor");
    }
}

fn accept_thread_waits() -> bool {
    std::fs::read_dir("/proc/self/task").unwrap().any(|task| {
        // A thread of the test harness can end meanwhile.
        std::fs::read_to_string(task.unwrap().path().join("stat"))
            .is_ok_and(|stat| stat.contains("(flea-ipc) S"))
    })
}
