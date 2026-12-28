//! The command line around the backend.
use super::listing::{Listing, Order};
use super::platform::{Os, Platform};
use super::server::Server;
use super::wire::{self, Out};
use super::{plugins, stores, update};
use crate::json::escape;
use crate::jsondoc;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::exit;

fn list(dir: &str, json: bool) -> i32 {
    let mut rows = match Listing::read(Some(Path::new(dir)), false) {
        Ok(rows) => rows,
        Err(e) => {
            eprintln!("flea: failed to list {dir}: {e}");
            return 1;
        }
    };
    rows.sort(Order::default());
    let named = (0..rows.len()).filter_map(|at| Some((at, rows.name(at)?)));
    if json {
        let items: Vec<String> = named
            .map(|(at, name)| {
                format!(
                    r#"{{"name":"{}","is_dir":{},"size":{},"modified_unix":{}}}"#,
                    escape(name),
                    rows.is_dir(at),
                    rows.size(at),
                    rows.mtime(at)
                )
            })
            .collect();
        println!("[{}]", items.join(","));
    } else {
        named.for_each(|(at, name)| println!("{name}{}", if rows.is_dir(at) { "/" } else { "" }));
    }
    0
}

/// Answers `plugins` requests for the settings window and nothing else.
fn plugin_host() -> i32 {
    let out = Out::stdout();
    for line in std::io::stdin()
        .lock()
        .lines()
        .map_while(Result::ok)
        .filter(|line| !line.trim().is_empty())
    {
        match jsondoc::parse(line.trim()) {
            Ok(doc) if wire::text(&doc, "c") == Some("plugins") => out.line(plugins::handle(&doc)),
            _ => break,
        }
    }
    0
}

/// The window's program beside this one, or whatever PATH finds.
pub fn window() -> PathBuf {
    let name = format!("flea-gui{}", std::env::consts::EXE_SUFFIX);
    let beside = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.join(&name)));
    beside
        .filter(|path| path.is_file())
        .unwrap_or_else(|| name.into())
}

fn make_default(on: bool) -> i32 {
    match Os::make_default(on) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("flea: {e}");
            1
        }
    }
}

pub fn main() {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let after = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|at| args.get(at + 1))
            .map(String::as_str)
    };
    if has("--backend") {
        Server::new(Out::stdout()).serve(BufReader::new(std::io::stdin().lock()));
        exit(0);
    }
    if has("--plugin-host") {
        exit(plugin_host());
    }
    match (args.first().map(String::as_str), args.get(1)) {
        (Some("--ui-state"), patch) => exit(stores::ui_state(patch.map(String::as_str))),
        (Some("--favourites"), Some(op)) => exit(stores::favourites(op)),
        (Some("--favourites"), None) => {
            eprintln!("flea: --favourites takes one JSON operation");
            exit(2);
        }
        (Some("plugin"), _) => exit(plugins::run_cli(&args[1..])),
        (Some("keys"), _) => return println!("{}", include_str!("../../keys.toml")),
        _ => {}
    }
    if has("--version") || has("-V") {
        return println!(
            "flea {} ({}, protocol v1)",
            env!("CARGO_PKG_VERSION"),
            Os::LABEL
        );
    }
    if has("--default") {
        exit(make_default(after("--default") != Some("off")));
    }
    if has("--update") {
        exit(update::run(after("--update") == Some("check")));
    }
    if has("--list") {
        exit(list(after("--list").unwrap_or("."), has("--json")));
    }
    // A torn-off tab passes --gui; the window takes the folder alone.
    let window = window();
    let started = std::process::Command::new(&window)
        .args(args.iter().filter(|arg| *arg != "--gui"))
        .spawn();
    if let Err(e) = started {
        eprintln!("flea: could not launch {}: {e}", window.display());
        exit(1);
    }
}
