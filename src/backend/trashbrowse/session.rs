// The browser session owns the listing, selection and reviewed confirmation.
use super::*;
use crate::json::field_str_array;
use std::time::{Duration, Instant};

const SUMMARY_BUDGET_MS: u64 = 2000;

impl Session {
    // Sample input: {"c":"trashbrowse","op":"prepare","id":1,"uris":["trash:///a.txt"],"all":false}.
    pub(super) fn handle(&mut self, line: &str) -> String {
        let id = field_usize(line, "id").unwrap_or(0);
        let op = field_str(line, "op").unwrap_or_default();
        match self.execute(&op, line) {
            Ok(fields) => format!(
                r#"{{"t":"trashbrowse","id":{},"op":"{}","ok":true,{}}}"#,
                id,
                escape(&op),
                fields
            ),
            Err(failure) => format!(
                r#"{{"t":"trashbrowse","id":{},"op":"{}","ok":false,"stale":{},"error":"{}"}}"#,
                id,
                escape(&op),
                op == "delete" && matches!(failure, Failure::Stale(_)),
                escape(&failure.shown())
            ),
        }
    }
    fn execute(&mut self, op: &str, line: &str) -> Result<String, Failure> {
        self.cancellation.check()?;
        match op {
            "list" => {
                let recovery = if field_bool(line, "recover") {
                    crate::backend::trashdelete::recover(&crate::backend::trashdelete::recovery_root()?)?
                } else { crate::backend::trashdelete::RecoveryReport::default() };
                self.items = list()?;
                let window = self.window(
                    field_usize(line, "start").unwrap_or(0),
                    field_usize(line, "count").unwrap_or(100),
                )?;
                let selected: HashSet<_> = field_str_array(line, "uris").into_iter().collect();
                let present = self.items.iter().filter(|item| selected.contains(&item.uri))
                    .map(|item| format!("\"{}\"", escape(&item.uri))).collect::<Vec<_>>();
                Ok(format!("{},\"present\":[{}],\"recoveredCount\":{},\"recoveryErrors\":[{}]", window, present.join(","),
                    recovery.recovered, recovery.failures.iter().map(|error| format!("\"{}\"", escape(error))).collect::<Vec<_>>().join(",")))
            }
            "summary" => Ok(self.summary()?),
            "select" => Ok(self.select_all()?),
            "window" => Ok(self.window(
                field_usize(line, "start").unwrap_or(0),
                field_usize(line, "count").unwrap_or(100),
            )?),
            "prepare" => Ok(self.prepare(line)?),
            "check" => {
                let valid = self.valid(field_usize(line, "token").unwrap_or(0))?;
                Ok(format!(r#""valid":{}"#, valid))
            }
            "cancel" => {
                self.confirmation = None;
                if field_bool(line, "clearSelection") { self.selection = None; }
                Ok(r#""cancelled":true"#.into())
            }
            "restore" => Ok(self.restore(line)?),
            "delete" => self.delete(line),
            _ => Err("Unknown Trash request.".into()),
        }
    }
    fn window(&mut self, start: usize, count: usize) -> Result<String, String> {
        let start = start.min(self.items.len().saturating_sub(1));
        self.cancellation.check()?;
        // One gio call reads the whole window, in order; any item it cannot read fails the window as before.
        let window = &self.items[start..self.items.len().min(start + count.min(350))];
        let rows = if window.is_empty() { Vec::new() } else { details::many(window)? };
        self.cancellation.check()?;
        let visible: HashMap<_, _> = rows.iter().map(|item| (&item.item.uri, item)).collect();
        let mut members = HashSet::new();
        let mut selected_count = 0;
        let mut stale = false;
        let token = self.selection.as_ref().map(|selection| selection.token).unwrap_or(0);
        if let Some(selection) = &self.selection {
            let listed = listed_uris(&self.items);
            let mut offset = 0;
            while let Some(bytes) = selection.items.records().next(&mut offset)? {
                self.cancellation.check()?;
                let text = record_text(bytes)?;
                let item = record_item(&text)?;
                if !listed.contains(item.uri.as_str()) { continue; }
                selected_count += 1;
                if let Some(current) = visible.get(&item.uri) {
                    let expected = field_str(&text, "identity").unwrap_or_default();
                    if !selection_current(current, &expected) { stale = true; }
                    else { members.insert(item.uri); }
                }
            }
        }
        if stale { self.selection = None; selected_count = 0; members.clear(); }
        let mut classes = HashMap::new();
        let rows = rows.iter().map(|item| {
            let mut text = row(item);
            text.pop();
            let class = if self.body.is_empty() { "null".into() } else {
                let class = item.backing.as_ref().and_then(Reviewed::thumbnail_path).and_then(|path| path.parent().map(flea::bytename::exact))
                    .map(|parent| *classes.entry(parent.clone()).or_insert_with(|| crate::backend::extclass::classify_in(&parent, &self.body))).unwrap_or("");
                format!(r#""{}""#, class)
            };
            text.push_str(&format!(r#","bulkSelected":{},"storageClass":{},"thumbnail":{},{}}}"#, members.contains(&item.item.uri), class, thumbnail(item), details::content(item)));
            text
        }).collect::<Vec<_>>();
        Ok(format!(r#""total":{},"start":{},"rows":[{}],"selectionToken":{},"selectionCount":{},"selectionStale":{}"#,
            self.items.len(), start, rows.join(","), if stale { 0 } else { token }, selected_count, stale))
    }
    fn select_all(&mut self) -> Result<String, String> {
        if self.confirmation.is_some() { return Err("Finish or cancel the Trash confirmation before selecting items.".into()); }
        self.selection = None;
        self.items = list()?;
        let mut records = Manifest::new(&self.scratch)?;
        for current in details::each(&self.items) {
            self.cancellation.check()?;
            let current = current?;
            if current.identity.is_empty() || current.backing.is_none() {
                return Err(indistinct(true).into());
            }
            records.append(row(&current).as_bytes())?;
        }
        if !same_items(&list()?, &self.items) { return Err("Trash changed while selecting its contents; select again.".into()); }
        let mut offset = 0;
        loop {
            let batch = details::records(&records, &mut offset)?;
            if batch.is_empty() { break; }
            let names = batch.iter().map(|text| record_item(text)).collect::<Result<Vec<_>, _>>()?;
            for (text, current) in batch.iter().zip(details::each(&names)) {
                self.cancellation.check()?;
                require_selected_identity(&current?, &field_str(text, "identity").unwrap_or_default())?;
            }
        }
        self.next_token += 1;
        self.selection = Some(Selection { token: self.next_token, items: records });
        Ok(format!(r#""selectionToken":{},"selectionCount":{}"#, self.next_token, self.items.len()))
    }
    fn summary(&self) -> Result<String, String> {
        let deadline = Instant::now() + Duration::from_millis(SUMMARY_BUDGET_MS);
        let mut bytes = 0u64;
        let mut partial = false;
        // Chunks double, so a slow Trash is never asked for much more than it answered inside the budget.
        let (mut rest, mut width) = (&self.items[..], 1);
        'chunks: while !rest.is_empty() {
            self.cancellation.check()?;
            if Instant::now() >= deadline {
                partial = true;
                break;
            }
            let (chunk, later) = rest.split_at(width.min(rest.len()));
            for detail in details::each_until(chunk, deadline) {
                self.cancellation.check()?;
                let Some(detail) = detail? else {
                    partial = true;
                    break 'chunks;
                };
                match detail.backing {
                    Some(backing) => {
                        let size = backing.bytes(deadline);
                        bytes += size.bytes;
                        partial |= size.partial;
                    }
                    None => {
                        bytes += detail.size;
                        partial |= detail.directory;
                    }
                }
            }
            (rest, width) = (later, (width * 2).min(details::TOGETHER));
        }
        Ok(format!(r#""bytes":{},"partial":{}"#, bytes, partial))
    }
    pub(super) fn targets(&self, line: &str) -> Result<Manifest, String> {
        let mut targets = Manifest::new(&self.scratch)?;
        let uris = field_str_array(line, "uris");
        let identities = field_str_array(line, "identities");
        let all = field_bool(line, "all");
        if !all && uris.len() != identities.len() {
            return Err(selection_changed("The reviewed identity for the Trash selection is missing.").into());
        }
        let mut explicit: HashMap<_, _> = uris.iter().zip(&identities).collect();
        let exclusions: HashSet<_> = field_str_array(line, "exclude").into_iter().collect();
        let token = field_usize(line, "selectionToken").unwrap_or(0);
        if all {
            for item in &self.items {
                self.cancellation.check()?;
                targets.append(format!(r#"{{"uri":"{}","original":"{}","identity":""}}"#,
                    escape(&item.uri), escape(&item.original)).as_bytes())?;
            }
        } else if token > 0 {
            let selection = self.selection.as_ref().filter(|selection| selection.token == token)
                .ok_or_else(|| selection_changed("The saved Trash selection is no longer current."))?;
            let mut offset = 0;
            while let Some(bytes) = selection.items.records().next(&mut offset)? {
                self.cancellation.check()?;
                let text = record_text(bytes)?;
                let item = record_item(&text)?;
                if exclusions.contains(&item.uri) { continue; }
                if explicit.contains_key(&item.uri) { continue; }
                targets.append(text.as_bytes())?;
            }
        }
        if !all {
            for uri in &uris {
                let Some(expected) = explicit.remove(uri) else { continue; };
                let item = self.items.iter().find(|item| &item.uri == uri)
                    .ok_or_else(|| selection_changed("The saved Trash selection is no longer current."))?;
                if expected.is_empty() { return Err(selection_changed("The reviewed identity for the Trash selection is missing.").into()); }
                targets.append(format!(r#"{{"uri":"{}","original":"{}","identity":"{}"}}"#,
                    escape(uri), escape(&item.original), escape(expected)).as_bytes())?;
            }
        }
        if targets.len() == 0 { return Err(if all { "Trash is empty." } else { "Select at least one Trash item." }.into()); }
        Ok(targets)
    }
    // Originals behind trash uris, checked against the mounts the loop holds slow writes on.
    pub(super) fn targets_blocked(&self, targets: &Manifest) -> Result<bool, String> {
        if self.pending.is_empty() { return Ok(false); }
        let mut offset = 0;
        while let Some(bytes) = targets.records().next(&mut offset)? {
            self.cancellation.check()?;
            let item = record_item(&record_text(bytes)?)?;
            let mount = crate::backend::iomount::mount_key(&flea::bytename::exact(&item.original), &self.body);
            if self.pending.iter().any(|held| held == &mount) {
                return Ok(true);
            }
        }
        Ok(false)
    }
    pub(super) fn refreshed_targets(&self, previous: &Confirmation) -> Result<Manifest, String> {
        if previous.all { return self.targets(r#"{"all":true}"#); }
        let mut targets = Manifest::new(&self.scratch)?;
        let mut cursor = 0;
        while let Some(bytes) = previous.targets.records().next(&mut cursor)? {
            self.cancellation.check()?;
            let old = record_item(&record_text(bytes)?)?;
            if let Some(current) = self.items.iter().find(|item| item.uri == old.uri) {
                targets.append(format!(r#"{{"uri":"{}","original":"{}","identity":""}}"#,
                    escape(&current.uri), escape(&current.original)).as_bytes())?;
            }
        }
        if targets.len() == 0 { return Err("The selected Trash items are no longer present.".into()); }
        Ok(targets)
    }
    fn prepare(&mut self, line: &str) -> Result<String, String> {
        let refresh_token = field_usize(line, "refreshToken").unwrap_or(0);
        self.items = list()?;
        let previous = self.confirmation.take();
        let all = field_bool(line, "all");
        let targets = if refresh_token > 0 {
            let previous = previous.as_ref().filter(|previous| previous.token == refresh_token && previous.all == all)
                .ok_or("Trash confirmation expired; start the action again.")?;
            self.refreshed_targets(previous)?
        } else { self.targets(line)? };
        let mut items = Manifest::new(&self.scratch)?;
        let mut trees = Manifest::new(&self.scratch)?;
        let mut cursor = 0;
        let mut count = 0;
        let mut nodes = 0usize;
        let mut bytes = 0u64;
        loop {
            let batch = details::records(&targets, &mut cursor)?;
            if batch.is_empty() { break; }
            self.cancellation.check()?;
            let names = batch.iter().map(|text| record_item(text)).collect::<Result<Vec<_>, _>>()?;
            let current_items = details::many(&names)?;
            for (text, mut current) in batch.into_iter().zip(current_items) {
                self.cancellation.check()?;
                if !all && refresh_token == 0 {
                    require_selected_identity(&current, &field_str(&text, "identity").unwrap_or_default())?;
                }
                if current.identity.is_empty() { return Err(indistinct(false).into()); }
                let backing = current.backing.as_mut().ok_or_else(|| unchecked(Op::Delete))?;
                let size = backing.snapshot(&mut trees, &self.scratch, &self.cancellation)?;
                nodes = nodes.checked_add(backing.reviewed_nodes()).ok_or("Trash file total exceeds the supported range.")?;
                bytes = bytes.checked_add(size).ok_or("Trash byte total exceeds the supported range.")?;
                items.append(save_detail(&current)?.as_bytes())?;
                count += 1;
            }
        }
        // Empty Trash also reviews what the listing leaves out; the count and bytes stay the listed items'.
        let sweep = if all && field_bool(line, "emptyTrash") {
            sweep::Sweep::review(&self.items, &mut trees, &self.scratch, &self.cancellation, gio)?
        } else { sweep::Sweep::default() };
        self.next_token += 1;
        self.confirmation = Some(Confirmation { token: self.next_token, items, trees, listing: self.items.clone(), targets, count, nodes, all, sweep });
        if !self.valid(self.next_token)? {
            self.confirmation = None;
            return Err("Trash changed while reviewing its contents; try the action again.".into());
        }
        Ok(format!(r#""token":{},"all":{},"count":{},"bytes":{},"partial":false"#,
            self.next_token, field_bool(line, "emptyTrash"), count, bytes))
    }
    pub(super) fn valid(&self, token: usize) -> Result<bool, String> {
        let confirmation = match self.confirmation.as_ref() {
            Some(c) if c.token == token => c,
            _ => return Ok(false),
        };
        self.cancellation.check()?;
        if !same_items(&list()?, &confirmation.listing) { return Ok(false); }
        if !confirmation.sweep.unchanged(&self.cancellation)? { return Ok(false); }
        let mut cursor = 0;
        let mut checked = 0;
        loop {
            self.cancellation.check()?;
            let batch = details::records(&confirmation.items, &mut cursor)?;
            if batch.is_empty() { break; }
            let old_items = batch.iter().map(|text| load_detail(text, &confirmation.trees)).collect::<Result<Vec<_>, _>>()?;
            let names = old_items.iter().map(|old| old.item.clone()).collect::<Vec<_>>();
            let current_items = details::many(&names)?;
            for (old, current) in old_items.iter().zip(current_items) {
                self.cancellation.check()?;
                let Some(backing) = old.backing.as_ref() else { return Ok(false); };
                if !backing.contents_unchanged(&self.cancellation)? { return Ok(false); }
                if !selection_current(&current, &selection_identity(old)) { return Ok(false); }
                checked += 1;
                if let Some(progress) = &self.job { progress.sample("checking", 0, checked, Some(old), false); }
            }
        }
        Ok(true)
    }
}
