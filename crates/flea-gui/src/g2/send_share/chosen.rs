use super::{join::Pipe, seams::Action};
use crate::state::Shell;
use flea::ui_logic_file_ops::collide::{self, Request};
use gpui::{Context, Window};

impl Shell {
    // A checked provider row: claim it, dispatch through this side's sender, then close the snapshot.
    pub(crate) fn provider_chosen(
        &mut self,
        chosen: &crate::g2::context_menus::join::Chosen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = chosen.captured.side;
        if !matches!(
            chosen.action.as_str(),
            "localsend" | "taildrop" | "sharelink" | "dropbox" | "airdrop" | "flux"
        ) || chosen.captured.background
            || self.panes.get(side).and_then(Option::as_ref).is_none()
            || !chosen.claim()
        {
            return;
        }
        let catalog = self.locale.catalog.clone();
        let id = chosen.captured.id;
        let actions = match chosen.action.as_str() {
            "localsend" => {
                let backend = self.panes[side]
                    .as_ref()
                    .and_then(|host| host.backend.as_ref());
                self.menu.providers.sides[side].send_localsend(
                    &Pipe(backend),
                    &chosen.leaf,
                    &chosen.paths,
                    &catalog,
                )
            }
            "airdrop" => {
                self.airdrop_chosen(chosen, window, cx);
                Vec::new()
            }
            "flux" => {
                self.menu.providers.sides[side].send_flux(&chosen.leaf, &chosen.paths, &catalog)
            }
            "taildrop" => {
                let backend = self.panes[side]
                    .as_ref()
                    .and_then(|host| host.backend.as_ref());
                self.menu.providers.sides[side].send_taildrop(
                    &Pipe(backend),
                    &chosen.leaf,
                    &chosen.paths,
                    id,
                    &catalog,
                )
            }
            "sharelink" => {
                let path = if chosen.paths.len() == 1 {
                    chosen.paths[0].as_str()
                } else {
                    ""
                };
                self.menu.providers.sides[side].copy_share_link(path, &catalog)
            }
            _ => {
                let dest = self.menu.providers.account[side].path.clone();
                if self.menu.providers.destination[side] == Some(true)
                    && !dest.is_empty()
                    && self.menu.providers.sides[side].dropbox_ready()
                {
                    let request = Request::new()
                        .with("c", &collide::text("transfer"))
                        .with("op", &collide::text("move"))
                        .with("menuId", &id.to_string())
                        .with("dest", &collide::text(&dest));
                    self.ask_operation(side, &request, &[], false, window, cx);
                    Vec::new()
                } else {
                    vec![Action::Say(catalog.tr("send.providers.menu_stale"), true)]
                }
            }
        };
        if self
            .menu
            .captured
            .as_ref()
            .is_none_or(|capture| capture.id != id || capture.side != side)
        {
            self.menu_send(
                side,
                format!("{{\"c\":\"menuaction\",\"op\":\"close\",\"id\":{id}}}"),
                cx,
            );
        }
        self.provider_actions(side, actions, window, cx);
    }
}
