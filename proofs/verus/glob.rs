// Scalar glob_prefix from src/ui_logic_listing_filter/matcher/glob.rs at f324678563.
use vstd::prelude::*;

verus! {

// Only the pattern interprets '*' and '?'. The candidate contains ordinary characters.
pub open spec fn matches_from(
    pattern: Seq<char>, hay: Seq<char>, p: int, h: int, end: int,
) -> bool
    decreases pattern.len() - p, end - h,
{
    if p >= pattern.len() {
        h == end
    } else if pattern[p] == '*' {
        matches_from(pattern, hay, p + 1, h, end)
            || (h < end && matches_from(pattern, hay, p, h + 1, end))
    } else {
        h < end && (pattern[p] == '?' || pattern[p] == hay[h])
            && matches_from(pattern, hay, p + 1, h + 1, end)
    }
}

pub open spec fn matches_prefix(pattern: Seq<char>, hay: Seq<char>, end: int) -> bool {
    0 <= end <= hay.len() && matches_from(pattern, hay, 0, 0, end)
}

spec fn sound(pattern: Seq<char>, hay: Seq<char>, p: int, h: int) -> bool {
    forall|end: int| h <= end <= hay.len() && #[trigger] matches_from(pattern, hay, p, h, end)
        ==> matches_prefix(pattern, hay, end)
}

spec fn later(pattern: Seq<char>, hay: Seq<char>, p: int, from: int, end: int) -> bool {
    exists|k: int| from <= k <= end && #[trigger] matches_from(pattern, hay, p, k, end)
}

spec fn complete(
    pattern: Seq<char>, hay: Seq<char>, star: Option<(usize, usize)>, p: int, h: int,
) -> bool {
    forall|end: int| #[trigger] matches_prefix(pattern, hay, end) ==> match star {
        None => h <= end && matches_from(pattern, hay, p, h, end),
        Some((at, from)) => later(pattern, hay, at + 1, from as int, end),
    }
}

spec fn state(
    pattern: Seq<char>, hay: Seq<char>, star: Option<(usize, usize)>, p: int, h: int,
) -> bool {
    &&& 0 <= p <= pattern.len() && 0 <= h <= hay.len()
    &&& sound(pattern, hay, p, h)
    &&& complete(pattern, hay, star, p, h)
    &&& match star {
        None => true,
        Some((at, from)) => {
            &&& at < p && from <= h && pattern[at as int] == '*'
            &&& h - from == p - at - 1
            &&& forall|i: int| at < i < p ==> pattern[i] != '*'
            &&& sound(pattern, hay, at as int, from as int)
            &&& forall|end: int| from <= end <= hay.len()
                && #[trigger] matches_from(pattern, hay, at + 1, from as int, end)
                ==> h <= end && matches_from(pattern, hay, p, h, end)
        }
    }
}

proof fn start(pattern: Seq<char>, hay: Seq<char>)
    ensures state(pattern, hay, None, 0, 0),
{}

// With no star in this stretch, every matching witness advances by the same distance.
proof fn walk(pattern: Seq<char>, hay: Seq<char>, a: int, p: int, k: int, end: int)
    requires
        0 <= a <= p <= pattern.len(),
        0 <= k <= end <= hay.len(),
        forall|i: int| a <= i < p ==> pattern[i] != '*',
        matches_from(pattern, hay, a, k, end),
    ensures
        k + p - a <= end,
        matches_from(pattern, hay, p, k + p - a, end),
    decreases p - a,
{
    if a < p {
        walk(pattern, hay, a + 1, p, k + 1, end);
    }
}

proof fn split_star(pattern: Seq<char>, hay: Seq<char>, p: int, h: int, end: int)
    requires
        0 <= p < pattern.len(),
        pattern[p] == '*',
        0 <= h <= end <= hay.len(),
        matches_from(pattern, hay, p, h, end),
    ensures later(pattern, hay, p + 1, h, end),
    decreases end - h,
{
    if matches_from(pattern, hay, p + 1, h, end) {
        assert(later(pattern, hay, p + 1, h, end));
    } else {
        split_star(pattern, hay, p, h + 1, end);
        let k = choose|k: int| h + 1 <= k <= end
            && #[trigger] matches_from(pattern, hay, p + 1, k, end);
        assert(later(pattern, hay, p + 1, h, end));
    }
}

proof fn new_star(
    pattern: Seq<char>, hay: Seq<char>, star: Option<(usize, usize)>, p: usize, h: usize,
)
    requires state(pattern, hay, star, p as int, h as int), p < pattern.len(), pattern[p as int] == '*',
    ensures state(pattern, hay, Some((p, h)), p + 1, h as int),
{
    assert forall|end: int| h <= end <= hay.len()
        && #[trigger] matches_from(pattern, hay, p + 1, h as int, end)
        implies matches_prefix(pattern, hay, end) by {
        assert(matches_from(pattern, hay, p as int, h as int, end));
    }

    assert forall|end: int| #[trigger] matches_prefix(pattern, hay, end)
        implies later(pattern, hay, p + 1, h as int, end) by {
        match star {
            None => split_star(pattern, hay, p as int, h as int, end),
            Some((at, from)) => {
                let k = choose|k: int| from <= k <= end
                    && #[trigger] matches_from(pattern, hay, at + 1, k, end);
                walk(pattern, hay, at + 1, p as int, k, end);
                let reached = k + p - at - 1;
                split_star(pattern, hay, p as int, reached, end);
                let start = choose|j: int| reached <= j <= end
                    && #[trigger] matches_from(pattern, hay, p + 1, j, end);
                assert(h <= start);
            }
        }
    }
}

proof fn advance(
    pattern: Seq<char>, hay: Seq<char>, star: Option<(usize, usize)>, p: int, h: int,
)
    requires
        state(pattern, hay, star, p, h),
        p < pattern.len(), h < hay.len(),
        pattern[p] != '*', pattern[p] == '?' || pattern[p] == hay[h],
    ensures state(pattern, hay, star, p + 1, h + 1),
{
    assert forall|end: int| h + 1 <= end <= hay.len()
        && #[trigger] matches_from(pattern, hay, p + 1, h + 1, end)
        implies matches_prefix(pattern, hay, end) by {
        assert(matches_from(pattern, hay, p, h, end));
    }
    if star is None {
        assert forall|end: int| #[trigger] matches_prefix(pattern, hay, end)
            implies h + 1 <= end && matches_from(pattern, hay, p + 1, h + 1, end) by {
            assert(matches_from(pattern, hay, p, h, end));
        }
    } else {
        let (at, from) = star->0;
        assert forall|end: int| from <= end <= hay.len()
            && #[trigger] matches_from(pattern, hay, at + 1, from as int, end)
            implies h + 1 <= end && matches_from(pattern, hay, p + 1, h + 1, end) by {
            assert(matches_from(pattern, hay, p, h, end));
        }
    }
}

spec fn mismatch(pattern: Seq<char>, hay: Seq<char>, p: int, h: int) -> bool {
    p < pattern.len() && pattern[p] != '*'
        && !(h < hay.len() && (pattern[p] == '?' || pattern[p] == hay[h]))
}

proof fn retry(pattern: Seq<char>, hay: Seq<char>, at: usize, from: usize, p: int, h: int)
    requires
        state(pattern, hay, Some((at, from)), p, h),
        mismatch(pattern, hay, p, h),
        from < hay.len(),
        from < usize::MAX,
    ensures state(pattern, hay, Some((at, (from + 1) as usize)), at + 1, from + 1),
{
    assert forall|end: int| from + 1 <= end <= hay.len()
        && #[trigger] matches_from(pattern, hay, at as int, from + 1, end)
        implies matches_prefix(pattern, hay, end) by {
        assert(matches_from(pattern, hay, at as int, from as int, end));
    }
    assert forall|end: int| from + 1 <= end <= hay.len()
        && #[trigger] matches_from(pattern, hay, at + 1, from + 1, end)
        implies matches_prefix(pattern, hay, end) by {
        assert(matches_from(pattern, hay, at as int, from + 1, end));
    }
    assert forall|end: int| #[trigger] matches_prefix(pattern, hay, end)
        implies later(pattern, hay, at + 1, from + 1, end) by {
        let k = choose|k: int| from <= k <= end
            && #[trigger] matches_from(pattern, hay, at + 1, k, end);
        if k == from {
            assert(matches_from(pattern, hay, p, h, end));
        }
        assert(k >= from + 1);
    }
}

proof fn stuck(pattern: Seq<char>, hay: Seq<char>, star: Option<(usize, usize)>, p: int, h: int)
    requires
        state(pattern, hay, star, p, h),
        mismatch(pattern, hay, p, h),
        star is Some ==> (star->0).1 >= hay.len(),
    ensures forall|end: int| !#[trigger] matches_prefix(pattern, hay, end),
{
    assert forall|end: int| #[trigger] matches_prefix(pattern, hay, end) implies false by {
        match star {
            None => assert(matches_from(pattern, hay, p, h, end)),
            Some((at, from)) => {
                let k = choose|k: int| from <= k <= end
                    && #[trigger] matches_from(pattern, hay, at + 1, k, end);
                assert(k == from);
                assert(matches_from(pattern, hay, p, h, end));
            }
        }
    }
}

proof fn finished(pattern: Seq<char>, hay: Seq<char>, star: Option<(usize, usize)>, h: int)
    requires state(pattern, hay, star, pattern.len() as int, h),
    ensures
        matches_prefix(pattern, hay, h),
        forall|end: int| #[trigger] matches_prefix(pattern, hay, end) ==> h <= end,
{
    assert(matches_from(pattern, hay, pattern.len() as int, h, h));
    assert forall|end: int| #[trigger] matches_prefix(pattern, hay, end) implies h <= end by {
        if let Some((at, from)) = star {
            let k = choose|k: int| from <= k <= end
                && #[trigger] matches_from(pattern, hay, at + 1, k, end);
            walk(pattern, hay, at + 1, pattern.len() as int, k, end);
        }
    }
}

pub fn glob_prefix(hay: &[char], pattern: &[char]) -> (result: Option<usize>)
    ensures match result {
        Some(end) => {
            &&& matches_prefix(pattern@, hay@, end as int)
            &&& forall|other: int| #[trigger] matches_prefix(pattern@, hay@, other) ==> end <= other
        }
        None => forall|end: int| !#[trigger] matches_prefix(pattern@, hay@, end),
    },
{
    let (mut h, mut p, mut star) = (0usize, 0usize, None::<(usize, usize)>);
    proof { start(pattern@, hay@); }
    loop
        invariant state(pattern@, hay@, star, p as int, h as int),
        decreases
            if star is Some { hay.len() - (star->0).1 } else { hay.len() + 1 },
            pattern.len() - p,
    {
        // Production counts one search step here.
        if p == pattern.len() {
            proof { finished(pattern@, hay@, star, h as int); }
            return Some(h);
        }
        if pattern[p] == '*' {
            proof { new_star(pattern@, hay@, star, p, h); }
            star = Some((p, h));
            p += 1;
        } else if h < hay.len() && (pattern[p] == '?' || pattern[p] == hay[h]) {
            proof { advance(pattern@, hay@, star, p as int, h as int); }
            h += 1;
            p += 1;
        } else {
            // Spell Option::filter as a guarded match.
            match star {
                Some((at, from)) if from < hay.len() => {
                    proof { retry(pattern@, hay@, at, from, p as int, h as int); }
                    star = Some((at, from + 1));
                    p = at + 1;
                    h = from + 1;
                }
                _ => {
                    proof { stuck(pattern@, hay@, star, p as int, h as int); }
                    return None;
                }
            }
        }
    }
}
fn main() {}

} // verus!
