/**
 * Semantic diff ordering and cognitive-forcing review badges.
 *
 * Ordering places multi-file diffs so readers see interface/contract changes
 * before core implementation, UI, tests, and docs:
 *   0: contracts / schemas / protos / types
 *   1: core / kernel / libs / state / platform
 *   2: UI / components / styles
 *   3: tests / fixtures
 *   4: documentation / misc config
 *
 * Cognitive-forcing review badges are emitted in this canonical order:
 * - `modified-conditionals`: control-flow conditions (`if`, `else if`, `switch`, `match`, ternary, boolean ops) modified
 * - `deleted-tests`: deleted test file or removed test cases/assertions (`expect`, `assert`, `assert!`, `assert_eq!`, `it(`, `test(`, `#[test]`)
 * - `high-deletion`: patch removes >= 30 lines and more than 2x as many lines as it adds
 * - `large-patch`: patch exceeds 200 changed lines (added + removed)
 *
 * The classifier is shared with the Rust target: both load
 * `testdata/diff_review_cases.json` and must produce the same results.
 */
export type DiffSemanticTier = "contracts" | "core" | "ui" | "tests" | "docs";
export type ReviewBadgeKind = "modified-conditionals" | "deleted-tests" | "high-deletion" | "large-patch";
export interface ReviewBadge {
    readonly kind: ReviewBadgeKind;
    readonly label: string;
    readonly detail: string;
    readonly severity: "warning" | "danger";
}
export interface FileDiffItem {
    readonly id: string;
    readonly path: string;
    readonly patch: string;
    readonly addedLines: number;
    readonly removedLines: number;
    readonly tier: DiffSemanticTier;
    readonly badges: readonly ReviewBadge[];
}
export type FileStatus = "added" | "modified" | "deleted" | "renamed";
export type ReviewSeverity = "info" | "warn";
export declare const LARGE_PATCH_THRESHOLD = 200;
export declare const HIGH_DELETION_THRESHOLD = 30;
export declare function classifyFileTier(filePath: string): DiffSemanticTier;
export declare function isAutoFoldedPath(filePath: string): boolean;
export declare function countPatchLines(patch: string): {
    readonly added: number;
    readonly removed: number;
};
export declare function detectFileStatus(diff: string): FileStatus;
export declare function detectReviewBadges(path: string, patch: string): readonly ReviewBadge[];
/**
 * Risk badges using explicit added and removed line counts, matching the Rust
 * `detect_risk_badges` helper. The optional path defaults to `"patch"`.
 */
export declare function detectRiskBadges(patch: string, addedLines: number, removedLines: number, path?: string): ReviewBadge[];
export declare function analyzeFileDiff(id: string, path: string, patch: string): FileDiffItem;
/**
 * Sort multi-file diffs semantically: contracts/types -> core -> ui -> tests -> docs,
 * breaking ties lexicographically by path.
 */
export declare function orderFileDiffsSemantically(items: readonly FileDiffItem[]): readonly FileDiffItem[];
/**
 * Split a multi-file unified diff string into individual `FileDiffItem` entries
 * ordered semantically with cognitive-forcing badges computed.
 */
export declare function parseAndOrderUnifiedDiff(rawPatch: string, idPrefix?: string): readonly FileDiffItem[];
