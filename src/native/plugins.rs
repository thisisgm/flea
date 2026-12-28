//! Installed plugins: the settings page's requests and `flea plugin`.
use super::platform::{Os, Platform};
use super::wire::{number, text};
use crate::json::escape;
use crate::jsondoc::Json;
use crate::ui_logic_plugin_settings::{
    manifest, store as plugin_store,
    wire::{
        self as plugin_wire, Listing as PluginListing, Outcome as PluginOutcome, Plugin, Source,
    },
};
use std::path::{Path, PathBuf};
use std::{fs, io};

fn dir() -> PathBuf {
    crate::userfile::config_home()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("flea")
        .join("plugins")
}

/// None unless `id` is one plain name: an empty or climbing id must never reach a recursive delete.
fn folder_of(id: &str) -> Option<PathBuf> {
    Os::valid_leaf(id).then(|| dir().join(id))
}

fn state_path() -> PathBuf {
    crate::userfile::config_home()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("flea")
        .join("plugins.json")
}

fn load_state() -> Json {
    fs::read_to_string(state_path())
        .ok()
        .and_then(|s| crate::jsondoc::parse(&s).ok())
        .unwrap_or_else(|| Json::Obj(Vec::new()))
}

fn save_plugin_enabled(id: &str, on: bool) -> io::Result<()> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let state = load_state();
    let mut map: Vec<(String, bool)> = Vec::new();
    if let Some(Json::Obj(entries)) = state.get(plugin_store::KEY) {
        for (k, v) in entries {
            if k != id {
                let en = v.get("enabled").and_then(Json::as_bool).unwrap_or(false);
                map.push((k.clone(), en));
            }
        }
    }
    map.push((id.to_string(), on));
    map.sort_by(|a, b| a.0.cmp(&b.0));
    let body: Vec<String> = map
        .into_iter()
        .map(|(k, en)| format!(r#""{}":{{"enabled":{}}}"#, escape(&k), en))
        .collect();
    fs::write(path, format!(r#"{{"plugins":{{{}}}}}"#, body.join(",")))
}

fn remove_plugin_state(id: &str) -> io::Result<()> {
    let path = state_path();
    if !path.is_file() {
        return Ok(());
    }
    let state = load_state();
    let mut map: Vec<(String, bool)> = Vec::new();
    if let Some(Json::Obj(entries)) = state.get(plugin_store::KEY) {
        for (k, v) in entries {
            if k != id {
                let en = v.get("enabled").and_then(Json::as_bool).unwrap_or(false);
                map.push((k.clone(), en));
            }
        }
    }
    let body: Vec<String> = map
        .into_iter()
        .map(|(k, en)| format!(r#""{}":{{"enabled":{}}}"#, escape(&k), en))
        .collect();
    fs::write(path, format!(r#"{{"plugins":{{{}}}}}"#, body.join(",")))
}

fn discover() -> Vec<Plugin> {
    let folder = dir();
    let state = load_state();
    let mut out = Vec::new();
    let Ok(rd) = fs::read_dir(&folder) else {
        return out;
    };
    let mut folders: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    folders.sort();
    for folder in folders {
        let mpath = folder.join("manifest.json");
        let Ok(raw) = fs::read_to_string(&mpath) else {
            continue;
        };
        if let Ok(m) = manifest::parse(&raw, false) {
            let id = m.id.clone();
            let enabled = plugin_store::enabled(&state, &id, id == "obuntu.tailscale");
            out.push(Plugin {
                identity: id,
                manifest: m,
                source: Source::Unknown,
                enabled,
                failure: None,
                mark_path: String::new(),
                settings: Vec::new(),
                shelf: None,
            });
        }
    }
    out
}

pub fn handle(doc: &Json) -> String {
    let id = number(doc, "id").unwrap_or(0);
    let op = text(doc, "op").unwrap_or("list");
    if op == "list" {
        let plugins = discover();
        plugin_wire::listing_line(&PluginListing { id, plugins })
    } else {
        let plugin_id = text(doc, "plugin").unwrap_or("").to_string();
        let _ = match op {
            "enable" => save_plugin_enabled(&plugin_id, true),
            "disable" => save_plugin_enabled(&plugin_id, false),
            "remove" => {
                if let Some(folder) = folder_of(&plugin_id) {
                    let _ = fs::remove_dir_all(folder);
                }
                remove_plugin_state(&plugin_id)
            }
            _ => Ok(()),
        };
        plugin_wire::outcome_line(&PluginOutcome {
            id,
            op: op.to_string(),
            plugin: plugin_id,
            error: None,
            version: "1.0.0".into(),
        })
    }
}

pub fn run_cli(args: &[String]) -> i32 {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    match sub {
        "list" => {
            let as_json = args.iter().any(|a| a == "--json");
            let plugins = discover();
            if as_json {
                let items: Vec<String> = plugins
                    .iter()
                    .map(|p| {
                        let kinds: Vec<String> = p
                            .manifest
                            .kinds
                            .iter()
                            .map(|k| format!("\"{}\"", k.as_str()))
                            .collect();
                        format!(
                            r#"{{"id":"{}","name":"{}","version":"{}","state":"{}","kinds":[{}]}}"#,
                            escape(&p.identity),
                            escape(&p.manifest.name),
                            escape(&p.manifest.version),
                            if p.enabled { "enabled" } else { "disabled" },
                            kinds.join(",")
                        )
                    })
                    .collect();
                println!("[{}]", items.join(","));
            } else {
                for p in &plugins {
                    println!(
                        "{:<24} {:<10} {}",
                        p.identity,
                        if p.enabled { "enabled" } else { "disabled" },
                        p.manifest.name
                    );
                }
            }
            0
        }
        "validate" => {
            let Some(path) = args.get(1) else {
                eprintln!("usage: flea plugin validate <dir>");
                return 2;
            };
            let mpath = Path::new(path).join("manifest.json");
            match fs::read_to_string(&mpath)
                .map_err(|e| e.to_string())
                .and_then(|s| manifest::parse(&s, false).map_err(|e| format!("{e:?}")))
            {
                Ok(m) => {
                    println!("valid: {} ({})", m.id, m.version);
                    0
                }
                Err(e) => {
                    eprintln!("invalid plugin: {e}");
                    1
                }
            }
        }
        "add" => {
            let Some(path) = args.get(1) else {
                eprintln!("usage: flea plugin add <dir>");
                return 2;
            };
            let src = Path::new(path);
            let mpath = src.join("manifest.json");
            let parsed = match fs::read_to_string(&mpath)
                .map_err(|e| e.to_string())
                .and_then(|s| manifest::parse(&s, false).map_err(|e| format!("{e:?}")))
            {
                Ok(m) => m,
                Err(e) => {
                    eprintln!("invalid plugin: {e}");
                    return 1;
                }
            };
            let Some(dst) = folder_of(&parsed.id) else {
                eprintln!("invalid plugin id: {}", parsed.id);
                return 1;
            };
            if dst.exists() {
                let _ = fs::remove_dir_all(&dst);
            }
            if let Err(e) = super::tree::copy(src, &dst) {
                eprintln!("failed to copy plugin: {e}");
                return 1;
            }
            println!("added: {} ({})", parsed.id, parsed.version);
            0
        }
        "enable" => {
            let Some(id) = args.get(1) else {
                eprintln!("usage: flea plugin enable <id>");
                return 2;
            };
            if let Err(e) = save_plugin_enabled(id, true) {
                eprintln!("failed to enable {id}: {e}");
                return 1;
            }
            println!("enabled: {id}");
            0
        }
        "disable" => {
            let Some(id) = args.get(1) else {
                eprintln!("usage: flea plugin disable <id>");
                return 2;
            };
            if let Err(e) = save_plugin_enabled(id, false) {
                eprintln!("failed to disable {id}: {e}");
                return 1;
            }
            println!("disabled: {id}");
            0
        }
        "remove" => {
            let Some(id) = args.get(1) else {
                eprintln!("usage: flea plugin remove <id>");
                return 2;
            };
            let Some(dst) = folder_of(id) else {
                eprintln!("invalid plugin id: {id}");
                return 1;
            };
            if dst.exists() {
                let _ = fs::remove_dir_all(&dst);
            }
            let _ = remove_plugin_state(id);
            println!("removed: {id}");
            0
        }
        _ => {
            println!("flea plugin list [--json] | validate <dir> | add <dir> | enable <id> | disable <id> | remove <id>");
            0
        }
    }
}
