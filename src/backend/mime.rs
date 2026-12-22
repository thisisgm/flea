use foldhash::quality::RandomState;

pub(super) type HashMap<K, V> = std::collections::HashMap<K, V, RandomState>;

// NAME_MAX, so every ASCII file name is lowercased on the stack.
pub(super) const LOWER_BYTES: usize = 256;

pub struct Db {
    // A "cs" glob keys on its original text, every other glob on a lowercased copy, so one .c can beat the other.
    by_suffix_cs: HashMap<String, (u32, String)>,
    by_suffix: HashMap<String, (u32, String)>,
    // Both flagged literal names have same-type unflagged twins here, so this map changes no answer today and exists to honour the flag uniformly.
    by_name_cs: HashMap<String, (u32, String)>,
    by_name: HashMap<String, (u32, String)>,
}

impl Db {
    pub fn load() -> Db {
        let sources = flea::mime_dirs::read_mime_files_high_to_low("globs2");
        Db::from_sources(sources.iter().map(String::as_str))
    }

    #[cfg(test)]
    pub fn from_str(text: &str) -> Db {
        Db::from_sources([text])
    }

    // Sample input, /usr/share/mime/globs2: "50:image/jpeg:*.jpeg", or with the flag field, "50:text/x-csrc:*.c:cs".
    // Sources arrive highest-to-lowest priority so equal-weight ties keep the higher-priority root.
    pub fn from_sources<'a>(sources: impl IntoIterator<Item = &'a str>) -> Db {
        let mut by_suffix_cs: HashMap<String, (u32, String)> = HashMap::default();
        let mut by_suffix: HashMap<String, (u32, String)> = HashMap::default();
        let mut by_name_cs: HashMap<String, (u32, String)> = HashMap::default();
        let mut by_name: HashMap<String, (u32, String)> = HashMap::default();

        for text in sources {
            for line in text.lines() {
                if line.starts_with('#') || line.is_empty() {
                    continue;
                }
                let mut parts = line.splitn(4, ':');
                let weight: u32 = match parts.next().and_then(|w| w.parse().ok()) {
                    Some(w) => w,
                    None => continue,
                };
                let mime = match parts.next() {
                    Some(m) if !m.is_empty() => m,
                    _ => continue,
                };
                let glob = match parts.next() {
                    Some(g) if !g.is_empty() => g,
                    _ => continue,
                };
                // The 4th field is a comma-separated flag list, and "cs" is the only flag this database uses.
                let cs = parts
                    .next()
                    .is_some_and(|f| f.split(',').any(|flag| flag == "cs"));

                // corner: 10 of 1594 globs use a character class or a non-leading star; see AGENTS.md "MIME globs".
                if glob.contains('[') || glob.contains('?') {
                    continue;
                }
                if let Some(suffix) = glob.strip_prefix('*') {
                    if suffix.is_empty() || suffix.contains('*') {
                        continue;
                    }
                    let (map, key) = match cs {
                        true => (&mut by_suffix_cs, suffix.to_string()),
                        false => (&mut by_suffix, suffix.to_lowercase()),
                    };
                    insert_heaviest(map, key, weight, mime);
                } else if !glob.contains('*') {
                    let (map, key) = match cs {
                        true => (&mut by_name_cs, glob.to_string()),
                        false => (&mut by_name, glob.to_lowercase()),
                    };
                    insert_heaviest(map, key, weight, mime);
                }
            }
        }
        Db {
            by_suffix_cs,
            by_suffix,
            by_name_cs,
            by_name,
        }
    }

    // Takes a name or a path, and answers on the last component: a directory's own dot is not a suffix.
    pub fn lookup(&self, name: &str) -> Option<&str> {
        // A name that is not UTF-8 is typed by its shown spelling, where its extension is.
        let shown = flea::bytename::display(last_component(name));
        with_lower(&shown, |lower| {
            self.by_whole_name(&shown, lower)
                .or_else(|| self.by_extension(&shown, lower))
        })
    }

    pub(super) fn by_whole_name(&self, name: &str, lower: &str) -> Option<&str> {
        let found = self
            .by_name_cs
            .get(name)
            .or_else(|| self.by_name.get(lower));
        found.map(|(_, mime)| camera_type(mime, name))
    }

    pub(super) fn by_extension(&self, name: &str, lower: &str) -> Option<&str> {
        // Lowercasing never adds or removes a dot, so the two strings' dots pair up and each offset indexes its own string.
        let dots = name.match_indices('.').zip(lower.match_indices('.'));
        // The earliest dot is the longest suffix, so .tar.gz beats .gz rather than racing it on weight.
        for ((dot, _), (dot_lower, _)) in dots {
            // A leading dot is a hidden file, not an extension, so .jpg must not match.
            if dot == 0 {
                continue;
            }
            if let Some((_, mime)) = self.by_suffix_cs.get(&name[dot..]) {
                return Some(camera_type(mime, name));
            }
            if let Some((_, mime)) = self.by_suffix.get(&lower[dot_lower..]) {
                return Some(camera_type(mime, name));
            }
        }
        flea::rawname::mime_for_name(name).or_else(|| dxf_type(name))
    }
}

// Issue 89, nixfred: a search or listpaths row is a path relative to the base, and the by-name globs are keyed on bare names.
pub(super) fn last_component(name: &str) -> &str {
    name.rfind('/').map_or(name, |cut| &name[cut + 1..])
}

pub(super) fn with_lower<T>(name: &str, read: impl FnOnce(&str) -> T) -> T {
    let mut buffer = [0; LOWER_BYTES];
    if name.is_ascii()
        && let Some(lower) = buffer.get_mut(..name.len())
    {
        lower.copy_from_slice(name.as_bytes());
        lower.make_ascii_lowercase();
        if let Ok(lower) = std::str::from_utf8(lower) {
            return read(lower);
        }
    }
    read(&name.to_lowercase())
}

fn dxf_type(name: &str) -> Option<&'static str> {
    let base = name.rsplit('/').next().unwrap_or(name);
    let (stem, ext) = base.rsplit_once('.')?;
    (!stem.is_empty() && ext.eq_ignore_ascii_case("dxf")).then_some("image/vnd.dxf")
}

fn camera_type<'a>(mime: &'a str, name: &str) -> &'a str {
    if mime == "application/octet-stream" {
        flea::rawname::mime_for_name(name)
            .or_else(|| dxf_type(name))
            .unwrap_or(mime)
    } else {
        mime
    }
}

fn insert_heaviest(map: &mut HashMap<String, (u32, String)>, key: String, weight: u32, mime: &str) {
    match map.get(&key) {
        Some((existing, _)) if *existing >= weight => {}
        _ => {
            map.insert(key, (weight, mime.to_string()));
        }
    }
}

#[cfg(test)]
#[path = "mime_tests.rs"]
mod tests;
