//! The Combine card borrows the captured selection's held pictures, including late viewport answers.
use crate::{
    g2::print_convert::{model::Card, seam::Thumbnail},
    state::Shell,
};
use gpui::Context;
use std::{
    path::Path,
    rc::{Rc, Weak},
    sync::Arc,
};

#[derive(Default)]
pub(super) struct Matches {
    generation: u64,
    window: Weak<crate::list::pane::Held>,
    path: String,
    indices: Vec<(String, Option<usize>)>,
}

impl Shell {
    pub(crate) fn sync_output_thumbnails(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.output.view.clone() else {
            return;
        };
        let current = view.read(cx);
        if !matches!(current.model.card, Some(Card::Combine(_))) {
            self.output.matched_thumbnails = Matches::default();
            return;
        }
        let Some(selection) = current.model.selection.as_ref() else {
            return;
        };
        let generation = selection.generation;
        let Some(host) = self.panes[self.output.owner].as_ref() else {
            return;
        };
        let matches = &mut self.output.matched_thumbnails;
        let window = Rc::downgrade(&host.pane.held);
        let order_matches = matches.indices.len() == selection.files.len()
            && matches
                .indices
                .iter()
                .zip(&selection.files)
                .all(|((cached, _), source)| cached == &source.path);
        if matches.generation != generation
            || !matches.window.ptr_eq(&window)
            || matches.path != host.path
            || !order_matches
        {
            let parent = Path::new(&host.path);
            let names: foldhash::HashMap<_, _> = host
                .pane
                .held
                .rows
                .iter()
                .enumerate()
                .map(|(at, row)| (row.name.as_str(), at))
                .collect();
            matches.indices = selection
                .files
                .iter()
                .map(|source| {
                    let path = Path::new(&source.path);
                    let index = (path.parent() == Some(parent))
                        .then(|| path.file_name()?.to_str())
                        .flatten()
                        .and_then(|name| names.get(name).copied());
                    (source.path.clone(), index)
                })
                .collect();
            matches.window = window;
            matches.generation = generation;
            matches.path.clone_from(&host.path);
        }
        let list = host.list.borrow();
        let pictures = selection
            .files
            .iter()
            .zip(&matches.indices)
            .map(|(source, (_, index))| {
                let index = (*index)?;
                let row = &host.pane.held.rows[index];
                let picture = list.pictures.lend(host.pane.held.index_at(index), row)?;
                Some(Thumbnail {
                    path: source.path.clone(),
                    size: picture.decoded(),
                    image: picture.image.clone(),
                })
            })
            .collect::<Option<Vec<_>>>();
        let Some(pictures) = pictures else { return };
        let same = pictures.len() == current.thumbnails.len()
            && pictures.iter().zip(&current.thumbnails).all(|(a, b)| {
                a.path == b.path && a.size == b.size && Arc::ptr_eq(&a.image, &b.image)
            });
        drop(list);
        if !same {
            view.update(cx, |view, cx| {
                view.set_thumbnails(generation, pictures, cx);
            });
        }
    }
}
