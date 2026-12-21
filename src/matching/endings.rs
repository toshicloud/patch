//! Preserve mixed line endings across replacements.

use std::ops::Range;

use similar::{DiffOp, TextDiff};

/// The dominant line ending in `text`, or `fallback` when CRLF and LF counts tie (or there are none).
pub fn dominant_ending<'a>(text: &str, fallback: &'a str) -> &'a str {
    let crlf_count = text.matches("\r\n").count();
    let lf_count = text.matches('\n').count().saturating_sub(crlf_count);
    if crlf_count > lf_count {
        "\r\n"
    } else if lf_count > crlf_count {
        "\n"
    } else {
        fallback
    }
}

/// Split `text` into `(content_without_ending, original_ending)` pairs for LCS ending preservation.
fn split_with_endings(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices('\n') {
        if text[start..at].ends_with('\r') {
            out.push((&text[start..at - 1], "\r\n"));
        } else {
            out.push((&text[start..at], "\n"));
        }
        start = at + 1;
    }
    if start < text.len() || out.is_empty() {
        out.push((&text[start..], ""));
    }
    out
}

/// Apply per-line CRLF/LF preservation to `new` (normalized to LF) against the original matched
/// slice `matched_orig`, using LCS (`similar::TextDiff::from_slices`) so unchanged and replaced
/// lines retain their own original endings in mixed CRLF/LF files.
pub fn preserve_line_endings(matched_orig: &str, new: &str, file_fallback: &str) -> String {
    let new_lf = new.replace("\r\n", "\n");
    if !new_lf.contains('\n') {
        return new_lf;
    }
    let fallback = dominant_ending(matched_orig, file_fallback);
    let old_lines = split_with_endings(matched_orig);
    let new_lines = split_with_endings(&new_lf);
    let old_contents: Vec<&str> = old_lines.iter().map(|&(c, _)| c).collect();
    let new_contents: Vec<&str> = new_lines.iter().map(|&(c, _)| c).collect();

    let diff = TextDiff::from_slices(&old_contents, &new_contents);
    let mut out = String::with_capacity(new_lf.len() + new_lines.len());
    for op in diff.ops() {
        match *op {
            DiffOp::Equal {
                old_index,
                new_index,
                len,
            } => {
                for k in 0..len {
                    let (content, new_end) = new_lines[new_index + k];
                    out.push_str(content);
                    if !new_end.is_empty() {
                        let orig_end = old_lines[old_index + k].1;
                        out.push_str(if orig_end.is_empty() {
                            fallback
                        } else {
                            orig_end
                        });
                    }
                }
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                for k in 0..new_len {
                    let (content, new_end) = new_lines[new_index + k];
                    out.push_str(content);
                    if !new_end.is_empty() {
                        let paired = old_lines[old_index + k.min(old_len.saturating_sub(1))].1;
                        out.push_str(if paired.is_empty() { fallback } else { paired });
                    }
                }
            }
            DiffOp::Insert {
                old_index,
                new_index,
                new_len,
            } => {
                let local = old_lines
                    .get(old_index)
                    .map(|&(_, e)| e)
                    .filter(|e| !e.is_empty())
                    .or_else(|| {
                        old_index
                            .checked_sub(1)
                            .and_then(|p| old_lines.get(p))
                            .map(|&(_, e)| e)
                            .filter(|e| !e.is_empty())
                    })
                    .unwrap_or(fallback);
                for k in 0..new_len {
                    let (content, new_end) = new_lines[new_index + k];
                    out.push_str(content);
                    if !new_end.is_empty() {
                        out.push_str(local);
                    }
                }
            }
            DiffOp::Delete { .. } => {}
        }
    }
    out
}

/// Replace each span in `places` in `text` with `new`, preserving per-line CRLF/LF endings for
/// each matched span independently.
pub fn replace_preserving_endings(text: &str, places: &[Range<usize>], new: &str) -> String {
    let file_fallback = dominant_ending(text, "\n");
    let mut out = String::with_capacity(text.len() + new.len() * places.len());
    let mut at = 0;
    for place in places {
        out.push_str(&text[at..place.start]);
        let replacement = preserve_line_endings(&text[place.start..place.end], new, file_fallback);
        out.push_str(&replacement);
        at = place.end;
    }
    out.push_str(&text[at..]);
    out
}
