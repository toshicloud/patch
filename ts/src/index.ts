/**
 * Semantic diff review classification, risk badges, file status and multi-file ordering.
 * Strings and plain data in, no runtime dependencies.
 */
export {
  analyzeFileDiff,
  classifyFileTier,
  countPatchLines,
  detectFileStatus,
  detectReviewBadges,
  detectRiskBadges,
  HIGH_DELETION_THRESHOLD,
  isAutoFoldedPath,
  LARGE_PATCH_THRESHOLD,
  orderFileDiffsSemantically,
  parseAndOrderUnifiedDiff,
} from "./diffReview.js";
export type {
  DiffSemanticTier,
  FileDiffItem,
  FileStatus,
  ReviewBadge,
  ReviewBadgeKind,
  ReviewSeverity,
} from "./diffReview.js";
