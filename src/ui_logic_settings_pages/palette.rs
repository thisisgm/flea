//! Command palette mode, category grouping, and fuzzy-ranked candidate scoring.
use super::sheet::{self, Candidate, RESULT_LIMIT};
use crate::i18n::I18n;
use crate::keys::SHEET_GROUPS;

#[path = "palette_eligibility.rs"]
mod eligibility;
#[path = "palette_fuzzy.rs"]
mod fuzzy;
pub use eligibility::Eligibility;
use fuzzy::PreparedQuery;
pub use fuzzy::{fuzzy_match, highlight_runs, FuzzyMatch};

#[cfg(test)]
#[path = "palette_tests.rs"]
mod tests;

/// Maximum rows shown in the palette when the query is empty.
pub const PALETTE_EMPTY_LIMIT: usize = 200;

/// Whether the modal opens as the Keyboard Shortcuts sheet or the Command Palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SheetMode {
    #[default]
    Shortcuts,
    Palette,
}

/// Category heading catalog key for a command palette candidate.
pub fn category_key(row: &Candidate) -> &'static str {
    if row.section == 2 {
        return "settings.sheet.where_places";
    }
    if row.section == 3 {
        return "palette.group.recent";
    }
    if row.section == 0
        && let Some(group) = SHEET_GROUPS
            .iter()
            .find(|group| group.actions.contains(&row.action.as_str()))
    {
        return group.label_key;
    }
    "palette.group.actions"
}

pub fn category_order(key: &str) -> usize {
    match key {
        "keys.group.move" => 0,
        "keys.group.look" => 1,
        "keys.group.find" => 2,
        "keys.group.change" => 3,
        "palette.group.actions" => 4,
        "settings.sheet.where_places" => 5,
        "palette.group.recent" => 6,
        _ => 7,
    }
}

fn normalize_keys(keys: &str) -> String {
    keys.replace(['-', '+'], " ")
}

fn score_candidate(
    row: &Candidate,
    trimmed: &str,
    direct: &PreparedQuery,
    spaced: &PreparedQuery,
    catalog: &I18n,
) -> Option<(i32, Candidate)> {
    let label = row.label.resolve(catalog);
    let menu_label = row.menu_label.resolve(catalog);
    let where_ = row.where_.resolve(catalog);

    let label_hit = direct.match_text(&label).map(|m| m.score);
    let menu_hit = (!menu_label.is_empty())
        .then(|| direct.match_text(&menu_label).map(|m| m.score))
        .flatten();
    let place_exact =
        (!row.name.is_empty() && row.name.eq_ignore_ascii_case(trimmed)).then_some(1100);
    let combined_hit = if !where_.is_empty() {
        direct
            .match_text(&format!("{label} {where_}"))
            .map(|m| m.score.saturating_sub(20))
    } else {
        None
    };
    let key_hit = if !row.keys.is_empty() {
        let direct_hit = direct
            .match_text(&row.keys)
            .map(|m| m.score.saturating_sub(60));
        let spaced_hit = spaced
            .match_text(&normalize_keys(&row.keys))
            .map(|m| m.score.saturating_sub(60));
        direct_hit.into_iter().chain(spaced_hit).max()
    } else {
        None
    };
    let cat_hit = direct
        .match_text(&catalog.tr(category_key(row)))
        .map(|m| m.score.saturating_sub(180));

    let best = [
        place_exact,
        label_hit,
        menu_hit,
        combined_hit,
        key_hit,
        cat_hit,
    ]
    .into_iter()
    .flatten()
    .max()?;
    // Enabled actions outrank disabled ones at the same match tier.
    let score = best.saturating_add(if row.disabled { 0 } else { 80 });
    let chosen = if menu_hit.is_some() && label_hit.is_none_or(|l| menu_hit > Some(l)) {
        Candidate {
            label: row.menu_label.clone(),
            ..row.clone()
        }
    } else {
        row.clone()
    };
    Some((score, chosen))
}

/// Fuzzy-ranks command palette candidates; empty query returns all candidates in category order.
pub fn rank(candidates: &[Candidate], query: &str, catalog: &I18n) -> Vec<Candidate> {
    let mut list = sheet::unique(candidates);
    let trimmed = query.trim();
    if trimmed.is_empty() {
        list.sort_by_key(|row| category_order(category_key(row)));
        let rows = sheet::without_listed_parents(list);
        return rows.into_iter().take(PALETTE_EMPTY_LIMIT).collect();
    }
    let direct = PreparedQuery::new(trimmed);
    let spaced = PreparedQuery::new(&normalize_keys(trimmed));
    let mut scored: Vec<(i32, usize, Candidate)> = list
        .iter()
        .enumerate()
        .filter_map(|(idx, row)| {
            let (score, chosen) = score_candidate(row, trimmed, &direct, &spaced, catalog)?;
            Some((score, idx, chosen))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let rows: Vec<Candidate> = scored
        .into_iter()
        .take(RESULT_LIMIT)
        .map(|(_, _, row)| row)
        .collect();
    sheet::without_listed_parents(rows)
}
