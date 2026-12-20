//! Key-table names for printable ASCII punctuation.
pub(super) const PUNCTUATION: [(&str, &str); 32] = [
    ("!", "Exclam"),
    ("\"", "QuoteDbl"),
    ("#", "NumberSign"),
    ("$", "Dollar"),
    ("%", "Percent"),
    ("&", "Ampersand"),
    ("'", "Apostrophe"),
    ("(", "ParenLeft"),
    (")", "ParenRight"),
    ("*", "Asterisk"),
    ("+", "Plus"),
    (",", "Comma"),
    ("-", "Minus"),
    (".", "Period"),
    ("/", "Slash"),
    (":", "Colon"),
    (";", "Semicolon"),
    ("<", "Less"),
    ("=", "Equal"),
    (">", "Greater"),
    ("?", "Question"),
    ("@", "At"),
    ("[", "BracketLeft"),
    ("\\", "Backslash"),
    ("]", "BracketRight"),
    ("^", "AsciiCircum"),
    ("_", "Underscore"),
    ("`", "QuoteLeft"),
    ("{", "BraceLeft"),
    ("|", "Bar"),
    ("}", "BraceRight"),
    ("~", "AsciiTilde"),
];

/// Normalize punctuation symbols to the names used by generated bindings.
pub fn canonical_punctuation(key: &str) -> &str {
    if let [byte] = key.as_bytes()
        && byte.is_ascii_punctuation()
    {
        return PUNCTUATION
            .iter()
            .find(|(symbol, _)| *symbol == key)
            .map_or(key, |(_, name)| name);
    }
    key
}

pub(super) fn punctuation(key: &str) -> Option<(&'static str, &'static str)> {
    PUNCTUATION
        .iter()
        .copied()
        .find(|(symbol, name)| *symbol == key || name.eq_ignore_ascii_case(key))
}
