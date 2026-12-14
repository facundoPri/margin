//! Fuzzy ranking for the switcher.

use crate::{SearchHit, SearchItem};

const SCORE_MATCH: i64 = 16;
const BONUS_CONSECUTIVE: i64 = 18;
const BONUS_WORD_START: i64 = 12;
const BONUS_FIRST_CHAR: i64 = 8;
/// Bonus per char of a term matched as one contiguous run.
const BONUS_SUBSTRING: i64 = 10;
const PENALTY_GAP_START: i64 = 3;
const PENALTY_GAP: i64 = 1;
const PENALTY_LEADING_MAX: i64 = 15;
/// Title scores count `TITLE_WEIGHT_NUM / TITLE_WEIGHT_DEN` times a body score.
const TITLE_WEIGHT_NUM: i64 = 3;
const TITLE_WEIGHT_DEN: i64 = 2;
const BONUS_TITLE_PREFIX: i64 = 100;
const SNIPPET_CHARS: usize = 60;
/// Chars of context kept before the match in a snippet.
const SNIPPET_LEAD: usize = 20;

pub(crate) fn search(query: &str, items: &[SearchItem<'_>]) -> Vec<SearchHit> {
    let terms: Vec<Vec<char>> = query
        .split_whitespace()
        .map(|t| t.chars().map(fold).collect())
        .collect();
    if terms.is_empty() {
        return (0..items.len())
            .map(|index| SearchHit {
                index,
                score: 0,
                title_matches: Vec::new(),
                snippet: None,
            })
            .collect();
    }
    let whole: Vec<char> = query.trim().chars().map(fold).collect();
    let mut scratch = Scratch::default();
    let mut hits: Vec<SearchHit> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| scratch.score(index, item, &terms, &whole))
        .collect();
    // Stable: ties keep input order.
    hits.sort_by_key(|hit| std::cmp::Reverse(hit.score));
    hits
}

/// Case folding that keeps one char per char, so indices stay aligned.
fn fold(c: char) -> char {
    if c.is_ascii() {
        c.to_ascii_lowercase()
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

fn is_word_start(text: &[char], i: usize) -> bool {
    let Some(prev) = i.checked_sub(1).map(|p| text[p]) else {
        return true;
    };
    let cur = text[i];
    (!prev.is_alphanumeric() && cur.is_alphanumeric())
        || (prev.is_lowercase() && cur.is_uppercase())
}

/// Score of the match at sorted `positions` in `text` (`orig` gives case for camelCase).
fn score_positions(orig: &[char], positions: &[usize]) -> i64 {
    let mut score = 0;
    for (k, &pos) in positions.iter().enumerate() {
        score += char_score(orig, pos);
        score += match k {
            0 => lead_score(pos),
            _ if pos == positions[k - 1] + 1 => BONUS_CONSECUTIVE,
            _ => -gap_penalty(pos - positions[k - 1] - 1),
        };
    }
    if positions
        .last()
        .zip(positions.first())
        .is_some_and(|(l, f)| l - f + 1 == positions.len())
    {
        score += BONUS_SUBSTRING * positions.len() as i64;
    }
    score
}

/// Penalty for `gap >= 1` skipped chars between two matched chars.
fn gap_penalty(gap: usize) -> i64 {
    PENALTY_GAP_START + (gap as i64 - 1) * PENALTY_GAP
}

fn char_score(orig: &[char], pos: usize) -> i64 {
    SCORE_MATCH
        + if is_word_start(orig, pos) {
            BONUS_WORD_START
        } else {
            0
        }
}

fn lead_score(pos: usize) -> i64 {
    if pos == 0 {
        BONUS_FIRST_CHAR
    } else {
        -(pos as i64).min(PENALTY_LEADING_MAX)
    }
}

/// Best possible raw score of a term of `len` chars (contiguous, word start, first char).
fn perfect_score(len: usize) -> i64 {
    let len = len as i64;
    len * (SCORE_MATCH + BONUS_SUBSTRING)
        + BONUS_WORD_START
        + BONUS_FIRST_CHAR
        + (len - 1) * BONUS_CONSECUTIVE
}

#[derive(Default)]
struct Scratch {
    title: Vec<char>,
    title_folded: Vec<char>,
    body: Vec<char>,
    body_ready: bool,
    dp: Vec<i64>,
    from: Vec<usize>,
    positions: Vec<usize>,
}

enum Best {
    Title(Vec<usize>),
    Body(usize),
}

impl Scratch {
    fn score(
        &mut self,
        index: usize,
        item: &SearchItem<'_>,
        terms: &[Vec<char>],
        whole: &[char],
    ) -> Option<SearchHit> {
        self.title.clear();
        self.title.extend(item.title.chars());
        self.title_folded.clear();
        self.title_folded
            .extend(self.title.iter().map(|&c| fold(c)));
        self.body_ready = false;

        let mut score = 0;
        let mut title_matches = Vec::new();
        let mut body_hit: Option<usize> = None;
        for term in terms {
            let title = self
                .title_match(term)
                .map(|s| s * TITLE_WEIGHT_NUM / TITLE_WEIGHT_DEN);
            let body = match title {
                Some(t) if t >= perfect_score(term.len()) => None,
                _ => {
                    if !self.body_ready {
                        self.body.clear();
                        self.body.extend(item.body.chars().map(fold));
                        self.body_ready = true;
                    }
                    body_match(&self.body, term)
                }
            };
            let (term_score, best) = match (title, body) {
                (Some(t), Some((b, _))) if t >= b => (t, Best::Title(self.positions.clone())),
                (Some(t), None) => (t, Best::Title(self.positions.clone())),
                (_, Some((b, pos))) => (b, Best::Body(pos)),
                (None, None) => return None,
            };
            score += term_score;
            match best {
                Best::Title(positions) => title_matches.extend(positions),
                Best::Body(pos) => {
                    body_hit.get_or_insert(pos);
                }
            }
        }
        if self.title_folded.starts_with(whole) {
            score += BONUS_TITLE_PREFIX;
        }
        title_matches.sort_unstable();
        title_matches.dedup();
        Some(SearchHit {
            index,
            score,
            title_matches,
            snippet: body_hit.map(|pos| snippet(item.body, &self.body, pos)),
        })
    }

    /// Optimal subsequence alignment of `term` in the title; positions land in `self.positions`.
    fn title_match(&mut self, term: &[char]) -> Option<i64> {
        const NONE: i64 = i64::MIN / 2;
        let (n, m) = (self.title_folded.len(), term.len());
        if m == 0 || m > n {
            return None;
        }
        self.dp.clear();
        self.dp.resize(n * m, NONE);
        self.from.clear();
        self.from.resize(n * m, 0);
        let text = &self.title_folded;
        for (j, &c) in text.iter().enumerate() {
            if c == term[0] {
                self.dp[j] = char_score(&self.title, j) + lead_score(j);
            }
        }
        for i in 1..m {
            let (prev, cur) = self.dp.split_at_mut(i * n);
            let prev = &prev[(i - 1) * n..];
            let cur = &mut cur[..n];
            let from = &mut self.from[i * n..(i + 1) * n];
            // Best `prev[k] + k * PENALTY_GAP` over k <= j - 2 (a gap of at least one).
            let mut gap_best = (NONE, 0usize);
            for j in i..n {
                if j >= 2 && prev[j - 2] > NONE {
                    let cand = prev[j - 2] + (j as i64 - 2) * PENALTY_GAP;
                    if cand > gap_best.0 {
                        gap_best = (cand, j - 2);
                    }
                }
                if text[j] != term[i] {
                    continue;
                }
                let consecutive = (prev[j - 1] > NONE).then(|| prev[j - 1] + BONUS_CONSECUTIVE);
                // prev[k] - gap_penalty(j - k - 1), with the k-dependent part folded into gap_best.
                let gapped = (gap_best.0 > NONE).then(|| {
                    gap_best.0 - (j as i64 - 1) * PENALTY_GAP - (PENALTY_GAP_START - PENALTY_GAP)
                });
                let (best, k) = match (consecutive, gapped) {
                    (Some(c), Some(g)) if g > c => (g, gap_best.1),
                    (Some(c), _) => (c, j - 1),
                    (None, Some(g)) => (g, gap_best.1),
                    (None, None) => continue,
                };
                cur[j] = best + char_score(&self.title, j);
                from[j] = k;
            }
        }
        let last = &self.dp[(m - 1) * n..];
        let (mut j, score) = last.iter().enumerate().filter(|(_, s)| **s > NONE).fold(
            None,
            |best: Option<(usize, i64)>, (j, &s)| match best {
                Some((_, b)) if b >= s => best,
                _ => Some((j, s)),
            },
        )?;
        self.positions.clear();
        self.positions.resize(m, 0);
        for i in (0..m).rev() {
            self.positions[i] = j;
            j = self.from[i * n + j];
        }
        let contiguous = self.positions[m - 1] - self.positions[0] + 1 == m;
        Some(
            score
                + if contiguous {
                    BONUS_SUBSTRING * m as i64
                } else {
                    0
                },
        )
    }
}

/// Best substring occurrence of `term` in `body`, else the first compact subsequence
/// (within one line, spanning at most `2 * len + 2` chars). Returns (score, start).
fn body_match(body: &[char], term: &[char]) -> Option<(i64, usize)> {
    let len = term.len();
    if len == 0 || len > body.len() {
        return None;
    }
    let mut best: Option<(i64, usize)> = None;
    let mut positions: Vec<usize> = Vec::with_capacity(len);
    for start in 0..=body.len() - len {
        if body[start..start + len] == *term {
            positions.clear();
            positions.extend(start..start + len);
            let score = score_positions(body, &positions);
            if best.is_none_or(|(b, _)| score > b) {
                best = Some((score, start));
            }
        }
    }
    if best.is_some() {
        return best;
    }
    let window = 2 * len + 2;
    for start in 0..body.len() {
        if body[start] != term[0] {
            continue;
        }
        positions.clear();
        positions.push(start);
        for (offset, &c) in body[start + 1..].iter().take(window - 1).enumerate() {
            if c == '\n' || positions.len() == len {
                break;
            }
            if c == term[positions.len()] {
                positions.push(start + 1 + offset);
            }
        }
        if positions.len() == len {
            return Some((score_positions(body, &positions), start));
        }
    }
    None
}

/// About `SNIPPET_CHARS` chars of the line holding char `pos`, single-line, `…` where cut.
fn snippet(body: &str, folded: &[char], pos: usize) -> String {
    let line_start = folded[..pos]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |p| p + 1);
    let line_end = folded[pos..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(folded.len(), |p| pos + p);
    let mut start = pos.saturating_sub(SNIPPET_LEAD).max(line_start);
    let end = (start + SNIPPET_CHARS).min(line_end);
    start = end.saturating_sub(SNIPPET_CHARS).max(line_start).min(start);
    let text: String = body
        .chars()
        .skip(start)
        .take(end - start)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    let mut out = String::with_capacity(text.len() + 6);
    if start > line_start {
        out.push('…');
    }
    out.push_str(text.trim());
    if end < line_end {
        out.push('…');
    }
    out
}
