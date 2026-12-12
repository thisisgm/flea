const BAT_FLAGS: [&str; 7] = [
    "--no-config",
    "--no-custom-assets",
    "--theme=ansi",
    "--color=always",
    "--style=plain",
    "--paging=never",
    "--wrap=never",
];

// bat panics when it finds no home directory, which a jail has no passwd entry to give it for a user the system looks up elsewhere.
fn bat_cmd(bat: &str) -> Vec<String> {
    ["env", "HOME=/tmp", bat]
        .iter()
        .chain(BAT_FLAGS.iter())
        .map(|arg| arg.to_string())
        .collect()
}

pub(super) fn text_argv(bat: &str, name: &str, lang: &str, range: &str) -> Vec<String> {
    let mut argv = bat_cmd(bat);
    if !lang.is_empty() {
        argv.push(format!("--language={lang}"));
    } else if !name.is_empty() {
        argv.push(format!("--file-name={name}"));
    }
    argv.push(format!("--line-range={range}"));
    argv
}

// The stdin bytes go to the jail's own /tmp (a private tmpfs in every jail) so jq's exit status is not lost in a pipe; a file jq refuses is coloured as it is.
pub(super) fn json_argv(bat: &str, range: &str) -> Vec<String> {
    let flags = BAT_FLAGS.join(" ");
    let script = format!(
        "export HOME=/tmp; cat > /tmp/i; if jq --indent 2 . /tmp/i > /tmp/j 2>/dev/null; then wc -l < /tmp/j; exec \"$2\" {flags} --language=json --line-range=\"$1\" /tmp/j; \
         else echo x; exec \"$2\" {flags} --language=json --line-range=\"$1\" /tmp/i; fi"
    );
    ["sh", "-c", &script, "sh", range, bat]
        .iter()
        .map(|arg| arg.to_string())
        .collect()
}
