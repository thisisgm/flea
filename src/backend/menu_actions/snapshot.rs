//! The snapshot reply carries captured kinds and modes from one inspection.
use super::*;
use std::os::unix::ffi::OsStrExt;

// Past this many items the answer carries no names, so a huge selection stays one short line.
const MAX_NAMED_ITEMS: usize = 512;

impl Snapshot {
    // Sample input: {"c":"menuaction","op":"snapshot","id":3}; run.rs resolves explicit paths or listing rows.
    pub(super) fn handle_request(
        &mut self,
        line: &str,
        paths: Vec<String>,
        cursor: Option<&str>,
        registry: &Registry,
        cancel: &Cancellation,
    ) -> String {
        let id = field_usize(line, "id").unwrap_or(0);
        let op = field_str(line, "op").unwrap_or_default();
        let result = if op == "snapshot" {
            self.id = 0;
            self.items.clear();
            self.cursor = None;
            self.deletion = None;
            self.provider_destination = None;
            self.provider_transfer = false;
            if id == 0 || paths.is_empty() {
                Err("There are no selected items to inspect.".into())
            } else {
                paths
                    .iter()
                    .map(|path| Selected::inspect(path))
                    .collect::<Result<Vec<_>, _>>()
                    .and_then(|items| {
                        self.cursor = cursor.map(Selected::inspect).transpose()?;
                        self.items = items;
                        self.id = id;
                        let kinds = self
                            .items
                            .iter()
                            .map(|item| item.kind.to_string())
                            .collect::<Vec<_>>()
                            .join(",");
                        let modes = self
                            .items
                            .iter()
                            .map(|item| item.mode.to_string())
                            .collect::<Vec<_>>()
                            .join(",");
                        let names = crate::json::names_field(
                            self.items.iter().map(|item| item.path.as_path()),
                            MAX_NAMED_ITEMS,
                        );
                        Ok(format!(
                            r#""count":{},"kinds":[{}],"modes":[{}]{names}"#,
                            self.items.len(),
                            kinds,
                            modes
                        ))
                    })
            }
        } else if op == "close" {
            if self.id == id {
                *self = Self::default();
            }
            Ok(String::new())
        } else {
            self.perform(id, &op, line, registry, cancel)
                .map(|mut fields| {
                    if matches!(op.as_str(), "validate" | "activate")
                        && field_str(line, "action").as_deref() == Some("compare")
                    {
                        fields.push_str(compare_rule_hidden(&self.items));
                    }
                    fields
                })
        };
        response(line, result)
    }
}

fn compare_rule_hidden(items: &[Selected]) -> &'static str {
    let Some(path) = items.first().map(|item| item.path.as_path()) else {
        return "";
    };
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return "";
    };
    if crate::backend::scan::dot_hidden::read(parent)
        .is_some_and(|names| names.contains(name.as_bytes()))
    {
        r#","ruleHidden":true"#
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{fifotest::BOUND, testdir::TestDir};
    use crate::jsondoc::{parse, Json};

    #[test]
    fn menu_actions_compare_reports_only_the_first_items_hidden_rule() {
        let dir = TestDir::new("menu-compare-hidden");
        dir.file(".hidden", "quiet.txt\n");
        let quiet = dir.file("quiet.txt", "quiet").exact_text().into_owned();
        let plain = dir.file("plain.txt", "plain").exact_text().into_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        let menu = MenuActions::new(tx);
        let reply = || {
            let OpMsg::Meta { line } = rx.recv_timeout(BOUND).unwrap() else {
                panic!("expected a menu reply");
            };
            let doc = parse(&line).unwrap();
            assert_eq!(doc.get("ok").and_then(Json::as_bool), Some(true), "{line}");
            doc
        };

        for (id, first, second, expected) in
            [(1, &quiet, &plain, Some(true)), (2, &plain, &quiet, None)]
        {
            assert!(menu.request(
                format!(r#"{{"c":"menuaction","op":"snapshot","id":{id}}}"#),
                vec![first.clone(), second.clone()],
                None,
            ));
            assert!(reply().get("ruleHidden").is_none());
            for op in ["validate", "activate"] {
                assert!(menu.request(
                    format!(r#"{{"c":"menuaction","op":"{op}","id":{id},"action":"compare"}}"#),
                    Vec::new(),
                    None,
                ));
                assert_eq!(
                    reply().get("ruleHidden").and_then(Json::as_bool),
                    expected,
                    "{op} {first}"
                );
            }
            assert!(menu.request(
                format!(r#"{{"c":"menuaction","op":"validate","id":{id},"action":"copy"}}"#),
                Vec::new(),
                None,
            ));
            assert!(reply().get("ruleHidden").is_none());
        }
    }
}
