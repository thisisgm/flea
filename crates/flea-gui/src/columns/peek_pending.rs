use std::collections::HashMap;

/// The asks this view made and still awaits, counted per sent key, so another client's reply never lands in a column.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pending(HashMap<String, InFlight>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct InFlight {
    path: String,
    count: u32,
    changed: bool,
}

impl Pending {
    pub fn track(&mut self, path: &str, sent: &str) {
        self.0
            .entry(sent.to_owned())
            .or_insert_with(|| InFlight {
                path: path.to_owned(),
                count: 0,
                changed: false,
            })
            .count += 1;
    }

    pub fn has(&self, sent: &str) -> bool {
        self.count(sent) > 0
    }

    pub fn count(&self, sent: &str) -> u32 {
        self.0.get(sent).map_or(0, |scan| scan.count)
    }

    pub(in crate::columns) fn mark_changed(&mut self, path: &str) -> bool {
        let mut scanning = false;
        for scan in self.0.values_mut().filter(|scan| scan.path == path) {
            scan.changed = true;
            scanning = true;
        }
        scanning
    }

    /// Retire one ask and report a change owed after the last scan for its path.
    pub fn drop_one(&mut self, sent: &str) -> bool {
        let Some(scan) = self.0.get_mut(sent) else {
            return false;
        };
        scan.count -= 1;
        if scan.count != 0 {
            return false;
        }
        let Some(scan) = self.0.remove(sent) else {
            return false;
        };
        scan.changed && !self.0.values().any(|waiting| waiting.path == scan.path)
    }

    pub fn len(&self) -> usize {
        self.0.values().map(|scan| scan.count as usize).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(in crate::columns) fn carry(&self, sent: &str, into: &mut Self) {
        if let Some(scan) = self.0.get(sent) {
            into.0.insert(sent.to_owned(), scan.clone());
        }
    }
}
