use super::peeks::{Landed, Peeked, Peeks};
use super::*;

/// Upper bound on non-drawn peeked directories kept in memory so cursor browsing stays bounded.
const MAX_HELD_PEEKS: usize = 32;

/// Extract the directory path from a `peek_key` (`"{path}\n{hidden}{hidden_last}"`), preserving newlines inside `path`.
fn key_path(key: &str) -> &str {
    key.rsplit_once('\n').map_or(key, |(path, _)| path)
}

impl Peeks {
    pub(super) fn touch_key(&mut self, key: String) {
        self.touch.retain(|held| held != &key);
        self.touch.push_back(key);
    }

    /// Evict oldest non-drawn peeked directories past `MAX_HELD_PEEKS`, protecting drawn tracks and `here`.
    pub(super) fn trim(&mut self, keep_paths: &[String], here: &str) {
        let protected = |path: &str| {
            (!here.is_empty() && path == here) || keep_paths.iter().any(|drawn| drawn == path)
        };
        let mut checked = 0;
        while self.rows.len() > MAX_HELD_PEEKS && checked < self.touch.len() {
            let Some(key) = self.touch.pop_front() else {
                break;
            };
            let path = key_path(&key);
            if protected(path) {
                self.touch.push_back(key);
                checked += 1;
                continue;
            }
            self.rows.remove(&key);
            self.orders.remove(&key);
            self.denials.remove(&key);
            if !self.rows.keys().any(|k| key_path(k) == path) {
                self.facts.remove(path);
            }
        }
    }

    /// Drop non-drawn peeked directories when leaving Columns view, keeping active tracks and `here`.
    pub fn retain_paths(&mut self, keep_paths: &[String], here: &str) {
        let protected = |path: &str| {
            (!here.is_empty() && path == here) || keep_paths.iter().any(|drawn| drawn == path)
        };
        let before = self.rows.len();
        self.rows.retain(|k, _| protected(key_path(k)));
        self.orders.retain(|k, _| self.rows.contains_key(k));
        self.denials.retain(|k, _| self.rows.contains_key(k));
        self.facts.retain(|p, _| protected(p));
        self.touch.retain(|k| self.rows.contains_key(k));
        if self.rows.len() != before {
            self.version += 1;
        }
    }
}

impl Area {
    /// ask(): again re-asks a held column, rearm asks with the first ask out, because the backend unwatched it.
    pub fn ask(&mut self, lens: &Lens<'_>, path: &str, again: bool, rearm: bool) {
        let ask = lens.ask(path, &self.drawn);
        if self.peeks.should_ask(&ask, again, rearm) {
            self.peeks.pending.track(path, &ask.sent());
            let child =
                std::path::Path::new(path).parent() == Some(std::path::Path::new(lens.here));
            let line = if self.folder_mtimes {
                ask.line_with_folder_mtime(child, true)
            } else {
                ask.line(child)
            };
            self.outbox.push(line);
            self.peek_requests += 1;
        }
    }

    /// onPeeked: a reply this view asked for under the folder's current order lands, the rest drop.
    pub fn peeked(
        &mut self,
        reply: &Peeked,
        pane: &PaneView<'_>,
        ports: &mut Ports<'_>,
        now: u64,
    ) -> Landed {
        let lens = pane.lens;
        let child = pane.child();
        let cursor_is_dir = pane.cursor_row.is_some_and(|row| row.dir);
        let (landed, changed) = self.peeks.land(reply, &lens.tag(&reply.path));
        if changed && self.draws(&reply.path) {
            self.ask(&lens, &reply.path, true, false);
        }
        if landed != Landed::Stored {
            return landed;
        }
        self.peeks.trim(&self.drawn, pane.lens.here);
        let settles = geometry::should_settle_hero(
            cursor_is_dir,
            &reply.path,
            &child,
            reply.denied.is_some(),
            reply.rows.len(),
        );
        if settles {
            self.hero_settled = Some(reply.path.clone());
        }
        self.landing.answered(&reply.path);
        // Nothing is laid out while the view is hidden: the sync that reveals it draws what the store holds by then.
        if !self.visible {
            return landed;
        }
        if self.defer_cursor {
            self.rebuild(pane);
            return landed;
        }
        let answered = self.answered(&lens, &child);
        self.host
            .peek_landed(Self::cursor(pane, &child), answered, ports.swap);
        self.sync(pane, ports, now);
        landed
    }

    /// A change during a scan is owed once the outstanding scan for that column has answered.
    pub fn changed(&mut self, path: &str, lens: &Lens<'_>) {
        if self.draws(path) && !self.peeks.pending.mark_changed(path) && self.answered(lens, path) {
            self.ask(lens, path, true, false);
        }
    }

    pub(crate) fn peek_superseded(&mut self, reply: &Peeked, pane: &PaneView<'_>) {
        if self.peeks.pending.drop_one(&reply.sent())
            && self.draws(&reply.path)
            && pane.child() == reply.path
        {
            self.ask(&pane.lens, &reply.path, true, false);
        }
    }

    fn draws(&self, path: &str) -> bool {
        self.visible && self.drawn.iter().any(|drawn| drawn == path)
    }

    /// A folder's remembered order changed with the path unchanged: each drawn column held under another order asks again.
    pub fn orders_changed(&mut self, lens: &Lens<'_>) {
        if self.visible {
            for path in self.drawn.clone() {
                self.ask(lens, &path, false, false);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_direct_child_is_replaceable_on_the_wire() {
        let mut area = Area::new(1100., 700., None, 0.33, PreviewSettings::default());
        let lens = Lens {
            here: "/files/open",
            hidden: false,
            hidden_last: false,
            first: 4,
            folder_size: flea::ui_logic_settings_pages::FolderSize::Size,
            orders: &|_| None,
        };
        area.ask(&lens, "/files", false, false);
        area.ask(&lens, "/files/open/child", false, false);
        assert_eq!(area.outbox.len(), 2);
        for (line, (path, child)) in area
            .outbox
            .iter()
            .zip([("/files", false), ("/files/open/child", true)])
        {
            let doc = flea::jsondoc::parse(line).unwrap();
            assert_eq!(
                doc.get("c").and_then(flea::jsondoc::Json::as_str),
                Some("peek")
            );
            assert_eq!(
                doc.get("path").and_then(flea::jsondoc::Json::as_str),
                Some(path)
            );
            assert_eq!(
                doc.get("child").and_then(flea::jsondoc::Json::as_bool),
                Some(child)
            );
        }
    }

    #[test]
    fn peeks_trim_bounds_cache_and_preserves_drawn_paths_including_newlines() {
        let mut peeks = Peeks::default();
        let here = "/files/open";
        let here_key = peeks::peek_key(here, false, false);
        peeks.seed(
            here_key.clone(),
            here,
            Rc::from([]),
            String::new(),
            peeks::Facts {
                dev: 77,
                writable: false,
            },
        );
        let kept = "/files/drawn\nname".to_string();
        let kept_key = peeks::peek_key(&kept, false, false);
        peeks.seed(
            kept_key.clone(),
            &kept,
            Rc::from([]),
            String::new(),
            peeks::Facts {
                dev: 1,
                writable: true,
            },
        );
        for i in 0..(MAX_HELD_PEEKS + 16) {
            let path = format!("/files/dir-{i}");
            peeks.seed(
                peeks::peek_key(&path, false, false),
                &path,
                Rc::from([]),
                String::new(),
                peeks::Facts {
                    dev: 1,
                    writable: true,
                },
            );
        }
        peeks
            .pending
            .track(&kept, &peeks::sent_key(&kept_key, 4, ""));
        peeks.trim(std::slice::from_ref(&kept), here);
        assert_eq!(peeks.rows.len(), MAX_HELD_PEEKS);
        assert!(peeks.answered(&here_key, here));
        assert_eq!(
            peeks.source(here),
            Some(peeks::Source {
                dir: here.into(),
                dev: 77,
                writable: false,
            })
        );
        assert!(peeks.answered(&kept_key, &kept));
        assert!(peeks.facts.contains_key(&kept));
        assert!(!peeks.facts.contains_key("/files/dir-0"));

        let version_before = peeks.version;
        peeks.retain_paths(std::slice::from_ref(&kept), here);
        assert_eq!(peeks.rows.len(), 2);
        assert_eq!(peeks.facts.len(), 2);
        assert_eq!(peeks.touch.len(), 2);
        assert!(peeks.answered(&here_key, here));
        assert_eq!(
            peeks.source(here),
            Some(peeks::Source {
                dir: here.into(),
                dev: 77,
                writable: false,
            })
        );
        assert!(peeks.answered(&kept_key, &kept));
        assert_eq!(peeks.pending.len(), 1, "in-flight asks remain tracked");
        assert_eq!(peeks.version, version_before + 1);
    }
}

#[cfg(test)]
mod folder_size_peek_tests {
    use super::*;
    use crate::navigation::folder_state::Order;
    use flea::ui_logic_settings_pages::FolderSize;

    #[test]
    fn size_ordered_peek_carries_folder_size_items_on_the_wire() {
        let mut area = Area::new(1100., 700., None, 0.33, PreviewSettings::default());
        let order = Order {
            key: "size",
            desc: true,
        };
        let lens = Lens {
            here: "/files/open",
            hidden: false,
            hidden_last: false,
            first: 20,
            folder_size: FolderSize::Items,
            orders: &|_| Some(order),
        };
        area.ask(&lens, "/files", false, false);
        assert_eq!(area.outbox.len(), 1);
        let doc = flea::jsondoc::parse(&area.outbox[0]).unwrap();
        assert_eq!(
            doc.get("folderSize").and_then(flea::jsondoc::Json::as_str),
            Some("items")
        );
        assert_eq!(
            doc.get("by").and_then(flea::jsondoc::Json::as_str),
            Some("size")
        );
    }
}
