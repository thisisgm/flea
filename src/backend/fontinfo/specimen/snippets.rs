use super::{Blue, Cyan, Green, Magenta, MenuLine, Red, Text, Yellow, LANGUAGES};

type Snippets = ([MenuLine; 3], &'static [MenuLine]);

// Keep each specimen's line breaks visible beside the ink assignments.
#[rustfmt::skip]
pub(super) const MULTILINE: [Snippets; LANGUAGES] = [
    // Markdown
    (
        [
            &[("# ", Magenta), ("Field notes", Blue)],
            &[("- ", Cyan), ("Pack the ", Text), ("**camera**", Yellow)],
            &[("- ", Cyan), ("Read ", Text), ("[map]", Blue), ("(trail.md)", Green)],
        ],
        &[
            &[("# ", Magenta), ("Field notes", Blue)],
            &[],
            &[("## ", Magenta), ("Morning hike", Blue)],
            &[("- ", Cyan), ("[x] ", Green), ("Pack the ", Text), ("**camera**", Yellow)],
            &[("- ", Cyan), ("[x] ", Green), ("Read ", Text), ("[map]", Blue), ("(trail.md)", Green)],
            &[("- ", Cyan), ("[ ] ", Yellow), ("Follow ", Text), ("`ridge-loop`", Green)],
            &[],
            &[("## ", Magenta), ("At the summit", Blue)],
            &[("> ", Cyan), ("Watch for ", Text), ("*falcons*", Magenta), (".", Text)],
        ],
    ),
    // Ruby
    (
        [
            &[("%w[bin src]", Green), (".", Text), ("each", Blue), (" ", Text),
              ("do", Magenta), (" ", Text), ("|", Cyan), ("dir", Text), ("|", Cyan)],
            &[("  ", Text), ("puts", Blue), (" dir", Text)],
            &[("end", Magenta)],
        ],
        &[
            &[("def", Magenta), (" ", Text), ("extensions", Blue), ("(paths)", Text)],
            &[("  paths.", Text), ("filter_map", Blue), (" ", Text), ("do", Magenta),
              (" ", Text), ("|", Cyan), ("p", Text), ("|", Cyan)],
            &[("    ext ", Text), ("=", Cyan), (" ", Text), ("File", Yellow),
              (".", Text), ("extname", Blue), ("(p)", Text)],
            &[("    ", Text), ("next", Magenta), (" ", Text), ("if", Magenta),
              (" ext.", Text), ("empty?", Blue)],
            &[("    ext.", Text), ("delete_prefix", Blue), ("(", Text), ("\".\"", Green), (")", Text)],
            &[("  ", Text), ("end", Magenta)],
            &[("end", Magenta)],
        ],
    ),
    // Rust
    (
        [
            &[("fn", Magenta), (" ", Text), ("square", Blue), ("(x: ", Text), ("i32", Yellow),
              (") ", Text), ("->", Cyan), (" ", Text), ("i32", Yellow), (" {", Text)],
            &[("    x ", Text), ("*", Cyan), (" x", Text)],
            &[("}", Text)],
        ],
        &[
            &[("fn", Magenta), (" ", Text), ("digits", Blue), ("(n: ", Text), ("u8", Yellow),
              (") ", Text), ("->", Cyan), (" ", Text), ("u8", Yellow), (" {", Text)],
            &[("    ", Text), ("match", Magenta), (" n {", Text)],
            &[("        ", Text), ("0", Yellow), ("..=", Cyan), ("9", Yellow), (" ", Text),
              ("=>", Cyan), (" ", Text), ("1", Yellow), (",", Text)],
            &[("        ", Text), ("10", Yellow), ("..=", Cyan), ("99", Yellow), (" ", Text),
              ("=>", Cyan), (" ", Text), ("2", Yellow), (",", Text)],
            &[("        _ ", Text), ("=>", Cyan), (" ", Text), ("3", Yellow), (",", Text)],
            &[("    }", Text)],
            &[("}", Text)],
        ],
    ),
    // TypeScript
    (
        [
            &[("const", Magenta), (" inc ", Text), ("=", Cyan), (" (n: ", Text),
              ("number", Yellow), (") ", Text), ("=>", Cyan), (" {", Text)],
            &[("  ", Text), ("return", Magenta), (" n ", Text),
              ("+", Cyan), (" ", Text), ("1", Yellow), (";", Text)],
            &[("};", Text)],
        ],
        &[
            &[("type", Magenta), (" Phase ", Text), ("=", Cyan), (" ", Text), ("\"idle\"", Green),
              (" ", Text), ("|", Cyan), (" ", Text), ("\"run\"", Green), (";", Text)],
            &[("function", Magenta), (" ", Text), ("next", Blue), ("(p: ", Text),
              ("Phase", Yellow), (") {", Text)],
            &[("  ", Text), ("if", Magenta), (" (p ", Text), ("===", Cyan), (" ", Text),
              ("\"idle\"", Green), (") {", Text)],
            &[("    ", Text), ("return", Magenta), (" ", Text), ("\"run\"", Green), (";", Text)],
            &[("  }", Text)],
            &[("  ", Text), ("return", Magenta), (" ", Text), ("\"idle\"", Green), (";", Text)],
            &[("}", Text)],
        ],
    ),
    // Go (spaces stand in for gofmt's tabs)
    (
        [
            &[("func", Magenta), (" ", Text), ("odd", Blue), ("(n ", Text), ("int", Yellow),
              (") ", Text), ("bool", Yellow), (" {", Text)],
            &[("    ", Text), ("return", Magenta), (" n", Text), ("%", Cyan), ("2", Yellow),
              (" ", Text), ("!=", Cyan), (" ", Text), ("0", Yellow)],
            &[("}", Text)],
        ],
        &[
            &[("func", Magenta), (" ", Text), ("sum", Blue), ("(xs []", Text),
              ("int", Yellow), (") ", Text), ("int", Yellow), (" {", Text)],
            &[("    total ", Text), (":=", Cyan), (" ", Text), ("0", Yellow)],
            &[("    ", Text), ("for", Magenta), (" _, x ", Text), (":=", Cyan), (" ", Text),
              ("range", Magenta), (" xs {", Text)],
            &[("        total ", Text), ("+=", Cyan), (" x", Text)],
            &[("    }", Text)],
            &[("    ", Text), ("return", Magenta), (" total", Text)],
            &[("}", Text)],
        ],
    ),
    // PHP
    (
        [
            &[("foreach", Magenta), (" ([", Text), ("'a'", Green), (", ", Text), ("'b'", Green),
              ("] ", Text), ("as", Magenta), (" ", Text), ("$x", Red), (") {", Text)],
            &[("    ", Text), ("echo", Magenta), (" ", Text), ("strtoupper", Blue),
              ("(", Text), ("$x", Red), (");", Text)],
            &[("}", Text)],
        ],
        &[
            &[("function", Magenta), (" ", Text), ("state", Blue), ("(", Text), ("int", Yellow),
              (" ", Text), ("$n", Red), ("): ", Text), ("string", Yellow)],
            &[("{", Text)],
            &[("    ", Text), ("return", Magenta), (" ", Text), ("match", Magenta),
              (" (", Text), ("$n", Red), (") {", Text)],
            &[("        ", Text), ("0", Yellow), (" ", Text), ("=>", Cyan),
              (" ", Text), ("'empty'", Green), (",", Text)],
            &[("        ", Text), ("default", Magenta), (" ", Text), ("=>", Cyan),
              (" ", Text), ("'ready'", Green), (",", Text)],
            &[("    };", Text)],
            &[("}", Text)],
        ],
    ),
    // C++
    (
        [
            &[("int", Yellow), (" ", Text), ("twice", Blue), ("(", Text), ("int", Yellow), (" n) {", Text)],
            &[("    ", Text), ("return", Magenta), (" ", Text), ("2", Yellow),
              (" ", Text), ("*", Cyan), (" n;", Text)],
            &[("}", Text)],
        ],
        &[
            &[("struct", Magenta), (" ", Text), ("Range", Yellow), (" {", Text)],
            &[("    ", Text), ("int", Yellow), (" lo, hi;", Text)],
            &[("    ", Text), ("bool", Yellow), (" ", Text), ("has", Blue), ("(", Text),
              ("int", Yellow), (" n) ", Text), ("const", Magenta), (" {", Text)],
            &[("        ", Text), ("return", Magenta), (" lo ", Text), ("<=", Cyan), (" n", Text)],
            &[("            ", Text), ("&&", Cyan), (" n ", Text), ("<", Cyan), (" hi;", Text)],
            &[("    }", Text)],
            &[("};", Text)],
        ],
    ),
    // Java
    (
        [
            &[("static", Magenta), (" ", Text), ("int", Yellow), (" ", Text), ("lowByte", Blue),
              ("(", Text), ("int", Yellow), (" n) {", Text)],
            &[("    ", Text), ("return", Magenta), (" n ", Text), ("&", Cyan),
              (" ", Text), ("0xff", Yellow), (";", Text)],
            &[("}", Text)],
        ],
        &[
            &[("record", Magenta), (" ", Text), ("Point", Yellow), ("(", Text), ("int", Yellow),
              (" x, ", Text), ("int", Yellow), (" y) {", Text)],
            &[("    ", Text), ("int", Yellow), (" ", Text), ("lengthSquared", Blue), ("() {", Text)],
            &[("        ", Text), ("int", Yellow), (" xx ", Text), ("=", Cyan),
              (" x ", Text), ("*", Cyan), (" x;", Text)],
            &[("        ", Text), ("int", Yellow), (" yy ", Text), ("=", Cyan),
              (" y ", Text), ("*", Cyan), (" y;", Text)],
            &[("        ", Text), ("return", Magenta), (" xx ", Text), ("+", Cyan), (" yy;", Text)],
            &[("    }", Text)],
            &[("}", Text)],
        ],
    ),
];
