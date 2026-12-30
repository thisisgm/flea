use super::*;

pub(in crate::backend::run) fn route(
    (request, line): (Request, &str),
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
) -> Control {
    let Services {
        tb,
        ops,
        flash,
        peeks,
        fsinfo,
        loop_tx,
        ..
    } = services;
    match request {
        // Never touches st.listing, which is the whole point: a column is not the pane's own listing.
        Request::Peek {
            path,
            first,
            details,
            hidden,
            hidden_last,
            focus,
            watch,
            keep,
            by,
            desc,
            folder_size,
        } => {
            if watch && !keep.is_empty() {
                peeks.keep(keep.into_iter().map(flea::bytename::exact).collect())
            }
            let order = match crate::backend::peek::Order::wire_with_mode(
                hidden_last,
                by.as_deref(),
                desc,
                folder_size,
            ) {
                Ok(order) => order,
                // A key this wire never defined answers the sort's own error, never a name-order column.
                Err(msg) => {
                    say(
                        out,
                        &error_line(&FleaError {
                            where_: "sort".to_string(),
                            path: by.unwrap_or_default(),
                            msg: msg.to_string(),
                        }),
                    );
                    return Control::Continue;
                }
            };
            let job = crate::backend::peek::worker::Job {
                path,
                first,
                details,
                folder_mtimes: crate::json::field_bool(line, "folderMtime"),
                hidden,
                order,
                focus,
                watch: watch.then(|| peeks.lease()),
                tx: loop_tx.clone(),
                mime: Arc::clone(&tb.mime),
                icons: Arc::clone(&tb.icons),
            };
            let latest = watch && crate::json::field_bool(line, "child");
            let scans = peeks.scans.get_or_insert_with(|| {
                mailbox::Worker::start(
                    crate::backend::peek::worker::QUEUE,
                    crate::backend::peek::worker::Job::run,
                )
            });
            match scans.submit(latest.then_some("child"), job) {
                Ok(Some(previous)) => say(out, &previous.reply("superseded")),
                Ok(None) => st.peeks_out += 1,
                Err(job) => say(out, &job.reply("failed")),
            }
        }
        // Compress takes absolute paths, extract takes one archive path, and the password goes only to stdin.
        Request::Archive {
            op,
            paths,
            path,
            dest,
            format,
            menu_id,
            password,
            encrypt_names,
        } => start_archive(
            out,
            ops,
            Arc::clone(&tb.formats),
            &op,
            crate::backend::archivereq::ArchiveRequest {
                compressing: op == "compress",
                paths,
                format,
                archive: flea::bytename::exact(&path),
                dest: flea::bytename::exact(&dest),
                password,
                encrypt_names,
            },
            menu_id,
        ),
        Request::Convert {
            path,
            dest,
            strip,
            menu_id,
            request_id,
            check,
        } => start_convert(
            out,
            ops,
            crate::backend::archivereq::ConvertRequest {
                input: flea::bytename::exact(&path),
                dest: flea::bytename::exact(&dest),
                strip,
                request_id,
            },
            menu_id,
            check,
        ),
        Request::PrintConvert(ask) => crate::backend::printreq::serve(
            out,
            ops,
            ask,
            Arc::clone(&tb.mime),
            Arc::clone(&tb.aliases),
        ),
        Request::Formats { id } => {
            let mut line = formats_line(&tb.formats, convert::available());
            line.insert_str(
                line.len() - 1,
                &format!(
                    r#", "id":{},"providers":{}"#,
                    id,
                    crate::backend::providers::facts()
                ),
            );
            say(out, &line);
        }
        // The class rides beside the figures once per directory change; a slow mount's fresh figures follow as a second line.
        Request::FsInfo => {
            let (info, class, system) = fsinfo.answer(&st.base);
            let tagable = fsinfo.tagable(&st.base, class);
            say(
                out,
                &fsinfo_line(
                    &info,
                    &flea::bytename::path_text(&st.base),
                    class,
                    tagable,
                    system,
                ),
            );
        }
        Request::PdfCopy { id, slot, path } => {
            crate::backend::pdfcopy::spawn(id, slot, flea::bytename::exact(&path), ops.tx.clone());
        }
        Request::OfficePdf { id, path, sheets } => {
            crate::backend::officepdf::serve(out, ops, &tb.mime, &tb.aliases, id, &path, sheets)
        }
        Request::FontLook(ask) => crate::backend::fontinfo::render::spawn(
            ask,
            Arc::clone(&tb.mime),
            Arc::clone(&tb.aliases),
            ops.tx.clone(),
        ),
        // One row, only when a client asked: the same no-sweep rule thumb and dirsize already follow.
        Request::Owner { row, token } => {
            let path = (row < st.listing.len()).then(|| st.listing.path(&st.base, row));
            crate::backend::owner::spawn(row, path, token, ops.tx.clone());
        }
        Request::Meta {
            row,
            text,
            media,
            archive,
            token,
        } => {
            let slot = match crate::json::field_str(line, "consumer").as_deref() {
                Some("columns") => Some("columns"),
                Some("quickLook") => Some("quickLook"),
                _ => None,
            };
            // A neighbour column has no row in this listing. Never substitute the cursor for its archive.
            let path = match crate::json::field_str(line, "path") {
                Some(path) if slot == Some("quickLook") && archive && path.starts_with('/') => {
                    Some(flea::bytename::exact(&path))
                }
                Some(_) => None,
                None => (row < st.listing.len()).then(|| st.listing.path(&st.base, row)),
            };
            if let Some(path) = path {
                let job = crate::backend::metareq::Job {
                    path,
                    row,
                    text,
                    media,
                    token,
                    archive: archive.then(|| Arc::clone(&tb.formats)),
                    tx: ops.tx.clone(),
                };
                st.metadata.submit(slot, job);
            }
        }
        // The Make executable row's own probe, answered on a thread: an open on a hung mount never returns.
        Request::Shebang { path, id } => {
            crate::backend::shebang::spawn(flea::bytename::exact(&path), id, ops.tx.clone())
        }
        // Answered on a thread, since bat runs in a jail and a read on a hung mount never returns.
        Request::Code(ask) => crate::backend::codereq::spawn(ask, ops.tx.clone()),
        Request::CodeClose { slot } => crate::backend::codereq::close(&slot),
        Request::Html(ask) => crate::backend::htmlreq::spawn(ask, ops.tx.clone()),
        Request::Model3d(ask) => crate::backend::model3dreq::spawn(ask, ops.tx.clone()),
        // Answered on a thread: diff runs in a jail and a read on a hung mount never returns.
        Request::Compare(ask) => crate::backend::compare::spawn(ask, ops.tx.clone()),
        tags @ (Request::SetTags { .. } | Request::TagStates { .. }) => {
            let written = crate::backend::tagsreq::handle(out, ops, st, tags);
            note_tag_writes(st, &written);
        }
        Request::Paths { mut rows } => {
            if let Some(held) = &st.contents.held {
                rows.retain(|&row| held.matches.get(row).is_some_and(|hit| hit.operable));
            }
            let paths = resolve_rows(Vec::new(), &rows, &st.base, &st.listing);
            if crate::json::field_bool(line, "hold") {
                crate::backend::linkheld::request(
                    out,
                    ops.tx.clone(),
                    paths,
                    st.generation,
                    true,
                    crate::json::field_usize(line, "id").unwrap_or(0),
                );
            } else {
                say(out, &paths_line(&paths));
            }
        }
        Request::ImagePaths(ask) => say(
            out,
            &paths_line(&crate::backend::viewerpaths::ordered(
                &st.base,
                &st.listing,
                &tb.mime,
                &ask,
            )),
        ),
        Request::Locate { path } => {
            let index = st.listing.index_of(&st.base, &flea::bytename::view(&path));
            let located = crate::backend::proto::located_line(
                &flea::bytename::path_text(&st.base),
                &path,
                index,
            );
            if let Some(generation) = crate::json::field_usize(line, "pickerGen") {
                say(
                    &mut listwork::requestgen::Writer::new(out, Some(generation)),
                    &crate::backend::rowguard::stamped(located, st.generation),
                );
            } else {
                say(out, &located);
            }
        }
        Request::LocateMany {
            paths,
            id,
            menu_id,
            transfer_id,
        } => {
            let mut matches = st.listing.indices_of(&st.base, &paths);
            let error = if transfer_id > 0 {
                if ops.transfer_retry.0 != transfer_id {
                    Some("The items changed; select them again.".to_string())
                } else {
                    crate::backend::opsreq::retain_retry(&ops.transfer_retry.1, &mut matches);
                    None
                }
            } else if menu_id == 0 {
                None
            } else {
                ops.menuactions
                    .as_ref()
                    .ok_or_else(|| "The items changed; select them again.".to_string())
                    .and_then(|menu| menu.retain_survivors(menu_id, &mut matches))
                    .err()
            };
            if error.is_some() {
                matches.clear();
            }
            say(
                out,
                &crate::backend::proto::located_many_line(
                    &flea::bytename::path_text(&st.base),
                    id,
                    transfer_id,
                    &matches,
                    error.as_deref(),
                ),
            );
        }
        Request::Jump {
            id,
            ranking,
            favourites,
            recent,
        } => crate::backend::jump::request(id, ranking, favourites, recent, ops.tx.clone()),
        Request::Devs { paths, id } => crate::backend::devsreq::request(paths, id, ops.tx.clone()),
        Request::Flash(req) => flashop::request(out, flash, req),
        Request::Quit => return Control::Quit,
        // corner: an unrecognised line is answered with silence, see AGENTS.md.
        Request::Unknown => {}
        _ => say(
            out,
            &error_line(&FleaError {
                where_: "request".into(),
                path: crate::json::field_str(line, "c").unwrap_or_default(),
                msg: "the backend has no handler for this request".into(),
            }),
        ),
    }
    finish_request(out, ops)
}
