use super::*;
use crate::backend::testdir::TestDir;
use crate::bytename::ExactText as _;
use std::os::unix::ffi::OsStrExt;

#[test]
fn stock_taildrop_has_literal_paths_and_omarchy_keeps_its_original_argument_order() {
    let fixture = TestDir::new("taildrop-sender");
    let path = Some(fixture.path().as_os_str());
    let stock = fixture.script(STOCK, "#!/bin/sh\nprintf '%s\\000' \"$@\"\n");
    let raw = fixture.path().join(OsStr::from_bytes(b"a name;\xff"));
    let paths = [raw.exact_text().into_owned()];
    let peer = "fd7a:115c:a1e0::1";
    let mut command = command_in(peer, &paths, path).unwrap();
    assert_eq!(command.get_program(), stock.as_os_str());
    let output = command.output().unwrap();
    assert!(output.status.success());
    let mut expected = b"file\0cp\0--\0".to_vec();
    expected.extend(raw.as_os_str().as_bytes());
    expected.extend(b"\0[fd7a:115c:a1e0::1]:\0");
    assert_eq!(output.stdout, expected);

    let oem = fixture.script(OMARCHY, "#!/bin/sh\nprintf '%s\\000' \"$@\"\n");
    let mut command = command_in(peer, &paths, path).unwrap();
    assert_eq!(command.get_program(), oem.as_os_str());
    let mut expected = peer.as_bytes().to_vec();
    expected.push(0);
    expected.extend(raw.as_os_str().as_bytes());
    expected.push(0);
    assert_eq!(command.output().unwrap().stdout, expected);
}

#[test]
fn stock_targets_accept_hostnames_and_reject_arguments_that_are_not_peers() {
    assert_eq!(
        stock_target("phone.tail.ts.net").unwrap(),
        "phone.tail.ts.net:"
    );
    assert_eq!(stock_target("100.64.0.1").unwrap(), "100.64.0.1:");
    assert_eq!(
        stock_target("[fd7a:115c:a1e0::1]").unwrap(),
        "[fd7a:115c:a1e0::1]:"
    );
    for peer in [
        "",
        "--help",
        "phone:/file",
        "two words",
        "100.64.0.1:",
        "phone\n",
    ] {
        assert_eq!(
            stock_target(peer).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
    }
    assert_eq!(
        command_in("phone", &[], None).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
}

#[test]
fn only_the_alias_an_older_window_made_is_a_gui_sender() {
    assert!(is_gui_sender("/run/user/1000/flea/taildrop-0a/flea-taildrop-send"));
    assert!(!is_gui_sender("/usr/bin/flea"));
}
