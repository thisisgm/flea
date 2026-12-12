use std::cmp::Ordering;

const COMMIT_HEX_DIGITS: usize = 7;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum NightlyBuild {
    Commit(u32),
    Run(u64),
}

impl NightlyBuild {
    // Sample input: "142" for a run or "abcdef0" for a commit.
    fn parse(text: &str) -> Option<Self> {
        if text.len() == COMMIT_HEX_DIGITS && text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return u32::from_str_radix(text, 16).ok().map(Self::Commit);
        }
        if text.len() < COMMIT_HEX_DIGITS {
            return number(text).filter(|&run| run > 0).map(Self::Run);
        }
        None
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Track {
    Nightly(u32, NightlyBuild),
    Stable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Version {
    base: [u64; 3],
    track: Track,
    revision: Option<u64>,
}

impl Version {
    // Sample input: "0.4.4" or "0.4.4-nightly.20261210.abcdef0".
    pub fn release(text: &str) -> Option<Self> {
        match text.split_once("-nightly.") {
            Some((base, stamp)) => Self::new(base, Some(stamp), None),
            None => Self::new(text, None, None),
        }
    }

    // Sample input: "0.4.4-1" or "0.4.4nightly.20261210.abcdef0-2".
    pub fn package(text: &str) -> Option<Self> {
        let (version, revision) = text.rsplit_once('-')?;
        let revision = Some(number(revision)?);
        match version.split_once("nightly.") {
            Some((base, stamp)) => Self::new(base, Some(stamp), revision),
            None => Self::new(version, None, revision),
        }
    }

    // Sample input: ("0.4.4", Some("20261210.142"), Some(2)).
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
                let date: u32 = date.parse().ok()?;
                let (year, month, day) = (date / 10_000, (date / 100) % 100, date % 100);
                if !valid_date(year, month, day) {
                    return None;
                }
                Track::Nightly(date, NightlyBuild::parse(run)?)
            }
        };
        Some(Self {
            base,
            track,
            revision,
        })
    }

    pub fn is_nightly(self) -> bool {
        matches!(self.track, Track::Nightly(..))
    }

    pub fn is_update_for(self, installed: Self) -> bool {
        // The feed selects between distinct commits on the same date.
        if self.base == installed.base
            && matches!(
                (self.track, installed.track),
                (
                    Track::Nightly(date, NightlyBuild::Commit(commit)),
                    Track::Nightly(old_date, NightlyBuild::Commit(old_commit)),
                ) if date == old_date && commit != old_commit
            )
        {
            return true;
        }
        match (self.base, self.track).cmp(&(installed.base, installed.track)) {
            Ordering::Greater => true,
            Ordering::Equal => self
                .revision
                .zip(installed.revision)
                .is_some_and(|(offer, have)| offer > have),
            Ordering::Less => false,
        }
    }
}

pub fn valid_date(year: u32, month: u32, day: u32) -> bool {
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let last_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(leap),
        _ => return false,
    };
    year > 0 && (1..=last_day).contains(&day)
}

// Sample input: "142", a canonical decimal release component.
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
            let first = Version::release(pair[0]).unwrap();
            let second = Version::release(pair[1]).unwrap();
            assert!(second.is_update_for(first));
            assert!(!first.is_update_for(second));
        }
        let first = Version::package("0.4.4nightly.20261210.10-2").unwrap();
        assert!(Version::package("0.4.4nightly.20261210.10-10")
            .unwrap()
            .is_update_for(first));
        assert!(Version::package("0.4.4-1").unwrap().is_update_for(first));
        assert!(!first.is_update_for(Version::release(releases[2]).unwrap()));
    }

    #[test]
    fn update_nightly_compares_commit_stamps_by_date_and_identity() {
        let commit = |stamp| Version::release(&format!("0.4.4-nightly.{stamp}")).unwrap();
        let installed = commit("20261210.abcdef0");
        for (stamp, available) in [
            ("20261209.ffffff0", false),
            ("20261210.ABCDEF0", false),
            ("20261210.0111111", true),
            ("20261210.fffffff", true),
            ("20261210.142", true),
            ("20261211.0000000", true),
        ] {
            assert_eq!(commit(stamp).is_update_for(installed), available, "{stamp}");
        }
        let numeric_commit = commit("20261210.1234567");
        assert_eq!(
            numeric_commit.track,
            Track::Nightly(20_261_210, NightlyBuild::Commit(0x1234567))
        );
        assert!(installed.is_update_for(numeric_commit));
        assert_eq!(
            NightlyBuild::parse("0123456"),
            Some(NightlyBuild::Commit(0x0123456))
        );
        assert_eq!(NightlyBuild::parse("1"), Some(NightlyBuild::Run(1)));
        assert_eq!(
            NightlyBuild::parse("999999"),
            Some(NightlyBuild::Run(999_999))
        );
        let package = |version| Version::package(version).unwrap();
        let installed = package("0.4.4nightly.20261210.abcdef0-2");
        assert!(package("0.4.4nightly.20261210.ABCDEF0-3").is_update_for(installed));
        assert!(!package("0.4.4nightly.20261210.ABCDEF0-1").is_update_for(installed));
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
            "0.4.4-nightly.20261301.42",
            "0.4.4-nightly.20260431.42",
            "0.4.4-nightly.20261200.42",
            "0.4.4-nightly.21000229.42",
            "0.4.4-nightly.20261210.0",
            "0.4.4-nightly.20261210.09",
            "0.4.4-nightly.20261210.12345678",
            "0.4.4-nightly.20261210.abcdef",
            "0.4.4-nightly.20261210.abcdef00",
            "0.4.4-nightly.20261210.abcdefg",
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
        assert!(Version::release("0.4.4-nightly.20000229.42").is_some());
    }
}
