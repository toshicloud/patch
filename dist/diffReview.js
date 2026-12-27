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
export const LARGE_PATCH_THRESHOLD = 200;
export const HIGH_DELETION_THRESHOLD = 30;
const TIER_RANK = {
    contracts: 0,
    core: 1,
    ui: 2,
    tests: 3,
    docs: 4,
};
const CALL_TOKENS = [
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
function asciiLower(value) {
    return value.replace(/[A-Z]/g, (char) => String.fromCharCode(char.charCodeAt(0) + 32));
}
function isIdentCode(code) {
    return ((code >= 48 && code <= 57) ||
        (code >= 65 && code <= 90) ||
        (code >= 97 && code <= 122) ||
        code === 95);
}
function isAsciiWhitespaceCode(code) {
    return code === 32 || code === 9 || code === 10 || code === 13 || code === 11 || code === 12;
}
function splitPatchLines(text) {
    return text.split("\n").map((line) => (line.endsWith("\r") ? line.slice(0, -1) : line));
}
function headerRaw(line) {
    let raw = line.slice(4);
    raw = raw.replace(/\r+$/, "");
    const tab = raw.indexOf("\t");
    if (tab >= 0)
        raw = raw.slice(0, tab);
    return raw.trim();
}
const GIT_PATH_ENCODER = new TextEncoder();
const GIT_PATH_DECODER = new TextDecoder();
function unquoteGitPath(raw) {
    if (raw.length < 2 || !raw.startsWith('"') || !raw.endsWith('"'))
        return raw;
    const inner = raw.slice(1, -1);
    const out = [];
    let i = 0;
    while (i < inner.length) {
        const ch = inner[i] ?? "";
        if (ch !== "\\" || i + 1 >= inner.length) {
            const codePoint = inner.codePointAt(i) ?? 0;
            const char = String.fromCodePoint(codePoint);
            for (const byte of GIT_PATH_ENCODER.encode(char))
                out.push(byte);
            i += char.length;
            continue;
        }
        const escape = inner[i + 1] ?? "";
        switch (escape) {
            case "\\":
                out.push(0x5c);
                i += 2;
                break;
            case '"':
                out.push(0x22);
                i += 2;
                break;
            case "t":
                out.push(0x09);
                i += 2;
                break;
            case "n":
                out.push(0x0a);
                i += 2;
                break;
            case "r":
                out.push(0x0d);
                i += 2;
                break;
            case "b":
                out.push(0x08);
                i += 2;
                break;
            case "f":
                out.push(0x0c);
                i += 2;
                break;
            case "v":
                out.push(0x0b);
                i += 2;
                break;
            case "a":
                out.push(0x07);
                i += 2;
                break;
            case "0":
            case "1":
            case "2":
            case "3":
            case "4":
            case "5":
            case "6":
            case "7": {
                let value = escape.charCodeAt(0) - 48;
                let used = 1;
                while (used < 3 && i + 1 + used < inner.length) {
                    const next = inner[i + 1 + used] ?? "";
                    if (next < "0" || next > "7")
                        break;
                    value = value * 8 + (next.charCodeAt(0) - 48);
                    used += 1;
                }
                out.push(value & 0xff);
                i += 1 + used;
                break;
            }
            default:
                for (const byte of GIT_PATH_ENCODER.encode(escape))
                    out.push(byte);
                i += 2;
        }
    }
    return GIT_PATH_DECODER.decode(Uint8Array.from(out));
}
function parseQuotedToken(text) {
    if (!text.startsWith('"'))
        return undefined;
    let i = 1;
    while (i < text.length) {
        const ch = text[i];
        if (ch === "\\") {
            i += 2;
            continue;
        }
        if (ch === '"') {
            const end = i + 1;
            return { value: unquoteGitPath(text.slice(0, end)), end };
        }
        i += 1;
    }
    return undefined;
}
function splitGitDiffTokens(rest) {
    if (rest.startsWith('"')) {
        const first = parseQuotedToken(rest);
        if (first === undefined)
            return undefined;
        const after = rest.slice(first.end);
        if (!after.startsWith(" "))
            return undefined;
        const secondRaw = after.slice(1);
        if (secondRaw.length === 0)
            return undefined;
        if (secondRaw.startsWith('"')) {
            const second = parseQuotedToken(secondRaw);
            if (second === undefined || second.end !== secondRaw.length)
                return undefined;
            return [first.value, second.value];
        }
        return [first.value, unquoteGitPath(secondRaw)];
    }
    if (rest.endsWith('"')) {
        for (let i = 0; i + 1 < rest.length; i += 1) {
            if (rest[i] === " " && rest[i + 1] === '"') {
                const second = parseQuotedToken(rest.slice(i + 1));
                if (second !== undefined && i + 1 + second.end === rest.length) {
                    const firstRaw = rest.slice(0, i).trim();
                    if (firstRaw.length > 0) {
                        return [unquoteGitPath(firstRaw), second.value];
                    }
                }
            }
        }
    }
    const idx = rest.lastIndexOf(" b/");
    if (idx >= 0) {
        const secondRaw = rest.slice(idx + 1).trim();
        if (secondRaw.length > 0) {
            const firstRaw = rest.slice(0, idx).trim();
            return [unquoteGitPath(firstRaw), unquoteGitPath(secondRaw)];
        }
    }
    if (rest.startsWith("a/")) {
        const afterA = rest.slice(2);
        for (let searchFrom = 1; searchFrom + 3 <= afterA.length; searchFrom += 1) {
            if (afterA.startsWith(" b/", searchFrom)) {
                if (searchFrom + 3 < afterA.length) {
                    const first = `a/${afterA.slice(0, searchFrom)}`;
                    const second = `b/${afterA.slice(searchFrom + 3)}`;
                    return [first, second];
                }
                break;
            }
        }
    }
    return undefined;
}
function isContractBasename(lower) {
    const slash = lower.lastIndexOf("/");
    const name = slash >= 0 ? lower.slice(slash + 1) : lower;
    const dot = name.lastIndexOf(".");
    if (dot < 0)
        return false;
    const base = name.slice(0, dot);
    const ext = name.slice(dot + 1);
    return ((base === "type" ||
        base === "types" ||
        base === "schema" ||
        base === "interface" ||
        base === "api" ||
        base === "proto") &&
        /^[a-z]+$/.test(ext));
}
function isTestBasename(lower) {
    const slash = lower.lastIndexOf("/");
    const name = slash >= 0 ? lower.slice(slash + 1) : lower;
    const dot = name.lastIndexOf(".");
    if (dot < 0)
        return false;
    const rest = name.slice(0, dot);
    const ext = name.slice(dot + 1);
    return /^[a-z]+$/.test(ext) && (rest.endsWith(".test") || rest.endsWith(".spec"));
}
export function classifyFileTier(filePath) {
    const lower = asciiLower(filePath);
    if (lower.includes("/contracts/") ||
        lower.startsWith("contracts/") ||
        lower.endsWith(".proto") ||
        lower.endsWith(".schema.json") ||
        lower.endsWith(".wit") ||
        lower.endsWith(".d.ts") ||
        isContractBasename(lower)) {
        return "contracts";
    }
    if (lower.includes("/test/") ||
        lower.includes("/tests/") ||
        lower.includes("/fixtures/") ||
        lower.startsWith("test/") ||
        lower.startsWith("tests/") ||
        isTestBasename(lower) ||
        lower.endsWith("_test.rs") ||
        lower.endsWith("_test.go")) {
        return "tests";
    }
    if (lower.endsWith(".md") ||
        lower.endsWith(".txt") ||
        lower.endsWith(".toml") ||
        lower.endsWith(".yml") ||
        lower.endsWith(".yaml") ||
        lower.endsWith(".json")) {
        return "docs";
    }
    if (lower.includes("/ui/") ||
        lower.includes("/components/") ||
        lower.endsWith(".tsx") ||
        lower.endsWith(".jsx") ||
        lower.endsWith(".css") ||
        lower.endsWith(".html")) {
        return "ui";
    }
    return "core";
}
export function isAutoFoldedPath(filePath) {
    const lower = asciiLower(filePath);
    const slash = lower.lastIndexOf("/");
    const name = slash >= 0 ? lower.slice(slash + 1) : lower;
    return (name === "cargo.lock" ||
        name === "package-lock.json" ||
        name === "pnpm-lock.yaml" ||
        name === "yarn.lock" ||
        name === "bun.lock" ||
        name.endsWith(".min.js") ||
        lower.includes("/gen/") ||
        lower.startsWith("gen/"));
}
export function countPatchLines(patch) {
    let added = 0;
    let removed = 0;
    for (const line of splitPatchLines(patch)) {
        if (line.startsWith("+++") || line.startsWith("---"))
            continue;
        if (line.startsWith("+"))
            added += 1;
        else if (line.startsWith("-"))
            removed += 1;
    }
    return { added, removed };
}
export function detectFileStatus(diff) {
    let minusRaw;
    let plusRaw;
    for (const line of splitPatchLines(diff)) {
        if (line.startsWith("@@"))
            break;
        const trimmed = line.trimEnd();
        if (line.startsWith("new file mode") || trimmed === "--- /dev/null")
            return "added";
        if (line.startsWith("deleted file mode") || trimmed === "+++ /dev/null")
            return "deleted";
        if (line.startsWith("rename from ") || line.startsWith("rename to "))
            return "renamed";
        if (line.startsWith("--- "))
            minusRaw = unquoteGitPath(headerRaw(line));
        else if (line.startsWith("+++ "))
            plusRaw = unquoteGitPath(headerRaw(line));
    }
    if (minusRaw !== undefined && plusRaw !== undefined) {
        const same = minusRaw === plusRaw ||
            (minusRaw.startsWith("a/") &&
                plusRaw.startsWith("b/") &&
                minusRaw.slice(2) === plusRaw.slice(2));
        if (!same)
            return "renamed";
    }
    return "modified";
}
function hasWord(text, word) {
    let index = 0;
    while (index + word.length <= text.length) {
        if (text.startsWith(word, index) &&
            (index === 0 || !isIdentCode(text.charCodeAt(index - 1))) &&
            (index + word.length === text.length || !isIdentCode(text.charCodeAt(index + word.length)))) {
            return true;
        }
        index += 1;
    }
    return false;
}
function hasTernary(text) {
    for (let i = 0; i < text.length; i += 1) {
        if (text[i] !== "?")
            continue;
        let j = i + 1;
        while (j < text.length) {
            const code = text.charCodeAt(j);
            if (code === 58) {
                if (j > i + 1)
                    return true;
                break;
            }
            if (code === 63)
                break;
            j += 1;
        }
    }
    return false;
}
function isConditionalLine(body) {
    return (body.includes("&&") ||
        body.includes("||") ||
        ["if", "switch", "case", "match", "while", "unless"].some((word) => hasWord(body, word)) ||
        hasTernary(body));
}
function hasCallToken(body, token) {
    let index = 0;
    while (index + token.length <= body.length) {
        if (body.startsWith(token, index) &&
            (index === 0 || !isIdentCode(body.charCodeAt(index - 1)))) {
            let k = index + token.length;
            if (token.startsWith("assert") && k < body.length && body[k] === "!")
                k += 1;
            while (k < body.length && isAsciiWhitespaceCode(body.charCodeAt(k)))
                k += 1;
            if (k < body.length && body[k] === "(")
                return true;
        }
        index += 1;
    }
    return false;
}
function hasStandaloneAssert(body) {
    for (let i = 0; i + 6 <= body.length; i += 1) {
        if (!body.startsWith("assert", i))
            continue;
        const boundary = i === 0 || isAsciiWhitespaceCode(body.charCodeAt(i - 1)) || body[i - 1] === ";";
        if (!boundary)
            continue;
        let k = i + 6;
        if (k < body.length && isAsciiWhitespaceCode(body.charCodeAt(k))) {
            while (k < body.length && isAsciiWhitespaceCode(body.charCodeAt(k)))
                k += 1;
            if (k < body.length)
                return true;
        }
    }
    return false;
}
function hasPrefixedTest(body, prefix) {
    let index = 0;
    while (index + prefix.length <= body.length) {
        if (body.startsWith(prefix, index) &&
            (index === 0 || !isIdentCode(body.charCodeAt(index - 1)))) {
            let k = index + prefix.length;
            if (k < body.length && isAsciiWhitespaceCode(body.charCodeAt(k))) {
                while (k < body.length && isAsciiWhitespaceCode(body.charCodeAt(k)))
                    k += 1;
                if (body.startsWith("test_", k))
                    return true;
            }
        }
        index += 1;
    }
    return false;
}
function isTestOrAssertionLine(body) {
    if (body.includes("#[test]") || body.includes("#[tokio::test]"))
        return true;
    if (CALL_TOKENS.some((token) => hasCallToken(body, token)))
        return true;
    if (hasStandaloneAssert(body))
        return true;
    return hasPrefixedTest(body, "def") || hasPrefixedTest(body, "fn");
}
export function detectReviewBadges(path, patch) {
    const { added, removed } = countPatchLines(patch);
    return detectBadgesWithCounts(path, patch, added, removed);
}
/**
 * Risk badges using explicit added and removed line counts, matching the Rust
 * `detect_risk_badges` helper. The optional path defaults to `"patch"`.
 */
export function detectRiskBadges(patch, addedLines, removedLines, path = "patch") {
    return [...detectBadgesWithCounts(path, patch, addedLines, removedLines)];
}
function detectBadgesWithCounts(path, patch, added, removed) {
    const badges = [];
    let conditionalChanges = 0;
    let deletedAssertions = 0;
    for (const line of splitPatchLines(patch)) {
        if (line.startsWith("+++") || line.startsWith("---"))
            continue;
        if (line.startsWith("+")) {
            if (isConditionalLine(line.slice(1)))
                conditionalChanges += 1;
        }
        else if (line.startsWith("-")) {
            const body = line.slice(1);
            if (isConditionalLine(body))
                conditionalChanges += 1;
            if (isTestOrAssertionLine(body))
                deletedAssertions += 1;
        }
    }
    if (conditionalChanges > 0) {
        badges.push({
            kind: "modified-conditionals",
            label: "Modified conditionals",
            detail: `${conditionalChanges} branch or guard line(s) changed in ${path}`,
            severity: "warning",
        });
    }
    const deletedTestFile = classifyFileTier(path) === "tests" && detectFileStatus(patch) === "deleted";
    if (deletedAssertions > 0 || deletedTestFile) {
        badges.push({
            kind: "deleted-tests",
            label: deletedAssertions > 0 ? "Deleted tests/assertions" : "Deleted test file",
            detail: deletedAssertions > 0
                ? `${deletedAssertions} removed test or assertion line(s) in ${path}`
                : `Deleted test file ${path}; verify coverage is preserved`,
            severity: "danger",
        });
    }
    if (removed >= HIGH_DELETION_THRESHOLD && removed > added * 2) {
        badges.push({
            kind: "high-deletion",
            label: `High deletion (-${removed}/+${added})`,
            detail: `Removed ${removed} lines vs ${added} added in ${path}`,
            severity: "warning",
        });
    }
    const totalChanged = added + removed;
    if (totalChanged > LARGE_PATCH_THRESHOLD) {
        badges.push({
            kind: "large-patch",
            label: `>${LARGE_PATCH_THRESHOLD} lines (${totalChanged})`,
            detail: `Large patch (+${added}/-${removed}) — review carefully by hunk`,
            severity: "danger",
        });
    }
    return badges;
}
export function analyzeFileDiff(id, path, patch) {
    const { added, removed } = countPatchLines(patch);
    return {
        id,
        path,
        patch,
        addedLines: added,
        removedLines: removed,
        tier: classifyFileTier(path),
        badges: detectReviewBadges(path, patch),
    };
}
/**
 * Sort multi-file diffs semantically: contracts/types -> core -> ui -> tests -> docs,
 * breaking ties lexicographically by path.
 */
export function orderFileDiffsSemantically(items) {
    return [...items].sort((a, b) => {
        const rankDiff = TIER_RANK[a.tier] - TIER_RANK[b.tier];
        if (rankDiff !== 0)
            return rankDiff;
        if (a.path < b.path)
            return -1;
        if (a.path > b.path)
            return 1;
        return 0;
    });
}
function parseHeaderPath(line, kind) {
    const raw = unquoteGitPath(headerRaw(line));
    if (raw.length === 0 || raw === "/dev/null")
        return undefined;
    const prefix = kind === "minus" ? "a/" : "b/";
    const path = raw.startsWith(prefix) ? raw.slice(prefix.length) : raw;
    return path.length > 0 ? path : undefined;
}
function parseHeaderPair(minusLine, plusLine) {
    const minusRaw = unquoteGitPath(headerRaw(minusLine));
    const plusRaw = unquoteGitPath(headerRaw(plusLine));
    let path;
    if (minusRaw === "/dev/null") {
        path = plusRaw.startsWith("b/") ? plusRaw.slice(2) : plusRaw;
    }
    else if (plusRaw === "/dev/null") {
        path = minusRaw.startsWith("a/") ? minusRaw.slice(2) : minusRaw;
    }
    else if (minusRaw.startsWith("a/") && plusRaw.startsWith("b/")) {
        path = plusRaw.slice(2);
    }
    else {
        path = plusRaw.length > 0 ? plusRaw : minusRaw;
    }
    return path.length > 0 && path !== "/dev/null" ? path : undefined;
}
function parseGitDiffPath(line) {
    let rest = line.slice("diff --git ".length);
    rest = rest.replace(/\r+$/, "");
    const tab = rest.indexOf("\t");
    if (tab >= 0)
        rest = rest.slice(0, tab);
    const tokens = splitGitDiffTokens(rest);
    if (tokens !== undefined) {
        const [, second] = tokens;
        const path = second.startsWith("b/") ? second.slice(2) : second;
        if (path.length > 0)
            return path;
    }
    return "patch";
}
/**
 * Split a multi-file unified diff string into individual `FileDiffItem` entries
 * ordered semantically with cognitive-forcing badges computed.
 */
export function parseAndOrderUnifiedDiff(rawPatch, idPrefix = "diff") {
    const trimmed = rawPatch.trim();
    if (trimmed.length === 0)
        return [];
    const chunks = [];
    let current;
    let oldRemaining = 0;
    let newRemaining = 0;
    const lines = rawPatch.split("\n");
    for (let i = 0; i < lines.length; i++) {
        const line = lines[i] ?? "";
        const nextLine = lines[i + 1];
        const inHunk = oldRemaining > 0 || newRemaining > 0;
        if (line.startsWith("diff --git ")) {
            // A hunk body line always starts with " ", "+", "-" or "\\", so this is never hunk content.
            oldRemaining = 0;
            newRemaining = 0;
            current = { path: parseGitDiffPath(line), lines: [line], hasFileHeader: false };
            chunks.push(current);
            continue;
        }
        if (line.startsWith("--- ") && nextLine?.startsWith("+++ ")) {
            if (!inHunk) {
                const headerPath = parseHeaderPair(line, nextLine);
                oldRemaining = 0;
                newRemaining = 0;
                if (current === undefined || current.hasFileHeader) {
                    current = { path: headerPath ?? "patch", lines: [line], hasFileHeader: true };
                    chunks.push(current);
                }
                else {
                    current.hasFileHeader = true;
                    if (current.path === "patch" && headerPath !== undefined)
                        current.path = headerPath;
                    current.lines.push(line);
                }
                continue;
            }
        }
        if (current === undefined && line.startsWith("--- ")) {
            current = { path: parseHeaderPath(line, "minus") ?? "patch", lines: [line], hasFileHeader: true };
            chunks.push(current);
            continue;
        }
        if (current === undefined)
            continue;
        if (inHunk) {
            const c = line.charAt(0);
            if (c === " ") {
                oldRemaining = Math.max(0, oldRemaining - 1);
                newRemaining = Math.max(0, newRemaining - 1);
            }
            else if (c === "-") {
                oldRemaining = Math.max(0, oldRemaining - 1);
            }
            else if (c === "+") {
                newRemaining = Math.max(0, newRemaining - 1);
            }
        }
        else {
            const hunk = /^@@ -\d+(?:,(\d+))? \+\d+(?:,(\d+))? @@/.exec(line);
            if (hunk !== null) {
                oldRemaining = hunk[1] === undefined ? 1 : Number.parseInt(hunk[1], 10);
                newRemaining = hunk[2] === undefined ? 1 : Number.parseInt(hunk[2], 10);
            }
        }
        current.lines.push(line);
    }
    if (chunks.length === 0) {
        return [analyzeFileDiff(`${idPrefix}:0`, "patch", rawPatch)];
    }
    const analyzed = chunks.map((chunk, idx) => analyzeFileDiff(`${idPrefix}:${chunk.path}:${idx}`, chunk.path, chunk.lines.join("\n")));
    return orderFileDiffsSemantically(analyzed);
}
