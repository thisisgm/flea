//! Stdio entry point for Flea's read-only MCP tools.
mod bridge;
mod catalog;
mod stdio;

use crate::jsondoc::Json;
use std::io;

const USAGE: &str = "Usage: flea mcp [--pid PID] [--read-only]\n\
    Serve Flea's read-only MCP tools over stdin and stdout.\n\
    Without --pid, discover running windows with flea_windows.";

const MAX_PID: u32 = i32::MAX as u32;

#[derive(Debug, Default, PartialEq)]
struct Options {
    pid: Option<u32>,
    read_only: bool,
    help: bool,
}

impl Options {
    // Sample input: ["--pid", "4242", "--read-only"]
    fn parse(arguments: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut arguments = arguments.iter().map(String::as_str);
        while let Some(argument) = arguments.next() {
            match argument {
                "--pid" if options.pid.is_none() => {
                    let pid = arguments
                        .next()
                        .and_then(parse_pid)
                        .ok_or("--pid needs a positive process id")?;
                    options.pid = Some(pid);
                }
                "--pid" => return Err("specify --pid only once".into()),
                "--read-only" => options.read_only = true,
                "--help" | "-h" => options.help = true,
                _ => return Err(format!("unknown option {argument:?}")),
            }
        }
        Ok(options)
    }
}

// Sample input: "4242"
fn parse_pid(value: &str) -> Option<u32> {
    value
        .parse::<u32>()
        .ok()
        .filter(|pid| (1..=MAX_PID).contains(pid))
}

pub fn run(arguments: &[String]) -> i32 {
    match Options::parse(arguments) {
        Err(error) => {
            eprintln!("flea mcp: {error}");
            2
        }
        Ok(options) if options.help => {
            println!("{USAGE}");
            0
        }
        Ok(options) => match stdio::serve(io::stdin().lock(), io::stdout().lock(), options) {
            Ok(()) => 0,
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 0,
            Err(error) => {
                eprintln!("flea mcp: {error}");
                1
            }
        },
    }
}

fn object<const N: usize>(fields: [(&str, Json); N]) -> Json {
    Json::Obj(fields.map(|(key, value)| (key.into(), value)).into())
}

fn string(text: impl Into<String>) -> Json {
    Json::Str(text.into())
}

fn number(value: impl ToString) -> Json {
    Json::Num(value.to_string())
}

// Sample input: Json::Num("4242")
fn unsigned(value: &Json) -> Option<u64> {
    match value {
        Json::Num(text) => text.parse().ok(),
        _ => None,
    }
}

type ToolResult = Result<Json, Json>;

fn tool_error(code: &str, message: impl Into<String>) -> Json {
    object([("code", string(code)), ("message", string(message))])
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
