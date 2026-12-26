// The per-user file xdg-mime writes, of which only the [Default Applications] section is ours to touch:
//   [Default Applications]
//   inode/directory=com.thisisgm.flea.desktop
//   image/png=imv.desktop
// Returns the file without Flea's claim on `mime`, or None when the file makes no such claim.
pub fn drop_default(text: &str, mime: &str, id: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut in_defaults = false;
    let mut changed = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let newline = &line[body.len()..];
        if body.starts_with('[') {
            in_defaults = body == "[Default Applications]";
        } else if in_defaults
            && let Some(value) = body.strip_prefix(mime).and_then(|rest| rest.strip_prefix('=')) {
                // A value is a semicolon list: gio writes a trailing semicolon and xdg-mime writes none.
                let all: Vec<&str> = value.split(';').filter(|v| !v.is_empty()).collect();
                let kept: Vec<&str> = all.iter().copied().filter(|v| *v != id).collect();
                if kept.len() != all.len() {
                    changed = true;
                    if !kept.is_empty() {
                        out.push_str(mime);
                        out.push('=');
                        out.push_str(&kept.join(";"));
                        out.push_str(newline);
                    }
                    continue;
                }
            }
        out.push_str(line);
    }
    if changed {
        Some(out)
    } else {
        None
    }
}
