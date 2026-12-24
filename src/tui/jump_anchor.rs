// The folder Tab filled in, held exactly while its lossy spelling still leads the typed line.
use super::completion;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Anchor {
    text: String,
    target: PathBuf,
}

impl Anchor {
    // The slash Tab adds is not part of the name, so deleting it still names the same folder.
    fn new(text: &str, target: PathBuf) -> Self {
        Self { text: text.strip_suffix('/').unwrap_or(text).to_owned(), target }
    }

    // Sample input: with the text "/d/raw", "/d/raw/kid" leaves "/kid", "/d/raw" leaves "" and "/d/rawer" is another folder.
    pub fn rest<'a>(&self, value: &'a str) -> Option<&'a str> {
        value.strip_prefix(self.text.as_str()).filter(|rest| rest.is_empty() || rest.starts_with('/'))
    }
}

// The path a typed line names: below the anchor when the line still starts with it, as spelled otherwise.
pub fn resolve(value: &str, anchor: Option<&Anchor>, home: &Path, current: &Path) -> PathBuf {
    match anchor.and_then(|anchor| Some((anchor, anchor.rest(value)?))) {
        Some((anchor, rest)) => anchor.target.join(rest.trim_start_matches('/')),
        None => completion::expand(value, home, current),
    }
}

impl super::Jump {
    pub fn anchor(&self) -> Option<&Anchor> {
        self.anchor.as_ref()
    }

    // Return, Tab and the listed completion all read the line here, so they cannot name different folders.
    pub fn resolve(&self, value: &str, current: &Path) -> PathBuf {
        completion::lexical(&resolve(value, self.anchor(), Path::new(&super::home()), current))
    }

    // Tab's text for the highlighted folder. Only a text that would open another folder needs its exact target kept.
    pub fn take(&mut self, current: &Path) -> Option<String> {
        let choice = self.chosen()?;
        let mut text = flea::bytename::display(&choice.path).into_owned();
        if !text.ends_with('/') {
            text.push('/');
        }
        let target = choice.target.clone();
        if self.resolve(&text, current) != completion::lexical(&target) {
            self.anchor = Some(Anchor::new(&text, target));
        }
        Some(text)
    }

    // An edit that leaves the anchored folder drops it for good: the same text typed again is only text.
    pub fn edited(&mut self, value: &str) {
        self.anchor = self.anchor.take().filter(|anchor| anchor.rest(value).is_some());
    }
}
