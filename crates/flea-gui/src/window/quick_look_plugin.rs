//! Quick Look asks a previewer plugin for a file it cannot show itself; the answer replaces the refusal card.
use super::super::docs::{wrap_saved, Look};
use crate::window::selection_preview::plugin::{previewers, Previewer};
use crate::{
    g2::quick_look_overlay::{
        doc::{Doc, View},
        Body, RasterRefusal, StagedPicture, Subject,
    },
    state::Shell,
};
use flea::{jsondoc::Json, protocol::RowFacts, ui_logic_preview_core::kinds::State};
use gpui::{AppContext, Context, Task, Window};

#[path = "quick_look_plugin_answer.rs"]
mod reply;
use reply::{receive, Answer, Content};

#[derive(Default)]
pub(in crate::window::quick_look) struct Asks {
    task: Option<Task<()>>,
    paging: Option<Paging>,
}

impl Asks {
    #[cfg(test)]
    pub(in crate::window::quick_look) fn stored(&self) -> bool {
        self.task.is_some()
    }

    #[cfg(test)]
    pub(in crate::window::quick_look) fn has_paging(&self) -> bool {
        self.paging.is_some()
    }

    #[cfg(test)]
    pub(in crate::window::quick_look) fn in_flight(&self) -> bool {
        self.paging
            .as_ref()
            .is_some_and(|paging| paging.in_flight.is_some())
    }
}

struct Paging {
    plugin: Previewer,
    row: RowFacts,
    path: String,
    shown: u32,
    desired: u32,
    in_flight: Option<Flight>,
    total: u32,
}

struct Flight {
    index: u32,
    _task: Task<()>,
}

#[path = "quick_look_plugin_turn.rs"]
mod turn;

fn request(path: &str, window: &Window) -> Json {
    let viewport = window.viewport_size();
    let dimension =
        |px: gpui::Pixels| Json::Num(f32::from(px).round().clamp(1., 8192.).to_string());
    Json::Obj(vec![
        ("op".into(), Json::Str("preview".into())),
        ("paths".into(), Json::Arr(vec![Json::Str(path.to_owned())])),
        ("width".into(), dimension(viewport.width)),
        ("height".into(), dimension(viewport.height)),
    ])
}

impl Shell {
    fn finish_quick_look_unsupported(
        &mut self,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut subject) = self
            .quick_look
            .as_ref()
            .filter(|host| host.token == token)
            .and_then(|host| host.view.read(cx).subject())
            .cloned()
        else {
            return;
        };
        subject.body = self.quick_look_refusal();
        self.show(subject, true, None, window, cx);
    }

    pub(in crate::window) fn quick_look_sniff_refused(
        &mut self,
        row: &RowFacts,
        path: &str,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.quick_look_previewer(row, path, token, window, cx) {
            self.finish_quick_look_unsupported(token, window, cx);
        }
    }

    pub(in crate::window::quick_look) fn quick_look_refusal(&self) -> Body {
        Body::cannot_show(
            &self.locale.catalog,
            State::Unsupported,
            false,
            false,
            Vec::new(),
        )
        .expect("an unsupported kind has a sentence")
    }

    // Only a local row asks; a later subject or a closed card drops the answer.
    pub(in crate::window::quick_look) fn quick_look_previewer(
        &mut self,
        row: &RowFacts,
        path: &str,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(card) = self.quick_look.as_mut() {
            card.previewer = Asks::default();
        }
        let host = crate::g2::plugins::service(cx);
        let plugins = previewers(host.read(cx));
        if plugins.is_empty() || !path.starts_with('/') {
            return false;
        }
        let request = request(path, window);
        let (row, path) = (row.clone(), path.to_owned());
        let task = cx.spawn_in(window, async move |this, cx| {
            for plugin in plugins {
                let asked = this.update(cx, |shell, cx| {
                    let current = shell.quick_look.as_ref().is_some_and(|h| h.token == token);
                    (current && shell.quick_look_open(cx)).then(|| {
                        host.update(cx, |h, cx| {
                            h.request_wait(&plugin.id, plugin.request(request.clone(), 0), cx)
                        })
                    })
                });
                let Ok(Some(receiver)) = asked else { return };
                let Some(receiver) = receiver else {
                    continue;
                };
                if let Some(answer) = receive(receiver, plugin.paged, 0, cx).await {
                    let staged = this.update_in(cx, |shell, window, cx| {
                        shell
                            .quick_look_current(token, cx)
                            .then(|| shell.stage_plugin_picture(&answer, window, cx))
                    });
                    let Ok(Some(staged)) = staged else { return };
                    let decoded = match staged {
                        Some(task) => match task.await {
                            Ok(picture) => Some(picture),
                            Err(refusal) => {
                                let _ = this.update_in(cx, |shell, window, cx| {
                                    if shell.quick_look_current(token, cx) {
                                        shell.first_plugin_picture_refused(refusal, window, cx);
                                    }
                                });
                                return;
                            }
                        },
                        None => None,
                    };
                    let _ = this.update_in(cx, |shell, window, cx| {
                        if shell.quick_look_current(token, cx) {
                            shell.quick_look_plugin_answer(
                                &row, &path, plugin, answer, decoded, window, cx,
                            );
                        }
                    });
                    return;
                }
            }
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.finish_quick_look_unsupported(token, window, cx);
            });
        });
        if let Some(card) = self.quick_look.as_mut() {
            card.previewer.task = Some(task);
            return true;
        }
        false
    }

    fn quick_look_current(&self, token: u64, cx: &gpui::App) -> bool {
        self.quick_look
            .as_ref()
            .is_some_and(|host| host.token == token && host.view.read(cx).is_open())
    }

    fn first_plugin_picture_refused(
        &mut self,
        refusal: RasterRefusal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.quick_look.as_ref() else {
            return;
        };
        let look = host.view.read(cx);
        let Some(mut subject) = look.subject().cloned() else {
            return;
        };
        subject.body = look
            .raster_refusal_body(State::Image, refusal)
            .unwrap_or_else(|| self.quick_look_refusal());
        self.show(subject, true, None, window, cx);
    }

    fn stage_plugin_picture(
        &self,
        answer: &Answer,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Task<Result<StagedPicture, RasterRefusal>>> {
        let Content::Picture { path, w, h } = &answer.content else {
            return None;
        };
        let page = answer.page.as_ref()?;
        let host = self.quick_look.as_ref()?;
        Some(host.view.update(cx, |view, cx| {
            view.stage_plugin_picture(path.clone(), (*w, *h), page, window, cx)
        }))
    }

    #[allow(clippy::too_many_arguments)]
    fn quick_look_plugin_answer(
        &mut self,
        row: &RowFacts,
        path: &str,
        plugin: Previewer,
        Answer { content, page }: Answer,
        decoded: Option<StagedPicture>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let subject = |state, body| Subject {
            name: row.name.clone(),
            hidden: crate::row::is_hidden_row(row),
            icon: row.icon.clone(),
            mode: row.mode,
            state,
            shape: flea::ui_logic_preview_core::rect::Shape::unknown(state),
            body,
        };
        let subject = match content {
            Content::Text(text) => {
                let theme = cx
                    .try_global::<crate::palette::Theme>()
                    .copied()
                    .unwrap_or_default();
                let look = Look {
                    theme,
                    face: self.active_typeface(),
                    muted: crate::list::Palette::inherited(&window.text_style(), theme).metadata,
                    mark: super::mark(row),
                };
                let catalog = self.locale.catalog.clone();
                let code = cx.new(|cx| {
                    let mut view = look.code(false);
                    view.set_catalog(catalog, cx);
                    view.set_active(true, cx);
                    view.set_subject(path, text.len() as u64, true, Some(text), cx);
                    view
                });
                let doc = Doc {
                    view: View::Code(code),
                    path: path.to_owned(),
                    page: 0,
                };
                // Opt-in text pages use saved wrap; legacy plugin replies keep their default.
                if page.is_some() {
                    wrap_saved(&doc.view, &self.launch.settings.data, cx);
                }
                let mut subject = subject(State::Text, Body::Doc(doc.clone()));
                subject.shape = doc.shape(State::Text, cx);
                subject
            }
            Content::Picture { path, w, h } => {
                let mut subject = subject(State::Image, Body::Image { path, w, h });
                subject.shape = flea::ui_logic_preview_core::rect::Shape {
                    kind: State::Image,
                    known: true,
                    w,
                    h,
                    orient: 1,
                };
                subject
            }
        };
        if let Some(host) = self.quick_look.as_mut() {
            host.ask = super::super::Ask::Nothing;
            let paging = page.as_ref().filter(|page| page.has_pager());
            host.previewer.paging = paging.map(|page| Paging {
                plugin,
                row: row.clone(),
                path: path.to_owned(),
                shown: page.index,
                desired: page.index,
                in_flight: None,
                total: page.total,
            });
        }
        let ready = subject.body.doc().is_some_and(|doc| doc.ready(cx));
        self.show_with_plugin_page(subject, ready || decoded.is_some(), None, page, window, cx);
        if let (Some(host), Some(picture)) = (&self.quick_look, decoded) {
            host.view
                .update(cx, |view, cx| view.install_plugin_picture(picture, cx));
        }
    }
}
