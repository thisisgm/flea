use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Paths {
    pub omarchy: PathBuf,
    pub language_file: PathBuf,
    // Highest priority first; a partial catalog can fall back through the remaining roots.
    pub catalogs: Vec<PathBuf>,
}

pub(super) fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

pub(super) fn catalog_dirs(
    override_dir: Option<PathBuf>,
    exe: Option<&Path>,
    source: &Path,
    debug: bool,
) -> Vec<PathBuf> {
    let mut catalogs: Vec<PathBuf> = override_dir.into_iter().collect();
    if let Some(prefix) = exe.and_then(Path::parent).and_then(Path::parent) {
        catalogs.push(prefix.join("share/flea/i18n"));
    }
    catalogs.extend([
        PathBuf::from("/usr/share/flea/i18n"),
        PathBuf::from("/usr/local/share/flea/i18n"),
    ]);
    if debug || exe.is_some_and(|path| path.starts_with(source.join("target"))) {
        catalogs.push(source.join("i18n"));
    }
    catalogs.dedup();
    catalogs
}

// Sample input: "de\n" selects de; only the first line of Omarchy's language file is used.
pub(super) fn language_code(text: &str) -> &str {
    text.lines().next().unwrap_or("").trim()
}

impl Default for Paths {
    fn default() -> Self {
        let config =
            env_path("XDG_CONFIG_HOME").or_else(|| env_path("HOME").map(|p| p.join(".config")));
        let language_file = env_path("OMARCHY_LANGUAGE_FILE").unwrap_or_else(|| {
            config
                .unwrap_or_else(|| PathBuf::from("/nonexistent"))
                .join("omarchy/language")
        });
        let exe = crate::install_paths::current_exe();
        let catalogs = catalog_dirs(
            env_path("FLEA_I18N"),
            exe.as_deref(),
            Path::new(env!("CARGO_MANIFEST_DIR")),
            cfg!(debug_assertions),
        );
        Self {
            omarchy: env_path("OMARCHY_PATH")
                .unwrap_or_else(|| PathBuf::from("/usr/share/omarchy")),
            language_file,
            catalogs,
        }
    }
}
