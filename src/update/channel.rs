use crate::jsondoc::Json;
use crate::uistore::Store;
pub use flea::build_info::ReleaseChannel as Channel;
use std::io::ErrorKind;

// Sample input: "stable" or "nightly".
pub(super) fn parse(text: &str) -> Option<Channel> {
    match text {
        "stable" => Some(Channel::Stable),
        "nightly" => Some(Channel::Nightly),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Preference {
    pub channel: Channel,
    pub set_by_user: bool,
}

impl Preference {
    // Sample input: {"updates":{"channel":"nightly","channelSetByUser":true}}.
    pub fn resolve(doc: &Json, build: Channel) -> Self {
        if let Some(updates) = doc.get("updates") {
            if updates.get("channelSetByUser").and_then(Json::as_bool) == Some(true) {
                if let Some(channel) = updates
                    .get("channel")
                    .and_then(Json::as_str)
                    .and_then(parse)
                {
                    return Self {
                        channel,
                        set_by_user: true,
                    };
                }
            }
        }
        Self {
            channel: build,
            set_by_user: false,
        }
    }

    pub fn status(self) -> String {
        let source = if self.set_by_user { "user" } else { "default" };
        format!("{} ({source})", self.channel)
    }
}

pub(super) fn read() -> Result<Preference, String> {
    let store = Store::user()?;
    let preference = read_from(&store, flea::build_info::channel())?;
    if !preference.set_by_user {
        // The store also defaults when it cannot inspect the parent of ui.json.
        let path = crate::uistore::state_home()?.join("flea/ui.json");
        if let Err(error) = path.symlink_metadata() {
            if error.kind() != ErrorKind::NotFound {
                return Err(format!("could not inspect {}: {error}", path.display()));
            }
        }
    }
    Ok(preference)
}

pub(super) fn read_from(store: &Store, build: Channel) -> Result<Preference, String> {
    let (doc, failed) = store.read_checked();
    if failed {
        return Err("could not read the update channel preference in ui.json".into());
    }
    Ok(Preference::resolve(&doc, build))
}

pub(super) fn ensure(track: Channel, preference: Preference) -> Result<(), String> {
    if preference.channel != track {
        return Err("the selected update channel changed while preparing the update".into());
    }
    Ok(())
}

pub(super) fn write(store: &Store, channel: Channel) -> Result<Preference, String> {
    let doc = store.update(&crate::jsondoc::parse(&format!(
        r#"{{"updates":{{"channel":"{channel}","channelSetByUser":true}}}}"#
    ))?)?;
    Ok(Preference::resolve(&doc, flea::build_info::channel()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{jsondoc, uistate};

    #[test]
    fn channel_resolution_uses_the_build_until_the_user_selects_a_track() {
        for build in [Channel::Stable, Channel::Nightly] {
            for selected in [Channel::Stable, Channel::Nightly] {
                for set in [true, false] {
                    let doc = jsondoc::parse(&format!(
                        r#"{{"updates":{{"channel":"{selected}","channelSetByUser":{set}}}}}"#
                    ))
                    .unwrap();
                    let resolved = Preference::resolve(&doc, build);
                    assert_eq!(resolved.channel, if set { selected } else { build });
                    assert_eq!(resolved.set_by_user, set);
                }
            }
        }
    }

    #[test]
    fn channel_state_round_trips_without_a_schema_bump() {
        let old = uistate::from_file(r#"{"updates":{"autoCheck":false}}"#);
        let updates = old.get("updates").unwrap();
        assert_eq!(updates.get("channel").unwrap().as_str(), Some("stable"));
        assert_eq!(updates.get("channelSetByUser"), Some(&Json::Bool(false)));
        let patch =
            jsondoc::parse(r#"{"updates":{"channel":"nightly","channelSetByUser":true}}"#).unwrap();
        let updated = uistate::patched(&old, &patch).unwrap();
        let reopened = uistate::from_file(&jsondoc::render(&updated));
        assert_eq!(old.get("stateVersion").and_then(Json::as_f64), Some(4.0));
        assert_eq!(old.get("stateVersion"), reopened.get("stateVersion"));
        assert_eq!(
            Preference::resolve(&reopened, Channel::Stable).status(),
            "nightly (user)"
        );
        assert_eq!(
            reopened.get("updates").unwrap().get("autoCheck"),
            Some(&Json::Bool(false))
        );
        assert!(uistate::patched(
            &old,
            &jsondoc::parse(r#"{"updates":{"channel":"preview"}}"#).unwrap()
        )
        .is_err());
    }

    #[test]
    fn channel_read_distinguishes_missing_corrupt_and_unreadable_state() {
        let root = crate::backend::testdir::TestDir::new("channel-read");
        let store = Store::at(root.path(), root.path());
        assert_eq!(
            read_from(&store, Channel::Nightly).unwrap().status(),
            "nightly (default)"
        );
        root.dir("flea");
        let path = root.file("flea/ui.json", "{");
        assert!(read_from(&store, Channel::Nightly)
            .unwrap_err()
            .contains("ui.json"));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(read_from(&store, Channel::Nightly)
            .unwrap_err()
            .contains("ui.json"));
    }
}
