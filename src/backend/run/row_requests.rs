use super::*;
use crate::backend::opsreq::destdir;

pub(in crate::backend::run) fn route(
    request: Request,
    line: &str,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
) -> Control {
    let Services {
        tb,
        pool,
        cache,
        ops,
        watch,
        loop_tx,
        ..
    } = services;
    match request {
        Request::Thumb {
            rows,
            cache_only,
            refresh,
            identity,
        } => {
            thumb_rows(
                out,
                &rows,
                st,
                tb,
                pool,
                cache,
                crate::backend::thumbreq::identity::Options {
                    cache_only,
                    refresh,
                    identity,
                },
            );
            out.flush().ok();
        }
        Request::ThumbWarm => super::thumbwarm::start(st, tb, pool, cache),
        Request::ThumbCancel { rows } => {
            if rows.is_empty() {
                cancel_all(st, pool);
            } else {
                for row in &rows {
                    cancel_row(out, st, pool, *row);
                }
            }
        }
        Request::TrashThumb { line } => {
            crate::backend::trashthumb::request(out, st, tb, pool, cache, &line);
            out.flush().ok();
        }
        Request::TrashThumbCancel { ids } => {
            crate::backend::trashthumb::cancel(out, st, pool, &ids);
        }
        Request::DirSize { rows, mode } => {
            if crate::backend::dirsizereq::current(st, line) {
                match mode {
                    crate::backend::proto::dircount::DirSizeMode::Size => {
                        queue_dirsizes(out, st, &rows);
                    }
                    mode @ crate::backend::proto::dircount::DirSizeMode::Items { .. } => {
                        crate::backend::dirsizereq::queue_dircounts(st, &rows, mode);
                    }
                }
            }
        }
        Request::DirSizeCancel { rows } => {
            crate::backend::dirsizereq::cancel(st, &rows, line);
        }
        Request::Transfer {
            op,
            paths,
            rows,
            dest,
            menu_id,
            shelf,
            into,
            collide,
        } => {
            let Some(held) = destdir::asked_dest(out, "transfer", &dest, into) else {
                return Control::Continue;
            };
            if !shelf.is_empty() {
                crate::backend::shelfdrop::start(out, ops, &shelf, &dest, collide)
            } else if menu_id != 0 {
                start_menu_transfer(out, ops, &op, menu_id, &dest, collide)
            } else {
                let named = resolve_rows(paths, &rows, &st.base, &st.listing);
                crate::backend::opsdispatch::start_transfer_into(
                    out,
                    ops,
                    &op,
                    named,
                    (&dest, held),
                    collide,
                )
            }
        }
        Request::Collisions {
            id,
            paths,
            rows,
            dest,
            menu_id,
            merge: true,
            ..
        } => crate::backend::merge::ask_beside(
            ops,
            id,
            menu_id,
            resolve_rows(paths, &rows, &st.base, &st.listing),
            &dest,
            &tb.mime,
            &tb.icons,
        ),
        Request::Collisions {
            id,
            paths,
            rows,
            dest,
            menu_id,
            fat,
            ..
        } => crate::backend::collide::ask_beside(
            ops,
            id,
            menu_id,
            resolve_rows(paths, &rows, &st.base, &st.listing),
            &dest,
            fat,
            (&tb.mime, &tb.icons),
        ),
        Request::PasteImage(ask) => crate::backend::pasteimage::start(out, ops, ask),
        Request::ClipSet { op, paths } => {
            crate::backend::clipreq::request_set(ops.tx.clone(), op, paths)
        }
        Request::ClipGet => crate::backend::clipreq::request_get(ops.tx.clone()),
        Request::ClipImage { id } => crate::backend::pasteimage::request_hash(ops.tx.clone(), id),
        Request::ClipClear { token, cut } => {
            crate::backend::clipreq::request_clear(ops.tx.clone(), token, cut)
        }
        Request::ClipWatch => {
            crate::backend::clipreq::request_watch(ops.tx.clone(), &mut st.clip_watching, None)
        }
        Request::Link {
            held,
            op,
            paths,
            rows,
            dest,
            into,
            collide,
        } => {
            let named = resolve_rows(paths, &rows, &st.base, &st.listing);
            if let Some(shown) = destdir::asked_dest(out, "link", &dest, into) {
                let dest = (dest.as_str(), shown);
                crate::backend::linkheld::start(out, ops, held, &op, named, dest, collide)
            }
        }
        Request::LinkTarget { path, id, expected } => {
            crate::backend::linkheld::target(ops, &path, id, expected)
        }
        Request::PermissionsBatch { paths, modes, id } => {
            let touched = do_permissions_batch(out, ops, paths, modes, id);
            inline_write(out, st, watch.has_open(), loop_tx, touched);
        }
        Request::TransferCancel { id } => cancel_transfer(out, ops, id),
        Request::Trash {
            paths,
            rows,
            menu_id,
            request,
        } => {
            let named = resolve_rows(paths, &rows, &st.base, &st.listing);
            start_trash(out, ops, named, menu_id, request)
        }
        Request::Rename { path, to, menu_id } => {
            #[cfg(test)]
            crate::backend::renametiming::begin();
            // The worker result patches the search index using the rename's owned paths.
            let touched = crate::backend::opsdispatch::rename_selected::request(
                out, ops, &path, &to, menu_id, line,
            );
            inline_write(out, st, watch.has_open(), loop_tx, touched);
        }
        Request::BulkRename { paths, names } => {
            let touched = crate::backend::bulkrename::do_bulkrename(out, ops, paths, names);
            inline_write(out, st, watch.has_open(), loop_tx, touched);
        }
        Request::MkDir {
            path,
            name,
            default_base,
            into,
        } => {
            let request = crate::json::field_usize(line, "request").unwrap_or(0);
            let touched = if into == Ok(None) && request == 0 {
                do_mkdir(out, ops, &path, &name, default_base.as_deref())
            } else {
                crate::backend::opsdispatch::created_request::mkdir_into(
                    out, ops, &path, name, default_base, request, into,
                )
            };
            inline_write(out, st, watch.has_open(), loop_tx, touched);
        }
        Request::NewFile { path, name, id, into } => {
            let touched = if into == Ok(None) {
                do_newfile(out, ops, &path, &name, id)
            } else {
                crate::backend::opsdispatch::created_request::newfile_into(
                    out, ops, &path, name, id, into,
                )
            };
            inline_write(out, st, watch.has_open(), loop_tx, touched);
        }
        Request::Duplicate { path, menu_id } => {
            let request = crate::json::field_usize(line, "request").unwrap_or(0);
            if request == 0 {
                start_duplicate(out, ops, &path, menu_id)
            } else {
                crate::backend::opsdispatch::created_request::duplicate(
                    out, ops, &path, menu_id, request,
                )
            }
        }
        Request::Undo => {
            start_undo(out, ops);
        }
        Request::Redo => start_redo(out, ops),
        rest => return preview_requests::route((rest, line), out, st, services),
    }
    finish_request(out, ops)
}
