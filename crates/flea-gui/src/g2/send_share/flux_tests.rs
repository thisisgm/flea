use super::*;
use crate::g2::send_share::seams::{ProviderState, Wire};
use flea::ui_logic_send_share::providers::Facts;

#[path = "flux_recipient_tests.rs"]
mod recipient_tests;
use recipient_tests::{verify_recipient_choices, Labels};

const READY: &str = r#"{"devices":[
    {"id":"phone","name":"Pixel","paired":true,"online":true},
    {"id":"a","name":"mac","paired":true,"online":true},
    {"id":"c","name":"mac","paired":true,"online":true},
    {"id":" raw ","name":"","paired":true,"online":false}
]}"#;

struct Pipe;
impl Wire for Pipe {
    fn send(&self, _: String) -> bool {
        false
    }
}

fn states(on: bool, failed: bool) -> [ProviderState; 1] {
    [ProviderState {
        plugin: Role::Flux.plugin_id().into(),
        enabled: on,
        failed,
    }]
}

fn facts(program: &str) -> Facts {
    Facts {
        installed: vec![Role::Flux],
        flux_command: program.into(),
        ..Facts::default()
    }
}

fn generation(actions: &[Action]) -> u64 {
    actions
        .iter()
        .find_map(|action| match action {
            Action::Run(RunKind::FluxStatus(generation), _) => Some(*generation),
            _ => None,
        })
        .expect("Flux status action")
}

#[test]
fn closes_cancels_and_discards_late_or_superseded_status_replies() {
    let mut sender = ProviderSend::default();
    let facts = facts("/fixture/flux-cli");
    let on = states(true, false);
    let requested = generation(&sender.menu_opened(&Pipe, &facts, Some(&on), &[], 0));
    sender.menu_closed();
    let builds = sender.builds.get();
    assert!(!sender.flux.checking());
    assert!(sender.flux_done(requested, status(READY, 0, "")).is_none());
    assert!(sender.flux.status.peers.is_empty());
    assert_eq!(sender.builds.get(), builds);

    let requested = generation(&sender.menu_opened(&Pipe, &facts, Some(&on), &[], 0));
    assert!(sender
        .menu_opened(&Pipe, &facts, Some(&on), &[], 0)
        .is_empty());
    let next = generation(
        &sender
            .flux_done(requested, status(READY, 0, ""))
            .expect("restart"),
    );
    assert_ne!(requested, next);
    assert!(sender.flux.status.peers.is_empty());
    assert!(sender.flux.checking());
    assert!(sender.flux_done(requested, status(READY, 0, "")).is_none());
    assert_eq!(
        sender.flux_done(next, status("", 124, "")),
        Some(Vec::new())
    );
    assert_eq!(sender.flux.status.code, "timeout");
}

#[test]
fn hides_flux_unless_executable_and_plugin_are_available() {
    let mut sender = ProviderSend::default();
    let on = states(true, false);
    for (facts, states, hidden) in [
        (facts(""), on.clone(), vec![]),
        (facts("/fixture/flux-cli"), states(false, false), vec![]),
        (facts("/fixture/flux-cli"), states(true, true), vec![]),
        (facts("/fixture/flux-cli"), on.clone(), vec!["flux".into()]),
    ] {
        assert!(sender
            .menu_opened(&Pipe, &facts, Some(&states), &hidden, 0)
            .is_empty());
        assert!(!sender.row_on(Role::Flux));
    }
    let requested =
        generation(&sender.menu_opened(&Pipe, &facts("/fixture/flux-cli"), Some(&on), &[], 0));
    sender.states_changed(Some(&states(false, false)), &[]);
    assert!(sender.flux_done(requested, status(READY, 0, "")).is_none());
    assert!(sender.flux.status.peers.is_empty());
}

#[gpui::test]
fn real_flux_worker_decodes_large_status_sends_files_and_reports_exit(
    cx: &mut gpui::TestAppContext,
) {
    let large = format!(r#"{{"unrelated":"{}","#, "x".repeat(1024 * 1024));
    verify_recipient_choices(
        cx,
        &(large + &READY[1..]),
        &["phone", "a", "c", " raw "],
        (500., 14),
        Labels::Whole,
        true,
    );
}

#[gpui::test]
fn flux_recipient_choices_stay_distinct_with_literal_codes_and_after_elision(
    cx: &mut gpui::TestAppContext,
) {
    let literal_name = r#"{"devices":[
        {"id":"a","name":"mac","paired":true,"online":true},
        {"id":"c","name":"mac","paired":true,"online":true},
        {"id":"d","name":"[e40c292c] mac","paired":true,"online":true}
    ]}"#;
    let literal_code = r#"{"devices":[
        {"id":"a","name":"","paired":true,"online":true},
        {"id":"b","name":"[e40c292c]","paired":true,"online":true}
    ]}"#;
    let prefix = "W".repeat(100);
    let shared_prefix = format!(
        r#"{{"devices":[
            {{"id":"a","name":"{prefix}A","paired":true,"online":true}},
            {{"id":"b","name":"{prefix}B","paired":true,"online":true}}
        ]}}"#
    );
    verify_recipient_choices(
        cx,
        literal_name,
        &["a", "c", "d"],
        (500., 14),
        Labels::Whole,
        false,
    );
    verify_recipient_choices(
        cx,
        literal_code,
        &["a", "b"],
        (500., 14),
        Labels::Whole,
        false,
    );
    verify_recipient_choices(
        cx,
        &shared_prefix,
        &["a", "b"],
        (200., 14),
        Labels::Elided,
        false,
    );
}

#[gpui::test]
fn offline_flux_recipients_keep_complete_codes_at_supported_text_sizes(
    cx: &mut gpui::TestAppContext,
) {
    let same_name = r#"{"devices":[
        {"id":"a","name":"mac","paired":true,"online":false},
        {"id":"b","name":"mac","paired":true,"online":false}
    ]}"#;
    verify_recipient_choices(
        cx,
        same_name,
        &["a", "b"],
        (200., 20),
        Labels::Codes(&["[e40c292c]", "[e70c2de5]"]),
        false,
    );
    let adjacent_codes = r#"{"devices":[
        {"id":"costarring","name":"costarring","paired":true,"online":false},
        {"id":"liquid","name":"liquid","paired":true,"online":false}
    ]}"#;
    verify_recipient_choices(
        cx,
        adjacent_codes,
        &["costarring", "liquid"],
        (200., 14),
        Labels::Codes(&["[5e4daa9d]", "[5e4daa9e]"]),
        false,
    );
    verify_recipient_choices(
        cx,
        same_name,
        &["a", "b"],
        (100., 20),
        Labels::Disabled,
        false,
    );
}
