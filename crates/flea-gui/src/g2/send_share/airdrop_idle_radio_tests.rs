// awdl0 up in the kernel with nothing receiving: the menu sends, and Receiving still reads off.
use super::*;

const IDLE: &str = r#"{"event":"status","backend":"native","ready":true,"radio":"on","receiving":false,"audience":"everyone","name":"host","configured_dir":"/d"}"#;

fn idle() -> AirDrop {
    let mut air = ready();
    air.status = cli::status(IDLE);
    air
}

#[test]
fn a_radio_that_is_up_browses_and_sends_without_turn_on() {
    let i18n = english();
    let mut air = idle();
    assert!(air.sendable() && air.ready());
    let (browse, _) = started(&air.menu_opened(1, &Seen::default()), Proc::Browse)
        .expect("the open menu lists devices at once");
    air.line(
        Proc::Browse,
        browse,
        r#"{"event":"peer","id":"86:08:04:8a:2b:f4","name":"A Mac","phone":false}"#,
        2,
        &i18n,
    );
    assert_eq!(air.devices().len(), 1);
    let wire = Lines::default();
    let said = air.send(&wire, "86:08:04:8a:2b:f4", &["/a".into()], 41, &i18n);
    assert!(matches!(&said[..], [Act::Say(_, false)]), "{said:?}");
    assert_eq!(wire.0.borrow().len(), 1);
}

#[test]
fn a_radio_that_is_up_does_not_read_as_receiving() {
    let mut air = idle();
    assert!(!air.on());
    assert!(!air.page("/d", "h").receiving);
    assert!(!air.watch(), "nothing polls for it");
    assert_eq!(air.turn_off(), [], "there is no receiver to stop");
    // The menu stays on Turn On until the next status says otherwise.
    assert!(!air.sendable());
}

#[test]
fn receiving_on_still_starts_the_radio_and_the_receiver() {
    let i18n = english();
    let mut air = idle();
    let acts = air.turn_on("/d", &i18n, &Seen::default());
    let (radio, argv) = started(&acts, Proc::Radio).expect("the radio starts");
    // The daemon lets it join whoever browses, so there is no one to wait for.
    assert!(!argv.contains(&"--retry-busy".to_string()), "{argv:?}");
    assert!(air.page("/d", "h").receiving);
    let up = r#"{"event":"ready","interface":"awdl0"}"#;
    let acts = air.line(Proc::Radio, radio, up, 0, &i18n);
    assert!(started(&acts, Proc::Receive).is_some());
}

#[test]
fn receiving_turned_on_in_one_window_keeps_the_browse_of_another() {
    let i18n = english();
    let (mut menu, mut settings) = (idle(), idle());
    started(&menu.menu_opened(1, &Seen::default()), Proc::Browse).expect("the menu browses");
    // The browse takes no lock, so the other window sees a free radio.
    let acts = settings.turn_on("/d", &i18n, &Seen::default());
    let (radio, _) = started(&acts, Proc::Radio).expect("the radio starts beside it");
    let up = r#"{"event":"ready","interface":"awdl0"}"#;
    let acts = settings.line(Proc::Radio, radio, up, 0, &i18n);
    assert!(started(&acts, Proc::Receive).is_some());
    let mut seen = Seen::default();
    seen.radio = Radio::On;
    let acts = menu.look(&seen);
    assert!(!acts.contains(&Act::Stop(Proc::Browse)), "{acts:?}");
    assert!(menu.browsing && menu.sendable());
}

#[test]
fn an_external_receiver_still_reads_as_receiving_with_the_radio_up() {
    let mut air = ready();
    air.status = cli::status(&IDLE.replace("\"receiving\":false", "\"receiving\":true"));
    assert!(air.on() && air.sendable() && !air.idle_radio());
    assert!(air.page("/d", "h").receiving);
    assert_eq!(air.turn_off(), [Act::StopReceiver, Act::Refresh]);
}

#[test]
fn a_radio_that_is_off_keeps_turn_on() {
    let mut air = ready();
    air.status = cli::status(&IDLE.replace("\"on\"", "\"off\""));
    assert!(!air.sendable());
    assert!(started(&air.menu_opened(1, &Seen::default()), Proc::Browse).is_none());
}

#[test]
fn this_windows_radio_going_down_forgets_what_the_status_said() {
    let (mut air, _) = on_with_menu();
    air.status = cli::status(IDLE);
    assert!(!air.idle_radio(), "its own radio comes first");
    air.turn_off();
    assert!(!air.sendable());
}
