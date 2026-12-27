//! Semantic diff review ordering, risk badges, file status and unified-diff splitting.
//!
//! The classifier is shared between the Rust and TypeScript targets: both load
//! `testdata/diff_review_cases.json` and must produce the same results.

use serde::Serialize;

/// Patch changed-line threshold after which a large-patch badge is emitted.
pub const LARGE_PATCH_THRESHOLD: usize = 200;

/// Removed-line threshold for a high-deletion badge.
pub const HIGH_DELETION_THRESHOLD: usize = 30;

/// Semantic review tier; lower ranks are reviewed first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewTier {
    /// Contracts, schemas, protos and type definitions.
    Contracts,
    /// Core implementation.
    Core,
    /// UI components and styling.
    Ui,
    /// Tests and fixtures.
    Tests,
    /// Docs and configuration text.
    Docs,
}

/// Backwards-compatible name for [`ReviewTier`].
pub type FileTier = ReviewTier;

/// Kind of cognitive-forcing review badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewBadgeKind {
    /// A changed line touches branching logic or boolean conditions.
    ModifiedConditionals,
    /// A test file was deleted or test/assertion lines were removed.
    DeletedTests,
    /// Many more lines were removed than added.
    HighDeletion,
    /// More than [`LARGE_PATCH_THRESHOLD`] lines changed.
    LargePatch,
}

/// Visual urgency of a review badge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ReviewSeverity {
    /// Needs attention during review.
    Warning,
    /// High-risk pattern.
    Danger,
}

/// A cognitive-forcing flag shown beside a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReviewBadge {
    /// Stable badge identifier.
    pub kind: ReviewBadgeKind,
    /// Short human-readable label.
    pub label: String,
    /// Detail string naming the affected path and counts.
    pub detail: String,
    /// Visual urgency.
    pub severity: ReviewSeverity,
}

impl ReviewBadge {
    /// True when this is the deleted-tests badge.
    #[must_use]
    pub const fn is_deleted_tests(&self) -> bool {
        matches!(self.kind, ReviewBadgeKind::DeletedTests)
    }
}

/// How a file changed, detected from unified-diff headers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileStatus {
    /// The file was created.
    Added,
    /// The file existed before and after.
    Modified,
    /// The file was removed.
    Deleted,
    /// The file was moved or renamed.
    Renamed,
}

/// Review classification for one file's diff.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffFileReview {
    /// Caller-provided identifier.
    pub id: String,
    /// File path.
    pub path: String,
    /// Unified diff for this file.
    pub patch: String,
    /// Count of added lines.
    pub added_lines: usize,
    /// Count of removed lines.
    pub removed_lines: usize,
    /// Semantic review tier.
    pub tier: ReviewTier,
    /// Badges in canonical order: modified conditionals, deleted tests, high deletion, large patch.
    pub badges: Vec<ReviewBadge>,
}

/// Classify `path` into its [`ReviewTier`].
///
/// Check order: contracts, tests, docs, UI, then core.
#[must_use]
pub fn classify_file(path: &str) -> ReviewTier {
    let lower = path.to_ascii_lowercase();
    if lower.contains("/contracts/")
        || lower.starts_with("contracts/")
        || [".proto", ".schema.json", ".wit", ".d.ts"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
        || is_contract_basename(&lower)
    {
        return ReviewTier::Contracts;
    }
    if lower.contains("/test/")
        || lower.contains("/tests/")
        || lower.contains("/fixtures/")
        || lower.starts_with("test/")
        || lower.starts_with("tests/")
        || is_test_basename(&lower)
        || lower.ends_with("_test.rs")
        || lower.ends_with("_test.go")
    {
        return ReviewTier::Tests;
    }
    if [".md", ".txt", ".toml", ".yml", ".yaml", ".json"]
        .iter()
        .any(|suffix| lower.ends_with(suffix))
    {
        return ReviewTier::Docs;
    }
    if lower.contains("/ui/")
        || lower.contains("/components/")
        || [".tsx", ".jsx", ".css", ".html"]
            .iter()
            .any(|suffix| lower.ends_with(suffix))
    {
        return ReviewTier::Ui;
    }
    ReviewTier::Core
}

/// Alias for [`classify_file`] preserving the historical name.
#[must_use]
pub fn classify_file_tier(path: &str) -> ReviewTier {
    classify_file(path)
}

fn is_contract_basename(lower: &str) -> bool {
    let name = lower.rsplit('/').next().unwrap_or(lower);
    let Some((base, ext)) = name.rsplit_once('.') else {
        return false;
    };
    matches!(
        base,
        "type" | "types" | "schema" | "interface" | "api" | "proto"
    ) && !ext.is_empty()
        && ext.bytes().all(|b| b.is_ascii_lowercase())
}

fn is_test_basename(lower: &str) -> bool {
    let name = lower.rsplit('/').next().unwrap_or(lower);
    let Some((rest, ext)) = name.rsplit_once('.') else {
        return false;
    };
    !ext.is_empty()
        && ext.bytes().all(|b| b.is_ascii_lowercase())
        && (rest.ends_with(".test") || rest.ends_with(".spec"))
}

/// Lockfiles, minified bundles and generated `gen/` files start collapsed in the review.
#[must_use]
pub fn is_auto_folded_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);
    matches!(
        name,
        "cargo.lock" | "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "bun.lock"
    ) || name.ends_with(".min.js")
        || lower.contains("/gen/")
        || lower.starts_with("gen/")
}

/// Status of the file a unified diff describes.
///
/// Git file headers and `/dev/null` sides are inspected before the first hunk.
/// A `---`/`+++` header pair with differing paths is also treated as a rename.
#[must_use]
pub fn detect_file_status(diff: &str) -> FileStatus {
    let mut minus_raw: Option<String> = None;
    let mut plus_raw: Option<String> = None;
    for line in split_patch_lines(diff) {
        if line.starts_with("@@") {
            break;
        }
        if line.starts_with("new file mode") || line.trim_end() == "--- /dev/null" {
            return FileStatus::Added;
        }
        if line.starts_with("deleted file mode") || line.trim_end() == "+++ /dev/null" {
            return FileStatus::Deleted;
        }
        if line.starts_with("rename from ") || line.starts_with("rename to ") {
            return FileStatus::Renamed;
        }
        if line.starts_with("--- ") {
            minus_raw = Some(unquote_git_path(header_raw(line)));
        } else if line.starts_with("+++ ") {
            plus_raw = Some(unquote_git_path(header_raw(line)));
        }
    }
    if let (Some(before), Some(after)) = (&minus_raw, &plus_raw) {
        let same = before == after
            || before
                .strip_prefix("a/")
                .zip(after.strip_prefix("b/"))
                .is_some_and(|(old, new)| old == new);
        if !same {
            return FileStatus::Renamed;
        }
    }
    FileStatus::Modified
}

/// Count added and removed lines in a unified diff, ignoring `---`/`+++` headers.
fn count_patch_lines(patch: &str) -> (usize, usize) {
    let mut added = 0usize;
    let mut removed = 0usize;
    for line in split_patch_lines(patch) {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        if line.starts_with('+') {
            added += 1;
        } else if line.starts_with('-') {
            removed += 1;
        }
    }
    (added, removed)
}

/// Risk badges for one file's diff.
///
/// Badges are returned in canonical order: modified conditionals, deleted tests,
/// high deletion, large patch.
#[must_use]
pub fn detect_review_badges(path: &str, patch: &str) -> Vec<ReviewBadge> {
    let (added, removed) = count_patch_lines(patch);
    detect_badges_with_counts(path, patch, added, removed)
}

/// Risk badges using explicit added and removed line counts.
#[must_use]
pub fn detect_risk_badges(
    path: &str,
    diff: &str,
    additions: usize,
    deletions: usize,
) -> Vec<ReviewBadge> {
    detect_badges_with_counts(path, diff, additions, deletions)
}

fn detect_badges_with_counts(
    path: &str,
    patch: &str,
    added: usize,
    removed: usize,
) -> Vec<ReviewBadge> {
    let mut conditional_changes = 0usize;
    let mut deleted_assertions = 0usize;
    for line in split_patch_lines(patch) {
        if line.starts_with("+++") || line.starts_with("---") {
            continue;
        }
        if let Some(body) = line.strip_prefix('+') {
            if is_conditional_line(body) {
                conditional_changes += 1;
            }
        } else if let Some(body) = line.strip_prefix('-') {
            if is_conditional_line(body) {
                conditional_changes += 1;
            }
            if is_test_or_assertion_line(body) {
                deleted_assertions += 1;
            }
        }
    }

    let mut badges = Vec::new();
    if conditional_changes > 0 {
        badges.push(ReviewBadge {
            kind: ReviewBadgeKind::ModifiedConditionals,
            label: "Modified conditionals".to_owned(),
            detail: format!("{conditional_changes} branch or guard line(s) changed in {path}"),
            severity: ReviewSeverity::Warning,
        });
    }

    let deleted_test_file = classify_file(path) == ReviewTier::Tests
        && detect_file_status(patch) == FileStatus::Deleted;
    if deleted_assertions > 0 || deleted_test_file {
        let (label, detail) = if deleted_assertions > 0 {
            (
                "Deleted tests/assertions".to_owned(),
                format!("{deleted_assertions} removed test or assertion line(s) in {path}"),
            )
        } else {
            (
                "Deleted test file".to_owned(),
                format!("Deleted test file {path}; verify coverage is preserved"),
            )
        };
        badges.push(ReviewBadge {
            kind: ReviewBadgeKind::DeletedTests,
            label,
            detail,
            severity: ReviewSeverity::Danger,
        });
    }

    if removed >= HIGH_DELETION_THRESHOLD && removed > added.saturating_mul(2) {
        badges.push(ReviewBadge {
            kind: ReviewBadgeKind::HighDeletion,
            label: format!("High deletion (-{removed}/+{added})"),
            detail: format!("Removed {removed} lines vs {added} added in {path}"),
            severity: ReviewSeverity::Warning,
        });
    }

    let total_changed = added.saturating_add(removed);
    if total_changed > LARGE_PATCH_THRESHOLD {
        let threshold = LARGE_PATCH_THRESHOLD;
        badges.push(ReviewBadge {
            kind: ReviewBadgeKind::LargePatch,
            label: format!(">{threshold} lines ({total_changed})"),
            detail: format!("Large patch (+{added}/-{removed}) — review carefully by hunk"),
            severity: ReviewSeverity::Danger,
        });
    }
    badges
}

/// Analyze one file diff into its tier, line counts and badges.
#[must_use]
pub fn analyze_diff(id: &str, path: &str, patch: &str) -> DiffFileReview {
    let (added, removed) = count_patch_lines(patch);
    DiffFileReview {
        id: id.to_owned(),
        path: path.to_owned(),
        patch: patch.to_owned(),
        added_lines: added,
        removed_lines: removed,
        tier: classify_file(path),
        badges: detect_badges_with_counts(path, patch, added, removed),
    }
}

/// Sort file diffs semantically: contracts → core → UI → tests → docs.
///
/// Ties break lexicographically by path.
#[must_use]
pub fn order_diffs_semantically(items: &[DiffFileReview]) -> Vec<DiffFileReview> {
    let mut ordered = items.to_vec();
    ordered.sort_by(|a, b| a.tier.cmp(&b.tier).then_with(|| a.path.cmp(&b.path)));
    ordered
}

/// Alias for [`order_diffs_semantically`] preserving the historical name.
#[must_use]
pub fn order_file_diffs_semantically(items: &[DiffFileReview]) -> Vec<DiffFileReview> {
    order_diffs_semantically(items)
}

struct DiffChunk<'a> {
    path: String,
    lines: Vec<&'a str>,
    has_file_header: bool,
}

fn parse_header_path(line: &str, minus: bool) -> Option<String> {
    let decoded = unquote_git_path(header_raw(line));
    if decoded.is_empty() || decoded == "/dev/null" {
        return None;
    }
    let prefix = if minus { "a/" } else { "b/" };
    let path = decoded.strip_prefix(prefix).unwrap_or(&decoded);
    (!path.is_empty()).then(|| path.to_owned())
}

fn header_raw(line: &str) -> &str {
    let rest = line.get(4..).unwrap_or("");
    let rest = rest.trim_end_matches('\r');
    let rest = rest.split_once('\t').map_or(rest, |(before, _)| before);
    rest.trim()
}

/// Decode a C-quoted Git path: surrounding quotes, backslash escapes and octal bytes.
fn unquote_git_path(raw: &str) -> String {
    if raw.len() < 2 || !raw.starts_with('"') || !raw.ends_with('"') {
        return raw.to_owned();
    }
    let inner = &raw[1..raw.len() - 1];
    let bytes = inner.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte != b'\\' || i + 1 >= bytes.len() {
            out.push(byte);
            i += 1;
            continue;
        }
        let escape = bytes[i + 1];
        match escape {
            b'\\' => {
                out.push(b'\\');
                i += 2;
            }
            b'"' => {
                out.push(b'"');
                i += 2;
            }
            b't' => {
                out.push(b'\t');
                i += 2;
            }
            b'n' => {
                out.push(b'\n');
                i += 2;
            }
            b'r' => {
                out.push(b'\r');
                i += 2;
            }
            b'b' => {
                out.push(0x08);
                i += 2;
            }
            b'f' => {
                out.push(0x0c);
                i += 2;
            }
            b'v' => {
                out.push(0x0b);
                i += 2;
            }
            b'a' => {
                out.push(0x07);
                i += 2;
            }
            b'0'..=b'7' => {
                let mut value = u32::from(escape - b'0');
                let mut used = 1usize;
                while used < 3 && i + 1 + used < bytes.len() {
                    let next = bytes[i + 1 + used];
                    if !(b'0'..=b'7').contains(&next) {
                        break;
                    }
                    value = value * 8 + u32::from(next - b'0');
                    used += 1;
                }
                out.push((value & 0xff) as u8);
                i += 1 + used;
            }
            other => {
                out.push(other);
                i += 2;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_quoted_token(text: &str) -> Option<(String, usize)> {
    if !text.starts_with('"') {
        return None;
    }
    let bytes = text.as_bytes();
    let mut i = 1usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => {
                let end = i + 1;
                return Some((unquote_git_path(&text[..end]), end));
            }
            _ => i += 1,
        }
    }
    None
}

fn split_git_diff_tokens(rest: &str) -> Option<(String, String)> {
    if rest.starts_with('"') {
        let (first, end) = parse_quoted_token(rest)?;
        let after = rest.get(end..)?.strip_prefix(' ')?;
        if after.is_empty() {
            return None;
        }
        let second = if after.starts_with('"') {
            let (second, end_second) = parse_quoted_token(after)?;
            if end_second != after.len() {
                return None;
            }
            second
        } else {
            unquote_git_path(after)
        };
        return Some((first, second));
    }
    if rest.ends_with('"') {
        let bytes = rest.as_bytes();
        let mut i = 0usize;
        while i + 1 < bytes.len() {
            if bytes[i] == b' '
                && bytes[i + 1] == b'"'
                && let Some((second, end_second)) = parse_quoted_token(&rest[i + 1..])
                && i + 1 + end_second == rest.len()
            {
                let first_raw = rest[..i].trim();
                if !first_raw.is_empty() {
                    return Some((unquote_git_path(first_raw), second));
                }
            }
            i += 1;
        }
    }
    if let Some(idx) = rest.rfind(" b/") {
        let second_raw = rest[idx + 1..].trim();
        if !second_raw.is_empty() {
            let first_raw = rest[..idx].trim();
            return Some((unquote_git_path(first_raw), unquote_git_path(second_raw)));
        }
    }
    if let Some(after_a) = rest.strip_prefix("a/") {
        let bytes = after_a.as_bytes();
        let mut search_from = 1usize;
        while search_from + 3 <= bytes.len() {
            if &bytes[search_from..search_from + 3] == b" b/" {
                if search_from + 3 < bytes.len() {
                    let first = format!("a/{}", &after_a[..search_from]);
                    let second = format!("b/{}", &after_a[search_from + 3..]);
                    return Some((first, second));
                }
                break;
            }
            search_from += 1;
        }
    }
    None
}

fn parse_header_pair(minus_line: &str, plus_line: &str) -> Option<String> {
    let minus_raw = unquote_git_path(header_raw(minus_line));
    let plus_raw = unquote_git_path(header_raw(plus_line));
    let path = if minus_raw == "/dev/null" {
        plus_raw.strip_prefix("b/").unwrap_or(&plus_raw)
    } else if plus_raw == "/dev/null" {
        minus_raw.strip_prefix("a/").unwrap_or(&minus_raw)
    } else if minus_raw.starts_with("a/") && plus_raw.starts_with("b/") {
        &plus_raw[2..]
    } else if !plus_raw.is_empty() {
        &plus_raw
    } else {
        &minus_raw
    };
    if !path.is_empty() && path != "/dev/null" {
        Some(path.to_owned())
    } else {
        None
    }
}

fn parse_git_diff_path(line: &str) -> String {
    let rest_raw = line.strip_prefix("diff --git ").unwrap_or("");
    let rest_raw = rest_raw.trim_end_matches('\r');
    let rest = rest_raw
        .split_once('\t')
        .map_or(rest_raw, |(before, _)| before);
    if let Some((_, second)) = split_git_diff_tokens(rest) {
        let path = second.strip_prefix("b/").unwrap_or(&second);
        if !path.is_empty() {
            return path.to_owned();
        }
    }
    "patch".to_owned()
}

fn parse_hunk_header(line: &str) -> Option<(usize, usize)> {
    if !line.starts_with("@@ -") {
        return None;
    }
    let bytes = line.as_bytes();
    let mut i = 4usize;
    let old_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == old_start {
        return None;
    }
    let mut old_count = None;
    if i < bytes.len() && bytes[i] == b',' {
        i += 1;
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
        old_count = Some(line[start..i].parse::<usize>().ok()?);
    }
    if !(i + 2 <= bytes.len() && bytes[i] == b' ' && bytes[i + 1] == b'+') {
        return None;
    }
    i += 2;
    let new_start = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == new_start {
        return None;
    }
    let mut new_count = None;
    if i < bytes.len() && bytes[i] == b',' {
        i += 1;
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            return None;
        }
        new_count = Some(line[start..i].parse::<usize>().ok()?);
    }
    if !(i + 3 <= bytes.len() && &bytes[i..i + 3] == b" @@") {
        return None;
    }
    Some((old_count.unwrap_or(1), new_count.unwrap_or(1)))
}

/// Split a multi-file unified diff into per-file reviews ordered semantically.
///
/// Each review id is `{id_prefix}:{path}:{index}`; a patch with no recognizable
/// file headers falls back to one review with id `{id_prefix}:0` and path `patch`.
#[must_use]
pub fn parse_and_order_unified_diff(raw_patch: &str, id_prefix: &str) -> Vec<DiffFileReview> {
    if raw_patch.trim().is_empty() {
        return Vec::new();
    }
    let lines: Vec<&str> = raw_patch.split('\n').collect();
    let mut chunks: Vec<DiffChunk<'_>> = Vec::new();
    let mut current: Option<usize> = None;
    let mut old_remaining = 0usize;
    let mut new_remaining = 0usize;

    for (index, &line) in lines.iter().enumerate() {
        let next_line = lines.get(index + 1).copied();
        let in_hunk = old_remaining > 0 || new_remaining > 0;

        if line.starts_with("diff --git ") {
            old_remaining = 0;
            new_remaining = 0;
            chunks.push(DiffChunk {
                path: parse_git_diff_path(line),
                lines: vec![line],
                has_file_header: false,
            });
            current = Some(chunks.len() - 1);
            continue;
        }

        if line.starts_with("--- ")
            && next_line.is_some_and(|next| next.starts_with("+++ "))
            && !in_hunk
        {
            let header_path = parse_header_pair(line, next_line.unwrap_or_default());
            old_remaining = 0;
            new_remaining = 0;
            let starts_new_chunk = match current {
                None => true,
                Some(idx) => chunks[idx].has_file_header,
            };
            if starts_new_chunk {
                chunks.push(DiffChunk {
                    path: header_path.unwrap_or_else(|| "patch".to_owned()),
                    lines: vec![line],
                    has_file_header: true,
                });
                current = Some(chunks.len() - 1);
            } else if let Some(idx) = current {
                let chunk = &mut chunks[idx];
                chunk.has_file_header = true;
                if chunk.path == "patch"
                    && let Some(path) = header_path
                {
                    chunk.path = path;
                }
                chunk.lines.push(line);
            }
            continue;
        }

        if current.is_none() && line.starts_with("--- ") {
            chunks.push(DiffChunk {
                path: parse_header_path(line, true).unwrap_or_else(|| "patch".to_owned()),
                lines: vec![line],
                has_file_header: true,
            });
            current = Some(chunks.len() - 1);
            continue;
        }

        let Some(idx) = current else {
            continue;
        };

        if in_hunk {
            match line.as_bytes().first().copied() {
                Some(b' ') => {
                    old_remaining = old_remaining.saturating_sub(1);
                    new_remaining = new_remaining.saturating_sub(1);
                }
                Some(b'-') => {
                    old_remaining = old_remaining.saturating_sub(1);
                }
                Some(b'+') => {
                    new_remaining = new_remaining.saturating_sub(1);
                }
                _ => {}
            }
        } else if let Some((old_count, new_count)) = parse_hunk_header(line) {
            old_remaining = old_count;
            new_remaining = new_count;
        }
        chunks[idx].lines.push(line);
    }

    if chunks.is_empty() {
        return vec![analyze_diff(&format!("{id_prefix}:0"), "patch", raw_patch)];
    }

    let analyzed: Vec<DiffFileReview> = chunks
        .iter()
        .enumerate()
        .map(|(idx, chunk)| {
            let patch = chunk.lines.join("\n");
            analyze_diff(
                &format!("{id_prefix}:{}:{idx}", chunk.path),
                &chunk.path,
                &patch,
            )
        })
        .collect();
    order_diffs_semantically(&analyzed)
}

fn split_patch_lines(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_whitespace_byte(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn has_word(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    let needle = word.as_bytes();
    if needle.is_empty() || needle.len() > bytes.len() {
        return false;
    }
    let mut i = 0usize;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
            && (i + needle.len() == bytes.len() || !is_ident_byte(bytes[i + needle.len()]))
        {
            return true;
        }
        i += 1;
    }
    false
}

fn has_ternary(text: &str) -> bool {
    let bytes = text.as_bytes();
    for i in 0..bytes.len() {
        if bytes[i] != b'?' {
            continue;
        }
        let mut j = i + 1;
        while j < bytes.len() {
            match bytes[j] {
                b':' => {
                    if j > i + 1 {
                        return true;
                    }
                    break;
                }
                b'?' => break,
                _ => j += 1,
            }
        }
    }
    false
}

fn is_conditional_line(body: &str) -> bool {
    body.contains("&&")
        || body.contains("||")
        || ["if", "switch", "case", "match", "while", "unless"]
            .iter()
            .any(|word| has_word(body, word))
        || has_ternary(body)
}

const CALL_TOKENS: &[&str] = &[
    "expect",
    "assert_matches",
    "assert_eq",
    "assert_ne",
    "assert",
    "it",
    "describe",
    "test",
    "toBe",
    "toEqual",
    "toThrow",
    "should",
];

fn has_call_token(body: &str, token: &str) -> bool {
    let bytes = body.as_bytes();
    let needle = token.as_bytes();
    if needle.is_empty() || needle.len() > bytes.len() {
        return false;
    }
    let mut i = 0usize;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut k = i + needle.len();
            if token.starts_with("assert") && k < bytes.len() && bytes[k] == b'!' {
                k += 1;
            }
            while k < bytes.len() && is_whitespace_byte(bytes[k]) {
                k += 1;
            }
            if k < bytes.len() && bytes[k] == b'(' {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn has_standalone_assert(body: &str) -> bool {
    let bytes = body.as_bytes();
    let needle = b"assert";
    if bytes.len() < needle.len() {
        return false;
    }
    for i in 0..=bytes.len() - needle.len() {
        if &bytes[i..i + needle.len()] != needle {
            continue;
        }
        let boundary = i == 0 || is_whitespace_byte(bytes[i - 1]) || bytes[i - 1] == b';';
        if !boundary {
            continue;
        }
        let mut k = i + needle.len();
        if k < bytes.len() && is_whitespace_byte(bytes[k]) {
            while k < bytes.len() && is_whitespace_byte(bytes[k]) {
                k += 1;
            }
            if k < bytes.len() {
                return true;
            }
        }
    }
    false
}

fn has_prefixed_test(body: &str, prefix: &str) -> bool {
    let bytes = body.as_bytes();
    let needle = prefix.as_bytes();
    if needle.is_empty() || needle.len() > bytes.len() {
        return false;
    }
    let mut i = 0usize;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + needle.len()] == needle && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let mut k = i + needle.len();
            if k < bytes.len() && is_whitespace_byte(bytes[k]) {
                while k < bytes.len() && is_whitespace_byte(bytes[k]) {
                    k += 1;
                }
                if body[k..].starts_with("test_") {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

fn is_test_or_assertion_line(body: &str) -> bool {
    if body.contains("#[test]") || body.contains("#[tokio::test]") {
        return true;
    }
    if CALL_TOKENS.iter().any(|token| has_call_token(body, token)) {
        return true;
    }
    if has_standalone_assert(body) {
        return true;
    }
    has_prefixed_test(body, "def") || has_prefixed_test(body, "fn")
}
