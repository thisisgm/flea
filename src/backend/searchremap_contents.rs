//! Use the standing search's existing remap reply for contents listings.
use super::*;
use flea::ui_logic_file_search::CONTENTS_REMAP_BATCH;

pub(super) fn answer(
    st: &mut State,
    r#gen: usize,
    from: usize,
    rows: &[usize],
    cursor: usize,
) -> String {
    let mapped = locate(st, r#gen, from, rows, cursor);
    let valid = mapped.is_some();
    let (rows, cursor) = mapped.unwrap_or((Vec::new(), Json::Null));
    line(st, r#gen, from, valid, rows, cursor)
}

fn locate(
    st: &mut State,
    r#gen: usize,
    from: usize,
    rows: &[usize],
    cursor: usize,
) -> Option<(Vec<usize>, Json)> {
    let source = st.contents.remap_source.as_ref().filter(|(stamp, _)| {
        *stamp == from as u64
            && st
                .contents
                .held
                .as_ref()
                .is_some_and(|held| held.ask.r#gen == r#gen)
    });
    let (_, source) = source?;
    let named =
        |row| (row < source.len()).then(|| source.path(&st.base, row).exact_text().into_owned());
    let mut paths: Vec<_> = rows.iter().filter_map(|&row| named(row)).collect();
    let marked = paths.len();
    paths.extend(named(cursor));
    st.contents.remap_source = None;

    let found: HashMap<_, _> = st
        .listing
        .indices_of(&st.base, &paths)
        .into_iter()
        .collect();
    let at = |path: &String| found.get(path.as_str()).copied();
    let mut mapped: Vec<_> = paths[..marked].iter().filter_map(at).collect();
    mapped.sort_unstable();
    mapped.dedup();
    let pointer = paths
        .get(marked)
        .and_then(at)
        .map_or(Json::Null, |at| Json::Num(at.to_string()));
    Some((mapped, pointer))
}

pub(in crate::backend) fn answer_marks(
    st: &mut State,
    r#gen: usize,
    from: usize,
    rows: &[usize],
    cursor: usize,
    mut send: impl FnMut(&str),
) {
    let Some((mapped, pointer)) = locate(st, r#gen, from, rows, cursor) else {
        return send(&line(st, r#gen, from, false, Vec::new(), Json::Null));
    };
    let held = st.contents.held.as_ref().expect("validated contents listing");
    let mut batches = mapped.chunks(CONTENTS_REMAP_BATCH).peekable();
    loop {
        let rows = batches.next().unwrap_or_default();
        let more = batches.peek().is_some();
        let marks = rows.iter().filter_map(|&index| {
            let hit = held.matches.get(index)?;
            if hit.row != index || hit.path != st.listing.name(index) {
                return None;
            }
            Some(Json::Obj(vec![
                ("row".into(), Json::Num(index.to_string())),
                ("path".into(), Json::Str(hit.path.clone())),
                ("directory".into(), Json::Bool(st.listing.is_dir(index))),
                ("operable".into(), Json::Bool(hit.operable)),
            ]))
        }).collect();
        let cursor = if more { Json::Null } else { pointer.clone() };
        let mut fields = fields(st, r#gen, from, true, rows, cursor);
        fields.push(("marks".into(), Json::Arr(marks)));
        fields.push(("more".into(), Json::Bool(more)));
        send(&render(fields));
        if !more {
            break;
        }
    }
}

pub(super) fn line(
    st: &State,
    r#gen: usize,
    from: usize,
    valid: bool,
    mapped: Vec<usize>,
    pointer: Json,
) -> String {
    render(fields(st, r#gen, from, valid, &mapped, pointer))
}

fn fields(
    st: &State,
    r#gen: usize,
    from: usize,
    valid: bool,
    mapped: &[usize],
    pointer: Json,
) -> Vec<(String, Json)> {
    vec![
        ("t".into(), Json::Str("searchremap".into())),
        ("ok".into(), Json::Bool(valid)),
        ("gen".into(), Json::Num(r#gen.to_string())),
        ("from".into(), Json::Num(from.to_string())),
        ("listing".into(), Json::Num(st.generation.to_string())),
        (
            "rows".into(),
            Json::Arr(
                mapped
                    .iter()
                    .map(|at| Json::Num(at.to_string()))
                    .collect(),
            ),
        ),
        ("cursor".into(), pointer),
    ]
}

fn render(fields: Vec<(String, Json)>) -> String {
    flea::jsondoc::render(&Json::Obj(fields)).replace('\n', "")
}
