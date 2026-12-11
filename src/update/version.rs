use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Track {
    Nightly(u32, u64),
    Stable,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Version {
    base: [u64; 3],
    track: Track,
    revision: Option<u64>,
}

impl Version {
    pub(super) fn release(text: &str) -> Option<Self> {
        match text.split_once("-nightly.") {
            Some((base, stamp)) => Self::new(base, Some(stamp), None),
            None => Self::new(text, None, None),
        }
    }

    pub(super) fn package(text: &str) -> Option<Self> {
        let (version, revision) = text.rsplit_once('-')?;
        let revision = Some(number(revision)?);
        match version.split_once("nightly.") {
            Some((base, stamp)) => Self::new(base, Some(stamp), revision),
            None => Self::new(version, None, revision),
        }
    }

    fn new(base: &str, stamp: Option<&str>, revision: Option<u64>) -> Option<Self> {
        let mut parts = base.split('.');
        let base = [
            number(parts.next()?)?,
            number(parts.next()?)?,
            number(parts.next()?)?,
        ];
        if parts.next().is_some() {
            return None;
        }
        let track = match stamp {
            None => Track::Stable,
            Some(stamp) => {
                let (date, run) = stamp.split_once('.')?;
                if date.len() != 8 || !date.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                Track::Nightly(date.parse().ok()?, number(run)?)
            }
        };
        Some(Self {
            base,
            track,
            revision,
        })
    }

    pub(super) fn is_nightly(self) -> bool {
        matches!(self.track, Track::Nightly(..))
    }

    pub(super) fn release_order(self, other: Self) -> Ordering {
        (self.base, self.track).cmp(&(other.base, other.track))
    }
}

// Stable and Nightly release components use canonical decimal numbers.
fn number(text: &str) -> Option<u64> {
    if (text.len() > 1 && text.starts_with('0')) || !text.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    text.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_versions_order_by_base_track_date_run_and_pkgrel() {
        let releases = [
            "0.4.3",
            "0.4.4-nightly.20261210.9",
            "0.4.4-nightly.20261210.10",
            "0.4.4-nightly.20261211.1",
            "0.4.4",
            "0.4.10",
        ];
        for pair in releases.windows(2) {
            assert!(Version::release(pair[0]).unwrap() < Version::release(pair[1]).unwrap());
        }
        let first = Version::package("0.4.4nightly.20261210.10-2").unwrap();
        assert!(first < Version::package("0.4.4nightly.20261210.10-10").unwrap());
        assert!(first < Version::package("0.4.4-1").unwrap());
        assert_eq!(
            first.release_order(Version::release(releases[2]).unwrap()),
            Ordering::Equal
        );
    }

    #[test]
    fn update_version_grammar_rejects_noncanonical_or_hostile_text() {
        for invalid in [
            "",
            "../0.4.4",
            "v0.4.4",
            "00.4.4",
            "0.4.4+metadata",
            "0.4.4-nightly.2026121.42",
            "0.4.4-nightly.20261210.09",
            "0.4.4-nightly.20261210.abcdef0",
            "0.4.4-nightly.20261210.42/asset",
            "0.4.4-nightly.20261210.42;ls",
            "0.4.4-nightly.20261210.42\n",
            "0.4.4nightly.20261210.42-1",
            "0.4.4-nightly.20261210.42-1",
            "0.4.\u{0664}",
            "0.4.18446744073709551616",
        ] {
            assert!(Version::release(invalid).is_none(), "{invalid:?}");
        }
        assert!(Version::package("0.4.4-nightly.20261210.42-1").is_none());
        assert!(Version::package("0.4.4-1.2").is_none());
    }
}
