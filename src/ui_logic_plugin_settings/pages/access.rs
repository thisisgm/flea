//! The ACCESS block: what a plugin may touch, in plain words.
use crate::i18n::I18n;

// Sample input: ["sha256sum","sha1sum","md5sum"] gives "sha256sum, sha1sum or md5sum".
fn joined(items: &[&str], i18n: &I18n) -> String {
    match items {
        [] => String::new(),
        [one] => (*one).to_string(),
        [rest @ .., last] => i18n.tr_args(
            "plugins.list.or",
            &[&rest.join(&i18n.tr("plugins.list.comma")), last],
        ),
    }
}

// Each declared access is one plain line; every exec: entry folds into one "Runs" line where the first one stood.
pub fn access_lines(access: &[String], i18n: &I18n) -> Vec<String> {
    let programs: Vec<&str> = access
        .iter()
        .filter_map(|a| a.strip_prefix("exec:"))
        .filter(|p| !p.is_empty())
        .collect();
    let mut lines = Vec::new();
    let mut ran = false;
    for entry in access {
        let key = match entry.as_str() {
            "selection" => "plugins.access.selection",
            "write:selection" => "plugins.access.write_selection",
            "folder" => "plugins.access.folder",
            "network" => "plugins.access.network",
            "notify" => "plugins.access.notify",
            "shelf:pile" => "plugins.access.shelf_pile",
            "shelf:bar" => "plugins.access.shelf_bar",
            "shelf:captures" => "plugins.access.shelf_captures",
            "shelf:downloads" => "plugins.access.shelf_downloads",
            "airdrop:send" => "plugins.access.airdrop_send",
            "airdrop:wifi" => "plugins.access.airdrop_wifi",
            "airdrop:receive" => "plugins.access.airdrop_receive",
            e if e.starts_with("exec:") && !ran && !programs.is_empty() => {
                ran = true;
                lines.push(i18n.tr_args("plugins.access.exec", &[&joined(&programs, i18n)]));
                continue;
            }
            // Later exec: entries are already in the one Runs line.
            e if e.starts_with("exec:") => continue,
            // An entry this Flea cannot name in plain words is still shown, as the plugin wrote it.
            other => {
                lines.push(i18n.tr_args("plugins.access.other", &[other]));
                continue;
            }
        };
        lines.push(i18n.tr(key));
    }
    lines
}
