use super::mime::{ascii_suffix, last_component, Db, HashMap};

// One pass over many names: each spelling of an extension is resolved once.
pub struct Lookups<'a> {
    db: &'a Db,
    seen: HashMap<String, Option<&'a str>>,
}

impl<'a> Lookups<'a> {
    pub fn new(db: &'a Db) -> Self {
        Lookups {
            db,
            seen: HashMap::default(),
        }
    }

    // The answer Db::lookup gives. Only a whole-name glob can part two names that agree from their first inner dot on.
    pub fn lookup(&mut self, name: &str) -> Option<&'a str> {
        let db = self.db;
        let base = last_component(name);
        let shown = flea::bytename::display(base);
        // Lowercasing can depend on the letters before it outside ASCII, so only an ASCII extension is shared.
        let Some(suffix) = ascii_suffix(&shown) else {
            return db.lookup(base);
        };
        if let Some(found) = db.by_dotted_whole_name(&shown) {
            return Some(found);
        }
        if let Some(found) = self.seen.get(suffix) {
            return *found;
        }
        let found = db.by_extension_suffix(&shown, suffix);
        self.seen.insert(suffix.to_owned(), found);
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotted_whole_names_beat_the_cached_suffix() {
        let globs = concat!(
            "50:text/plain:*.txt\n",
            "50:text/x-cmake:CMakeLists.txt\n",
            "50:text/x-literal:k.txt\n",
        );
        let db = Db::from_str(globs);
        let mut pass = Lookups::new(&db);
        assert_eq!(pass.lookup("other.txt"), Some("text/plain"));
        for (name, expected) in [
            ("CMakeLists.txt", "text/x-cmake"),
            ("CMa\u{212a}eLists.txt", "text/x-cmake"),
            ("\u{212a}.txt", "text/x-literal"),
        ] {
            assert_eq!(pass.lookup(name), Some(expected), "{name}");
        }
        assert_eq!(pass.lookup("another.txt"), Some("text/plain"));
    }

    #[test]
    fn one_pass_answers_every_name_as_a_single_lookup_does() {
        let globs = concat!(
            "50:text/plain:*.txt\n",
            "50:text/x-c++src:*.C:cs\n",
            "50:text/x-csrc:*.c\n",
            "50:application/x-compressed-tar:*.tar.gz\n",
            "50:application/gzip:*.gz\n",
            "50:text/x-cmake:CMakeLists.txt\n",
            "50:text/x-readme:README.MD:cs\n",
            "50:text/markdown:*.md\n",
            "50:application/octet-stream:*.dxf\n",
            "50:text/x-long:*.long\n",
        );
        let d = Db::from_str(globs);
        let long = format!("{}.LONG", "a".repeat(super::super::mime::LOWER_BYTES));
        let exact_txt = flea::bytename::name_text(b"bad\xff.txt");
        let exact_long = flea::bytename::name_text(b"bad\xff.LONG");
        let names = [
            "a.txt",
            "b.txt",
            "B.TXT",
            "CMakeLists.txt",
            "cmakelists.TXT",
            "x/CMakeLists.txt",
            "a.c",
            "a.C",
            "x.tar.gz",
            "x.y.tar.gz",
            "x.gz",
            "README.MD",
            "readme.md",
            "plan.dxf",
            ".dxf",
            ".txt",
            ".hidden.txt",
            "none",
            "",
            "dir.txt/none",
            "photo.nef",
            "x.\u{3a3}",
            "a.b.\u{e9}",
            "\u{130}.txt",
            "trailing.",
            "..",
            long.as_str(),
            exact_txt.as_ref(),
            exact_long.as_ref(),
        ];
        let mut pass = Lookups::new(&d);
        for _ in 0..2 {
            for name in names {
                assert_eq!(pass.lookup(name), d.lookup(name), "{name:?}");
            }
        }
        assert_eq!(d.lookup(&long), Some("text/x-long"));
    }
}
