use flea::packedmap::{ArenaBuilder, SubMap};
use foldhash::fast::RandomState;

pub(super) type HashMap<K, V> = std::collections::HashMap<K, V, RandomState>;

// NAME_MAX, so every ASCII file name is lowercased on the stack.
pub(super) const LOWER_BYTES: usize = 256;

pub struct Db {
    arena: Box<str>,
    // A "cs" glob keys on its original text, every other glob on a lowercased copy, so one .c can beat the other.
    by_suffix_cs: SubMap,
    by_suffix: SubMap,
    // Both flagged literal names have same-type unflagged twins here, so this map changes no answer today and exists to honour the flag uniformly.
    by_name_cs: SubMap,
    by_name: SubMap,
    // Fast-reject masks for dotted literals such as CMakeLists.txt.
    dot_first_mask: u128,
    dot_last_mask: u128,
    dot_len_mask: u64,
    name_cs_len_mask: u64,
    name_len_mask: u64,
    // Fast-reject masks for case-sensitive suffix globs (e.g. *.C, *.c), so common suffixes skip hashing by_suffix_cs.
    cs_last_mask: u128,
    cs_len_mask: u64,
    // Bit 0: non-ASCII or >= 64 byte dotted whole-name glob present. Bit 1: non-ASCII or >= 64 byte cs suffix present.
    flags: u8,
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

        let (mut dot_first_mask, mut dot_last_mask, mut dot_len_mask, mut flags) =
            (0u128, 0u128, 0u64, 0u8);
        for name in by_name_cs.keys().chain(by_name.keys()) {
            if !name.contains('.') {
                continue;
            }
            if !name.is_ascii() || name.len() >= 64 {
                flags |= 1;
            } else {
                let bytes = name.as_bytes();
                dot_first_mask |= ascii_case_bits(bytes[0]);
                dot_last_mask |= ascii_case_bits(bytes[bytes.len() - 1]);
                dot_len_mask |= 1u64 << name.len();
            }
        }
        let (mut cs_last_mask, mut cs_len_mask) = (0u128, 0u64);
        for suffix in by_suffix_cs.keys() {
            if !suffix.is_ascii() || suffix.len() >= 64 {
                flags |= 2;
            } else if let Some(&last) = suffix.as_bytes().last() {
                cs_last_mask |= 1u128 << last;
                cs_len_mask |= 1u64 << suffix.len();
            }
        }

        let name_cs_len_mask = name_lengths(by_name_cs.keys());
        let name_len_mask = name_lengths(by_name.keys());
        let mut arena = ArenaBuilder::new();
        let by_suffix_cs = arena.table(
            by_suffix_cs
                .iter()
                .map(|(k, (_, v))| (k.as_str(), v.as_str())),
        );
        let by_suffix = arena.table(by_suffix.iter().map(|(k, (_, v))| (k.as_str(), v.as_str())));
        let by_name_cs = arena.table(
            by_name_cs
                .iter()
                .map(|(k, (_, v))| (k.as_str(), v.as_str())),
        );
        let by_name = arena.table(by_name.iter().map(|(k, (_, v))| (k.as_str(), v.as_str())));
        Db {
            arena: arena.finish(),
            by_suffix_cs,
            by_suffix,
            by_name_cs,
            by_name,
            dot_first_mask,
            dot_last_mask,
            dot_len_mask,
            name_cs_len_mask,
            name_len_mask,
            cs_last_mask,
            cs_len_mask,
            flags,
        }
    }

    // False guarantees no literal whole-name glob can match a dotted filename `name`.
    #[inline]
    pub(super) fn may_be_dotted_whole_name(&self, name: &str) -> bool {
        if self.flags & 1 != 0 {
            return true;
        }
        if self.dot_len_mask == 0 {
            return false;
        }
        let bytes = name.as_bytes();
        let [first, .., last] = bytes else {
            return false;
        };
        // An ASCII endpoint keeps its position through Unicode lowercasing.
        if *last < 128 && self.dot_last_mask & (1u128 << last) == 0 {
            return false;
        }
        if *first < 128 {
            if self.dot_first_mask & (1u128 << first) == 0 {
                return false;
            }
        } else if !name
            .chars()
            .next()
            .and_then(|c| c.to_lowercase().next())
            .is_some_and(|c| c.is_ascii() && self.dot_first_mask & (1u128 << u32::from(c)) != 0)
        {
            return false;
        }
        // Unicode lowercasing can change the byte count (e.g. U+212A to k).
        self.dot_len_mask & length_bit(bytes.len()) != 0 || !name.is_ascii()
    }

    #[inline]
    fn may_be_cs_suffix(&self, suffix: &str) -> bool {
        if self.flags & 2 != 0 {
            return true;
        }
        let len = suffix.len();
        if len == 0 || len >= 64 || (self.cs_len_mask & (1u64 << len)) == 0 {
            return false;
        }
        let last = suffix.as_bytes()[len - 1];
        last < 128 && (self.cs_last_mask & (1u128 << last)) != 0
    }

    // Takes a name or a path, and answers on the last component: a directory's own dot is not a suffix.
    pub fn lookup(&self, name: &str) -> Option<&str> {
        // A name that is not UTF-8 is typed by its shown spelling, where its extension is.
        let shown = flea::bytename::display(last_component(name));
        if self.may_be_dotted_whole_name(&shown) {
            return self.by_name_or_extension(&shown);
        }
        match inner_suffix(&shown) {
            Some(suffix) if suffix.is_ascii() => self.by_extension_suffix(&shown, suffix),
            Some(_) => with_lower(&shown, |lower| self.by_extension(&shown, lower)),
            // A leading dot alone is neither an extension nor a RAW or DXF stem.
            None => self.by_whole_name(&shown),
        }
    }

    #[inline]
    pub(super) fn by_whole_name(&self, name: &str) -> Option<&str> {
        let len = length_bit(name.len());
        if self.name_cs_len_mask & len != 0
            && let Some(mime) = self.by_name_cs.get(&self.arena, name)
        {
            return Some(camera_type(mime, name));
        }
        if self.name_len_mask & len == 0 && name.is_ascii() {
            return None;
        }
        with_lower(name, |lower| {
            self.by_name
                .get(&self.arena, lower)
                .map(|mime| camera_type(mime, name))
        })
    }

    pub(super) fn by_name_or_extension(&self, name: &str) -> Option<&str> {
        let len = length_bit(name.len());
        if self.name_cs_len_mask & len != 0
            && let Some(mime) = self.by_name_cs.get(&self.arena, name)
        {
            return Some(camera_type(mime, name));
        }
        with_lower(name, |lower| {
            self.by_name
                .get(&self.arena, lower)
                .map(|mime| camera_type(mime, name))
                .or_else(|| {
                    inner_suffix(name)?;
                    self.by_extension(name, lower)
                })
        })
    }

    fn by_extension(&self, name: &str, lower: &str) -> Option<&str> {
        // Lowercasing never adds or removes a dot, so the two strings' dots pair up and each offset indexes its own string.
        let dots = name.match_indices('.').zip(lower.match_indices('.'));
        // The earliest dot is the longest suffix, so .tar.gz beats .gz rather than racing it on weight.
        for ((dot, _), (dot_lower, _)) in dots {
            // A leading dot is a hidden file, not an extension, so .jpg must not match.
            if dot == 0 {
                continue;
            }
            let raw = &name[dot..];
            if self.may_be_cs_suffix(raw)
                && let Some(mime) = self.by_suffix_cs.get(&self.arena, raw)
            {
                return Some(camera_type(mime, name));
            }
            if let Some(mime) = self.by_suffix.get(&self.arena, &lower[dot_lower..]) {
                return Some(camera_type(mime, name));
            }
        }
        flea::rawname::mime_for_name(name).or_else(|| dxf_type(name))
    }

    // Extension-only lookup from an ASCII suffix starting at the first inner dot of `name`.
    pub(super) fn by_extension_suffix(&self, name: &str, suffix: &str) -> Option<&str> {
        with_lower(suffix, |lower| {
            for (dot, _) in suffix.match_indices('.') {
                let raw = &suffix[dot..];
                if self.may_be_cs_suffix(raw)
                    && let Some(mime) = self.by_suffix_cs.get(&self.arena, raw)
                {
                    return Some(camera_type(mime, name));
                }
                if let Some(mime) = self.by_suffix.get(&self.arena, &lower[dot..]) {
                    return Some(camera_type(mime, name));
                }
            }
            flea::rawname::mime_for_name(name).or_else(|| dxf_type(name))
        })
    }
}

// Issue 89, nixfred: a search or listpaths row is a path relative to the base, and the by-name globs are keyed on bare names.
pub(super) fn last_component(name: &str) -> &str {
    name.rfind('/').map_or(name, |cut| &name[cut + 1..])
}

#[inline]
pub(super) fn inner_suffix(name: &str) -> Option<&str> {
    let after_hidden_dot = name.strip_prefix('.').unwrap_or(name);
    Some(&after_hidden_dot[after_hidden_dot.find('.')?..])
}

// Record both spellings so an ASCII lookup can test the original byte.
fn ascii_case_bits(byte: u8) -> u128 {
    (1u128 << byte.to_ascii_lowercase()) | (1u128 << byte.to_ascii_uppercase())
}

// One bucket covers lengths of 63 bytes and up.
fn length_bit(len: usize) -> u64 {
    1u64 << len.min(63)
}

fn name_lengths<'a>(names: impl Iterator<Item = &'a String>) -> u64 {
    names.fold(0, |mask, name| mask | length_bit(name.len()))
}

pub(super) fn with_lower<T>(name: &str, read: impl FnOnce(&str) -> T) -> T {
    let bytes = name.as_bytes();
    if bytes.iter().all(|&b| b < 128 && !b.is_ascii_uppercase()) {
        return read(name);
    }
    let mut buffer = [0; LOWER_BYTES];
    if name.is_ascii()
        && let Some(lower) = buffer.get_mut(..name.len())
    {
        lower.copy_from_slice(bytes);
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
