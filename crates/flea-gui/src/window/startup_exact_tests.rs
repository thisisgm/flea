use super::*;

#[test]
fn a_folder_that_is_not_utf8_survives_the_launch_and_a_new_window() {
    use std::os::unix::ffi::OsStrExt;
    let raw = Path::new(OsStr::from_bytes(b"/d\xff/f\xfe"));
    let text = flea::bytename::path_text;
    let mut args = Arguments {
        select: Some(text(Path::new(OsStr::from_bytes(b"f\xfe"))).into_owned()),
        ..Default::default()
    };
    args.absolutize(raw.parent().unwrap());
    assert_eq!(args.select.as_deref(), Some(&*text(raw)));
    assert_eq!(args.path.as_deref(), Some(&*text(raw.parent().unwrap())));
    let command = new_window_command(&text(raw));
    let sent: Vec<_> = command.get_args().collect();
    assert_eq!(
        sent,
        [OsStr::new("--gui"), OsStr::new("--"), raw.as_os_str()]
    );
}
