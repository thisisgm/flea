use flea::packedmap::PackedMap;
use foldhash::quality::RandomState;
use std::collections::{HashMap, HashSet};

pub struct Aliases {
    to_canonical: PackedMap,
    raw_mimes: HashSet<String, RandomState>,
    raw_image_only: bool,
}

impl Aliases {
    pub fn load() -> Aliases {
        let sources = flea::mime_dirs::read_mime_files_low_to_high("aliases");
        Aliases::from_sources(sources.iter().map(String::as_str))
    }

    #[cfg(test)]
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(text: &str) -> Aliases {
        Aliases::from_sources([text])
    }

    // Sample input, /usr/share/mime/aliases: "image/heic image/heif", the alias first, then its canonical name.
    // Sources arrive lowest-to-highest priority so a higher-priority alias overrides a colliding lower entry.
    pub fn from_sources<'a>(sources: impl IntoIterator<Item = &'a str>) -> Aliases {
        let mut to_canonical: HashMap<&'a str, &'a str, RandomState> =
            HashMap::with_hasher(RandomState::default());
        // corner: a blank, comment or spaceless line is skipped; see AGENTS.md "MIME aliases".
        for text in sources {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((alias, canonical)) = line.split_once(' ') {
                    let alias = alias.trim();
                    let canonical = canonical.trim();
                    if !alias.is_empty() && !canonical.is_empty() {
                        to_canonical.insert(alias, canonical);
                    }
                }
            }
        }
        let to_canonical = PackedMap::from_pairs(to_canonical);
        let mut raw_mimes = HashSet::with_hasher(RandomState::default());
        let mut raw_image_only = true;
        for (_, mime) in flea::rawname::FORMATS {
            let canonical = to_canonical.get(mime).unwrap_or(mime);
            if !canonical.starts_with("image/") {
                raw_image_only = false;
            }
            raw_mimes.insert(canonical.to_string());
        }
        Aliases {
            to_canonical,
            raw_mimes,
            raw_image_only,
        }
    }

    // Returns a borrow of the input when there is no alias, so a caller pays no allocation per row.
    pub fn canonical<'a>(&'a self, mime: &'a str) -> &'a str {
        match self.to_canonical.get(mime) {
            Some(c) => c,
            None => mime,
        }
    }

    // Precomputed canonical camera RAW MIME set; non-image types reject in one prefix check.
    pub fn is_camera_raw(&self, canonical: &str) -> bool {
        if self.raw_image_only && !canonical.starts_with("image/") {
            return false;
        }
        self.raw_mimes.contains(canonical)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Sample input, rows copied from /usr/share/mime/aliases: the alias first, then its canonical name.
    const ALIAS_ROWS: &str = concat!(
        "image/heic image/heif\n",
        "video/x-matroska video/matroska\n",
    );

    // A fixture table rather than this box's own, because update-mime-database merges /usr/share/mime/packages and an installed application can add an alias.
    fn a() -> Aliases {
        Aliases::from_str(ALIAS_ROWS)
    }

    #[test]
    fn an_alias_resolves_to_its_canonical_name() {
        let a = a();
        assert_eq!(a.canonical("image/heic"), "image/heif");
        assert_eq!(a.canonical("video/x-matroska"), "video/matroska");
    }

    #[test]
    fn a_canonical_name_is_returned_unchanged() {
        let a = a();
        assert_eq!(a.canonical("image/heif"), "image/heif");
        assert_eq!(a.canonical("video/matroska"), "video/matroska");
    }

    #[test]
    fn an_unknown_type_is_returned_unchanged() {
        let a = a();
        assert_eq!(a.canonical("nonsense/nothing"), "nonsense/nothing");
        assert_eq!(a.canonical(""), "");
    }

    #[test]
    fn the_two_sides_of_a_pair_compare_equal_through_canonical() {
        let a = a();
        assert_eq!(a.canonical("image/heic"), a.canonical("image/heif"));
        assert_eq!(
            a.canonical("video/x-matroska"),
            a.canonical("video/matroska")
        );
    }

    #[test]
    fn a_missing_file_is_empty_not_a_panic() {
        let a = Aliases::from_str("");
        assert_eq!(a.canonical("image/heic"), "image/heic");
    }

    #[test]
    fn a_malformed_line_is_skipped_not_a_panic() {
        let a = Aliases::from_str("noSpaceHere\n\nimage/heic image/heif\n  \n");
        assert_eq!(a.canonical("image/heic"), "image/heif");
        assert_eq!(a.canonical("noSpaceHere"), "noSpaceHere");
    }

    // The only test here that reads this box's own file, and it asserts the property the row path depends on: one hop settles a type, because a canonical name is never itself an alias.
    #[test]
    fn the_live_table_resolves_in_one_hop() {
        let a = Aliases::load();
        for mime in [
            "image/heic",
            "video/x-matroska",
            "image/jpeg",
            "nonsense/nothing",
        ] {
            let once = a.canonical(mime).to_string();
            assert_eq!(a.canonical(&once), once, "{mime} needs a second hop");
        }
    }

    #[test]
    fn higher_priority_aliases_override_collisions_without_dropping_system_rows() {
        let system = "image/heic image/heif\napplication/x-shared text/plain\n";
        let user = "application/x-shared application/json\napplication/x-custom text/x-custom\n";
        let a = Aliases::from_sources([system, user]);
        assert_eq!(a.canonical("image/heic"), "image/heif");
        assert_eq!(a.canonical("application/x-shared"), "application/json");
        assert_eq!(a.canonical("application/x-custom"), "text/x-custom");
    }

    #[test]
    fn camera_raw_lookup_honours_aliases_including_non_image_targets() {
        let plain = Aliases::from_str("image/x-panasonic-raw2 image/x-panasonic-rw2\n");
        assert!(plain.is_camera_raw(plain.canonical("image/x-panasonic-raw2")));
        assert!(!plain.is_camera_raw("text/plain"));
        assert!(!plain.is_camera_raw("image/png"));

        let remapped = Aliases::from_str("image/x-canon-cr2 application/x-custom-raw\n");
        assert!(remapped.is_camera_raw("application/x-custom-raw"));
        assert!(!remapped.is_camera_raw("image/x-canon-cr2"));
    }

    #[test]
    fn raw_aliases_keep_long_canonical_overrides() {
        let raw = "image/x-canon-cr2";
        for len in [65535, 65536] {
            let prefix = "application/";
            let canonical = format!("{prefix}{}", "x".repeat(len - prefix.len()));
            let user = format!("{raw} {canonical}\n");
            let aliases = Aliases::from_sources(["image/x-canon-cr2 image/x-old\n", &user]);
            let resolved = aliases.canonical(raw);
            assert!(aliases.is_camera_raw(resolved), "RAW target of {len} bytes");
            assert!(resolved == canonical, "canonical target of {len} bytes");
            assert!(!aliases.is_camera_raw("image/x-old"));
        }
    }
}
