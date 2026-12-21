//! A V4A patch is an envelope of file operations, `*** Begin Patch` to `*** End Patch`, each starting at a header:
//! `*** Add File: <path>` (every following line a `+` line), `*** Delete File: <path>` or `*** Update File: <path>`,
//! which a `*** Move to: <path>` line may follow and whose chunks each start at a `@@` line.
//! A standard unified-diff header (`@@ -L[,N] +L[,N] @@`, optionally with a trailing section heading)
//! also starts a chunk and is not treated as a literal anchor.
//!
//! An update's chunk is its context and `-` lines replaced by its context and `+` lines, found once, in order,
//! after the chunk before it. Text after `@@` names a line the chunk comes after. Lines are matched as written,
//! then with trailing whitespace ignored, then with both ends' whitespace ignored, then with typographic quotes and
//! dashes read as plain ones. A chunk with no line to remove or keep is added at the end.

use crate::hashline::Line;
use crate::matching::{miss_hint, plain};

/// Opening marker for a patch envelope.
pub const BEGIN: &str = "*** Begin Patch";
/// Closing marker for a patch envelope.
pub const END: &str = "*** End Patch";
const MOVE: &str = "*** Move to:";
const END_OF_FILE: &str = "*** End of File";

/// The operation named by a file header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Create a file from added lines.
    Add,
    /// Remove an existing file.
    Delete,
    /// Apply hunks and optionally move the file.
    Update,
}

/// One file operation as the envelope writes it.
#[derive(Debug)]
pub struct Op {
    /// Action to perform.
    pub kind: Kind,
    /// Path from the file header, before caller resolution.
    pub path: String,
    /// Optional move destination for an update.
    pub dest: Option<String>,
    /// Lines following the headers, including any hunk markers and prefixes.
    pub body: Vec<String>,
}

/// Parse a patch envelope into operations in source order.
pub fn parse(text: &str) -> Result<Vec<Op>, String> {
    if text.contains('\0') {
        return Err("patch text must not contain NUL bytes".to_owned());
    }
    let lines: Vec<&str> = text.trim().lines().collect();
    if lines.len() < 2 || lines[0].trim() != BEGIN || lines[lines.len() - 1].trim() != END {
        return Err(format!("patch needs {BEGIN} and {END}"));
    }
    let mut ops: Vec<Op> = Vec::new();
    for line in &lines[1..lines.len() - 1] {
        if let Some((kind, path)) = header(line.trim()) {
            if path.is_empty() {
                return Err(format!("a file header names no path: {line}"));
            }
            ops.push(Op {
                kind,
                path: path.to_owned(),
                dest: None,
                body: Vec::new(),
            });
            continue;
        }
        let Some(op) = ops.last_mut() else {
            return Err("patch text before its first file header".to_owned());
        };
        if let Some(dest) = line
            .strip_prefix(MOVE)
            .filter(|_| op.kind == Kind::Update && op.body.is_empty())
        {
            let dest = dest.trim();
            if dest.is_empty() {
                return Err(format!(
                    "Move destination for '{}' must not be empty",
                    op.path
                ));
            }
            op.dest = Some(dest.to_owned());
        } else if op.kind == Kind::Update || line.trim_end() != END_OF_FILE {
            // An indented marker is a context line.
            op.body.push((*line).to_owned());
        }
    }
    if ops.is_empty() {
        return Err("patch holds no file operation".to_owned());
    }
    Ok(ops)
}

fn header(line: &str) -> Option<(Kind, &str)> {
    let rest = line.strip_prefix("*** ")?;
    let (kind, rest) = if let Some(rest) = rest.strip_prefix("Add File:") {
        (Kind::Add, rest)
    } else if let Some(rest) = rest.strip_prefix("Delete File:") {
        (Kind::Delete, rest)
    } else {
        (Kind::Update, rest.strip_prefix("Update File:")?)
    };
    Some((kind, rest.trim()))
}

/// True for a standard unified-diff hunk header after the leading `@@`:
/// `-L[,N] +L[,N] @@` with an optional trailing section heading. Such a header is not a literal
/// anchor: the chunk is located from its own context and `-` lines.
pub fn is_unified_hunk_header(after_at: &str) -> bool {
    fn parse_range(s: &str) -> Option<&str> {
        let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 {
            return None;
        }
        let rest = &s[digits..];
        match rest.strip_prefix(',') {
            Some(after_comma) => {
                let count = after_comma
                    .bytes()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                (count > 0).then(|| &after_comma[count..])
            }
            None => Some(rest),
        }
    }
    let s = after_at.trim();
    let Some(rest) = s.strip_prefix('-') else {
        return false;
    };
    let Some(rest) = parse_range(rest) else {
        return false;
    };
    if !rest.as_bytes().first().is_some_and(u8::is_ascii_whitespace) {
        return false;
    }
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let Some(rest) = rest.strip_prefix('+') else {
        return false;
    };
    let Some(rest) = parse_range(rest) else {
        return false;
    };
    let rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
    let Some(rest) = rest.strip_prefix("@@") else {
        return false;
    };
    rest.is_empty() || rest.as_bytes().first().is_some_and(u8::is_ascii_whitespace)
}

/// One chunk: the line it comes after, if it names one, and its lines.
struct Chunk<'a> {
    anchor: Option<&'a str>,
    lines: Vec<&'a str>,
    eof: bool,
}

/// `text` with an update's chunks applied, or why one doesn't apply.
pub fn hunks(text: &str, body: &[String], path: &str) -> Result<String, String> {
    let mut old = Line::split(text);
    let mut chunks: Vec<Chunk<'_>> = Vec::new();
    for line in body {
        if let Some(anchor) = line.strip_prefix("@@") {
            let anchor = anchor.trim();
            let anchor = (!anchor.is_empty() && !is_unified_hunk_header(anchor)).then_some(anchor);
            chunks.push(Chunk {
                anchor,
                lines: Vec::new(),
                eof: false,
            });
            continue;
        }
        if line.trim_end() == END_OF_FILE {
            let Some(chunk) = chunks.last_mut() else {
                return Err(format!("missing chunk before {END_OF_FILE} in {path}"));
            };
            chunk.eof = true;
            continue;
        }
        if !matches!(line.chars().next(), None | Some(' ' | '-' | '+')) {
            return Err(format!(
                "patch line is not context, - or +: {line:?} in {path}"
            ));
        }
        match chunks.last_mut() {
            Some(chunk) => chunk.lines.push(line),
            None => chunks.push(Chunk {
                anchor: None,
                lines: vec![line],
                eof: false,
            }),
        }
    }
    if chunks.is_empty() {
        return Err(format!("Update file hunk for path '{path}' is empty"));
    }
    let mut pos = 0;
    for chunk in &chunks {
        if chunk.lines.is_empty() {
            return Err(format!(
                "Update hunk for '{path}' does not contain any lines"
            ));
        }
        let mut header = None;
        if let Some(anchor) = chunk.anchor {
            let headers = positions(&old, &[anchor], pos);
            let Some(&first) = headers.first() else {
                return Err(miss(
                    &old,
                    format!("patch context {anchor:?} was not found in {path}"),
                    anchor,
                    "",
                ));
            };
            header = (headers.len() == 1).then_some(anchor);
            pos = first + 1;
        }
        let side = |keep: char| -> Vec<&str> {
            chunk
                .lines
                .iter()
                .filter(|l| l.is_empty() || l.starts_with(' ') || l.starts_with(keep))
                .map(|l| l.get(1..).unwrap_or(""))
                .collect()
        };
        let before = side('-');
        pos = if before.is_empty() {
            old.len()
        } else {
            // A unique literal header directly adjoining the hunk is itself context.
            // A repeated header only moves the cursor; the hunk must still be unique.
            let from = if chunk.eof {
                pos.max(old.len().saturating_sub(before.len()))
            } else {
                pos
            };
            let hits = positions(&old, &before, from);
            match hits.as_slice() {
                [] => {
                    return Err(miss(
                        &old,
                        format!("patch chunk does not match {path}"),
                        &before.join("\n"),
                        &side('+').join("\n"),
                    ));
                }
                [at] => *at,
                [at, ..] if header.is_some() && *at == pos => *at,
                _ => {
                    let numbers = hits
                        .iter()
                        .take(12)
                        .map(|i| (i + 1).to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let more = if hits.len() > 12 { ", …" } else { "" };
                    let lines: Vec<_> = old.iter().map(|l| l.text).collect();
                    let detail = crate::matching::edit_hints::ambiguous_line_previews(
                        &lines,
                        &hits,
                        before.len(),
                    );
                    return Err(format!(
                        "patch chunk matched {} times in {path} at lines {numbers}{more}; add more surrounding context or an @@ header\n{detail}",
                        hits.len()
                    ));
                }
            }
        };
        // Splice each run of changes, leaving context (even a relaxed match) byte-identical.
        let mut lines = chunk.lines.iter().copied().peekable();
        while let Some(&line) = lines.peek() {
            if line.is_empty() || line.starts_with(' ') {
                lines.next();
                pos += 1;
                continue;
            }
            let mut remove = 0;
            let mut insert = Vec::new();
            while let Some(change) = lines.next_if(|l| l.starts_with(['+', '-'])) {
                if let Some(added) = change.strip_prefix('+') {
                    insert.push(added);
                } else {
                    remove += 1;
                }
            }
            Line::splice(&mut old, pos..pos + remove, &insert);
            pos += insert.len();
        }
    }
    Ok(Line::render(&old, text.ends_with('\n') || text.is_empty()))
}

fn miss(lines: &[Line<'_>], mut error: String, want: &str, replacement: &str) -> String {
    if let Some(hint) = miss_hint(&Line::render(lines, false), want, replacement) {
        error.push('\n');
        error.push_str(&hint);
    }
    error
}

/// All positions in the strongest matching tier, including overlapping occurrences.
fn positions(lines: &[Line<'_>], want: &[&str], from: usize) -> Vec<usize> {
    let ways: [fn(&str, &str) -> bool; 4] = [
        |a, b| a == b,
        |a, b| a.trim_end() == b.trim_end(),
        |a, b| a.trim() == b.trim(),
        |a, b| a.trim().chars().map(plain).eq(b.trim().chars().map(plain)),
    ];
    for matches in ways {
        let hits: Vec<_> = lines
            .windows(want.len())
            .enumerate()
            .skip(from)
            .filter(|(_, span)| span.iter().zip(want).all(|(have, w)| matches(have.text, w)))
            .map(|(i, _)| i)
            .collect();
        if !hits.is_empty() {
            return hits;
        }
    }
    Vec::new()
}

#[cfg(test)]
mod location_tests {
    use super::*;

    fn apply(text: &str, patch: &str) -> Result<String, String> {
        let envelope = format!("{BEGIN}\n*** Update File: f\n{patch}\n{END}");
        hunks(text, &parse(&envelope).unwrap()[0].body, "f")
    }

    #[test]
    fn ambiguous_hunks_require_context_or_an_eof_marker() {
        let text = "old\nheading\nold\n";
        let err = apply(text, "-old\n+new").unwrap_err();
        assert!(err.contains("matched 2 times in f at lines 1, 3"), "{err}");
        assert!(
            apply("old  \nold \n", "-old\n+new")
                .unwrap_err()
                .contains("matched 2 times")
        );
        assert!(
            apply("h\nold\nh\nold\n", "@@ h\n-old\n+new")
                .unwrap_err()
                .contains("matched 2 times")
        );
        assert_eq!(apply("old  \nold\n", "-old\n+new").unwrap(), "old  \nnew\n");
        assert_eq!(
            apply(text, " heading\n-old\n+new").unwrap(),
            "old\nheading\nnew\n"
        );
        assert_eq!(
            apply(text, "-old\n+new\n*** End of File").unwrap(),
            "old\nheading\nnew\n"
        );
        assert!(apply("old\nother\n", "-old\n+new\n*** End of File").is_err());
    }

    #[test]
    fn mixed_endings_and_relaxed_context_remain_verbatim() {
        let text = "first  \nold\r\nnext\nlast";
        assert_eq!(
            apply(text, " first\n-old\n+new\n+more\n next").unwrap(),
            "first  \nnew\r\nmore\r\nnext\nlast"
        );
    }

    #[test]
    fn missed_context_quotes_the_actual_nearby_lines() {
        let err = apply(
            "unique heading\nactual\nunique footer\n",
            " unique heading\n-wrong\n+new\n unique footer",
        )
        .unwrap_err();
        assert!(
            err.contains("Nearest lines:") && err.contains("2: actual"),
            "{err}"
        );
        let err = apply(
            "unique   heading\nactual\n",
            "@@ unique heading\n-actual\n+new",
        )
        .unwrap_err();
        assert!(err.contains("1: unique   heading"), "{err}");
    }
}
