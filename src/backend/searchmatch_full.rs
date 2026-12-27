use super::*;

impl Matcher {
    #[cfg(test)]
    pub(crate) fn full(&self, path: &[u8]) -> Option<i32> {
        FullScratch::new(self).score(self, path)
    }
}

pub(crate) struct FullScratch {
    letters: Vec<Letter>,
    leaf: Vec<Letter>,
    state: State,
    typo: super::super::searchtypo::Scratch,
}

impl FullScratch {
    pub(crate) fn new(matcher: &Matcher) -> Self {
        Self {
            letters: Vec::new(),
            leaf: Vec::new(),
            state: State::new(matcher.needle.len()),
            typo: Default::default(),
        }
    }

    pub(crate) fn score(&mut self, matcher: &Matcher, path: &[u8]) -> Option<i32> {
        let Self { letters, leaf, state, typo } = self;
        let base = path.iter().rposition(|&b| b == b'/').map_or(0, |at| at + 1);
        fold(&path[base..], leaf);
        state.reset();
        let name = matcher.name_bytes(&path[base..], leaf, state, typo);
        if name.is_some_and(|score| score > NAME + HIT_SPAN) || base == 0 {
            return name;
        }
        fold(path, letters);
        state.reset();
        let split = letters.len() - leaf.len();
        state.advance(&matcher.needle, &letters[..split], false);
        state.advance(&matcher.needle, leaf, true);
        if let Some(score) = matcher.acronym_score(leaf.as_slice()) {
            state.hit = state.hit.max(score);
        }
        let mut path_score = state.score(if matcher.needle.contains(&'/') {
            ALIGNED
        } else {
            NAME
        });
        if matcher.extension_query() && name.is_none_or(|score| score < NAME - HIT_SPAN) {
            path_score = path_score.map(|_| LOOSE);
        }
        let mut score = if path_score == Some(LOOSE) {
            let typo = name.filter(|&score| score > SHADOW_TYPO);
            Some(typo.map_or(LOOSE, |score| score - LOOSE_FALLBACK_PENALTY))
        } else {
            name.max(path_score)
        };
        if matcher.needle.contains(&'/') {
            score = score.max(
                matcher.distance(letters, typo)
                    .map(|distance| TYPO - distance as i32 * TYPO_EDIT),
            );
        }
        score
    }
}
