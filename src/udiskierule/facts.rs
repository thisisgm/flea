// What Settings > About and a caller may read without changing udiskie's config.
use super::*;
use std::path::Path;

// Whose config udiskie reads from its folder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Config {
    #[default]
    Absent,
    Flea,
    User,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub installed: bool,
    pub config: Config,
    // A running udiskie was started with -c, --config or --no-config, so it never reads config.yml.
    pub custom_config: bool,
}

// Read-only: never writes, restarts or creates anything.
pub fn inspect() -> Facts {
    let Ok(home) = config_home() else {
        return Facts::default();
    };
    let dir = home.join(PROGRAM);
    let running = readers(&dir);
    let installed = !running.is_empty() || on_path(PROGRAM);
    inspect_in(&dir, installed, &running)
}

pub fn inspect_in(dir: &Path, installed: bool, running: &[Running]) -> Facts {
    let config = match held(&dir.join(YAML)) {
        Ok(text) if text == rule_text().as_bytes() => Config::Flea,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && !present(&dir.join(JSON)) => Config::Absent,
        // Other text, a config.json, a link, a fifo, a folder or an unreadable file: something is there and Flea did not write it.
        _ => Config::User,
    };
    Facts {
        installed,
        config: if installed { config } else { Config::Absent },
        custom_config: running.iter().any(|r| names_config(&r.args)),
    }
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
