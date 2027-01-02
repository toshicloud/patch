//! Line selection and diagnostics over text already authorized for this edit.

use std::fmt::Write;
use std::ops::Range;

use super::cut_utf16;

const PREVIEWED: usize = 5;
const MAX_BYTES: usize = 2048;
const CONTEXT: usize = 2;
const PATCH_MAX_BYTES: usize = 1536;
const PATCH_CONTEXT: usize = 1;

#[derive(Clone, Copy)]
struct WindowBudget {
    context: usize,
    max_bytes: usize,
}
/// Maximum snapshot size in bytes for stale-base diff diagnostics.
pub const MAX_OBSERVED_TEXT_BYTES: usize = 256 * 1024;

const STALE_DIFF_MAX_LINES: usize = 40;
const STALE_DIFF_MAX_BYTES: usize = MAX_BYTES;
const STALE_SNIPPET_RADIUS: usize = 8;
const STALE_DIFF_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(200);

/// Select only among matches from the first successful tier. Ranges arrive in source order;
/// count line breaks between starts once, including for overlapping indentation matches.
pub fn select_line<'a>(
    text: &str,
    places: &'a [Range<usize>],
    line: usize,
) -> Result<&'a Range<usize>, String> {
    if let [only] = places {
        let actual = 1 + text[..only.start].matches('\n').count();
        if actual.abs_diff(line) > 50 {
            return Err(format!(
                "Stale line hint: oldString matches at line {actual}, more than 50 lines from line {line}.\n{}",
                line_context(text, line)
            ));
        }
        return Ok(only);
    }

    let mut previous = 0;
    let mut row = 1;
    let mut first_nearby = None;
    let mut nearby_count = 0usize;
    let mut first_exact = None;
    let mut exact_count = 0usize;
    for place in places {
        row += text[previous..place.start].matches('\n').count();
        previous = place.start;
        if row.abs_diff(line) <= 15 {
            first_nearby.get_or_insert(place);
            nearby_count += 1;
            if row == line {
                first_exact.get_or_insert(place);
                exact_count += 1;
            }
        }
    }
    let reason = match (nearby_count, first_nearby, exact_count, first_exact) {
        (1, Some(place), _, _) | (_, _, 1, Some(place)) => return Ok(place),
        (0, _, _, _) => "no matches",
        _ => "multiple matches",
    };
    Err(format!(
        "oldString was found {} times, with {reason} within 15 lines of line {line}. Give more surrounding lines.\n{}",
        places.len(),
        match_previews(text, places)
    ))
}

/// Display only authorized source, numbered from one. Out-of-file hints need no allocation
/// proportional to the requested line number.
pub fn line_context(text: &str, line: usize) -> String {
    let lo = line.saturating_sub(3).max(1);
    let hi = line.saturating_add(3);
    let mut out = format!("Context around line {line}:");
    let mut total = 0;
    for (i, source) in text.lines().take(hi).enumerate() {
        total = i + 1;
        if total >= lo {
            let _ = write!(out, "\n  {total}: {}", preview(source));
        }
    }
    if line > total {
        return format!("Requested line {line} is out of range; file has {total} lines.");
    }
    out
}

/// Format a bounded preview of matches given byte ranges in source order.
pub fn match_previews(text: &str, places: &[Range<usize>]) -> String {
    // At most eight additional locations in the overflow notice, even for millions of hits.
    let mut breaks = text.match_indices('\n').map(|(at, _)| at).peekable();
    let mut row = 0;
    let hits: Vec<_> = places
        .iter()
        .take(PREVIEWED + 8)
        .map(|p| {
            while breaks.next_if(|&at| at < p.start).is_some() {
                row += 1;
            }
            let span = &text[p.clone()];
            let height = span
                .strip_suffix('\n')
                .unwrap_or(span)
                .matches('\n')
                .count()
                + 1;
            row..row + height
        })
        .collect();
    let mut lines: Vec<_> = text.split_terminator('\n').collect();
    if hits.last().is_some_and(|hit| hit.start == lines.len()) {
        lines.push("");
    }
    windows(
        "Matches:",
        &lines,
        &hits,
        places.len(),
        WindowBudget {
            context: CONTEXT,
            max_bytes: MAX_BYTES,
        },
    )
}

/// Compact `Matches:` snippet preview for ambiguous patch chunks using 1 line of context and a 1.5 KiB cap.
pub fn ambiguous_line_previews(lines: &[&str], starts: &[usize], height: usize) -> String {
    let height = height.max(1);
    let hits: Vec<_> = starts
        .iter()
        .take(PREVIEWED + 8)
        .map(|&start| start..start.saturating_add(height).min(lines.len()))
        .collect();
    windows(
        "Matches:",
        lines,
        &hits,
        starts.len(),
        WindowBudget {
            context: PATCH_CONTEXT,
            max_bytes: PATCH_MAX_BYTES,
        },
    )
}

fn overflow(hits: &[Range<usize>], remaining: usize) -> String {
    if remaining == 0 {
        return String::new();
    }
    let mut out = format!("\n- ... (+{remaining} more at lines ");
    for (i, hit) in hits.iter().take(8).enumerate() {
        if i != 0 {
            out.push_str(", ");
        }
        out.push_str(&(hit.start + 1).to_string());
    }
    if remaining > 8 {
        out.push_str(", …");
    }
    out.push(')');
    out
}

/// Row ranges are zero-based, end-exclusive. A whole group fits or yields to compact summaries.
fn windows(
    header: &str,
    lines: &[&str],
    hits: &[Range<usize>],
    count: usize,
    budget: WindowBudget,
) -> String {
    let mut out = header.to_owned();
    let mut i = 0;
    let limit = count.min(PREVIEWED);
    while i < limit {
        let mut hi = hits[i].end + budget.context;
        let mut next = i + 1;
        while next < limit && hits[next].start.saturating_sub(budget.context) <= hi {
            hi = hi.max(hits[next].end + budget.context);
            next += 1;
        }
        let room = |n: usize| {
            budget
                .max_bytes
                .saturating_sub(out.len())
                .saturating_sub(overflow(&hits[n..], count - n).len())
        };
        if let Some(group) = window(lines, &hits[i..next], room(next), budget.context) {
            out.push_str(&group);
            i = next;
            continue;
        }
        // The merged window may not fit even though the first hit's own context does.
        if i == 0 {
            let first = &hits[..1];
            let first_window = window(lines, first, room(1), budget.context)
                .unwrap_or_else(|| clipped_window(lines, &hits[0], room(1), budget.context));
            out.push_str(&first_window);
            i = 1;
        }
        break;
    }
    while i < limit {
        let row = hits[i].start;
        let summary = format!("\n- line {}: {}", row + 1, preview(lines[row]));
        if out.len() + summary.len() + overflow(&hits[i + 1..], count - i - 1).len()
            > budget.max_bytes
        {
            break;
        }
        out.push_str(&summary);
        i += 1;
    }
    out.push_str(&overflow(&hits[i..], count - i));
    out
}

fn window(lines: &[&str], hits: &[Range<usize>], room: usize, context: usize) -> Option<String> {
    let lo = hits.first()?.start.saturating_sub(context);
    let hi = (hits.iter().map(|hit| hit.end).max()? + context).min(lines.len());
    let mut group = format!(
        "\n- lines {}-{hi} (match at line {}",
        lo + 1,
        hits[0].start + 1
    );
    for hit in &hits[1..] {
        let _ = write!(group, ", line {}", hit.start + 1);
    }
    group.push_str("):");
    for (row, line) in lines.iter().enumerate().take(hi).skip(lo) {
        let _ = write!(group, "\n  {}: {}", row + 1, preview(line));
        if group.len() > room {
            return None;
        }
    }
    Some(group)
}

/// Even a single window can exceed the byte budget after the UTF-16 cut. Keep both
/// edges of a large block and share the remaining bytes across its context lines.
fn clipped_window(lines: &[&str], hit: &Range<usize>, room: usize, context: usize) -> String {
    let lo = hit.start.saturating_sub(context);
    let hi = (hit.end + context).min(lines.len());
    let mut out = format!(
        "\n- lines {}-{hi} (match at line {}):",
        lo + 1,
        hit.start + 1
    );
    let rows = (hi - lo).min(12);
    let budget = (room - out.len() - "\n  …".len()) / rows;
    for offset in 0..rows {
        if offset == 6 && hi - lo > rows {
            out.push_str("\n  …");
        }
        let row = if offset < 6 {
            lo + offset
        } else {
            hi - (rows - offset)
        };
        let mut line = format!("\n  {}: {}", row + 1, preview(lines[row]));
        if line.len() > budget {
            line.truncate(line.floor_char_boundary(budget - '…'.len_utf8()));
            line.push('…');
        }
        out.push_str(&line);
    }
    out
}

fn preview(line: &str) -> String {
    cut_utf16(line.strip_suffix('\r').unwrap_or(line), 160)
}

/// Recognize only the display separator, not the indentation in the displayed source.
pub(super) fn unnumbered(line: &str) -> Option<&str> {
    let line = line.trim_start();
    let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == line.len() {
        return None;
    }
    if let Some(content) = rest.strip_prefix('\t') {
        return Some(content);
    }
    if let Some(tag) = rest.strip_prefix('#') {
        let (hash, content) = tag.split_at_checked(2)?;
        if hash.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return content.strip_prefix('|');
        }
        return None;
    }
    rest.trim_start()
        .strip_prefix([':', '|'])?
        .strip_prefix(char::is_whitespace)
}

const MAX_TYPO_BYTES: usize = 200 * 1024;
const MIN_FUZZY_NON_WS_CHARS: usize = 10;
const MAX_FUZZY_LINES: usize = 5_000;
const MAX_FUZZY_WORK: usize = 1_000_000;
const MAX_FUZZY_ANCHORS: usize = 4;
const MIN_FUZZY_SCORE: f64 = 0.55;
const DOMINANT_FUZZY_DELTA: f64 = 0.08;

/// Explain how a stale snapshot differs from the current text.
///
/// Uses a unified diff (at most 40 lines and 2 KiB) between `prior` and the already-authorized
/// `current` text when both are available and within the observed text cap; otherwise emits a
/// bounded ±8-line snippet (at most 40 lines and 2 KiB) around the intended target region.
pub fn stale_base_hint(
    path: &str,
    prior: Option<&str>,
    current: &str,
    old_string: &str,
    line: Option<usize>,
) -> String {
    let cap = MAX_OBSERVED_TEXT_BYTES;
    if let Some(before) = prior
        && before != current
        && before.len() <= cap
        && current.len() <= cap
    {
        let diff = similar::TextDiff::configure()
            .timeout(STALE_DIFF_TIMEOUT)
            .diff_lines(before, current)
            .unified_diff()
            .context_radius(3)
            .header(path, path)
            .to_string();
        if !diff.is_empty() {
            return format_bounded_block(
                "Diff since last read:",
                diff.lines(),
                "... (diff truncated)",
            );
        }
    }
    stale_snippet(current, old_string, line)
}

fn stale_snippet(current: &str, old_string: &str, line: Option<usize>) -> String {
    use std::collections::VecDeque;

    if current.is_empty() {
        return "Current file is empty.".to_owned();
    }
    let cap = MAX_OBSERVED_TEXT_BYTES;
    let (center, header) = if let Some(hint) = line.filter(|&n| n >= 1) {
        (hint, format!("Current file around line {hint}:"))
    } else if !old_string.is_empty() {
        let search_end = current.floor_char_boundary(current.len().min(cap));
        let haystack = &current[..search_end];
        let located = haystack.find(old_string).or_else(|| {
            let needle = old_string.lines().map(str::trim).find(|l| l.len() >= 3)?;
            haystack.find(needle)
        });
        match located {
            Some(at) => {
                let row = 1 + current[..at].matches('\n').count();
                (row, format!("Current file around line {row}:"))
            }
            None => (1, "Current file snippet (target not found):".to_owned()),
        }
    } else {
        (1, "Current file snippet:".to_owned())
    };
    let lo = center.saturating_sub(STALE_SNIPPET_RADIUS).max(1);
    let hi = center.saturating_add(STALE_SNIPPET_RADIUS);
    let mut window = Vec::new();
    let mut tail = VecDeque::with_capacity(STALE_SNIPPET_RADIUS + 1);
    let mut total = 0usize;
    for (idx, src) in current.lines().enumerate() {
        let row = idx + 1;
        total = row;
        if row > hi {
            break;
        }
        let formatted = format!("  {row}: {}", preview(src));
        if tail.len() == STALE_SNIPPET_RADIUS + 1 {
            tail.pop_front();
        }
        tail.push_back(formatted.clone());
        if row >= lo {
            window.push(formatted);
        }
    }
    if center > total {
        let out_header =
            format!("Requested line {center} is out of range; file has {total} lines (tail):");
        let tail_lines: Vec<String> = tail.into_iter().collect();
        return format_bounded_block(
            &out_header,
            tail_lines.iter().map(String::as_str),
            "... (snippet truncated)",
        );
    }
    format_bounded_block(
        &header,
        window.iter().map(String::as_str),
        "... (snippet truncated)",
    )
}

/// Format `header` followed by `lines`, guaranteed to stay within `STALE_DIFF_MAX_LINES` (40)
/// lines and `STALE_DIFF_MAX_BYTES` (2048) bytes on valid UTF-8 boundaries.
fn format_bounded_block<'a>(
    header: &str,
    lines: impl Iterator<Item = &'a str>,
    truncation_note: &str,
) -> String {
    let mut out = if header.len() <= STALE_DIFF_MAX_BYTES {
        header.to_owned()
    } else {
        header[..header.floor_char_boundary(STALE_DIFF_MAX_BYTES)].to_owned()
    };
    let mut lines_used = 1usize;
    let mut truncated = false;
    let reserve = truncation_note.len() + 1;
    let mut iter = lines.peekable();
    while let Some(raw) = iter.next() {
        let has_more = iter.peek().is_some();
        let clean = raw.strip_suffix('\r').unwrap_or(raw);
        if has_more && lines_used + 1 >= STALE_DIFF_MAX_LINES {
            truncated = true;
            break;
        }
        let min_reserve = if has_more { reserve } else { 0 };
        let fits_whole = out.len() + 1 + clean.len() + min_reserve <= STALE_DIFF_MAX_BYTES;
        if fits_whole {
            out.push('\n');
            out.push_str(clean);
            lines_used += 1;
            continue;
        }
        let ellipsis = '…';
        let room = STALE_DIFF_MAX_BYTES.saturating_sub(out.len() + 1 + reserve);
        if lines_used + 1 < STALE_DIFF_MAX_LINES && room > ellipsis.len_utf8() {
            let cut = clean.floor_char_boundary(room - ellipsis.len_utf8());
            out.push('\n');
            out.push_str(&clean[..cut]);
            out.push(ellipsis);
            lines_used += 1;
        }
        truncated = true;
        break;
    }
    if truncated && lines_used < STALE_DIFF_MAX_LINES && out.len() + reserve <= STALE_DIFF_MAX_BYTES
    {
        out.push('\n');
        out.push_str(truncation_note);
    }
    out
}

/// Compare adjacent character pairs as multisets. Count only pairs seen in the query, so
/// scoring every row takes linear time even when the query itself is very long.
fn bigrams(line: &str) -> impl Iterator<Item = (char, char)> + '_ {
    let chars = line.chars().filter(|c| !c.is_whitespace());
    chars.clone().zip(chars.skip(1))
}

pub(super) fn nearest(lines: &[&str], search: &[&str], bytes: usize) -> Option<String> {
    use std::cmp::Reverse;
    use std::collections::HashSet;

    if lines.is_empty()
        || bytes > MAX_TYPO_BYTES
        || lines.len() > MAX_FUZZY_LINES
        || search.len() > super::MAX_VOTE_SEARCH_LINES
    {
        return None;
    }
    let multiline = search
        .iter()
        .filter(|line| !line.trim().is_empty())
        .nth(1)
        .is_some();
    let max_chars = MAX_FUZZY_WORK / lines.len();
    let mut seen = HashSet::new();
    let mut anchors = Vec::new();
    for line in search {
        if line.len() > MAX_TYPO_BYTES {
            continue;
        }
        let query = line.trim();
        if !seen.insert(query) {
            continue;
        }
        let non_ws = query.chars().filter(|c| !c.is_whitespace()).count();
        if !(MIN_FUZZY_NON_WS_CHARS..=max_chars).contains(&non_ws) {
            continue;
        }
        // Prefer code to long dividers, preserving source order for equal ranks.
        let signal = query.chars().filter(|c| c.is_alphanumeric()).count();
        if signal > 0 {
            anchors.push((signal, query.chars().count(), query));
        }
    }
    anchors.sort_by_key(|&(signal, len, _)| Reverse((signal, len)));
    anchors
        .into_iter()
        .take(MAX_FUZZY_ANCHORS)
        .find_map(|(_, _, query)| nearest_anchor(lines, query, multiline))
}

fn nearest_anchor(lines: &[&str], query: &str, multiline: bool) -> Option<String> {
    use std::collections::HashMap;

    let mut wanted = HashMap::new();
    let mut size = 0;
    for pair in bigrams(query) {
        // Each pair carries its query count and a row-local counter, reset lazily.
        wanted.entry(pair).or_insert((0, 0, 0)).0 += 1;
        size += 1;
    }
    if size == 0 {
        return None;
    }
    let mut best: Option<(usize, f64)> = None;
    let mut second = 0.0f64;
    let mut candidates: Vec<(usize, f64)> = Vec::new();
    for (row, line) in lines.iter().enumerate() {
        let mut common = 0;
        let mut total = size;
        for pair in bigrams(line) {
            total += 1;
            if let Some((limit, last_row, hits)) = wanted.get_mut(&pair) {
                if *last_row != row {
                    *last_row = row;
                    *hits = 0;
                }
                *hits += 1;
                if *hits <= *limit {
                    common += 1;
                }
            }
        }
        let score = f64::from(2 * common) / f64::from(total);
        if !multiline && score >= MIN_FUZZY_SCORE {
            candidates.push((row, score));
        }
        match best {
            None => best = Some((row, score)),
            Some((_, high)) if score > high => {
                second = high;
                best = Some((row, score));
            }
            Some(_) if score > second => {
                second = score;
            }
            Some(_) => {}
        }
    }
    let (best_row, best_score) = best?;
    if best_score < MIN_FUZZY_SCORE {
        return None;
    }
    // Only single-line searches collect ambiguous previews. For a block, try another anchor.
    if candidates.len() > 1 && best_score - second < DOMINANT_FUZZY_DELTA {
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let total_close = candidates
            .iter()
            .filter(|&&(_, score)| best_score - score < DOMINANT_FUZZY_DELTA)
            .count();
        let close: Vec<Range<usize>> = candidates
            .iter()
            .filter(|&&(_, score)| best_score - score < DOMINANT_FUZZY_DELTA)
            .take(PREVIEWED + 8)
            .map(|&(row, _)| row..row + 1)
            .collect();
        return Some(windows(
            "Ambiguous nearest lines (multiple close matches; provide more surrounding lines):",
            lines,
            &close,
            total_close,
            WindowBudget {
                context: CONTEXT,
                max_bytes: MAX_BYTES,
            },
        ));
    }
    // Reject non-dominant winners even when the runner-up sits just below MIN_FUZZY_SCORE.
    if second > 0.0 && best_score - second < DOMINANT_FUZZY_DELTA {
        return None;
    }
    Some(windows(
        "Nearest lines:",
        lines,
        std::slice::from_ref(&(best_row..best_row + 1)),
        1,
        WindowBudget {
            context: if multiline { 4 } else { CONTEXT },
            max_bytes: MAX_BYTES,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::select_line;

    #[test]
    fn exact_line_tie_breaker_resolves_unique_exact_match_within_window() {
        let text = "target\nother\ntarget\nother\ntarget\n";
        let places: Vec<_> = text
            .match_indices("target")
            .map(|(s, m)| s..s + m.len())
            .collect();
        assert_eq!(select_line(text, &places, 3).unwrap(), &places[1]);
        assert!(
            select_line(text, &places, 4)
                .unwrap_err()
                .contains("multiple matches")
        );

        let same_line = "target target\nother\ntarget\n";
        let places: Vec<_> = same_line
            .match_indices("target")
            .map(|(s, m)| s..s + m.len())
            .collect();
        assert!(
            select_line(same_line, &places, 1)
                .unwrap_err()
                .contains("multiple matches")
        );
    }
}
