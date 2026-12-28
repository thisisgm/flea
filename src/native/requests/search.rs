//! Search over a folder tree.
use crate::json::escape;
use crate::jsondoc::Json;
use crate::native::search;
use crate::native::search::Session;
use crate::native::server::{Current, Reply, Server};
use crate::native::wire::{flag, joined, number, numbers, text};

impl Server {
    pub(in crate::native) fn search_request(&mut self, command: &str, doc: &Json) {
        let out = &self.shared.out;
        let mut current = self.shared.current();
        let generation = number(doc, "gen").unwrap_or(0);
        let scope = |current: &Current| {
            let mut scope = current.view.scope.clone();
            if let Some(path) = text(doc, "path") {
                scope.go(path);
            }
            scope.hidden = flag(doc, "hidden").unwrap_or(scope.hidden);
            scope
        };
        let searched = |rows: usize, scanned: usize, ms: f64, extra: &str| {
            format!(r#"{{"t":"searched","n":{rows},"scanned":{scanned},"ms":{ms:.3},{extra}}}"#)
        };
        match command {
            "searchopen" => {
                let scope = scope(&current);
                current.search = scope
                    .dir
                    .map(|dir| Session::open(scope.wire.clone(), dir, scope.hidden));
                out.line(format!(
                    r#"{{"t":"searchopened","path":"{}"}}"#,
                    escape(&scope.wire)
                ));
            }
            "searchquery" | "search" => {
                if command == "search" {
                    let scope = scope(&current);
                    current.search = scope
                        .dir
                        .map(|dir| Session::whole(scope.wire, dir, scope.hidden));
                }
                let Some(session) = current.search.as_mut() else {
                    return;
                };
                let found = session.query(text(doc, "query").unwrap_or(""));
                let (wire, dir) = (session.wire.clone(), session.scope.clone());
                (current.view.scope.wire, current.view.scope.dir) = (wire, Some(dir));
                let rows = found.rows.len();
                let first = number(doc, "count").unwrap_or(120) as usize;
                let typed = (command == "searchquery").then_some(generation);
                self.gather(
                    &mut current,
                    found.rows,
                    Reply {
                        first,
                        generation: typed,
                        picker: None,
                    },
                );
                if command == "search" {
                    current.search = None;
                }
                let stamp =
                    typed.map_or_else(String::new, |generation| format!(r#""gen":{generation},"#));
                out.line(searched(rows, found.scanned, found.ms, &format!(
                    r#""cancelled":false,{stamp}"walking":{},"partial":{},"partial_reason":"{}""#,
                    found.walking,
                    !found.reason.is_empty(),
                    found.reason
                )));
            }
            "searchcancel" => {
                if let Some(session) = &current.search {
                    session.cancel();
                    out.line(searched(current.view.rows.len(), session.scanned(), 0.1,
                        r#""cancelled":true,"gen":0,"walking":false,"partial":true,"partial_reason":"cancelled""#));
                }
            }
            "searchclose" => {
                let closed = current.search.take();
                let wire = closed
                    .as_ref()
                    .map_or_else(|| current.view.scope.wire.clone(), |s| s.wire.clone());
                let before = std::mem::take(&mut current.before);
                drop(current);
                out.line(format!(
                    r#"{{"t":"searchclosed","path":"{}"}}"#,
                    escape(&wire)
                ));
                drop((closed, before));
                crate::heap::give_back();
            }
            _ => {
                let cursor = number(doc, "cursor").map_or(usize::MAX, |at| at as usize);
                let (rows, cursor) = match &current.search {
                    Some(_) => search::remap(
                        &current.before,
                        &current.view.rows,
                        &numbers(doc, "rows"),
                        cursor,
                    ),
                    None => (Vec::new(), None),
                };
                out.line(format!(
                    r#"{{"t":"searchremap","ok":true,"gen":{generation},"from":{},"listing":{},"rows":[{}],"cursor":{}}}"#,
                    number(doc, "from").unwrap_or(0),
                    current.view.id,
                    joined(&rows),
                    cursor.map_or_else(|| "null".into(), |at| at.to_string())
                ));
            }
        }
    }
}
