//! The Kind words of one rows answer: each row carries an index, and each type is described once.
use super::{Aliases, Kinds, UNKNOWN_KIND};
use foldhash::{HashMap, HashMapExt};

pub(super) struct KindList<'a> {
    // In the order the rows first use them, which is the order the wire sends.
    words: Vec<String>,
    by_type: HashMap<&'a str, usize>,
}

impl<'a> KindList<'a> {
    pub(super) fn new() -> Self {
        Self {
            words: Vec::new(),
            by_type: HashMap::new(),
        }
    }

    pub(super) fn word(&mut self, word: &str) -> usize {
        self.words
            .iter()
            .position(|known| known == word)
            .unwrap_or_else(|| {
                self.words.push(word.to_owned());
                self.words.len() - 1
            })
    }

    pub(super) fn of(
        &mut self,
        folder: bool,
        mime: Option<&'a str>,
        aliases: &Aliases,
        kinds: &mut Kinds,
    ) -> usize {
        if folder {
            return self.word("Folder");
        }
        let Some(mime) = mime else {
            return self.word(UNKNOWN_KIND);
        };
        if let Some(&at) = self.by_type.get(mime) {
            return at;
        }
        let described = kinds.comment(aliases.canonical(mime));
        let at = self.word(described.as_deref().unwrap_or(UNKNOWN_KIND));
        self.by_type.insert(mime, at);
        at
    }

    pub(super) fn words(&self) -> &[String] {
        &self.words
    }
}
