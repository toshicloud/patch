import { readFileSync } from "node:fs";

import { describe, expect, it } from "vitest";

import {
  HIGH_DELETION_THRESHOLD,
  analyzeFileDiff,
  classifyFileTier,
  detectFileStatus,
  detectReviewBadges,
  detectRiskBadges,
  isAutoFoldedPath,
  parseAndOrderUnifiedDiff,
  type FileDiffItem,
  type ReviewBadge,
  type ReviewSeverity,
} from "../src/index.js";

interface ClassifyCase {
  readonly path: string;
  readonly expected: string;
}

interface AutoFoldedCase {
  readonly path: string;
  readonly expected: boolean;
}

interface FileStatusCase {
  readonly diff: string;
  readonly expected: string;
}

interface BadgeCase {
  readonly path: string;
  readonly patch: string;
  readonly expected: readonly ReviewBadge[];
}

interface AnalyzeCase {
  readonly id: string;
  readonly path: string;
  readonly patch: string;
  readonly expected: FileDiffItem;
}

interface ParseAndOrderCase {
  readonly idPrefix: string;
  readonly patch: string;
  readonly expected: readonly FileDiffItem[];
}

interface GoldenFixture {
  readonly classify: readonly ClassifyCase[];
  readonly autoFolded: readonly AutoFoldedCase[];
  readonly fileStatus: readonly FileStatusCase[];
  readonly badges: readonly BadgeCase[];
  readonly analyze: readonly AnalyzeCase[];
  readonly parseAndOrder: readonly ParseAndOrderCase[];
}

const fixture = JSON.parse(
  readFileSync(new URL("../../testdata/diff_review_cases.json", import.meta.url), "utf8"),
) as GoldenFixture;

describe("shared golden parity fixtures", () => {
  it("classifyFileTier matches the shared cases", () => {
    for (const testCase of fixture.classify) {
      expect(classifyFileTier(testCase.path)).toBe(testCase.expected);
    }
  });

  it("isAutoFoldedPath matches the shared cases", () => {
    for (const testCase of fixture.autoFolded) {
      expect(isAutoFoldedPath(testCase.path)).toBe(testCase.expected);
    }
  });

  it("detectFileStatus matches the shared cases", () => {
    for (const testCase of fixture.fileStatus) {
      expect(detectFileStatus(testCase.diff)).toBe(testCase.expected);
    }
  });

  it("detectReviewBadges matches the shared cases", () => {
    for (const testCase of fixture.badges) {
      expect(detectReviewBadges(testCase.path, testCase.patch)).toEqual(testCase.expected);
    }
  });

  it("analyzeFileDiff matches the shared cases", () => {
    for (const testCase of fixture.analyze) {
      expect(analyzeFileDiff(testCase.id, testCase.path, testCase.patch)).toEqual(
        testCase.expected,
      );
    }
  });

  it("parseAndOrderUnifiedDiff matches the shared cases", () => {
    for (const testCase of fixture.parseAndOrder) {
      expect(parseAndOrderUnifiedDiff(testCase.patch, testCase.idPrefix)).toEqual(
        testCase.expected,
      );
    }
  });

  it("exports threshold, severity type, and count-based risk badges", () => {
    expect(HIGH_DELETION_THRESHOLD).toBe(30);
    const severity: ReviewSeverity = "warn";
    expect(severity).toBe("warn");

    const removedLines = [
      "@@ -1,30 +0,0 @@",
      ...Array.from({ length: 30 }, (_, index) => `-const old${index} = ${index};`),
    ].join("\n");
    const defaultPathBadges = detectRiskBadges(removedLines, 0, 30);
    expect(defaultPathBadges.map((badge) => badge.kind)).toEqual(["high-deletion"]);
    expect(defaultPathBadges[0]?.detail).toBe("Removed 30 lines vs 0 added in patch");

    const namedBadges = detectRiskBadges(removedLines, 0, 30, "src/cleanup.ts");
    expect(namedBadges.map((badge) => badge.kind)).toEqual(["high-deletion"]);
    expect(detectRiskBadges("+if (ready) {", 1, 0).map((badge) => badge.kind)).toEqual([
      "modified-conditionals",
    ]);
  });
});
