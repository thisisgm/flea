//! Unicode-safe fuzzy subsequence and multi-token matcher with bounded DP and highlight spans.

/// Maximum whitespace-separated tokens accepted in a single query.
const MAX_TOKENS: usize = 16;
/// Worst-case DP dimensions before falling back to linear O(n) greedy subsequence matching.
const MAX_DP_PAT: usize = 64;
const MAX_DP_TEXT: usize = 256;
const MAX_DP_CELLS: usize = 16_384;

/// Fuzzy match score and coalesced character-index `(start, length)` runs for highlighting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuzzyMatch {
    pub score: i32,
    pub runs: Vec<(usize, usize)>,
}

/// Pre-folded query tokens so ranking avoids re-splitting and re-folding the query per candidate.
pub(super) struct PreparedQuery {
    tokens: Vec<Vec<char>>,
    too_many: bool,
}

impl PreparedQuery {
    pub(super) fn new(query: &str) -> Self {
        let mut tokens = Vec::new();
        for tok in query.split_whitespace() {
            if tokens.len() >= MAX_TOKENS {
                return Self {
                    tokens,
                    too_many: true,
                };
            }
            tokens.push(tok.chars().map(fold_char).collect());
        }
        Self {
            tokens,
            too_many: false,
        }
    }

    pub(super) fn match_text(&self, text: &str) -> Option<FuzzyMatch> {
        if self.too_many || self.tokens.is_empty() {
            return None;
        }
        let orig: Vec<char> = text.chars().collect();
        let lower: Vec<char> = orig.iter().map(|&c| fold_char(c)).collect();
        if self.tokens.len() == 1 {
            return match_token(&orig, &lower, &self.tokens[0]);
        }
        let mut total = 0i32;
        let mut runs = Vec::new();
        for tok in &self.tokens {
            let hit = match_token(&orig, &lower, tok)?;
            total = total.saturating_add(hit.score);
            runs.extend(hit.runs);
        }
        Some(FuzzyMatch {
            score: total,
            runs: merge_runs(runs),
        })
    }
}

/// Consistent 1-to-1 lowercase folding for both text and query so multi-char folds (e.g. Turkish U+0130) align.
fn fold_char(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn is_boundary(chars: &[char], idx: usize) -> bool {
    if idx == 0 {
        return true;
    }
    let prev = chars[idx - 1];
    let curr = chars[idx];
    matches!(prev, ' ' | '-' | '_' | '/' | '.' | ':' | '+' | '(' | '[')
        || (prev.is_lowercase() && curr.is_uppercase())
}

fn coalesce(indices: &[usize]) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &idx in indices {
        if let Some(last) = runs.last_mut()
            && last.0 + last.1 == idx
        {
            last.1 += 1;
            continue;
        }
        runs.push((idx, 1));
    }
    runs
}

/// Linear O(n) subsequence check with zero heap allocations.
fn is_subsequence(haystack: &[char], needle: &[char]) -> bool {
    let mut i = 0usize;
    for &c in haystack {
        if c == needle[i] {
            i += 1;
            if i == needle.len() {
                return true;
            }
        }
    }
    false
}

/// Linear O(n) greedy subsequence fallback when `(n, m)` exceeds the DP budget.
fn greedy_subsequence(orig: &[char], lower: &[char], pat: &[char]) -> Option<FuzzyMatch> {
    let mut pos = Vec::with_capacity(pat.len());
    let mut score = 0i32;
    let mut prev: Option<usize> = None;
    let mut p = 0usize;
    for (j, &c) in lower.iter().enumerate() {
        if c != pat[p] {
            continue;
        }
        let boundary = if is_boundary(orig, j) { 36 } else { 0 };
        let step = match prev {
            Some(last) if last + 1 == j => 12 + 28 + boundary,
            Some(last) => 12 + boundary - ((j - last) as i32).saturating_mul(2),
            None => 12 + boundary - (j as i32).saturating_mul(2),
        };
        score = score.saturating_add(step);
        pos.push(j);
        prev = Some(j);
        p += 1;
        if p == pat.len() {
            return Some(FuzzyMatch {
                score: score.saturating_sub(lower.len() as i32),
                runs: coalesce(&pos),
            });
        }
    }
    None
}

/// Matches a single lowercase pattern token against `orig`/`lower` character slices.
fn match_token(orig: &[char], lower: &[char], pat: &[char]) -> Option<FuzzyMatch> {
    let (n, m) = (lower.len(), pat.len());
    if m == 0 || m > n {
        return None;
    }
    if lower == pat {
        return Some(FuzzyMatch {
            score: 1000i32.saturating_sub(n as i32),
            runs: vec![(0, n)],
        });
    }
    if lower.starts_with(pat) {
        return Some(FuzzyMatch {
            score: 480i32.saturating_sub(n as i32),
            runs: vec![(0, m)],
        });
    }
    if !is_subsequence(lower, pat) {
        return None;
    }
    let mut best_sub: Option<(i32, usize)> = None;
    for start in 0..=(n - m) {
        if &lower[start..start + m] == pat {
            let boundary = is_boundary(orig, start);
            let score = (if boundary { 320i32 } else { 180i32 })
                .saturating_sub((start as i32).saturating_mul(2))
                .saturating_sub(n as i32);
            if best_sub.is_none_or(|(best, _)| score > best) {
                best_sub = Some((score, start));
            }
        }
    }
    if let Some((score, start)) = best_sub {
        return Some(FuzzyMatch {
            score,
            runs: vec![(start, m)],
        });
    }
    if m > MAX_DP_PAT || n > MAX_DP_TEXT || n.saturating_mul(m) > MAX_DP_CELLS {
        return greedy_subsequence(orig, lower, pat);
    }
    const NEG: i32 = i32::MIN / 4;
    let mut dp = vec![NEG; m * n];
    let mut back = vec![0u16; m * n];
    for j in 0..n {
        if lower[j] == pat[0] {
            let bonus = if is_boundary(orig, j) { 36 } else { 0 };
            dp[j] = 12 + bonus - (j as i32) * 2;
        }
    }
    for (i, &target) in pat.iter().enumerate().skip(1) {
        let prev_row = (i - 1) * n;
        let cur_row = i * n;
        let mut best_prev = NEG;
        let mut best_pos = 0usize;
        for j in i..n {
            let prev = dp[prev_row + j - 1];
            if prev > NEG / 2 {
                let carried = prev + (j as i32 - 1) * 2;
                if carried > best_prev {
                    best_prev = carried;
                    best_pos = j - 1;
                }
            }
            if lower[j] != target {
                continue;
            }
            let boundary = if is_boundary(orig, j) { 36 } else { 0 };
            let mut score = NEG;
            let mut from = 0usize;
            if prev > NEG / 2 {
                score = prev + 12 + 28 + boundary;
                from = j - 1;
            }
            if best_prev > NEG / 2 {
                let gapped = best_prev - (j as i32) * 2 + 12 + boundary;
                if gapped > score {
                    score = gapped;
                    from = best_pos;
                }
            }
            dp[cur_row + j] = score;
            back[cur_row + j] = from as u16;
        }
    }
    let last_row = (m - 1) * n;
    let (end_j, best) = (0..n)
        .filter(|&j| dp[last_row + j] > NEG / 2)
        .map(|j| (j, dp[last_row + j]))
        .max_by_key(|&(_, s)| s)?;
    let mut pos = vec![0usize; m];
    let mut cur = end_j;
    for i in (0..m).rev() {
        pos[i] = cur;
        if i > 0 {
            cur = usize::from(back[i * n + cur]);
        }
    }
    Some(FuzzyMatch {
        score: best.saturating_sub(n as i32),
        runs: coalesce(&pos),
    })
}

fn merge_runs(mut runs: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    if runs.len() <= 1 {
        return runs;
    }
    runs.sort_unstable_by_key(|&(start, _)| start);
    let mut out: Vec<(usize, usize)> = Vec::with_capacity(runs.len());
    for (start, len) in runs {
        let end = start + len;
        if let Some(last) = out.last_mut()
            && start <= last.0 + last.1
        {
            last.1 = (last.0 + last.1).max(end) - last.0;
            continue;
        }
        out.push((start, len));
    }
    out
}

/// Fuzzy-matches `query` (single or whitespace-separated tokens) against `text`.
pub fn fuzzy_match(text: &str, query: &str) -> Option<FuzzyMatch> {
    PreparedQuery::new(query).match_text(text)
}

/// Highlight runs for `text` under `query`, lighting every matching token even for cross-field queries.
pub fn highlight_runs(text: &str, query: &str) -> Vec<(usize, usize)> {
    let prepared = PreparedQuery::new(query);
    if prepared.tokens.is_empty() {
        return Vec::new();
    }
    if let Some(hit) = prepared.match_text(text) {
        return hit.runs;
    }
    let orig: Vec<char> = text.chars().collect();
    let lower: Vec<char> = orig.iter().map(|&c| fold_char(c)).collect();
    let mut runs = Vec::new();
    for pat in &prepared.tokens {
        if let Some(hit) = match_token(&orig, &lower, pat) {
            runs.extend(hit.runs);
        }
    }
    merge_runs(runs)
}
