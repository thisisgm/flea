//! Sorting an outline listing groups rows by their parent folder, sorts each group, and renumbers them.
use super::append;
use crate::backend::{
    dirsize::{Known, SortSizes},
    listing::Listing,
    meta::{stat_btime_groups, stat_groups, PreStat, Stat},
    mime::Db,
    ordering::{request_known_prepared, Request, StatKind},
};
use foldhash::quality::RandomState;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

enum PreparedGroups {
    None,
    Stats(Vec<Vec<Stat>>),
    Born(Vec<Vec<Option<(i64, u32)>>>),
}

pub fn ordered(
    listing: &mut Listing,
    base: &Path,
    mime: &Db,
    line: &str,
    known: &Known,
) -> Result<(f64, f64, SortSizes), &'static str> {
    let request = Request::parse(line)?;
    request.validate()?;
    let mut groups = BTreeMap::<String, Listing>::new();
    for i in 0..listing.len() {
        let name = listing.name(i);
        // Sample input: "A", "A/b.txt" and "A/B/c.txt", grouped under "", "A" and "A/B".
        let (parent, leaf) = name.rsplit_once('/').unwrap_or(("", name));
        let group = match groups.get_mut(parent) {
            Some(group) => group,
            None => groups
                .entry(parent.to_owned())
                .or_insert_with(|| Listing::with_reserve(0, 0)),
        };
        let (before, meta_before, target_before) = (
            group.names.len(),
            group.gio_meta.len(),
            group.gio_targets.len(),
        );
        let Some(row) = append(group, listing, i, "") else {
            continue;
        };
        let span = &mut group.spans[row];
        span.off += (name.len() - leaf.len()) as u32;
        span.len = leaf.len() as u16;
        // Offsets remain stable for cached GIO metadata while the span names only its leaf.
        for meta in &mut group.gio_meta[meta_before..] {
            if meta.name_off == before as u32 {
                meta.name_off = span.off;
            }
        }
        for target in &mut group.gio_targets[target_before..] {
            if target.name_off == before as u32 {
                target.name_off = span.off;
            }
        }
    }
    let bases: Vec<PathBuf> = groups
        .keys()
        .map(|parent| base.join(flea::bytename::view(parent)))
        .collect();
    let (batch, mut pass) = match request.stat_kind() {
        Some(kind) => {
            let refs: Vec<(&Path, &Listing)> = bases
                .iter()
                .map(PathBuf::as_path)
                .zip(groups.values())
                .collect();
            match kind {
                StatKind::Stats => {
                    let (all, ms) = stat_groups((base, listing), &refs);
                    (PreparedGroups::Stats(all), ms)
                }
                StatKind::Born => {
                    let (all, ms) = stat_btime_groups((base, listing), &refs);
                    (PreparedGroups::Born(all), ms)
                }
            }
        }
        None => (PreparedGroups::None, 0.0),
    };
    let mut sort = 0.;
    let mut seeds = HashMap::<String, SortSizes, RandomState>::default();
    for (idx, (parent, group)) in groups.iter_mut().enumerate() {
        let prepared = match &batch {
            PreparedGroups::None => PreStat::None,
            PreparedGroups::Stats(all) => PreStat::Stats(&all[idx]),
            PreparedGroups::Born(all) => PreStat::Born(&all[idx]),
        };
        let (p, s, seed) =
            request_known_prepared(group, &bases[idx], mime, &request, known, prepared)?;
        pass += p;
        sort += s;
        seeds.insert(parent.clone(), seed);
    }
    // Each group's walked sizes follow its rows into the one numbering, so the sizes answered after the sort need no walk of their own.
    fn flatten(
        parent: &str,
        groups: &BTreeMap<String, Listing>,
        seeds: &HashMap<String, SortSizes, RandomState>,
        any_seed: bool,
        out: &mut Listing,
        sized: &mut SortSizes,
    ) {
        let Some(group) = groups.get(parent) else {
            return;
        };
        let prefix = if parent.is_empty() {
            String::new()
        } else {
            format!("{parent}/")
        };
        let seed = seeds.get(parent).filter(|seed| !seed.is_empty());
        let mut child_key = String::new();
        for i in 0..group.len() {
            if append(out, group, i, &prefix).is_none() {
                continue;
            }
            if any_seed {
                sized.push(seed.and_then(|seed| seed.get(i).copied().flatten()));
            }
            if group.is_dir(i) {
                let child = if prefix.is_empty() {
                    group.name(i)
                } else {
                    child_key.clear();
                    child_key.push_str(&prefix);
                    child_key.push_str(group.name(i));
                    &child_key
                };
                if groups.contains_key(child) {
                    flatten(child, groups, seeds, any_seed, out, sized);
                }
            }
        }
    }
    let any_seed = seeds.values().any(|seed| !seed.is_empty());
    let mut out = Listing::with_reserve(listing.names.len(), listing.len());
    let mut sized = if any_seed {
        Vec::with_capacity(listing.len())
    } else {
        Vec::new()
    };
    out.keep_base(listing);
    out.outline_open = std::mem::take(&mut listing.outline_open);
    out.outline_watches = std::mem::take(&mut listing.outline_watches);
    flatten("", &groups, &seeds, any_seed, &mut out, &mut sized);
    *listing = out;
    if sized.iter().all(Option::is_none) {
        sized.clear();
    }
    Ok((pass, sort, sized))
}
