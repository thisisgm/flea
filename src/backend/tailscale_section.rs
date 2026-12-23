//! The Tailnet rail section Flea answers itself, with no shell, jq or Python in between.
use super::RUNNING;
use crate::backend::{nearby, nearbytool::Tool, networkaddress};
use flea::jsondoc::Json;
use flea::plugin_runtime::Reply;
use flea::ui_logic_plugin_settings::{schema::Value, wire::Plugin};
use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};

#[path = "tailscale_peers.rs"]
mod peers;
use peers::Machine;

const STEP: Duration = Duration::from_millis(10);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Settings {
    shown: bool,
    offline: bool,
    protocol: String,
    username: String,
}

impl Settings {
    // The listing's values are already clamped to the manifest's own schema.
    fn read(plugin: &Plugin) -> Self {
        let value = |name: &str| {
            plugin
                .settings
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value)
        };
        let on = |name: &str, default| match value(name) {
            Some(Value::Bool(on)) => *on,
            _ => default,
        };
        let text = |name: &str| match value(name) {
            Some(Value::Text(text) | Value::Choice(text)) => text.clone(),
            _ => String::new(),
        };
        Settings {
            shown: on("showInSidebar", true),
            offline: on("showOffline", false),
            protocol: text("protocol"),
            username: Some(text("username").trim().to_owned())
                .filter(|name| networkaddress::valid_login(name))
                .unwrap_or_default(),
        }
    }
}

pub(super) fn answer(plugin: &Plugin) -> Reply {
    answer_in(plugin, None, nearby::LIMIT)
}

fn answer_in(plugin: &Plugin, path: Option<&Path>, limit: Duration) -> Reply {
    let settings = Settings::read(plugin);
    let search = path
        .map(|path| path.as_os_str().to_owned())
        .or_else(|| std::env::var_os("PATH"));
    let installed =
        || flea::runtime_program::find_in(OsStr::new("tailscale"), search.as_deref()).is_some();
    if !settings.shown || !installed() {
        return reply(&settings, &[], true);
    }
    let deadline = Instant::now() + limit;
    let machines = status(path, deadline).and_then(|output| {
        peers::machines(&output, settings.offline, &mut || running(deadline)).ok()
    });
    let mut answer = reply(&settings, machines.as_deref().unwrap_or_default(), false);
    // An empty list may mean every machine is offline, so a reading that failed says so itself.
    if let (None, Json::Obj(fields)) = (machines, &mut answer.message) {
        fields.push(("unread".into(), Json::Bool(true)));
    }
    answer
}

// The host process waits for its workers, so a closing one drops the question at once.
fn running(deadline: Instant) -> bool {
    Instant::now() < deadline && !RUNNING.lock().unwrap_or_else(|p| p.into_inner()).closed
}

// Dropping the tool ends its whole process group.
fn status(path: Option<&Path>, deadline: Instant) -> Option<String> {
    let mut tool = Tool::spawn("tailscale", &["status", "--json"], None, path).ok()?;
    while !tool.ended() {
        if !running(deadline) {
            tool.finish(true);
            return None;
        }
        tool.poll();
        if !tool.ended() {
            std::thread::sleep(STEP);
        }
    }
    let (output, problem) = tool.finish(false);
    problem.is_none().then_some(output)
}

fn text(value: &str) -> Json {
    Json::Str(value.to_owned())
}

fn object(fields: Vec<(&str, Json)>) -> Json {
    Json::Obj(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

struct Addresses {
    sftp: String,
    smb: String,
    ssh: String,
}

fn addresses(settings: &Settings, machine: &Machine) -> Addresses {
    let host = machine.host();
    let user = &settings.username;
    let at = if user.is_empty() { "" } else { "@" };
    Addresses {
        sftp: format!("sftp://{}{at}{host}/", networkaddress::encode(user, false)),
        smb: format!("smb://{host}/"),
        ssh: format!("{user}{at}{host}"),
    }
}

fn windows(machine: &Machine) -> bool {
    machine.os.eq_ignore_ascii_case("windows")
}

fn row(settings: &Settings, machine: &Machine) -> Json {
    let urls = addresses(settings, machine);
    let smb = match settings.protocol.as_str() {
        "smb" => true,
        "sftp" => false,
        _ => windows(machine),
    };
    // Tailscale names macOS "macOS"; a desktop draws a drive and anything else a server.
    let desktop = windows(machine) || machine.os.eq_ignore_ascii_case("macos");
    object(vec![
        ("id", text(&machine.id)),
        ("label", text(&machine.label)),
        ("opens", Json::Str(if smb { urls.smb } else { urls.sftp })),
        ("state", text(if machine.online { "on" } else { "off" })),
        ("glyph", text(if desktop { "drive" } else { "server" })),
    ])
}

fn peer(settings: &Settings, machine: &Machine) -> Json {
    let urls = addresses(settings, machine);
    object(vec![
        ("id", text(&machine.id)),
        ("label", text(&machine.label)),
        ("dns", text(&machine.dns)),
        ("ip", text(&machine.ip)),
        ("ip6", text(&machine.ip6)),
        ("os", text(&machine.os)),
        ("online", Json::Bool(machine.online)),
        (
            "taildropTarget",
            text(if machine.taildrop { machine.host() } else { "" }),
        ),
        ("sftpUri", Json::Str(urls.sftp)),
        ("smbUri", Json::Str(urls.smb)),
        ("sshTarget", Json::Str(urls.ssh)),
    ])
}

fn reply(settings: &Settings, machines: &[Machine], idle: bool) -> Reply {
    let each = |draw: fn(&Settings, &Machine) -> Json| {
        Json::Arr(
            machines
                .iter()
                .map(|machine| draw(settings, machine))
                .collect(),
        )
    };
    let mut fields = vec![
        ("op", text("section")),
        ("rows", each(row)),
        ("peers", each(peer)),
    ];
    if idle {
        fields.push(("idle", Json::Bool(true)));
    }
    Reply {
        message: object(fields),
        progress: Vec::new(),
    }
}

#[cfg(test)]
#[path = "tailscale_section_tests.rs"]
mod tests;
