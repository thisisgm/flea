use super::{sandbox, Source};
use flea::bytename::ExactText as _;

const BAT_FLAGS: [&str; 8] = [
    "--no-config",
    "--no-custom-assets",
    "--theme=ansi",
    "--color=always",
    "--style=plain",
    "--paging=never",
    "--wrap=never",
    "--tabs=0",
];

pub(super) fn jail_argv(inner: &[String]) -> Vec<String> {
    let mut argv = sandbox::wrap_readonly_extra(inner, &[]);
    // bat needs a home directory even when the jail has no passwd entry for the caller.
    let at = argv.len() - inner.len();
    argv.splice(at..at, ["--setenv", "HOME", "/tmp"].map(str::to_owned));
    sandbox::add_status(&mut argv, inner.len());
    argv
}

pub(super) fn colour_argv(
    source: &Source,
    bat: &str,
    range: &str,
    json: Option<Vec<String>>,
) -> (Vec<String>, bool) {
    if let Some(argv) = json {
        return (argv, true);
    }
    let (name, lang) = match source {
        Source::File(path) => (path.as_str(), ""),
        Source::Text { name, lang, .. } => (name.as_str(), lang.as_str()),
    };
    (text_argv(bat, name, lang, range), false)
}

pub(super) fn text_argv(bat: &str, name: &str, lang: &str, range: &str) -> Vec<String> {
    let mut argv: Vec<_> = std::iter::once(bat)
        .chain(BAT_FLAGS)
        .map(str::to_owned)
        .collect();
    if !lang.is_empty() {
        argv.push(format!("--language={lang}"));
    } else if !name.is_empty() {
        argv.push(format!("--file-name={name}"));
    }
    argv.push(format!("--line-range={range}"));
    argv
}

pub(super) fn json_argv(bat: &str, range: &str) -> Option<Vec<String>> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    json_argv_with(bat, range, |name| {
        sandbox::programs::candidates(&path, name)
            .find_map(sandbox::programs::visible)
            .map(|program| program.exact_text().into_owned())
    })
}

// Use the jail's private /tmp so jq's exit status decides which copy bat reads.
fn json_argv_with(
    bat: &str,
    range: &str,
    program: impl Fn(&str) -> Option<String>,
) -> Option<Vec<String>> {
    let flags = BAT_FLAGS.join(" ");
    let script = format!(
        "\"$3\" > /tmp/i || exit 1; if \"$4\" --indent 2 . /tmp/i > /tmp/j 2>/dev/null; then \"$5\" -l < /tmp/j || exit 1; exec \"$2\" {flags} --language=json --line-range=\"$1\" /tmp/j; \
         else echo x; exec \"$2\" {flags} --language=json --line-range=\"$1\" /tmp/i; fi"
    );
    let sh = program("sh")?;
    let cat = program("cat")?;
    let jq = program("jq")?;
    let wc = program("wc")?;
    Some(vec![
        sh,
        "-c".into(),
        script,
        "sh".into(),
        range.into(),
        bat.into(),
        cat,
        jq,
        wc,
    ])
}

#[cfg(test)]
#[path = "codeargv_tests.rs"]
mod tests;
