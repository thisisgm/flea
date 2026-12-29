use super::glob_prefix;

fn exact(hay: &[char], pattern: &[char]) -> bool {
    match pattern.split_first() {
        None => hay.is_empty(),
        Some(('*', tail)) => {
            exact(hay, tail) || (!hay.is_empty() && exact(&hay[1..], pattern))
        }
        Some((&token, tail)) => {
            hay.split_first().is_some_and(|(&ch, rest)| {
                (token == '?' || token == ch) && exact(rest, tail)
            })
        }
    }
}

#[kani::proof]
#[kani::unwind(8)]
fn glob_returns_the_shortest_matching_prefix() {
    let hay: [char; 1] = kani::any();
    let pattern: [char; 2] = kani::any();
    let len = kani::any_where(|len: &usize| *len <= pattern.len());
    let pattern = &pattern[..len];
    let expected = if exact(&[], pattern) {
        Some(0)
    } else if exact(&hay, pattern) {
        Some(1)
    } else {
        None
    };
    assert_eq!(glob_prefix(&hay, pattern), expected);
}
