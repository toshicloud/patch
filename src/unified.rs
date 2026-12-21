//! Bounded unified-diff detection.

/// Leading lines [`is_unified_diff`] and [`looks_like_unified_diff`] read: a diff names its file and
/// first hunk at the top, so a huge output is sniffed in bounded time.
pub const DIFF_SNIFF_LINES: usize = 64;

/// True when `text` looks like a unified diff: a hunk header and a file header within its first
/// [`DIFF_SNIFF_LINES`] lines.
pub fn is_unified_diff(text: &str) -> bool {
    let mut has_hunk = false;
    let mut has_header = false;
    for line in text.lines().take(DIFF_SNIFF_LINES) {
        if line.starts_with("@@ ") {
            has_hunk = true;
        } else if line.starts_with("--- ") || line.starts_with("+++ ") {
            has_header = true;
        }
        if has_hunk && has_header {
            return true;
        }
    }
    false
}

/// A looser [`is_unified_diff`]: a hunk header alone (a hunk-only patch) or a `---`/`+++` header pair
/// within the first [`DIFF_SNIFF_LINES`] lines.
pub fn looks_like_unified_diff(text: &str) -> bool {
    let mut has_old = false;
    let mut has_new = false;
    for line in text.lines().take(DIFF_SNIFF_LINES) {
        if line.starts_with("@@ ") {
            return true;
        }
        has_old |= line.starts_with("--- ");
        has_new |= line.starts_with("+++ ");
        if has_old && has_new {
            return true;
        }
    }
    false
}
