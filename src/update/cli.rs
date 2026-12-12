use super::{apply, channel, machine, Channel, Install, State, FAILED};
use crate::uistore::Store;

#[derive(Debug, Eq, PartialEq)]
enum Action {
    Channel(Option<Channel>),
    Check {
        channel: Option<Channel>,
        json: bool,
    },
    Install,
    Relaunch,
}

// Sample input: ["--update", "check", "--channel", "nightly", "--json"].
fn parse(args: &[String]) -> Result<Option<Action>, &'static str> {
    let mut words = args.iter().map(String::as_str);
    match (words.next(), words.next()) {
        (Some("--channel"), None) => Ok(Some(Action::Channel(None))),
        (Some("--channel"), Some(track)) if words.next().is_none() => channel::parse(track)
            .map(|track| Some(Action::Channel(Some(track))))
            .ok_or("--channel takes stable or nightly"),
        (Some("--channel"), Some(_)) => Err("--channel takes one channel"),
        (Some("--update"), None) => Ok(Some(Action::Install)),
        (Some("--update"), Some("relaunch")) if words.next().is_none() => {
            Ok(Some(Action::Relaunch))
        }
        (Some("--update"), Some("check")) => {
            let mut track = None;
            let mut json = false;
            while let Some(word) = words.next() {
                match word {
                    "--channel" if track.is_none() => {
                        track = Some(
                            words
                                .next()
                                .and_then(channel::parse)
                                .ok_or("--channel takes stable or nightly")?,
                        );
                    }
                    "--json" if !json => json = true,
                    _ => return Err("--update check accepts one --channel and one --json"),
                }
            }
            Ok(Some(Action::Check {
                channel: track,
                json,
            }))
        }
        (Some("--update"), _) => Err("--update takes nothing, check, or relaunch"),
        _ => Ok(None),
    }
}

pub fn run(args: &[String]) -> Option<i32> {
    let action = parse(args).unwrap_or_else(|error| crate::usage(error))?;
    let result = match action {
        Action::Channel(None) => channel::read().map(|preference| println!("{}", preference.status())),
        Action::Channel(Some(track)) => Store::user()
            .and_then(|store| channel::write(&store, track))
            .map(|preference| {
                println!("{}", preference.status());
                if preference.channel != flea::build_info::channel() {
                    eprintln!("flea: on managed OPR, Nightly package, or standalone installs, run flea --update to switch channels");
                }
            }),
        Action::Check { channel, json } => {
            let install = Install::detect();
            let track = channel.map_or_else(|| super::channel::read().map(|p| p.channel), Ok);
            let (track, report, detail) = match track {
                Ok(track) => (Some(track), install.check(track), None),
                Err(detail) => (
                    None,
                    super::CheckResult::failed(
                        install.kind,
                        install.installed,
                        "could not read the saved update channel preference",
                    ),
                    Some(detail),
                ),
            };
            if json {
                println!(
                    "{}",
                    report.json(track, flea::build_info::channel(), detail.as_deref())
                );
            } else {
                println!("{}", report.line());
            }
            if let State::Failed(why) = report.state {
                eprintln!("flea: {}", detail.as_deref().unwrap_or(why));
            }
            return Some(report.status());
        }
        Action::Install => channel::read().and_then(|preference| {
            apply::install(&Install::detect(), preference.channel, |state| {
                if *state == machine::State::RestartRequired {
                    eprintln!("flea: restart to use the installed release");
                }
            })
        }),
        Action::Relaunch => Install::detect().relaunch(),
    };
    Some(match result {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("flea: {why}");
            FAILED
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testdir::TestDir;

    fn cli(words: &[&str]) -> Result<Option<Action>, &'static str> {
        parse(&words.iter().map(|word| (*word).into()).collect::<Vec<_>>())
    }

    #[test]
    fn channel_cli_accepts_only_a_bare_query_or_a_known_channel() {
        assert_eq!(cli(&["--channel"]), Ok(Some(Action::Channel(None))));
        assert_eq!(
            cli(&["--channel", "nightly"]),
            Ok(Some(Action::Channel(Some(Channel::Nightly))))
        );
        for words in [
            &["--channel", "preview"][..],
            &["--channel", "stable", "--json"],
            &["--channel", "--backend"],
        ] {
            assert!(cli(words).is_err());
        }
    }

    #[test]
    fn update_cli_checks_parse_json_and_channel_in_either_order() {
        let expected = Ok(Some(Action::Check {
            channel: Some(Channel::Stable),
            json: true,
        }));
        assert_eq!(
            cli(&["--update", "check", "--json", "--channel", "stable"]),
            expected
        );
        assert_eq!(
            cli(&["--update", "check", "--channel", "stable", "--json"]),
            expected
        );
        for words in [
            &["--update", "check", "--channel"][..],
            &["--update", "check", "--json", "--json"],
            &[
                "--update",
                "check",
                "--channel",
                "nightly",
                "--channel",
                "stable",
            ],
            &["--update", "check", "--backend"],
        ] {
            assert!(cli(words).is_err());
        }
    }

    #[test]
    fn channel_cli_patch_persists_both_keys_without_replacing_other_settings() {
        let root = TestDir::new("channel-cli");
        let store = Store::at(&root.dir("state"), &root.dir("config"));
        store
            .update(&crate::jsondoc::parse(r#"{"updates":{"autoCheck":false}}"#).unwrap())
            .unwrap();
        assert_eq!(
            channel::write(&store, Channel::Nightly).unwrap().status(),
            "nightly (user)"
        );
        let doc = store.read();
        let updates = doc.get("updates").unwrap();
        assert_eq!(updates.get("autoCheck").unwrap().as_bool(), Some(false));
        assert_eq!(
            updates.get("channelSetByUser").unwrap().as_bool(),
            Some(true)
        );
        assert_eq!(updates.get("channel").unwrap().as_str(), Some("nightly"));
    }

    #[test]
    fn update_cli_json_preserves_machine_fields_and_an_explicit_switch() {
        let report = super::super::CheckResult::new(
            State::Switch,
            super::super::Kind::PacmanNightly,
            Some("0.4.4nightly.20261210.142-1".into()),
            Some("0.4.3-1".into()),
        );
        assert_eq!(
            report.line(),
            "switch pacman_nightly 0.4.4nightly.20261210.142-1 0.4.3-1"
        );
        assert_eq!(report.status(), 0);
        let json = report.json(Some(Channel::Stable), Channel::Nightly, None);
        let doc = crate::jsondoc::parse(&json).unwrap();
        for (key, expected) in [
            ("channel", "stable"),
            ("build_channel", "nightly"),
            ("state", "switch"),
            ("kind", "pacman_nightly"),
            ("installed", "0.4.4nightly.20261210.142-1"),
            ("latest", "0.4.3-1"),
        ] {
            assert_eq!(doc.get(key).unwrap().as_str(), Some(expected));
        }
    }
}
