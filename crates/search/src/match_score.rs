//! Fast case-insensitive prefix, substring and fuzzy scoring for search results.

/// Scores how well `query` matches `candidate`. Returns `None` when `query` does not match.
///
/// Higher scores rank first: exact > prefix > word-boundary > contiguous substring > fuzzy
/// subsequence, with shorter candidates preferred on ties.
pub fn score(query: &str, candidate: &str) -> Option<i32> {
    let q = query.trim();
    if q.is_empty() {
        return Some(0);
    }
    let q_lower = q.to_ascii_lowercase();
    let c_lower = candidate.to_ascii_lowercase();

    if c_lower == q_lower {
        return Some(1000);
    }
    if c_lower.starts_with(&q_lower) {
        let len_penalty = (candidate.len().saturating_sub(q.len())).min(80) as i32;
        return Some(850 - len_penalty);
    }
    if let Some(pos) = c_lower.find(&q_lower) {
        let boundary = pos == 0
            || matches!(
                c_lower.as_bytes().get(pos.saturating_sub(1)),
                Some(b' ' | b'-' | b'_' | b'/' | b'.')
            );
        let base = if boundary { 720 } else { 580 };
        return Some(base - (pos.min(120) as i32));
    }

    // Fuzzy subsequence match across characters.
    let mut c_chars = c_lower.char_indices().peekable();
    let mut total = 300_i32;
    let mut prev_pos: Option<usize> = None;
    for qc in q_lower.chars() {
        if qc.is_whitespace() {
            continue;
        }
        let mut found = None;
        for (idx, cc) in c_chars.by_ref() {
            if cc == qc {
                found = Some(idx);
                break;
            }
        }
        let pos = found?;
        if let Some(prev) = prev_pos {
            if pos == prev + 1 {
                total += 18;
            } else {
                total -= ((pos - prev).min(12)) as i32;
            }
        } else if pos == 0 {
            total += 25;
        }
        if pos > 0
            && matches!(
                c_lower.as_bytes().get(pos - 1),
                Some(b' ' | b'-' | b'_' | b'/' | b'.')
            )
        {
            total += 20;
        }
        prev_pos = Some(pos);
    }
    Some(total.max(1))
}

/// Scores `query` across a primary title and secondary fields (subtitle, keywords), weighting the
/// primary title higher.
pub fn score_fields(query: &str, primary: &str, secondary: &[&str]) -> Option<i32> {
    if query.trim().is_empty() {
        return Some(0);
    }
    let mut best = score(query, primary).map(|s| s + 120);
    for field in secondary {
        if field.is_empty() {
            continue;
        }
        if let Some(s) = score(query, field) {
            best = Some(best.map_or(s, |cur| cur.max(s)));
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_beats_prefix_beats_substring_beats_fuzzy() {
        let exact = score("term", "Term").expect("exact");
        let prefix = score("term", "Terminal").expect("prefix");
        let boundary = score("term", "Ghostty Terminal").expect("boundary");
        let substring = score("term", "MytermApp").expect("substring");
        let fuzzy = score("term", "The Real Machine").expect("fuzzy");
        assert!(exact > prefix);
        assert!(prefix > boundary);
        assert!(boundary > substring);
        assert!(substring > fuzzy);
        assert_eq!(score("zzz", "Terminal"), None);
    }
}
