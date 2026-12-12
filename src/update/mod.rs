mod apply;
mod archive;
mod backup;
mod channel;
mod cli;
mod feed;
mod machine;
mod package;
mod standalone;
mod transport;

use crate::jsondoc::{self, Json};
use channel::Channel;
pub use cli::run;
use feed::{Artifact, Release};
use flea::update_local::{version, workdir};
use version::Version;

const AVAILABLE: i32 = 0;
const FAILED: i32 = 2;
const NOTHING_TO_INSTALL: i32 = 3;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Opr,
    PacmanNightly,
    Standalone,
    Release,
    Local,
    Unowned,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Opr => "opr",
            Kind::PacmanNightly => "pacman_nightly",
            Kind::Standalone => "standalone",
            Kind::Release => "release",
            Kind::Local => "local",
            Kind::Unowned => "unowned",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Available,
    Switch,
    Current,
    Failed(&'static str),
    Unchecked,
}

pub struct CheckResult {
    pub state: State,
    pub kind: Kind,
    pub installed: Option<String>,
    pub latest: Option<String>,
    release: Option<Release>,
    downgrade_warning: bool,
}

impl CheckResult {
    fn new(state: State, kind: Kind, installed: Option<String>, latest: Option<String>) -> Self {
        Self {
            state,
            kind,
            installed,
            latest,
            release: None,
            downgrade_warning: false,
        }
    }

    fn failed(kind: Kind, installed: Option<String>, reason: &'static str) -> Self {
        Self::new(State::Failed(reason), kind, installed, None)
    }

    fn word(&self) -> &'static str {
        match self.state {
            State::Available => "available",
            State::Switch => "switch",
            State::Current => "current",
            State::Failed(_) => "failed",
            State::Unchecked => "unchecked",
        }
    }

    pub fn line(&self) -> String {
        format!(
            "{} {} {} {}",
            self.word(),
            self.kind.word(),
            self.installed.as_deref().unwrap_or("-"),
            self.latest.as_deref().unwrap_or("-")
        )
    }

    pub fn status(&self) -> i32 {
        match self.state {
            State::Available | State::Switch => AVAILABLE,
            State::Failed(_) => FAILED,
            State::Current | State::Unchecked => NOTHING_TO_INSTALL,
        }
    }

    fn json(&self, track: Option<Channel>, build: Channel, detail: Option<&str>) -> String {
        let text = |value: &str| Json::Str(value.to_owned());
        let version = |value: &Option<String>| value.as_deref().map_or(Json::Null, text);
        jsondoc::render_compact(&Json::Obj(vec![
            ("state".into(), text(self.word())),
            ("kind".into(), text(self.kind.word())),
            ("installed".into(), version(&self.installed)),
            ("latest".into(), version(&self.latest)),
            (
                "channel".into(),
                track.map_or(Json::Null, |track| text(track.as_str())),
            ),
            ("build_channel".into(), text(build.as_str())),
            (
                "downgrade_warning".into(),
                Json::Bool(self.downgrade_warning),
            ),
            (
                "notes".into(),
                self.release
                    .as_ref()
                    .and_then(|release| release.notes.as_deref())
                    .map_or(Json::Null, text),
            ),
            (
                "error".into(),
                match self.state {
                    State::Failed(reason) => text(detail.unwrap_or(reason)),
                    _ => Json::Null,
                },
            ),
        ]))
    }
}

struct Install {
    kind: Kind,
    installed: Option<String>,
    described: bool,
    standalone: Option<standalone::Install>,
}

impl Install {
    fn detect() -> Self {
        let exe = std::env::current_exe().ok();
        if let Some(package) = exe.as_deref().and_then(package::detect) {
            return Self {
                kind: package.kind,
                installed: package.installed,
                described: package.described,
                standalone: None,
            };
        }
        let standalone = exe.as_deref().and_then(standalone::Install::detect);
        if let Some(standalone) = standalone {
            Self {
                kind: Kind::Standalone,
                installed: Some(flea::build_info::version().to_owned()),
                described: true,
                standalone: Some(standalone),
            }
        } else {
            Self {
                kind: Kind::Unowned,
                installed: None,
                described: true,
                standalone: None,
            }
        }
    }

    fn build_channel(&self) -> Channel {
        flea::build_info::channel()
    }

    fn check(&self, track: Channel) -> CheckResult {
        let kind = self.kind;
        let installed = self.installed.clone();
        if !self.described {
            return CheckResult::failed(
                kind,
                installed,
                "pacman could not find the package that installed Flea",
            );
        }
        if matches!(kind, Kind::Release | Kind::Local | Kind::Unowned) {
            return CheckResult::new(State::Unchecked, kind, installed, None);
        }
        let switch = track != self.build_channel();
        if kind == Kind::Opr && track == Channel::Stable && !switch {
            return package::from_source(kind, installed, package::stable_offer(false));
        }
        if kind != Kind::Standalone && track == Channel::Stable {
            return self.stable_switch();
        }
        let artifact = if kind == Kind::Standalone {
            Artifact::Tarball
        } else {
            Artifact::Pacman
        };
        let release = match feed::latest(track, artifact) {
            Ok(release) => release,
            Err(reason) => return CheckResult::failed(kind, installed, reason),
        };
        from_release(kind, installed, track, switch, release)
    }

    fn stable_switch(&self) -> CheckResult {
        let installed = self.installed.clone();
        let kind = self.kind;
        match package::stable_offer(true) {
            Ok(Some(offer)) if Version::package(&offer).is_some_and(|v| !v.is_nightly()) => {
                let warning = match backup::needed(None) {
                    Ok(warning) => warning,
                    Err(reason) => return CheckResult::failed(kind, installed, reason),
                };
                let mut result = CheckResult::new(State::Switch, kind, installed, Some(offer));
                result.downgrade_warning = warning;
                result
            }
            Err(reason) => CheckResult::failed(kind, installed, reason),
            _ => CheckResult::failed(
                kind,
                installed,
                "the Stable package reports an invalid version",
            ),
        }
    }

    fn relaunch(&self) -> Result<(), String> {
        self.standalone
            .as_ref()
            .ok_or_else(|| "only a standalone Flea can use the updater to relaunch".to_owned())?
            .relaunch()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

fn from_release(
    kind: Kind,
    installed: Option<String>,
    track: Channel,
    switch: bool,
    release: Release,
) -> CheckResult {
    let compare = if kind == Kind::Standalone {
        Version::release
    } else {
        Version::package
    };
    let have = installed.as_deref().and_then(compare);
    let Some(offer) = Version::release(&release.version) else {
        return CheckResult::failed(kind, installed, "the update has an invalid release version");
    };
    let (offer, latest) = if kind == Kind::PacmanNightly && track == Channel::Nightly {
        let Some(package) = &release.package_version else {
            return CheckResult::failed(
                kind,
                installed,
                "the update has an invalid package version",
            );
        };
        (package.parsed, &package.text)
    } else {
        (offer, &release.version)
    };
    let state = match have.map(|have| offer.is_update_for(have)) {
        _ if switch => State::Switch,
        Some(true) => State::Available,
        Some(false) => State::Current,
        None => {
            return CheckResult::failed(
                kind,
                installed,
                "the installed Flea reports an invalid version",
            )
        }
    };
    let downgrade_warning = if switch && track == Channel::Stable {
        match backup::needed(Some(release.min_state_version)) {
            Ok(warning) => warning,
            Err(reason) => return CheckResult::failed(kind, installed, reason),
        }
    } else {
        false
    };
    let mut report = CheckResult::new(state, kind, installed, Some(latest.clone()));
    report.release = Some(release);
    report.downgrade_warning = downgrade_warning;
    report
}
