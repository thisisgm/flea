use std::ffi::OsString;
use std::path::PathBuf;

pub const USAGE: &str = "Usage: flea-airdrop {doctor|status|radio up|radio down|browse|receive|receive stop|send|config set} [--json]";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    Everyone,
    Contacts,
}

impl Audience {
    pub fn parse(value: &str) -> Result<Self, &'static str> {
        match value {
            "everyone" => Ok(Self::Everyone),
            "contacts" => Ok(Self::Contacts),
            _ => Err("Audience must be everyone or contacts."),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Everyone => "everyone",
            Self::Contacts => "contacts",
        }
    }
}

#[derive(Default)]
pub struct Changes {
    pub dir: Option<PathBuf>,
    pub audience: Option<Audience>,
    pub name: Option<String>,
}

pub enum Command {
    Doctor,
    Status,
    Up(u32, bool),
    Down,
    Browse(u32),
    Receive(Changes, bool),
    StopReceive,
    ReceiveStatus,
    Send(String, Vec<PathBuf>),
    Configure(Changes),
    Help,
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, &'static str> {
    let mut args = args.into_iter().peekable();
    let first = args.next().ok_or("Missing command.")?;
    let command = match first.to_str() {
        Some("-h" | "--help") => return Ok(Command::Help),
        Some("radio" | "config") => match (
            first.to_str(),
            args.next().as_deref().and_then(|v| v.to_str()),
        ) {
            (Some("radio"), Some("up")) => "up",
            (Some("radio"), Some("down")) => "down",
            (Some("config"), Some("set")) => "set",
            _ => return Err("Unknown subcommand."),
        },
        Some("receive") if args.peek().is_some_and(|arg| arg == "stop") => {
            args.next();
            "receive-stop"
        }
        Some(command @ ("doctor" | "status" | "browse" | "receive" | "send")) => command,
        _ => return Err("Unknown command."),
    };
    let mut changes = Changes::default();
    let mut yes = false;
    let mut json = false;
    let mut receiver_only = false;
    let mut retry_busy = false;
    let mut duration = None;
    let mut to = None;
    let mut paths = Vec::new();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--json") if !json => json = true,
            Some("--dir") if matches!(command, "receive" | "set") && changes.dir.is_none() => {
                let value = args.next().ok_or("Missing download directory.")?;
                if value.is_empty() || value.as_encoded_bytes().starts_with(b"--") {
                    return Err("Invalid download directory.");
                }
                changes.dir = Some(value.into());
            }
            Some("--audience")
                if matches!(command, "receive" | "set") && changes.audience.is_none() =>
            {
                changes.audience = Some(Audience::parse(&argument(args.next())?)?);
            }
            Some("--name") if matches!(command, "receive" | "set") && changes.name.is_none() => {
                let value = argument(args.next())?;
                if value.len() > 255 || value.chars().any(char::is_control) {
                    return Err(
                        "Name must have at most 255 bytes and contain no control characters.",
                    );
                }
                changes.name = Some(value);
            }
            Some("--accept") if command == "receive" && !yes => yes = true,
            Some("--receiver-only") if command == "status" && !receiver_only => {
                receiver_only = true
            }
            Some("--retry-busy") if command == "up" && !retry_busy => retry_busy = true,
            Some("--for") if command == "up" && duration.is_none() => {
                duration = Some(seconds(args.next(), 3600)?);
            }
            Some("--seconds") if command == "browse" && duration.is_none() => {
                duration = Some(seconds(args.next(), 3600)?);
            }
            Some("--to") if command == "send" && to.is_none() => to = Some(argument(args.next())?),
            Some("--") if command == "send" => {
                paths.extend(args.map(PathBuf::from));
                break;
            }
            _ if command == "send"
                && !arg.is_empty()
                && !arg.as_encoded_bytes().starts_with(b"-") =>
            {
                paths.push(arg.into());
            }
            _ => return Err("Unknown or repeated option."),
        }
    }
    match command {
        "doctor" => Ok(Command::Doctor),
        "status" if receiver_only => Ok(Command::ReceiveStatus),
        "status" => Ok(Command::Status),
        "receive-stop" => Ok(Command::StopReceive),
        "up" => Ok(Command::Up(duration.unwrap_or(600), retry_busy)),
        "down" => Ok(Command::Down),
        "browse" => Ok(Command::Browse(duration.unwrap_or(30))),
        "receive" if changes.dir.is_some() => Ok(Command::Receive(changes, yes)),
        "receive" => Err("Receive requires --dir."),
        "send" => match to {
            Some(peer)
                if !paths.is_empty() && paths.iter().all(|path| !path.as_os_str().is_empty()) =>
            {
                Ok(Command::Send(peer, paths))
            }
            _ => Err("Send requires --to and at least one path."),
        },
        "set" if changes.dir.is_some() || changes.audience.is_some() || changes.name.is_some() => {
            Ok(Command::Configure(changes))
        }
        _ => Err("Config set requires a setting."),
    }
}

fn argument(value: Option<OsString>) -> Result<String, &'static str> {
    value
        .and_then(|value| value.into_string().ok())
        .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
        .ok_or("Missing or invalid option value.")
}

fn seconds(value: Option<OsString>, max: u32) -> Result<u32, &'static str> {
    argument(value)?
        .parse::<u32>()
        .ok()
        .filter(|value| (1..=max).contains(value))
        .ok_or("Duration out of range.")
}
