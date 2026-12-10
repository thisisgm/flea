use super::{worker::Worker, Sources, State, FALLBACK_FAMILY, TICK};
use crate::presentation::{
    face,
    fixture::Fixture,
    source::{Inputs, GTK_CSS, INPUT_CAP},
};
use std::{
    cell::Cell,
    fs,
    os::unix::fs::symlink,
    process::Command,
    sync::{Arc, Mutex},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Overlay {
    Ok,
    Oversize,
    StatErr,
}

#[test]
fn input_report_model_matches_failure_streaks_and_required_updates() {
    use Overlay::{Ok, Oversize, StatErr};
    let steps = [
        (false, Ok),
        (false, Oversize),
        (false, Oversize),
        (true, Oversize),
        (true, StatErr),
        (false, StatErr),
        (false, StatErr),
        (false, Ok),
        (false, StatErr),
        (false, Oversize),
        (false, Ok),
        (false, Oversize),
        (true, Oversize),
        (false, Oversize),
        (false, Ok),
    ];
    for omarchy in [false, true] {
        let fixture = Fixture::new("input-report-model");
        let dir = fixture.path();
        let marker = dir.join("omarchy");
        if omarchy {
            fixture.mkdir(&marker);
        }
        let required_file = dir.join("colors.toml");
        let font_file = dir.join("shell.toml");
        let sheet = dir.join("gtk.css");
        let next = dir.join("next.css");
        let sources = Sources::at(
            std::array::from_fn(|at| match at {
                0 => required_file.clone(),
                1 => font_file.clone(),
                GTK_CSS => sheet.clone(),
                _ => dir.join("absent"),
            }),
            dir.join("fc-match"),
        )
        .with_omarchy(marker);
        let (sender, stopping) = async_channel::unbounded();
        let resolve = |sources: &Sources, inputs: &Inputs| {
            sources
                .resolve_with(
                    inputs,
                    FALLBACK_FAMILY,
                    None,
                    || Command::new("/usr/bin/false"),
                    face::LAUNCH,
                )
                .0
        };
        let initial = resolve(&sources, &Default::default());
        let mut worker = Worker {
            state: Arc::new(Mutex::new(State {
                current: initial,
                published: 0,
                subscribers: Vec::new(),
                open: true,
            })),
            seen: sources.stamps(),
            sources,
            inputs: Default::default(),
            reported: Default::default(),
            retry: false,
            appearance: None,
            portal: None,
            omarchy,
            watching: None,
            tick: TICK,
            stopping,
            sender,
        };
        let (mut required, mut optional) = (None, None);
        let (mut required_streak, mut optional_streak) = (false, None);
        let (required_logs, optional_logs) = (Cell::new(0), Cell::new(0));
        let (mut want_required, mut want_optional) = (0, 0);
        for (step, (required_err, overlay)) in steps.into_iter().enumerate() {
            if required != Some(required_err) {
                let colors = if required_err {
                    " ".repeat(INPUT_CAP + 1)
                } else {
                    "background = '#223344'\nforeground = '#ffffff'".into()
                };
                fixture.write(&required_file, colors);
                required = Some(required_err);
            }
            if optional != Some(overlay) {
                match overlay {
                    Ok => fixture.write(&next, "@define-color window_bg_color #223344;"),
                    Oversize => fixture.write(&next, " ".repeat(INPUT_CAP + 1)),
                    StatErr => {
                        fixture.check(&next).unwrap();
                        symlink("gtk.css", &next).unwrap();
                    }
                }
                fs::rename(&next, &sheet).unwrap();
                optional = Some(overlay);
            }
            let size = 15 + step;
            fixture.write(&font_file, format!("[font]\nbase-size={size}\n"));
            let stamps = worker.sources.stamps();
            let read = worker.read_inputs(
                &stamps,
                |_| required_logs.set(required_logs.get() + 1),
                |_, _| optional_logs.set(optional_logs.get() + 1),
            );
            if required_err {
                want_required += usize::from(!required_streak);
                assert!(read.is_none(), "step {step}");
            } else {
                let failed = (!omarchy && overlay != Ok).then_some(overlay);
                want_optional += usize::from(failed.is_some() && failed != optional_streak);
                optional_streak = failed;
                let (inputs, optional_failed) = read.expect("required inputs are readable");
                assert_eq!(optional_failed, failed.is_some(), "step {step}");
                let snapshot = resolve(&worker.sources, &inputs);
                assert_eq!(snapshot.fonts.base, size as u32, "step {step}");
            }
            required_streak = required_err;
            assert_eq!(required_logs.get(), want_required, "step {step}");
            assert_eq!(optional_logs.get(), want_optional, "step {step}");
        }
        assert_eq!(want_required, 2);
        assert_eq!(want_optional, if omarchy { 0 } else { 5 });
        fixture.cleanup();
    }
}
