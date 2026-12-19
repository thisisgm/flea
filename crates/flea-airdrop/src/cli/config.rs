use std::env;
use std::fs;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use toml_edit::{value, DocumentMut};

use super::args::{Audience, Changes};

#[derive(Clone)]
pub struct Config {
    pub dir: PathBuf,
    pub dir_configured: bool,
    pub name: String,
    pub audience: Audience,
}

impl Config {
    pub fn load() -> io::Result<Self> {
        Self::from_doc(&read_doc(&config_dir()?.join("airdrop.toml"))?)
    }

    fn from_doc(doc: &DocumentMut) -> io::Result<Self> {
        let audience = match doc.get("audience").and_then(|item| item.as_str()) {
            Some(value) => Audience::parse(value).map_err(io::Error::other)?,
            None => Audience::Everyone,
        };
        let dir = doc
            .get("dir")
            .and_then(|item| item.as_str())
            .map(PathBuf::from);
        let name = doc
            .get("name")
            .and_then(|item| item.as_str())
            .map(String::from);
        Ok(Self {
            dir_configured: dir.is_some(),
            dir: dir.unwrap_or(home()?.join("Downloads")),
            name: name.unwrap_or_else(|| {
                fs::read_to_string("/proc/sys/kernel/hostname")
                    .map(|value| value.trim().into())
                    .unwrap_or_else(|_| "Flea".into())
            }),
            audience,
        })
    }

    pub fn apply(&mut self, changes: Changes) -> io::Result<()> {
        if let Some(dir) = changes.dir {
            self.dir = std::path::absolute(dir)?;
            self.dir_configured = true;
        }
        if let Some(name) = changes.name {
            self.name = name;
        }
        if let Some(audience) = changes.audience {
            self.audience = audience;
        }
        Ok(())
    }

    pub fn set(changes: Changes) -> io::Result<Self> {
        let root = config_dir()?;
        fs::create_dir_all(&root)?;
        let _lock = lock(&root.join("airdrop-config.lock"), 0)?;
        Self::set_at(&root.join("airdrop.toml"), changes)
    }

    fn set_at(path: &Path, changes: Changes) -> io::Result<Self> {
        let (target, existing) = match fs::symlink_metadata(path) {
            Ok(_) => (fs::canonicalize(path)?, true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (path.to_path_buf(), false),
            Err(error) => return Err(error),
        };
        let (mut doc, mode) = if existing {
            let file = crate::config_file::open(&target, libc::O_NOFOLLOW)?;
            let mode = file.metadata()?.permissions().mode() & 0o777;
            (parse_doc(crate::config_file::read(file)?)?, mode)
        } else {
            (DocumentMut::new(), 0o600)
        };
        let mut config = Self::from_doc(&doc)?;
        if let Some(path) = &changes.dir {
            let dir = std::path::absolute(path)?;
            doc["dir"] = value(
                dir.to_str()
                    .ok_or_else(|| io::Error::other("Download path must be UTF-8."))?,
            );
        }
        if let Some(audience) = changes.audience {
            doc["audience"] = value(audience.name());
        }
        if let Some(name) = changes.name.as_deref() {
            doc["name"] = value(name);
        }
        config.apply(changes)?;
        let text = doc.to_string();
        crate::config_file::check_size(text.len())?;
        let root = target
            .parent()
            .ok_or_else(|| io::Error::other("Missing config directory."))?;
        let mut temporary = tempfile::NamedTempFile::new_in(root)?;
        temporary.write_all(text.as_bytes())?;
        temporary
            .as_file()
            .set_permissions(fs::Permissions::from_mode(mode))?;
        temporary.as_file().sync_all()?;
        if existing {
            temporary.persist(target)?;
        } else {
            temporary.persist_noclobber(target)?;
        }
        Ok(config)
    }
}

fn read_doc(path: &Path) -> io::Result<DocumentMut> {
    match crate::config_file::read_text(path) {
        Ok(text) => parse_doc(text),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(DocumentMut::new()),
        Err(error) => Err(error),
    }
}

fn parse_doc(text: String) -> io::Result<DocumentMut> {
    text.parse().map_err(io::Error::other)
}

#[cfg(test)]
mod tests;

pub fn lock(path: &Path, flags: libc::c_int) -> io::Result<fs::File> {
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    // SAFETY: the file owns a valid descriptor and holds the lock until drop.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | flags) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(file)
}

fn home() -> io::Result<PathBuf> {
    env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other("HOME is unavailable."))
}

pub fn config_dir() -> io::Result<PathBuf> {
    base("XDG_CONFIG_HOME", ".config").map(|path| path.join("flea"))
}

pub fn data_dir() -> io::Result<PathBuf> {
    base("XDG_DATA_HOME", ".local/share").map(|path| path.join("flea/airdrop"))
}

fn base(var: &str, fallback: &str) -> io::Result<PathBuf> {
    match env::var_os(var)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        Some(path) => Ok(path),
        None => Ok(home()?.join(fallback)),
    }
}

pub fn runtime_dir() -> io::Result<PathBuf> {
    let path = env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| {
            // SAFETY: geteuid takes no arguments.
            let uid = unsafe { libc::geteuid() };
            PathBuf::from(format!("/run/user/{uid}"))
        });
    if !path.is_dir() {
        return Err(io::Error::other(
            "The desktop runtime directory is unavailable.",
        ));
    }
    Ok(path)
}
