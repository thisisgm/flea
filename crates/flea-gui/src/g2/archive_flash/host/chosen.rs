//! Menu choices the archive host claims: compress, a password card, extract and flash.
use super::*;
use crate::backend::transfers::Kind;
use flea::ui_logic_settings_pages::pages;

impl Shell {
    /// A captured menu choice this host owns; true once it claimed the snapshot.
    pub(crate) fn archive_chosen(
        &mut self,
        chosen: &Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let action = chosen.action.as_str();
        if !matches!(
            action,
            "compress" | "compressPassword" | "extract" | "flashDrive"
        ) {
            return false;
        }
        let side = chosen.captured.side;
        if !chosen.captured.ready || chosen.captured.background || chosen.paths.is_empty() {
            return false;
        }
        let Some(host) = self.panes.get(side).and_then(Option::as_ref) else {
            return false;
        };
        if host.backend.is_none() || !chosen.claim() {
            return false;
        }
        let base = host.path.clone();
        let menu = chosen.captured.id;
        let catalog = self.locale.catalog.clone();
        let password = action == "compressPassword" || chosen.leaf == "compressPassword";
        if action == "compress" && !password {
            let paths: Vec<&str> = chosen.paths.iter().map(String::as_str).collect();
            let leaves = logic::path_leaves(&paths);
            let stem = archive::archive_stem(
                &leaves.iter().map(String::as_str).collect::<Vec<_>>(),
                &logic::leaf_of(&base),
            );
            let format = chosen.leaf.as_str();
            let line = wire::compress_request(
                &paths,
                &join(&base, &format!("{stem}.{format}")),
                format,
                menu,
            );
            let sticky = logic::compress_sticky(&catalog, paths.len(), format);
            self.archive_effects(
                side,
                vec![
                    Effect::Send(line),
                    Effect::Say {
                        text: sticky,
                        error: false,
                    },
                ],
                window,
                cx,
            );
            self.archive_menu_close(side, menu, cx);
        } else if password {
            if let Some(busy) =
                super::super::card_busy(self.operations.archive.card_open(), false, &catalog)
            {
                self.archive_effects(side, vec![busy], window, cx);
                self.archive_menu_close(side, menu, cx);
                return true;
            }
            let reported: Vec<&str> = self.operations.archive.formats[side]
                .archive
                .iter()
                .map(String::as_str)
                .collect();
            let (card, effects) = Compress::open(
                chosen.paths.clone(),
                &base,
                &logic::leaf_of(&base),
                menu,
                &reported,
            );
            // A new card reads no eye until it paints, never the last card's.
            self.operations.archive.eye.set(None);
            self.operations.archive.confirm_eye.set(None);
            self.operations.archive.compress = Some(card);
            self.operations.archive.card_side = side;
            self.operations.archive.card_menu = Some(menu);
            self.archive_effects(side, effects, window, cx);
        } else if action == "extract" {
            // Issue 397: several archives run one of today's extracts each, into its own folder with its own card.
            let mut effects = Vec::with_capacity(chosen.paths.len());
            for path in &chosen.paths {
                effects.push(self.extract_beside(side, path, menu));
            }
            self.archive_effects(side, effects, window, cx);
            self.archive_menu_close(side, menu, cx);
        } else {
            let path = chosen.paths[0].clone();
            self.archive_menu_close(side, menu, cx);
            if self.operations.archive.flash.running() && self.operations.archive.flash_side != side
            {
                let busy = flea::ui_logic_archive_flash::flash::already_running(&catalog);
                self.archive_effects(
                    side,
                    vec![Effect::Say {
                        text: busy,
                        error: true,
                    }],
                    window,
                    cx,
                );
                return true;
            }
            self.operations.archive.flash_side = side;
            let effects = self.operations.archive.flash.open_with_image(&path);
            self.archive_effects(side, effects, window, cx);
        }
        cx.notify();
        true
    }

    /// One archive's extract into its own folder beside it, remembered synchronously on send.
    fn extract_beside(&mut self, side: usize, path: &str, menu: u64) -> Effect {
        let dest = join(parent(path), &archive::extract_dir(&logic::leaf_of(path)));
        let line = wire::extract_request(path, &dest, menu);
        let asked = (side, path.to_owned(), dest);
        let extracts = &mut self.operations.archive.extracts;
        extracts.retain(|extract| *extract != asked);
        extracts.push(asked);
        Effect::Send(line)
    }

    /// Settings > View > Opening: an opened real archive extracts beside itself; false leaves the open to its usual route.
    pub(crate) fn extract_opened(
        &mut self,
        side: usize,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !path.starts_with('/') {
            return false;
        }
        let leaf = logic::leaf_of(path);
        let formats = &self.operations.archive.formats[side];
        if !pages::not_false(&self.launch.settings.data, &["extractOnOpen"])
            || !formats.known
            || !archive::can_extract_on_open(&leaf, formats.caps)
        {
            return false;
        }
        // Check both the synchronously registered extracts list (closing the race before extractstarted arrives)
        // and the backend transfer tracker so a second press never starts a duplicate copy.
        let pending = self
            .operations
            .archive
            .extracts
            .iter()
            .any(|(s, p, _)| *s == side && p == path);
        let running = self.panes[side]
            .as_ref()
            .and_then(|host| host.backend.as_ref())
            .and_then(|backend| backend.transfers_where(&|at| at == path));
        if pending || running == Some(Kind::Archive) {
            let busy = self.locale.catalog.tr("archive.already_extracting");
            self.opener_say(side, busy, false, cx);
            return true;
        }
        let extract = self.extract_beside(side, path, 0);
        self.archive_effects(side, vec![extract], window, cx);
        true
    }
}
