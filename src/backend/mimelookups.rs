use super::mime::{last_component, with_lower, Db, HashMap};

// One pass over many names: each spelling of an extension is resolved once.
pub struct Lookups<'a, 'n> {
    db: &'a Db,
    seen: HashMap<&'n str, Option<&'a str>>,
}

impl<'a, 'n> Lookups<'a, 'n> {
    pub fn new(db: &'a Db) -> Self {
        Lookups {
            db,
            seen: HashMap::default(),
        }
    }

    // The answer Db::lookup gives. Only a whole-name glob can part two names that agree from their first inner dot on.
    pub fn lookup(&mut self, name: &'n str) -> Option<&'a str> {
        let db = self.db;
        let base = last_component(name);
        let inner_dot = base
            .bytes()
            .skip(1)
            .position(|byte| byte == b'.')
            .map(|at| at + 1);
        // Lowercasing can depend on the letters before it outside ASCII, so only an ASCII extension is shared.
        let suffix = inner_dot
            .map(|dot| &base[dot..])
            .filter(|suffix| suffix.is_ascii());
        let (Some(suffix), std::borrow::Cow::Borrowed(shown)) =
            (suffix, flea::bytename::display(base))
        else {
            return db.lookup(base);
        };
        with_lower(shown, |lower| {
            db.by_whole_name(shown, lower).or_else(|| {
                *self
                    .seen
                    .entry(suffix)
                    .or_insert_with(|| db.by_extension(shown, lower))
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
