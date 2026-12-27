//! Use the standing search's existing remap reply for contents listings.
use super::*;

pub(super) fn answer(
    st: &mut State,
    r#gen: usize,
    from: usize,
    rows: &[usize],
    cursor: usize,
) -> String {
    let source = st.contents.remap_source.as_ref().filter(|(stamp, _)| {
        *stamp == from as u64
            && st
                .contents
                .held
                .as_ref()
                .is_some_and(|held| held.ask.r#gen == r#gen)
    });
    let Some((_, source)) = source else {
        return line(st, r#gen, from, false, Vec::new(), Json::Null);
    };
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
    line(st, r#gen, from, true, mapped, pointer)
}

pub(super) fn line(
    st: &State,
    r#gen: usize,
    from: usize,
    valid: bool,
    mapped: Vec<usize>,
    pointer: Json,
) -> String {
    flea::jsondoc::render(&Json::Obj(vec![
        ("t".into(), Json::Str("searchremap".into())),
        ("ok".into(), Json::Bool(valid)),
        ("gen".into(), Json::Num(r#gen.to_string())),
        ("from".into(), Json::Num(from.to_string())),
        ("listing".into(), Json::Num(st.generation.to_string())),
        (
            "rows".into(),
            Json::Arr(
                mapped
                    .into_iter()
                    .map(|at| Json::Num(at.to_string()))
                    .collect(),
            ),
        ),
        ("cursor".into(), pointer),
    ]))
    .replace('\n', "")
}
