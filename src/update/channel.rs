use crate::jsondoc::Json;
use crate::uistore::Store;
pub use flea::build_info::ReleaseChannel as Channel;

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

pub(super) fn read() -> Preference {
    let doc = Store::user()
        .map(|store| store.read())
        .unwrap_or(Json::Null);
    Preference::resolve(&doc, flea::build_info::channel())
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
}
