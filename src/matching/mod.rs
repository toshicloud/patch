//! Find and replace text while retaining byte offsets into the original input.
//!
//! [`locate`] returns matches from the first successful tier:
//!
//! 1. Exact text.
//! 2. Typographic quotes, dashes and spaces folded to their plain forms.
//! 3. Whole lines with the same folding and trailing whitespace ignored.
//!
//! For an optional fourth tier, use [`locate_indent_flexible_lf_view`].
//!
//! Trailing whitespace is what JavaScript's `trimEnd()` strips: a space, a tab, U+000B, U+000C, U+00A0, U+1680,
//! U+2000 to U+200A, U+2028, U+2029, U+202F, U+205F, U+3000, U+FEFF, and a carriage return that is not part of a
//! CRLF line ending. U+0085 and U+200B are not. The typographic space variants are U+00A0, U+2002 to U+200A,
//! U+202F, U+205F and U+3000, so U+1680, U+2000 and U+2001 are ignored at a line's end only.

use std::collections::HashMap;
use std::ops::Range;

pub mod edit_hints;
mod endings;

pub use endings::{dominant_ending, preserve_line_endings, replace_preserving_endings};

/// The places `old` locates in `text`, in order and never overlapping, by the first way that locates any.
pub fn locate(text: &str, old: &str) -> Vec<Range<usize>> {
    if old.is_empty() {
        return Vec::new();
    }
    let exact: Vec<Range<usize>> = text
        .match_indices(old)
        .map(|(at, found)| at..at + found.len())
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let typographic = typographic(text, old);
    if !typographic.is_empty() {
        return typographic;
    }
    trailing(text, old)
}

/// `text` with every place replaced by `new`.
pub fn replace(text: &str, places: &[Range<usize>], new: &str) -> String {
    let mut out = String::with_capacity(text.len() + new.len() * places.len());
    let mut at = 0;
    for place in places {
        out.push_str(&text[at..place.start]);
        out.push_str(new);
        at = place.end;
    }
    out.push_str(&text[at..]);
    out
}

/// `text` with each line feed written as a CRLF line ending, one already there kept as it is.
#[cfg(test)]
pub fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

/// Normalize `text` from CRLF to LF while recording the LF-view indices where a `\r` was stripped,
/// locate `old` (normalized to LF) using [`locate`], and map every matched span back to exact byte
/// offsets in `text`.
pub fn locate_lf_view(text: &str, old: &str) -> Vec<Range<usize>> {
    let old_lf = old.replace("\r\n", "\n");
    if !text.contains("\r\n") {
        return locate(text, &old_lf);
    }
    let (view, removed) = lf_view(text);
    locate(&view, &old_lf)
        .into_iter()
        .map(|range| from_view(&removed, range.start)..from_view(&removed, range.end))
        .collect()
}

/// `text` with each CRLF line ending read as a line feed, and the offsets in that view where a carriage return went.
fn lf_view(text: &str) -> (String, Vec<usize>) {
    let mut view = String::with_capacity(text.len());
    let mut removed = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("\r\n") {
        view.push_str(&rest[..at]);
        removed.push(view.len());
        view.push('\n');
        rest = &rest[at + 2..];
    }
    view.push_str(rest);
    (view, removed)
}

/// Where an offset of [`lf_view`]'s view stands in the text it was made from.
fn from_view(removed: &[usize], offset: usize) -> usize {
    offset + removed.partition_point(|&r| r < offset)
}

/// Result of an indentation-flexible search, with byte ranges in the original text.
#[derive(Debug, PartialEq, Eq)]
pub enum IndentMatch {
    /// No match, or an all-whitespace query.
    None,
    /// Exactly one match.
    Unique(Range<usize>),
    /// Multiple matches, including any overlapping candidates.
    Ambiguous(Vec<Range<usize>>),
}

/// Compare lines after removing each block's common indentation.
/// If that fails, trim both ends of each line and fold typographic variants.
/// CRLF counts as LF. The match includes the final line break only if `old` does.
pub fn locate_indent_flexible_lf_view(text: &str, old: &str) -> IndentMatch {
    let old_lf = old.replace("\r\n", "\n");
    let ends_in_break = old_lf.ends_with('\n');
    let body = old_lf.strip_suffix('\n').unwrap_or(&old_lf);
    if body.split('\n').all(blank) {
        return IndentMatch::None;
    }
    let n = body.split('\n').count();
    let (view, removed) = lf_view(text);
    let file = lines(&view);
    let hits = indent_flexible_hits(&view, &file, &old_lf);
    let span = |i| {
        let place = place(&view, &file, i, n, ends_in_break);
        from_view(&removed, place.start)..from_view(&removed, place.end)
    };
    match hits[..] {
        [] => IndentMatch::None,
        [i] => IndentMatch::Unique(span(i)),
        _ => IndentMatch::Ambiguous(hits.into_iter().map(span).collect()),
    }
}

/// 0-based starting row indices in `file` where `target_lf` matches ignoring indentation: first by [`key`] past each
/// block's common indent, then, where that locates nothing, trimmed and plain. Blank matches blank; all-blank locates
/// nothing. Overlapping runs both count.
fn indent_flexible_hits(view: &str, file: &[Line], target_lf: &str) -> Vec<usize> {
    let body = target_lf.strip_suffix('\n').unwrap_or(target_lf);
    let wanted: Vec<&str> = body
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    if wanted.iter().all(|l| blank(l)) {
        return Vec::new();
    }
    let rows: Vec<&str> = file.iter().map(|l| &view[l.start..l.content]).collect();
    let n = wanted.len();
    let stripped = |block: &[&str]| -> Vec<String> {
        let base = common_indent(block.iter().copied()).len();
        block
            .iter()
            .map(|l| {
                if blank(l) {
                    String::new()
                } else {
                    key(&l[base..])
                }
            })
            .collect()
    };
    let want = stripped(&wanted);
    let hits = runs(rows.len(), n, true, |i| stripped(&rows[i..i + n]) == want);
    if !hits.is_empty() {
        return hits;
    }
    let trimmed = |l: &&str| l.trim().chars().map(plain).collect::<String>();
    let want: Vec<String> = wanted.iter().map(trimmed).collect();
    runs(rows.len(), n, true, |i| {
        rows[i..i + n].iter().map(trimmed).eq(want.iter().cloned())
    })
}

/// The first rows of every run of `n` of `rows` rows that `hit`. Where `overlapping`, as for the fourth way, two
/// runs sharing lines both count, so it refuses them as ambiguous; otherwise, as for [`trailing`], each starts past
/// the last.
fn runs(rows: usize, n: usize, overlapping: bool, hit: impl Fn(usize) -> bool) -> Vec<usize> {
    let (mut hits, mut i) = (Vec::new(), 0);
    while i + n <= rows {
        let found = hit(i);
        hits.extend(found.then_some(i));
        i += if found && !overlapping { n.max(1) } else { 1 };
    }
    hits
}

/// Whether a line holds nothing but whitespace.
fn blank(line: &str) -> bool {
    line.trim().is_empty()
}

/// The longest run of leading spaces and tabs every non-blank line of `lines` starts with.
fn common_indent<'a>(lines: impl IntoIterator<Item = &'a str>) -> &'a str {
    let mut base: Option<&str> = None;
    for line in lines.into_iter().filter(|l| !blank(l)) {
        let indent = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
        base = Some(base.map_or(indent, |b| {
            &b[..b
                .bytes()
                .zip(indent.bytes())
                .take_while(|(x, y)| x == y)
                .count()]
        }));
    }
    base.unwrap_or("")
}

/// `new` (as LF) re-indented for `matched_orig`: each line's indent past `old`'s common one kept past the place's, tabs
/// and spaces converted where the two differ (a tab per smallest space step, 4 when none), a line under `old`'s common
/// indent outdented by as much (never past none). Where both indent in spaces by different steps, the indent past the
/// common one is rescaled from `old`'s step to the place's. Blank lines come out empty; a last line break stays.
pub fn reindent_replacement(matched_orig: &str, old: &str, new: &str) -> String {
    let matched_lf = matched_orig.replace("\r\n", "\n");
    let (old_lf, new_lf) = (old.replace("\r\n", "\n"), new.replace("\r\n", "\n"));
    let matched_base = common_indent(matched_lf.split('\n'));
    let old_base = common_indent(old_lf.split('\n'));
    let (matched_tabs, old_tabs) = (
        uses_tabs(&matched_lf, matched_base),
        uses_tabs(&old_lf, old_base),
    );
    let (to_tabs, to_spaces) = (matched_tabs && !old_tabs, old_tabs && !matched_tabs);
    let (from, base) = if to_tabs {
        (&old_lf, old_base)
    } else {
        (&matched_lf, matched_base)
    };
    let from_new = || space_step(&new_lf, old_base).filter(|_| to_tabs);
    let unit = space_step(from, base).or_else(from_new).unwrap_or(4);
    let old_unit = || space_step(&old_lf, old_base).or_else(|| space_step(&new_lf, old_base));
    let rescale = match (!matched_tabs && !old_tabs)
        .then(|| (old_unit(), space_step(&matched_lf, matched_base)))
    {
        Some((Some(from), Some(to))) if from != to => Some((from, to)),
        _ => None,
    };
    let line = |line: &str| -> String {
        if blank(line) {
            return String::new();
        }
        let rest = line.trim_start_matches([' ', '\t']);
        let lead = &line[..line.len() - rest.len()];
        let shared = lead
            .bytes()
            .zip(old_base.bytes())
            .take_while(|(a, b)| a == b)
            .count();
        let outdent = match (to_tabs, to_spaces) {
            (true, _) => (old_base.len() - shared).div_ceil(unit),
            (_, true) => (old_base.len() - shared) * unit,
            _ => old_base.len() - shared,
        };
        let base = &matched_base[..matched_base.len().saturating_sub(outdent)];
        let rel = &lead[shared..];
        let rel = if to_tabs {
            let spaces = rel.len() - rel.trim_start_matches(' ').len();
            format!(
                "{}{}{}",
                "\t".repeat(spaces / unit),
                " ".repeat(spaces % unit),
                &rel[spaces..]
            )
        } else if to_spaces {
            rel.replace('\t', &" ".repeat(unit))
        } else if let Some((from, to)) = rescale {
            let spaces = rel.len() - rel.trim_start_matches(' ').len();
            // Rounded down but never to none, so nesting keeps its order and a step's multiples land exactly.
            let spaces_to = if spaces == 0 {
                0
            } else {
                (spaces * to / from).max(1)
            };
            format!("{}{}", " ".repeat(spaces_to), &rel[spaces..])
        } else {
            rel.to_owned()
        };
        format!("{base}{rel}{rest}")
    };
    new_lf.split('\n').map(line).collect::<Vec<_>>().join("\n")
}

/// Whether `text` indents in tabs: its common indent `base` holds one, or a non-blank line's indent past it starts with one.
fn uses_tabs(text: &str, base: &str) -> bool {
    base.contains('\t')
        || text
            .split('\n')
            .filter(|l| !blank(l))
            .any(|l| l[base.len()..].starts_with('\t'))
}

/// The fewest spaces a non-blank line of `text` that starts with `base` is indented past it, where one is.
fn space_step(text: &str, base: &str) -> Option<usize> {
    text.split('\n')
        .filter(|l| !blank(l))
        .filter_map(|l| l.strip_prefix(base))
        .map(|l| l.len() - l.trim_start_matches(' ').len())
        .filter(|&w| w > 0)
        .min()
}

/// JavaScript's `\s` / `trim()` character set: [`trailing_space`] plus `\n`.
fn is_js_space(c: char) -> bool {
    c == '\n' || trailing_space(c)
}

/// A line's voting key for [`miss_hint`]: typographic variants folded to plain, runs of JS
/// whitespace collapsed to a single ASCII space, and leading/trailing whitespace trimmed.
fn hint_key(line: &str) -> String {
    let mut out = String::new();
    let mut in_space = false;
    for c in line.trim_matches(is_js_space).chars() {
        if is_js_space(c) {
            if !in_space {
                out.push(' ');
                in_space = true;
            }
        } else {
            out.push(plain(c));
            in_space = false;
        }
    }
    out
}

/// Whether a voting key carries at least one Unicode letter (`\p{L}`) or number (`\p{N}`), so
/// blank and punctuation/bracket-only lines cast no vote.
fn is_distinct(key: &str) -> bool {
    key.chars().any(|c| c.is_alphabetic() || c.is_numeric())
}

/// Truncate `line` to at most `max_units` UTF-16 code units, appending `"…"` when cut and dropping
/// any character whose surrogate pair would be split at the boundary.
fn cut_utf16(line: &str, max_units: usize) -> String {
    if line.encode_utf16().count() <= max_units {
        return line.to_owned();
    }
    let mut out = String::new();
    let mut units = 0usize;
    for c in line.chars() {
        let len = c.len_utf16();
        if units + len > max_units {
            break;
        }
        out.push(c);
        units += len;
    }
    out.push('…');
    out
}

/// Locate `new_lf` in LF-normalized `view` for [`miss_hint`]'s already-applied check, returning
/// `(first_line_1based, match_count)` by the first matching tier:
/// 1. Exact / typographic-plain substring (`plain()`).
/// 2. Trailing-whitespace-trimmed lines (Pass 3).
/// 3. Indentation-flexible lines (Pass 4).
fn already_applied_matches(view: &str, new_lf: &str) -> Option<(usize, usize)> {
    let plain_new: String = new_lf.chars().map(plain).collect();
    let plain_view: String = view.chars().map(plain).collect();
    let mut matches = plain_view.match_indices(&plain_new);
    if let Some((first_at, _)) = matches.next() {
        let count = 1 + matches.count();
        let line = 1 + plain_view[..first_at].matches('\n').count();
        return Some((line, count));
    }
    let ends_in_break = new_lf.ends_with('\n');
    let body = new_lf.strip_suffix('\n').unwrap_or(new_lf);
    let n = body.split('\n').count();
    let file = lines(view);
    let has_break = |i: usize| !ends_in_break || file[i + n - 1].end > file[i + n - 1].content;
    let pass3: Vec<usize> = trailing_hits(view, &file, new_lf)
        .into_iter()
        .filter(|&i| has_break(i))
        .collect();
    if let Some(&first) = pass3.first() {
        return Some((first + 1, pass3.len()));
    }
    let pass4: Vec<usize> = indent_flexible_hits(view, &file, new_lf)
        .into_iter()
        .filter(|&i| has_break(i))
        .collect();
    pass4.first().map(|&first| (first + 1, pass4.len()))
}

/// Helpful hint when `old` locates no place in `text`: detects when `new` (>= 20 trimmed UTF-16
/// code units) is already present in `text` (exact/plain, trailing-whitespace, or indent-flexible),
/// otherwise shows the aligned span with one line of context (at most 12 lines) when at least
/// half of distinct lines agree, or tries up to four distinct fuzzy anchors ranked by signal.
pub fn miss_hint(text: &str, old: &str, new: &str) -> Option<String> {
    let view = text.replace("\r\n", "\n");
    let new_lf = new.replace("\r\n", "\n");
    if new_lf.trim_matches(is_js_space).encode_utf16().count() >= 20
        && let Some((line, count)) = already_applied_matches(&view, &new_lf)
    {
        return Some(if count == 1 {
            format!(
                "newString is already in the file at line {line} (1 match), so this edit may already be applied."
            )
        } else {
            format!(
                "newString is already in the file ({count} matches, first at line {line}); verify whether this edit was already applied or matched another region."
            )
        });
    }
    let old_lf = old.replace("\r\n", "\n");
    let file_lines: Vec<&str> = view.split_terminator('\n').collect();
    let mut search_lines: Vec<&str> = old_lf.split_terminator('\n').collect();
    // Never strip a prefix in the matchers. Only the diagnostic, after an authorized miss,
    // compares unnumbered lines, and only when this isn't already a numbered file.
    let numbered = search_lines
        .iter()
        .any(|line| edit_hints::unnumbered(line).is_some())
        && !file_lines
            .iter()
            .any(|line| edit_hints::unnumbered(line).is_some());
    if numbered {
        for line in &mut search_lines {
            *line = edit_hints::unnumbered(line).unwrap_or(line);
        }
    }
    let hint = voted_lines(&file_lines, &search_lines)
        .or_else(|| edit_hints::nearest(&file_lines, &search_lines, text.len()));
    if numbered {
        let mut out = String::from(
            "oldString appears to include line-number prefixes (e.g. \"50: \" or \"50#ab|\"); omit prefixes when calling edit.",
        );
        if let Some(lines) = hint {
            out.push('\n');
            out.push_str(&lines);
        }
        return Some(out);
    }
    hint
}

const MAX_VOTE_FILE_LINES: usize = 20_000;
const MAX_VOTE_SEARCH_LINES: usize = 1_000;
const MAX_VOTE_PAIRINGS: usize = 100_000;
const MAX_VOTE_PREVIEW: usize = 12;

fn voted_lines(file_lines: &[&str], search_lines: &[&str]) -> Option<String> {
    if file_lines.len() > MAX_VOTE_FILE_LINES || search_lines.len() > MAX_VOTE_SEARCH_LINES {
        return None;
    }
    let file_keys: Vec<String> = file_lines.iter().map(|line| hint_key(line)).collect();
    let search_keys: Vec<String> = search_lines.iter().map(|line| hint_key(line)).collect();

    let mut where_map: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, key) in file_keys.iter().enumerate() {
        if is_distinct(key) {
            where_map.entry(key.as_str()).or_default().push(i);
        }
    }
    let wanted: Vec<usize> = search_keys
        .iter()
        .enumerate()
        .filter(|(_, key)| is_distinct(key))
        .map(|(o, _)| o)
        .collect();

    // Preserve insertion order so ties keep the start that received its first vote first.
    let mut votes: Vec<(isize, usize)> = Vec::new();
    let mut vote_index: HashMap<isize, usize> = HashMap::new();
    let mut pairings = 0usize;
    for &o in &wanted {
        if let Some(positions) = where_map.get(search_keys[o].as_str()) {
            for &i in positions {
                pairings += 1;
                if pairings > MAX_VOTE_PAIRINGS {
                    return None;
                }
                let start = (i as isize) - (o as isize);
                if let Some(&idx) = vote_index.get(&start) {
                    votes[idx].1 += 1;
                } else {
                    vote_index.insert(start, votes.len());
                    votes.push((start, 1));
                }
            }
        }
    }

    let mut best_start = 0isize;
    let mut best_count = 0usize;
    for (start, count) in votes {
        if count > best_count {
            best_start = start;
            best_count = count;
        }
    }
    if best_count == 0 || best_count * 2 < wanted.len() {
        return None;
    }

    // Keep disagreeing rows at both ends, even when the alignment starts before the file.
    let mut first = (best_start - 1).max(0) as usize;
    let mut end = (search_lines.len() + 1)
        .saturating_add_signed(best_start)
        .min(file_lines.len());
    if end - first > MAX_VOTE_PREVIEW {
        // Only voting rows anchor the cap: matching braces can precede every real hit.
        let mut hits = wanted.iter().filter_map(|&offset| {
            let row = offset.checked_add_signed(best_start)?;
            (file_keys.get(row)? == &search_keys[offset]).then_some(row)
        });
        let first_hit = hits.next()?;
        let last_hit = hits.next_back().unwrap_or(first_hit);
        // If the cap clips a hit or its neighbor, start near the first vote. Give up the
        // leading context only when the votes themselves fill the window.
        if last_hit + 1 >= first + MAX_VOTE_PREVIEW {
            let leading = usize::from(last_hit - first_hit + 1 < MAX_VOTE_PREVIEW);
            first = first_hit
                .saturating_sub(leading)
                .clamp(first, end - MAX_VOTE_PREVIEW);
        }
        end = first + MAX_VOTE_PREVIEW;
    }
    let mut out = String::from("Nearest lines:");
    for (i, line) in file_lines[first..end].iter().enumerate() {
        out.push_str(&format!("\n{}: {}", first + i + 1, cut_utf16(line, 200)));
    }
    Some(out)
}

/// A typographic quote, dash or space variant's plain form; any other character as it is.
pub fn plain(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{00A0}' | '\u{2002}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}' => ' ',
        c => c,
    }
}

/// A character `trimEnd()` strips from a line's end, a lone carriage return included.
fn trailing_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t' | '\u{000B}' | '\u{000C}' | '\r' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// The second way: both texts with typographic variants read as plain. Each variant is one character and so is its
/// plain form, so a place in the plain text maps back to the file's own bytes character by character.
fn typographic(text: &str, old: &str) -> Vec<Range<usize>> {
    // `starts[i]`: where the i-th character starts in the file and in its plain form, with the ends last.
    let mut starts: Vec<(usize, usize)> = Vec::with_capacity(text.len() + 1);
    let mut plain_text = String::with_capacity(text.len());
    for (at, c) in text.char_indices() {
        starts.push((plain_text.len(), at));
        plain_text.push(plain(c));
    }
    starts.push((plain_text.len(), text.len()));
    let plain_old: String = old.chars().map(plain).collect();
    let back = |offset: usize| {
        starts
            .binary_search_by_key(&offset, |&(plain_at, _)| plain_at)
            .map(|i| starts[i].1)
    };
    plain_text
        .match_indices(&plain_old)
        .filter_map(|(at, found)| Some(back(at).ok()?..back(at + found.len()).ok()?))
        .collect()
}

/// One line of a file: where it starts, where its content ends (before a line feed, and before the carriage
/// return of a CRLF ending) and where it ends, its line feed included.
struct Line {
    start: usize,
    content: usize,
    end: usize,
}

fn lines(text: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices('\n') {
        let content = if text[start..at].ends_with('\r') {
            at - 1
        } else {
            at
        };
        lines.push(Line {
            start,
            content,
            end: at + 1,
        });
        start = at + 1;
    }
    lines.push(Line {
        start,
        content: text.len(),
        end: text.len(),
    });
    lines
}

/// A line's key for the last way: its trailing whitespace dropped, its typographic variants read as plain.
fn key(line: &str) -> String {
    line.trim_end_matches(trailing_space)
        .chars()
        .map(plain)
        .collect()
}

/// 0-based starting row indices in `file` where `target` matches line by line with trailing whitespace ignored and
/// typographic variants read as plain. Non-overlapping, matching [`trailing`].
fn trailing_hits(text: &str, file: &[Line], target: &str) -> Vec<usize> {
    let body = target.strip_suffix('\n').unwrap_or(target);
    let wanted: Vec<String> = body
        .split('\n')
        .map(|line| key(line.strip_suffix('\r').unwrap_or(line)))
        .collect();
    let keys: Vec<String> = file
        .iter()
        .map(|line| key(&text[line.start..line.content]))
        .collect();
    runs(file.len(), wanted.len(), false, |i| {
        keys[i..i + wanted.len()] == wanted[..]
    })
}

/// The third way: `old`'s lines against each run of as many file lines, compared by [`key`]. Where `old` ends in a
/// line break the place takes the last line's line feed too; where it doesn't and that line ends in a lone carriage
/// return, the carriage return stays in the file.
fn trailing(text: &str, old: &str) -> Vec<Range<usize>> {
    let ends_in_break = old.ends_with('\n');
    let body = old.strip_suffix('\n').unwrap_or(old);
    let n = body.split('\n').count();
    let file = lines(text);
    trailing_hits(text, &file, old)
        .into_iter()
        .map(|i| place(text, &file, i, n, ends_in_break))
        .collect()
}

/// The place of the `n` lines of `file` from the `i`-th in `text`. Where `old` ends in a line break it takes the last
/// line's line feed too; where it doesn't and that line ends in a lone carriage return, the carriage return stays out.
fn place(text: &str, file: &[Line], i: usize, n: usize, ends_in_break: bool) -> Range<usize> {
    let last = &file[i + n - 1];
    let end = if ends_in_break {
        last.end
    } else if text[last.start..last.content].ends_with('\r') {
        last.content - 1
    } else {
        last.content
    };
    file[i].start..end
}

#[cfg(test)]
mod tests;
