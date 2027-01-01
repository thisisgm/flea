//! Strictly unique serialized accessible names across Hidden Drives rows and their `Show` buttons.
use super::super::fit::tags::{fold_caption_payload, fold_str};
use super::{HiddenDeviceLayout, HiddenInput};
use std::collections::{HashMap, HashSet};

fn record_id(row_id: &str) -> &str {
    row_id.strip_prefix("hiddenDevice:").unwrap_or(row_id)
}

fn comma_key(left: &str, right: &str) -> String {
    match (left.is_empty(), right.is_empty()) {
        (true, true) => String::new(),
        (false, true) => format!("{left},"),
        (true, false) => format!(", {right}"),
        (false, false) => format!("{left}, {right}"),
    }
}

fn show_button_key(action_key: &str, drive_key: &str) -> String {
    if action_key.is_empty() {
        format!("({drive_key})")
    } else {
        format!("{action_key} ({drive_key})")
    }
}

struct DualKey {
    payload: String,
    whole: String,
}

impl DualKey {
    fn new(payload: String, whole: String) -> Self {
        Self { payload, whole }
    }

    fn intersects(&self, other: &Self) -> bool {
        self.payload == other.payload
            || self.payload == other.whole
            || self.whole == other.payload
            || self.whole == other.whole
    }

    fn any_occupied(&self, occupied: &HashSet<String>) -> bool {
        occupied.contains(&self.payload)
            || (self.whole != self.payload && occupied.contains(&self.whole))
    }

    fn insert_into(self, occupied: &mut HashSet<String>) {
        if self.whole != self.payload {
            occupied.insert(self.whole);
        }
        occupied.insert(self.payload);
    }
}

fn push_dual_key<'a>(
    buckets: &mut HashMap<&'a str, Vec<(usize, bool)>>,
    key: &'a DualKey,
    entry: (usize, bool),
) {
    buckets.entry(key.payload.as_str()).or_default().push(entry);
    if key.whole != key.payload {
        buckets.entry(key.whole.as_str()).or_default().push(entry);
    }
}

fn colliding_indices(
    items: &[HiddenInput],
    drive_keys: &[DualKey],
    btn_keys: &[DualKey],
) -> Vec<usize> {
    let mut buckets: HashMap<&str, Vec<(usize, bool)>> = HashMap::with_capacity(items.len() * 4);
    for i in 0..items.len() {
        push_dual_key(&mut buckets, &drive_keys[i], (i, false));
        push_dual_key(&mut buckets, &btn_keys[i], (i, true));
    }
    let mut out = HashSet::new();
    for bucket in buckets.into_values() {
        let distinct: HashSet<(&str, bool)> = bucket
            .iter()
            .map(|&(i, is_btn)| (items[i].id.as_str(), is_btn))
            .collect();
        if distinct.len() >= 2 {
            for (i, _) in bucket {
                out.insert(i);
            }
        }
    }
    let mut indices: Vec<usize> = out.into_iter().collect();
    indices.sort_unstable();
    indices
}

/// Populates `accessible_drive` and `accessible_button`, reserving both outer row and inner `Show`
/// names (payload key and whole serialized key) in one shared set so all `2 * N` controls stay unique.
pub(super) fn resolve_accessible_names(items: &[HiddenInput], layouts: &mut [HiddenDeviceLayout]) {
    let mut action_cache: HashMap<&str, String> = HashMap::new();
    let mut name_keys = Vec::with_capacity(items.len());
    let mut drive_keys = Vec::with_capacity(items.len());
    let mut btn_keys = Vec::with_capacity(items.len());
    for (item, layout) in items.iter().zip(layouts.iter_mut()) {
        let name_key = fold_str(&item.drive_name);
        let action_key = action_cache
            .entry(item.action_text.as_str())
            .or_insert_with(|| fold_str(&item.action_text));
        let (drive, dkey) = if item.disambiguator.is_empty() {
            (
                item.drive_name.clone(),
                DualKey::new(name_key.clone(), name_key.clone()),
            )
        } else {
            let cap_key = fold_caption_payload(&item.disambiguator);
            let drive = format!("{}, {}", item.drive_name, item.disambiguator);
            let dwhole = fold_str(&drive);
            (
                drive,
                DualKey::new(comma_key(&name_key, cap_key.as_ref()), dwhole),
            )
        };
        let button = format!("{} ({drive})", item.action_text);
        let bkey = DualKey::new(
            show_button_key(action_key, &dkey.payload),
            fold_str(&button),
        );
        layout.accessible_button = button;
        layout.accessible_drive = drive;
        btn_keys.push(bkey);
        drive_keys.push(dkey);
        name_keys.push(name_key);
    }

    let mut promoted = vec![false; items.len()];
    let mut rec_keys: HashMap<usize, String> = HashMap::new();
    loop {
        let all = colliding_indices(items, &drive_keys, &btn_keys);
        if all.is_empty() {
            return;
        }
        let colliding: Vec<usize> = all.into_iter().filter(|&idx| !promoted[idx]).collect();
        if colliding.is_empty() {
            break;
        }
        for idx in colliding {
            promoted[idx] = true;
            let item = &items[idx];
            let rec = record_id(&item.id);
            let rec_key = rec_keys
                .entry(idx)
                .or_insert_with(|| fold_caption_payload(rec).into_owned());
            let with_id = format!("{}, {rec}", item.drive_name);
            let button = format!("{} ({with_id})", item.action_text);
            let dkey = DualKey::new(comma_key(&name_keys[idx], rec_key), fold_str(&with_id));
            let action_key = &action_cache[item.action_text.as_str()];
            let bkey = DualKey::new(
                show_button_key(action_key, &dkey.payload),
                fold_str(&button),
            );
            layouts[idx].accessible_button = button;
            layouts[idx].accessible_drive = with_id;
            btn_keys[idx] = bkey;
            drive_keys[idx] = dkey;
        }
    }

    let mut occupied: HashSet<String> = HashSet::with_capacity(layouts.len() * 4);
    let mut next_ord: HashMap<String, usize> = HashMap::new();
    let max_ord = layouts.len() * 4 + 64;
    for (idx, (item, (dk, bk))) in items
        .iter()
        .zip(drive_keys.into_iter().zip(btn_keys))
        .enumerate()
    {
        if !dk.intersects(&bk) && !dk.any_occupied(&occupied) && !bk.any_occupied(&occupied) {
            dk.insert_into(&mut occupied);
            bk.insert_into(&mut occupied);
            continue;
        }
        let rec = record_id(&item.id);
        let rec_key = rec_keys
            .entry(idx)
            .or_insert_with(|| fold_caption_payload(rec).into_owned());
        let action_key = &action_cache[item.action_text.as_str()];
        let mut cursor = next_ord
            .get(&dk.payload)
            .copied()
            .unwrap_or(1)
            .max(next_ord.get(&dk.whole).copied().unwrap_or(1));
        while cursor <= max_ord {
            let ordinal = cursor;
            cursor += 1;
            let drive = format!("{}, {rec} #{ordinal}", item.drive_name);
            let button = format!("{} ({drive})", item.action_text);
            let rec_ord = if rec_key.is_empty() {
                format!("#{ordinal}")
            } else {
                format!("{rec_key} #{ordinal}")
            };
            let cdk = DualKey::new(comma_key(&name_keys[idx], &rec_ord), fold_str(&drive));
            let cbk = DualKey::new(show_button_key(action_key, &cdk.payload), fold_str(&button));
            if !cdk.intersects(&cbk) && !cdk.any_occupied(&occupied) && !cbk.any_occupied(&occupied)
            {
                cdk.insert_into(&mut occupied);
                cbk.insert_into(&mut occupied);
                layouts[idx].accessible_drive = drive;
                layouts[idx].accessible_button = button;
                break;
            }
        }
        if dk.whole != dk.payload {
            next_ord.insert(dk.whole, cursor);
        }
        next_ord.insert(dk.payload, cursor);
    }
}
