use super::{version::Version, CheckResult, Kind, State};
use std::cmp::Ordering;
use std::path::Path;
use std::process::Stdio;

const OPR_PACKAGE: &str = "flea";
const RELEASE_PACKAGE: &str = "flea-bin";
const NIGHTLY_PACKAGE: &str = "flea-nightly";

pub(super) struct Package {
    pub kind: Kind,
    pub installed: Option<String>,
    pub described: bool,
}

pub(super) fn detect(exe: &Path) -> Option<Package> {
    let owner = owner(exe)?;
    let described = run("pacman", &["-Qi", &owner]).filter(|ran| ran.code == 0);
    let (installed, signed) = described
        .as_ref()
        .map(|ran| package_info(&ran.stdout))
        .unwrap_or_default();
    Some(Package {
        kind: kind_for(&owner, signed),
        installed: installed.filter(|v| Version::package(v).is_some()),
        described: described.is_some(),
    })
}

fn owner(exe: &Path) -> Option<String> {
    let ran = run("pacman", &["-Qqo", exe.to_str()?])?;
    (ran.code == 0).then(|| owner_from(&ran.stdout)).flatten()
}

pub(super) fn stable_offer(switch: bool) -> Result<Option<String>, &'static str> {
    if !switch {
        return repo_latest(OPR_PACKAGE);
    }
    let why = "pacman could not find the Stable Flea package";
    let repo = run("pacman", &["-Si", OPR_PACKAGE])
        .filter(|ran| ran.code == 0)
        .ok_or(why)?;
    package_info(&repo.stdout).0.map(Some).ok_or(why)
}

pub(super) fn from_source(
    kind: Kind,
    installed: Option<String>,
    latest: Result<Option<String>, &'static str>,
) -> CheckResult {
    let latest = match latest {
        Ok(latest) => latest,
        Err(why) => return CheckResult::failed(kind, installed, why),
    };
    let Some(have) = installed.as_deref() else {
        return CheckResult::failed(
            kind,
            None,
            "the installed Flea reports a version this check cannot compare",
        );
    };
    let Some(offer) = latest else {
        return CheckResult::new(State::Current, kind, installed, None);
    };
    if !valid_version(&offer) {
        return CheckResult::failed(
            kind,
            installed,
            "the package source answered with a version this check cannot compare",
        );
    }
    let order = run("vercmp", &[&offer, have])
        .filter(|ran| ran.code == 0)
        .and_then(|ran| vercmp_order(&ran.stdout));
    decide(kind, installed, offer, order)
}

fn valid_version(text: &str) -> bool {
    Version::package(text).is_some_and(|version| !version.is_nightly())
}

fn decide(
    kind: Kind,
    installed: Option<String>,
    offer: String,
    order: Option<Ordering>,
) -> CheckResult {
    let state = match order {
        Some(Ordering::Greater) => State::Available,
        Some(_) => State::Current,
        None => State::Failed("the two versions could not be compared"),
    };
    CheckResult::new(state, kind, installed, Some(offer))
}

// Sample input: "1\n".
fn vercmp_order(text: &str) -> Option<Ordering> {
    let value: i64 = text.trim().parse().ok()?;
    Some(value.cmp(&0))
}

// checkupdates exits 0 with updates, 2 with none and 1 on an error, and syncs its own database copy.
fn repo_latest(package: &str) -> Result<Option<String>, &'static str> {
    const UPDATES: i32 = 0;
    const NO_UPDATES: i32 = 2;
    let why = "the package mirrors could not be asked for a newer Flea";
    let ran = run("checkupdates", &[]).ok_or(why)?;
    match ran.code {
        UPDATES => checkupdates_version(&ran.stdout, package),
        NO_UPDATES => Ok(None),
        _ => Err(why),
    }
}

struct Ran {
    code: i32,
    stdout: String,
}

// A read-only query under the C locale, because pacman translates the field names -Qi prints.
fn run(program: &str, args: &[&str]) -> Option<Ran> {
    let output = crate::backend::locale::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    // A child killed by a signal has no exit code, which reads as a failure like any other.
    let code = output.status.code().unwrap_or(-1);
    Some(Ran {
        code,
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
    })
}

// Sample input: "flea\n"
fn owner_from(text: &str) -> Option<String> {
    let name = text.trim();
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "@._+-".contains(c);
    if name.starts_with('-') || name.is_empty() || !name.chars().all(allowed) {
        return None;
    }
    Some(name.to_string())
}

// Sample input: "Name            : flea\nVersion         : 0.3.2-1\nValidated By    : Signature\n"
fn package_info(text: &str) -> (Option<String>, bool) {
    let mut version = None;
    let mut signed = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "Version" => version = Some(value.trim().to_string()),
            // One or more methods separated by two spaces, such as "SHA-256 Sum  Signature".
            "Validated By" => signed = value.split_whitespace().any(|method| method == "Signature"),
            _ => {}
        }
    }
    (version, signed)
}

// Signed flea and flea-nightly are managed packages. flea-bin is a prebuilt release.
fn kind_for(owner: &str, signed: bool) -> Kind {
    match owner {
        OPR_PACKAGE if signed => Kind::Opr,
        RELEASE_PACKAGE => Kind::Release,
        NIGHTLY_PACKAGE => Kind::PacmanNightly,
        _ => Kind::Local,
    }
}

// Sample input: "linux 6.16.8-1 -> 6.16.9-1\nflea 0.3.2-1 -> 0.3.3-1\n"
fn checkupdates_version(text: &str, package: &str) -> Result<Option<String>, &'static str> {
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if words.next() != Some(package) {
            continue;
        }
        match (
            words.next(),
            words.next(),
            words.next(),
            words.next(),
            words.next(),
        ) {
            (Some(_), Some("->"), Some(newer), None, None) => return Ok(Some(newer.to_owned())),
            (Some(_), Some("->"), Some(_), Some("[ignored]"), None) => {}
            _ => return Err("checkupdates returned a malformed row for Flea"),
        }
    }
    Ok(None)
}

#[cfg(test)]
#[path = "package_tests.rs"]
mod package_tests;
