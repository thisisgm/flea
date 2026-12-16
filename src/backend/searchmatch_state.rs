use super::{ascii, ranking, HIT_SPAN};

const DEAD: i32 = i32::MIN / 4;

// State::advance's bonuses for a matched letter that continues a run, starts a word, or sits in the basename.
pub(crate) const RUN_BONUS: i32 = 8;
pub(crate) const BOUNDARY_BONUS: i32 = 6;
pub(crate) const BASENAME_BONUS: i32 = 4;

#[derive(Clone, Copy)]
pub(crate) struct Letter {
    pub lower: char,
    pub boundary: bool,
}

pub(crate) fn fold(bytes: &[u8], into: &mut Vec<Letter>) {
    into.clear();
    if bytes.is_ascii() {
        let mut before: Option<u8> = None;
        into.extend(bytes.iter().map(|&c| {
            let boundary = before.is_none_or(|p| {
                separator(p as char) || (c.is_ascii_uppercase() && !p.is_ascii_uppercase())
            });
            before = Some(c);
            Letter {
                lower: c.to_ascii_lowercase() as char,
                boundary,
            }
        }));
        return;
    }
    let mut before: Option<char> = None;
    for c in String::from_utf8_lossy(bytes).chars() {
        let boundary =
            before.is_none_or(|p| separator(p) || (c.is_uppercase() && !p.is_uppercase()));
        into.push(Letter {
            lower: c.to_lowercase().next().unwrap_or(c),
            boundary,
        });
        before = Some(c);
    }
}

pub(crate) fn separator(c: char) -> bool {
    matches!(c, '/' | '-' | '_' | '.' | ' ')
}

pub(crate) fn subsequence_reach(needle: &[char], bytes: &[u8], mut at: usize) -> usize {
    if at == needle.len() {
        return at;
    }
    if bytes.is_ascii() {
        for &byte in bytes {
            if needle.get(at) == Some(&(byte.to_ascii_lowercase() as char)) {
                at += 1;
                if at == needle.len() {
                    break;
                }
            }
        }
    } else {
        for c in String::from_utf8_lossy(bytes).chars() {
            if needle.get(at) == Some(&c.to_lowercase().next().unwrap_or(c)) {
                at += 1;
                if at == needle.len() {
                    break;
                }
            }
        }
    }
    at
}

#[derive(Clone)]
pub(crate) struct State {
    pub(super) best: Vec<i32>,
    pub(super) end: Vec<i32>,
    pub hit: i32,
}

impl State {
    pub(crate) fn new(len: usize) -> Self {
        let mut best = vec![DEAD; len + 1];
        best[0] = 0;
        Self {
            best,
            end: vec![DEAD; len + 1],
            hit: if len == 0 { 0 } else { DEAD },
        }
    }

    pub(crate) fn resize(&mut self, len: usize) {
        self.best.resize(len + 1, DEAD);
        self.end.resize(len + 1, DEAD);
        self.reset();
    }

    #[cfg(test)]
    pub(crate) fn heap_bytes(&self) -> usize {
        (self.best.capacity() + self.end.capacity()) * std::mem::size_of::<i32>()
    }

    pub(crate) fn best(&self) -> &[i32] {
        &self.best
    }

    pub(crate) fn copy_from(&mut self, other: &Self) {
        self.best.clone_from(&other.best);
        self.end.clone_from(&other.end);
        self.hit = other.hit;
    }

    pub(crate) fn reset(&mut self) {
        self.best.fill(DEAD);
        self.best[0] = 0;
        self.end.fill(DEAD);
        self.hit = if self.best.len() == 1 { 0 } else { DEAD };
    }

    // Descending query positions preserve the previous column without allocating another one.
    pub(crate) fn advance(&mut self, query: &[char], letters: &[Letter], basename: bool) {
        let acronym = basename && ranking::acronym_len(query.len());
        let mut word_age = 0;
        for (at, letter) in letters.iter().enumerate() {
            let decay = if acronym {
                ranking::gap_step(letter.boundary, &mut word_age)
            } else {
                1
            };
            for k in (1..=query.len()).rev() {
                let matched = if query[k - 1] == letter.lower {
                    self.best[k - 1].max(self.end[k - 1] + RUN_BONUS)
                        + i32::from(letter.boundary) * BOUNDARY_BONUS
                        + i32::from(basename) * BASENAME_BONUS
                        + i32::from(acronym && at == 0 && k == 1) * ranking::START_BONUS
                } else {
                    DEAD
                };
                self.best[k] = (self.best[k] - decay).max(matched);
                self.end[k] = matched;
            }
            self.hit = self.hit.max(self.end[query.len()]);
        }
    }

    // advance over ASCII bytes: a byte matching no query position only ages bests by one, so bests stay offset by the letter count.
    pub(super) fn advance_lanes(
        &mut self,
        lanes: &[u64; 256],
        len: usize,
        bytes: &[u8],
        basename: bool,
    ) {
        let mut last = usize::MAX;
        let acronym = basename && ranking::acronym_len(len);
        let (mut age, mut word_age) = (0, 0);
        for (at, &byte) in bytes.iter().enumerate() {
            let hits = lanes[byte as usize];
            if hits == 0 && !acronym {
                age += 1;
                continue;
            }
            let boundary = ascii::Text::boundary(ascii::Ascii(bytes), at);
            let step = if acronym {
                ranking::gap_step(boundary, &mut word_age)
            } else {
                1
            };
            if hits == 0 {
                age += step;
                continue;
            }
            let run = last.wrapping_add(1) == at;
            let bonus = i32::from(boundary) * BOUNDARY_BONUS + i32::from(basename) * BASENAME_BONUS;
            for k in (1..=len).rev() {
                if hits & (1 << k) == 0 {
                    self.end[k] = DEAD;
                    continue;
                }
                let before = if k == 1 {
                    self.best[0]
                } else {
                    (self.best[k - 1] - age).max(DEAD)
                };
                let end = if run { self.end[k - 1] } else { DEAD };
                let start = i32::from(acronym && at == 0 && k == 1) * ranking::START_BONUS;
                let matched = before.max(end + RUN_BONUS) + bonus + start;
                self.best[k] = self.best[k].max(matched + age + step);
                self.end[k] = matched;
            }
            self.hit = self.hit.max(self.end[len]);
            last = at;
            age += step;
        }
        for best in &mut self.best[1..=len] {
            *best = (*best - age).max(DEAD);
        }
        if last.wrapping_add(1) != bytes.len() {
            self.end[1..=len].fill(DEAD);
        }
    }

    pub(crate) fn score(&self, tier: i32) -> Option<i32> {
        (self.hit > DEAD / 2).then(|| tier + self.hit.clamp(-HIT_SPAN, HIT_SPAN))
    }
}
