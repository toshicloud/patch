//! Content-anchored line addressing and editing.
//!
//! Each line is tagged with a process-salted hash of its number and content (`{lineno}#{tag}|{content}`).
//! Anchor-based edits verify every referenced line's tag against the current file before mutating
//! anything, rejecting stale edits when the file has changed underneath.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::ops::Range;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// 32-symbol lowercase Crockford-style base32 alphabet (no ambiguous i/l/o/u).
const ALPHABET: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

// Keep tags stable across reads and edits in one process, not across restarts.
// Ten bits are a stale-line check, not a substitute for checking file versions.
fn salt() -> u64 {
    static SALT: OnceLock<u64> = OnceLock::new();
    *SALT.get_or_init(|| RandomState::new().hash_one("hashline"))
}

fn line_hash_with_salt(salt: u64, lineno: usize, line: &str) -> [u8; 2] {
    let trimmed = line.strip_suffix('\r').unwrap_or(line);
    let bytes = salt
        .to_le_bytes()
        .into_iter()
        .chain((lineno as u64).to_le_bytes())
        .chain(trimmed.bytes());
    let h = bytes.fold(0x811c_9dc5_u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    });
    let folded = (h ^ (h >> 16)) & 0x03ff;
    [
        ALPHABET[(folded >> 5) as usize],
        ALPHABET[(folded & 31) as usize],
    ]
}

/// The first line's two base32 bytes.
pub fn line_hash(line: &str) -> [u8; 2] {
    line_hash_with_salt(salt(), 1, line)
}

/// The first line's tag.
pub fn line_tag(line: &str) -> String {
    line_tag_at(1, line)
}

/// Returns a process-local tag for a one-based line number and its text.
pub fn line_tag_at(lineno: usize, line: &str) -> String {
    let bytes = line_hash_with_salt(salt(), lineno, line);
    String::from_utf8(bytes.to_vec()).expect("ALPHABET is ASCII")
}

/// Formats one 1-based line in hashline form: `{lineno}#{tag}|{content}`.
pub fn format_line(lineno: usize, line: &str) -> String {
    format!("{lineno}#{}|{line}", line_tag_at(lineno, line))
}

/// A parsed `{lineno}#{tag}` anchor (1-based line number).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    /// One-based line number.
    pub line: usize,
    /// Two-character tag produced by [`line_tag_at`].
    pub tag: String,
}

impl Anchor {
    /// Parses `"<lineno>#<tag>"` (e.g. `"42#k7"`).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let Some((num, tag)) = raw.split_once('#') else {
            return Err(format!("invalid anchor {raw:?}: expected '<line>#<tag>'"));
        };
        let line: usize = num.parse().map_err(|_| {
            format!("invalid anchor {raw:?}: line number is not a positive integer")
        })?;
        if line == 0 {
            return Err(format!("invalid anchor {raw:?}: line numbers start at 1"));
        }
        if tag.len() != 2 || !tag.bytes().all(|b| ALPHABET.contains(&b)) {
            return Err(format!(
                "invalid anchor {raw:?}: tag must be 2 base32 characters"
            ));
        }
        Ok(Self {
            line,
            tag: tag.to_owned(),
        })
    }
}

/// One anchor-verified edit operation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AnchorOp {
    /// Replace a single anchored line (or inclusive range `anchor..=end_anchor`) with `content`.
    Replace {
        anchor: String,
        #[serde(default)]
        end_anchor: Option<String>,
        content: String,
    },
    /// Insert `content` lines immediately after `anchor`.
    InsertAfter { anchor: String, content: String },
    /// Delete a single anchored line (or inclusive range `anchor..=end_anchor`).
    Delete {
        anchor: String,
        #[serde(default)]
        end_anchor: Option<String>,
    },
}

/// Shared by anchor edits and patch hunks. Only inserted lines adopt a new ending;
/// untouched lines (including patch context) retain their original bytes.
#[derive(Clone, Copy)]
pub(super) struct Line<'a> {
    pub(super) text: &'a str,
    ending: &'static str,
}

impl<'a> Line<'a> {
    pub(super) fn split(text: &'a str) -> Vec<Self> {
        text.split_inclusive('\n')
            .map(|raw| {
                let (text, ending) = if let Some(line) = raw.strip_suffix("\r\n") {
                    (line, "\r\n")
                } else if let Some(line) = raw.strip_suffix('\n') {
                    (line, "\n")
                } else {
                    (raw, "")
                };
                Self { text, ending }
            })
            .collect()
    }

    /// Use the dominant ending in the replaced span, breaking ties by its first line.
    /// Pure insertions and an unterminated final line use the nearest existing separator.
    pub(super) fn splice(lines: &mut Vec<Self>, range: Range<usize>, replacement: &[&'a str]) {
        let span = &lines[range.clone()];
        let crlf = span.iter().filter(|l| l.ending == "\r\n").count();
        let lf = span.iter().filter(|l| l.ending == "\n").count();
        let ending = match crlf.cmp(&lf) {
            std::cmp::Ordering::Greater => "\r\n",
            std::cmp::Ordering::Less => "\n",
            std::cmp::Ordering::Equal => span
                .iter()
                .chain(lines[..range.start].iter().rev())
                .chain(&lines[range.end..])
                .map(|l| l.ending)
                .find(|s| !s.is_empty())
                .unwrap_or("\n"),
        };
        if !replacement.is_empty()
            && range.start == lines.len()
            && let Some(last) = lines.last_mut()
            && last.ending.is_empty()
        {
            last.ending = ending;
        }
        lines.splice(range, replacement.iter().map(|&text| Self { text, ending }));
    }

    pub(super) fn render(lines: &[Self], trailing_newline: bool) -> String {
        let mut out = String::new();
        for (i, line) in lines.iter().enumerate() {
            out.push_str(line.text);
            if i + 1 < lines.len() || trailing_newline {
                out.push_str(line.ending);
            }
        }
        out
    }
}

struct ResolvedOp<'a> {
    start_idx: usize,
    end_idx: usize,
    kind: ResolvedKind<'a>,
}

enum ResolvedKind<'a> {
    Replace(Vec<&'a str>),
    InsertAfter(Vec<&'a str>),
    Delete,
}

fn split_content_lines(content: &str) -> Vec<&str> {
    content.lines().collect()
}

fn verify_anchor(lines: &[Line<'_>], raw: &str) -> Result<usize, String> {
    let anchor = Anchor::parse(raw)?;
    if anchor.line > lines.len() {
        return Err(format!(
            "stale anchor {raw}: file has only {} lines",
            lines.len()
        ));
    }
    let idx = anchor.line - 1;
    let line = lines[idx].text;
    let actual = line_tag_at(anchor.line, line);
    if actual != anchor.tag {
        let mut chars = line.chars();
        let mut preview: String = chars.by_ref().take(160).collect();
        if chars.next().is_some() {
            preview.push('…');
        }
        return Err(format!(
            "stale anchor {raw}: line {} is now {}#{actual}|{preview}",
            anchor.line, anchor.line
        ));
    }
    Ok(idx)
}

/// Applies `edits` to `text` after verifying every anchor against the original lines.
///
/// Edits are sorted bottom-up so earlier line indices remain stable. Overlapping ranges are
/// rejected before any mutation occurs. Preserves CRLF vs LF and trailing newline.
pub fn apply_anchor_edits(text: &str, edits: &[AnchorOp]) -> Result<String, String> {
    if edits.is_empty() {
        return Err("anchor_edits is empty: nothing to apply".to_owned());
    }
    let mut lines = Line::split(text);

    let mut resolved = Vec::with_capacity(edits.len());
    for edit in edits {
        match edit {
            AnchorOp::Replace {
                anchor,
                end_anchor,
                content,
            } => {
                let start_idx = verify_anchor(&lines, anchor)?;
                let end_idx = match end_anchor {
                    Some(end) => {
                        let e = verify_anchor(&lines, end)?;
                        if e < start_idx {
                            return Err(format!(
                                "invalid range {anchor}..{end}: end_anchor precedes anchor"
                            ));
                        }
                        e
                    }
                    None => start_idx,
                };
                resolved.push(ResolvedOp {
                    start_idx,
                    end_idx,
                    kind: ResolvedKind::Replace(split_content_lines(content)),
                });
            }
            AnchorOp::InsertAfter { anchor, content } => {
                let idx = verify_anchor(&lines, anchor)?;
                resolved.push(ResolvedOp {
                    start_idx: idx,
                    end_idx: idx,
                    kind: ResolvedKind::InsertAfter(split_content_lines(content)),
                });
            }
            AnchorOp::Delete { anchor, end_anchor } => {
                let start_idx = verify_anchor(&lines, anchor)?;
                let end_idx = match end_anchor {
                    Some(end) => {
                        let e = verify_anchor(&lines, end)?;
                        if e < start_idx {
                            return Err(format!(
                                "invalid range {anchor}..{end}: end_anchor precedes anchor"
                            ));
                        }
                        e
                    }
                    None => start_idx,
                };
                resolved.push(ResolvedOp {
                    start_idx,
                    end_idx,
                    kind: ResolvedKind::Delete,
                });
            }
        }
    }

    // Check for overlapping ranges by sorting ascending first.
    resolved.sort_by_key(|op| (op.start_idx, op.end_idx));
    for pair in resolved.windows(2) {
        if pair[1].start_idx <= pair[0].end_idx {
            return Err(format!(
                "overlapping anchor edits at line {}",
                pair[1].start_idx + 1
            ));
        }
    }

    // Apply bottom-up so earlier indices stay valid.
    for op in resolved.into_iter().rev() {
        let range = op.start_idx..op.end_idx + 1;
        match op.kind {
            ResolvedKind::Replace(replacement) => Line::splice(&mut lines, range, &replacement),
            ResolvedKind::InsertAfter(inserted) => {
                Line::splice(&mut lines, range.end..range.end, &inserted)
            }
            ResolvedKind::Delete => Line::splice(&mut lines, range, &[]),
        }
    }

    Ok(Line::render(&lines, text.ends_with('\n')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_line_is_deterministic_and_ignores_cr() {
        let a = format_line(1, "fn main() {}");
        let b = format_line(1, "fn main() {}\r");
        assert_eq!(a, format!("1#{}|fn main() {{}}", line_tag("fn main() {}")));
        assert_eq!(line_hash("fn main() {}"), line_hash("fn main() {}\r"));
        assert!(b.starts_with("1#"));
        assert_ne!(
            line_hash_with_salt(42, 1, "alpha"),
            line_hash_with_salt(42, 1, "beta")
        );
    }

    #[test]
    fn identical_lines_are_bound_to_their_positions_and_salt() {
        let second = line_hash_with_salt(42, 2, "}");
        assert_ne!(second, line_hash_with_salt(42, 5, "}"));
        assert_ne!(second, line_hash_with_salt(43, 2, "}"));
    }

    #[test]
    fn anchored_edits_keep_mixed_endings_and_an_unterminated_last_line() {
        let src = "first\nold\r\nnext\nlast";
        let edits = [
            AnchorOp::Replace {
                anchor: format!("2#{}", line_tag_at(2, "old")),
                end_anchor: None,
                content: "new\nmore".into(),
            },
            AnchorOp::InsertAfter {
                anchor: format!("4#{}", line_tag_at(4, "last")),
                content: "tail".into(),
            },
        ];
        assert_eq!(
            apply_anchor_edits(src, &edits).unwrap(),
            "first\nnew\r\nmore\r\nnext\nlast\ntail"
        );
    }

    #[test]
    fn replace_insert_and_delete_by_anchor() {
        let src = "line one\nline two\nline three\n";
        let a1 = format!("1#{}", line_tag("line one"));
        let a2 = format!("2#{}", line_tag_at(2, "line two"));
        let a3 = format!("3#{}", line_tag_at(3, "line three"));

        let replaced = apply_anchor_edits(
            src,
            &[AnchorOp::Replace {
                anchor: a2.clone(),
                end_anchor: None,
                content: "LINE TWO".into(),
            }],
        )
        .expect("replace");
        assert_eq!(replaced, "line one\nLINE TWO\nline three\n");

        let inserted = apply_anchor_edits(
            src,
            &[AnchorOp::InsertAfter {
                anchor: a1.clone(),
                content: "inserted".into(),
            }],
        )
        .expect("insert");
        assert_eq!(inserted, "line one\ninserted\nline two\nline three\n");

        let deleted = apply_anchor_edits(
            src,
            &[AnchorOp::Delete {
                anchor: a2,
                end_anchor: Some(a3),
            }],
        )
        .expect("delete range");
        assert_eq!(deleted, "line one\n");
    }

    #[test]
    fn stale_hash_is_rejected_without_mutation() {
        let src = "alpha\nbeta\n";
        let bad_tag = if line_tag_at(2, "beta") == "00" {
            "11"
        } else {
            "00"
        };
        let err = apply_anchor_edits(
            src,
            &[AnchorOp::Replace {
                anchor: format!("2#{bad_tag}"),
                end_anchor: None,
                content: "gamma".into(),
            }],
        )
        .expect_err("stale hash must fail");
        assert!(err.contains("stale anchor"), "got: {err}");
        assert!(err.contains(&format_line(2, "beta")), "{err}");
    }

    #[test]
    fn multi_edit_applies_bottom_up_preserving_indices() {
        let src = "a\nb\nc\nd\n";
        let a1 = format!("1#{}", line_tag("a"));
        let a3 = format!("3#{}", line_tag_at(3, "c"));
        let a4 = format!("4#{}", line_tag_at(4, "d"));
        // Pass in top-down order; implementation must apply bottom-up cleanly.
        let out = apply_anchor_edits(
            src,
            &[
                AnchorOp::InsertAfter {
                    anchor: a1,
                    content: "a2\na3".into(),
                },
                AnchorOp::Replace {
                    anchor: a3,
                    end_anchor: None,
                    content: "C".into(),
                },
                AnchorOp::Delete {
                    anchor: a4,
                    end_anchor: None,
                },
            ],
        )
        .expect("multi-edit");
        assert_eq!(out, "a\na2\na3\nb\nC\n");
    }
}
