//! Live choice validation and the flyout leaf and tag shortcuts.
use super::*;

impl Menu {
    pub(in crate::g2::context_menus) fn keyboard_flyout(&self) -> Option<&Flyout> {
        self.flyout.as_ref().filter(|flyout| !flyout.preview)
    }

    /// A menu-context action from the key table.
    pub fn act(
        &mut self,
        action: &str,
        live: Option<&[Entry]>,
        identity_now: &str,
        env: &Env,
        window: &Window,
    ) -> Outcome {
        if !self.opened() {
            return Outcome::Nothing;
        }
        let in_flyout = self.keyboard_flyout().is_some();
        match action {
            "escape" if in_flyout => self.close_flyout(),
            "escape" => self.close(),
            "parent" if self.flyout.as_ref().is_some_and(|f| f.parent.is_some()) => {
                self.close_flyout()
            }
            "cursorDown" | "focusNext" => self.step(in_flyout, 1),
            "cursorUp" | "focusPrevious" => self.step(in_flyout, -1),
            "menuRight" => self.enter_row(env, window),
            "open" | "preview" => self.choose(live, identity_now, env, window),
            _ => self.letter(action, live, identity_now, window),
        }
    }

    fn close_flyout(&mut self) -> Outcome {
        if self
            .flyout
            .as_ref()
            .is_some_and(|flyout| flyout.parent.is_none())
        {
            return self.close();
        }
        if self.flyout.is_none() {
            return Outcome::Nothing;
        }
        self.retire_flyout();
        Outcome::Redraw
    }

    pub(in crate::g2::context_menus) fn step(&mut self, in_flyout: bool, delta: isize) -> Outcome {
        if !in_flyout {
            self.retire_flyout();
        }
        let card = match (in_flyout, &mut self.flyout, &mut self.card) {
            (true, Some(flyout), _) => &mut flyout.card,
            (_, _, Some(card)) => card,
            _ => return Outcome::Nothing,
        };
        card.step(delta, self.last_pointer);
        Outcome::Redraw
    }

    fn enter_row(&mut self, env: &Env, window: &Window) -> Outcome {
        if self.flyout.is_some() {
            return self.enter_preview();
        }
        let Some(row) = self.card.as_ref().and_then(|card| card.cursor) else {
            return Outcome::Nothing;
        };
        self.open_row(row, false, env, window)
    }

    pub(super) fn enter_preview(&mut self) -> Outcome {
        let Some(flyout) = self.flyout.as_mut().filter(|f| f.preview) else {
            return Outcome::Nothing;
        };
        flyout.preview = false;
        flyout.card.cursor = Card::first(&flyout.card.entries);
        flyout.card.settle_cursor(self.last_pointer);
        Outcome::Redraw
    }

    pub(super) fn refresh_open_leaves(&mut self, row: usize, env: &Env, window: &Window) {
        let Some(flyout) = self.flyout.as_ref().filter(|f| f.parent == Some(row)) else {
            return;
        };
        let preview = flyout.preview;
        let selected = flyout
            .card
            .cursor
            .map(|index| flyout.card.entries[index].id.clone());
        if self.open_row(row, preview, env, window) == Outcome::Nothing {
            self.retire_flyout();
            return;
        }
        if let (Some(selected), Some(flyout)) = (selected, &mut self.flyout)
            && let Some(index) = flyout
                .card
                .entries
                .iter()
                .position(|leaf| leaf.id == selected && leaf.steppable())
        {
            flyout.card.cursor = Some(index);
            flyout.card.settle();
            flyout.card.seed_pointer(self.last_pointer);
        }
    }

    pub(super) fn open_row(
        &mut self,
        row: usize,
        preview: bool,
        env: &Env,
        window: &Window,
    ) -> Outcome {
        let Some(card) = &self.card else {
            return Outcome::Nothing;
        };
        let entry = &card.entries[row];
        let Some(leaves) = entry
            .submenu
            .as_ref()
            .filter(|leaves| entry.steppable() && !leaves.is_empty())
        else {
            return Outcome::Nothing;
        };
        let action = entry.action.to_string();
        self.open_flyout(Some(row), &action, leaves.clone(), env, window);
        if preview && let Some(flyout) = &mut self.flyout {
            flyout.preview = true;
            flyout.card.cursor = None;
        }
        Outcome::Redraw
    }

    fn moved(&self, identity_now: &str) -> bool {
        self.face.holds_selection() && identity_now != self.identity
    }

    fn fire(
        &mut self,
        live: Option<&[Entry]>,
        action: String,
        leaf: String,
        identity_now: &str,
    ) -> Outcome {
        let rows = live.map_or_else(
            || {
                self.card
                    .as_ref()
                    .map(|c| c.entries.clone())
                    .unwrap_or_default()
            },
            <[Entry]>::to_vec,
        );
        let checked = refresh::validate_choice(&rows, &action, &leaf, self.moved(identity_now));
        // A Tags choice keeps the menu and its flyout up for the answer, as v0.3.12 ContextMenu.qml does; a refusal still closes.
        if action != "tags" || checked.is_err() {
            self.close();
        }
        match checked {
            Ok(()) => Outcome::Fire { action, leaf },
            Err(refusal) => Outcome::Refused(refusal.key()),
        }
    }

    pub(super) fn choose(
        &mut self,
        live: Option<&[Entry]>,
        identity_now: &str,
        env: &Env,
        window: &Window,
    ) -> Outcome {
        if let Some(flyout) = self.keyboard_flyout() {
            let Some(leaf) = flyout
                .card
                .cursor
                .map(|at| flyout.card.entries[at].id.to_string())
            else {
                return Outcome::Nothing;
            };
            return self.choose_leaf(&leaf, live, identity_now, window);
        }
        let Some(card) = &self.card else {
            return Outcome::Nothing;
        };
        let Some(row) = card.cursor else {
            return Outcome::Nothing;
        };
        if card.entries[row].has_submenu() {
            return self.enter_row(env, window);
        }
        let action = card.entries[row].action.to_string();
        self.fire(live, action, String::new(), identity_now)
    }

    pub(super) fn choose_leaf(
        &mut self,
        leaf: &str,
        live: Option<&[Entry]>,
        identity_now: &str,
        window: &Window,
    ) -> Outcome {
        let Some(flyout) = &self.flyout else {
            return Outcome::Nothing;
        };
        let action = flyout.action.clone();
        if flyout.parent.is_some() {
            let card = &flyout.card;
            let fits_viewport =
                card.frame.x + card.frame.w <= f32::from(window.viewport_size().width);
            if !card.entries.iter().any(|entry| {
                entry.id == leaf
                    && entry.steppable()
                    && (entry.label_prefix_len.is_none() || fits_viewport)
            }) {
                self.close();
                return Outcome::Refused(Refusal::Unavailable.key());
            }
            return self.fire(live, action, leaf.to_owned(), identity_now);
        }
        let for_rail = matches!(self.face, Face::Rail | Face::Place);
        let lone = rows::lone_choice(
            &action,
            leaf,
            for_rail,
            self.face == Face::Header,
            self.face.holds_selection(),
            &self.identity,
            identity_now,
        );
        self.close();
        match lone {
            Lone::Moved => Outcome::Refused(Refusal::Moved.key()),
            Lone::Unknown => Outcome::Refused(Refusal::Unavailable.key()),
            Lone::Fire(_) => Outcome::Fire {
                action,
                leaf: leaf.to_owned(),
            },
        }
    }

    // A flyout leaf's own letter, or a tag digit for the Tags flyout.
    pub(super) fn letter(
        &mut self,
        action: &str,
        live: Option<&[Entry]>,
        identity_now: &str,
        window: &Window,
    ) -> Outcome {
        if let Some(flyout) = self.keyboard_flyout()
            && flyout
                .card
                .entries
                .iter()
                .any(|leaf| leaf.id == action && leaf.steppable())
        {
            return self.choose_leaf(action, live, identity_now, window);
        }
        let Some(slot) = action
            .strip_prefix("tag")
            .and_then(|n| n.parse::<u8>().ok())
        else {
            return Outcome::Nothing;
        };
        let tags = self.card.as_ref().and_then(|card| {
            card.entries
                .iter()
                .find(|e| e.action == "tags" && !e.disabled)
        });
        let Some(leaf) = tags
            .and_then(|row| row.submenu.as_ref())
            .and_then(|leaves| leaves.iter().find(|l| l.tag == Some(slot)))
        else {
            return Outcome::Nothing;
        };
        let leaf = leaf.id.to_string();
        self.fire(live, "tags".into(), leaf, identity_now)
    }
}

/// Resolves a flyout action against live menu entries, including dynamic flyouts like Open With, Compress, Sort, Scripts and Share providers.
pub(in crate::g2::context_menus) fn submenu_for(
    action: &str,
    entries: &[Entry],
    clipboard: bool,
) -> rows::Submenu {
    match rows::submenu_for(action, entries, clipboard) {
        rows::Submenu::None
            if matches!(
                action,
                "openWith"
                    | "compress"
                    | "sort"
                    | "taildrop"
                    | "airdrop"
                    | "flux"
                    | "localsend"
                    | "sendRclone"
                    | "runScript"
            ) =>
        {
            let role = crate::g2::plugins::menu::send_role(action);
            entries
                .iter()
                .position(|entry| {
                    entry.action == action
                        || role.is_some_and(|wanted| {
                            crate::g2::plugins::menu::send_role(&entry.action) == Some(wanted)
                        })
                })
                .map_or(rows::Submenu::Refuse, |row| {
                    if entries[row].disabled || !entries[row].has_submenu() {
                        rows::Submenu::Refuse
                    } else {
                        rows::Submenu::Row(row)
                    }
                })
        }
        other => other,
    }
}
