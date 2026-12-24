// The escapes an address may be written with, in CSS and in an HTML attribute.
use std::iter::Peekable;
use std::str::Chars;

// The longest character reference after its ampersand, "#x10FFFF;", with room for a few leading zeros.
const MAX_ENTITY: usize = 12;
// CSS Syntax 3 reads at most six hex digits after a backslash.
const MAX_ESCAPE_DIGITS: usize = 6;

// A CSS string or bare address up to its unescaped end. Sample input: `my\20 image.png")` up to '"' answers "my image.png".
pub(super) fn css_text(css: &str, end: char) -> String {
    let mut out = String::new();
    let mut rest = css.chars().peekable();
    while let Some(c) = rest.next().filter(|c| *c != end) {
        if c == '\\' {
            out.extend(css_escape(&mut rest));
        } else {
            out.push(c);
        }
    }
    out
}

// What stands after a backslash: up to six hex digits and one whitespace, a line's end that joins two lines, or a character kept as it is.
fn css_escape(rest: &mut Peekable<Chars>) -> Option<char> {
    let (mut code, mut digits) = (0, 0);
    while digits < MAX_ESCAPE_DIGITS
        && let Some(digit) = rest.peek().and_then(|c| c.to_digit(16))
    {
        code = code * 16 + digit;
        digits += 1;
        rest.next();
    }
    let space = |c: &char| matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0c');
    let next = if digits == 0 {
        rest.next()
    } else {
        rest.next_if(space)
    };
    // CSS counts a carriage return and its line feed as one line's end.
    if next == Some('\r') {
        rest.next_if_eq(&'\n');
    }
    if digits == 0 {
        return next.filter(|c| !matches!(c, '\n' | '\r' | '\x0c'));
    }
    let known = char::from_u32(code).filter(|c| *c != '\0');
    Some(known.unwrap_or(char::REPLACEMENT_CHARACTER))
}

// Sample input: "a&amp;b&#39;c" answers "a&b'c"; a reference it does not know stays as written.
pub(super) fn unescaped(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // Only this far, or a page of bare ampersands is read to its end once for each.
        let named = rest[..rest.floor_char_boundary(MAX_ENTITY + 1)]
            .find(';')
            .and_then(|end| Some((character(&rest[1..end])?, end)));
        let (character, end) = named.unwrap_or(('&', 0));
        out.push(character);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn character(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "lt" => Some('<'),
        "gt" => Some('>'),
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16),
                None => digits.parse(),
            };
            char::from_u32(code.ok()?)
        }
    }
}
