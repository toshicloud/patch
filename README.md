# toshi-patch

Apply text edits and preview multi-file patches in memory. You supply file
snapshots, decide which paths are allowed, and commit the resulting changes.
The crate performs no filesystem I/O and enforces `#![forbid(unsafe_code)]`.

The same semantic diff-review classifier is published for Rust and TypeScript.

## Modules

- `hashline` tags numbered lines and checks those tags before applying edits.
  Tags are process-local and short; they do not replace file version checks.
- `matching` locates text, handles typographic and whitespace differences,
  and preserves mixed LF and CRLF line endings during replacement.
- `v4a` parses `*** Begin Patch` envelopes and applies update hunks.
- `virtual_fs` checks adds, updates, moves, and deletes against a read-only
  `PatchSource`. Later operations see the results of earlier ones.
- `unified` detects unified diffs by inspecting the first 64 lines.
- `review` classifies file tiers, detects added/deleted/renamed/modified status,
  flags cognitive-forcing risks, splits multi-file unified diffs, and orders
  reviews semantically.

## Rust usage

```toml
[dependencies]
toshi-patch = "0.1.0"
```

This source exposes one file. The resolver accepts only that path, and the
overlay returns the original snapshot and the proposed text without writing it.

```rust
use toshi_patch::v4a;
use toshi_patch::virtual_fs::{PatchSource, SourceFile, SourceStat, VirtualFs};

struct Notes;
const TEXT: &str = "Draft\n";

impl PatchSource for Notes {
    type Error = &'static str;

    fn stat(&self, path: &str) -> Result<Option<SourceStat>, Self::Error> {
        Ok((path == "notes.txt").then_some(SourceStat {
            dir: false,
            size: TEXT.len() as u64,
        }))
    }

    fn read(&self, path: &str) -> Result<SourceFile, Self::Error> {
        if path != "notes.txt" {
            return Err("unknown file");
        }
        Ok(SourceFile {
            bytes: TEXT.as_bytes().to_vec(),
            digest: "revision-1".into(),
        })
    }
}

let patch = "*** Begin Patch
*** Update File: notes.txt
@@
-Draft
+Ready
*** End Patch";

let mut overlay = VirtualFs::new(Notes);
for op in v4a::parse(patch).unwrap() {
    overlay.apply_op(&op, |path| match path {
        "notes.txt" => Ok(path.to_owned()),
        _ => Err("unexpected path".into()),
    }).unwrap();
}

let changes = overlay.into_changes();
assert_eq!(changes.len(), 1);
assert_eq!(changes[0].before.as_ref().unwrap().1, "revision-1");
assert_eq!(changes[0].after.as_deref(), Some("Ready\n"));
```

If an operation fails, discard the overlay. Before writing, check that each
source still matches its original digest and that new paths are still absent.

### Rust diff review

`analyze_diff` classifies one file; `parse_and_order_unified_diff` splits and
orders a multi-file diff. Badges are emitted in a stable order: modified
conditionals, deleted tests, high deletion, large patch. A patch over 200 changed
lines gets the `large-patch` badge.

```rust
use toshi_patch::review::{
    FileStatus, ReviewBadgeKind, ReviewTier, analyze_diff, detect_file_status,
    is_auto_folded_path, parse_and_order_unified_diff,
};

let diff = "diff --git a/tests/store.test.ts b/tests/store.test.ts
--- a/tests/store.test.ts
+++ b/tests/store.test.ts
@@ -1 +1 @@
-expect(total).toBe(3);
+expect(total).toBe(4);
diff --git a/proto/ui.proto b/proto/ui.proto
--- a/proto/ui.proto
+++ b/proto/ui.proto
@@ -1 +1 @@
-message Old {}
+message UiPanel {}";

let reviews = parse_and_order_unified_diff(diff, "review");
assert_eq!(reviews.len(), 2);
assert_eq!(reviews[0].path, "proto/ui.proto");
assert_eq!(reviews[0].tier, ReviewTier::Contracts);
assert_eq!(reviews[1].path, "tests/store.test.ts");
assert_eq!(reviews[1].tier, ReviewTier::Tests);
assert!(reviews[1]
    .badges
    .iter()
    .any(|badge| badge.kind == ReviewBadgeKind::DeletedTests));

let item = analyze_diff("1", "Cargo.toml", "@@ -1 +1 @@\n-a\n+b");
assert_eq!(item.tier, ReviewTier::Docs);
assert!(is_auto_folded_path("Cargo.lock"));
assert_eq!(
    detect_file_status("--- a/old.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n"),
    FileStatus::Deleted,
);
```

## TypeScript usage

```sh
npm install github:toshicloud/patch
```

The built ES modules and type declarations are committed in `dist/`, so
installing with `--ignore-scripts` works. There are no runtime dependencies.

```ts
import {
  analyzeFileDiff,
  detectFileStatus,
  isAutoFoldedPath,
  parseAndOrderUnifiedDiff,
} from "@toshicloud/patch";

const diff = [
  "diff --git a/tests/a.test.ts b/tests/a.test.ts",
  "--- a/tests/a.test.ts",
  "+++ b/tests/a.test.ts",
  "@@ -1 +1 @@",
  "-expect(total).toBe(3);",
  "+expect(total).toBe(4);",
].join("\n");

const reviews = parseAndOrderUnifiedDiff(diff, "review");
if (reviews[0]?.tier === "tests") {
  // Review contract changes first.
}

const item = analyzeFileDiff("1", "Cargo.toml", "@@ -1 +1 @@\n-a\n+b");
if (item.badges.some((badge) => badge.kind === "deleted-tests")) {
  // Deleted tests or assertions need a closer look.
}

isAutoFoldedPath("Cargo.lock"); // true
detectFileStatus("--- a/old.rs\n+++ /dev/null\n@@ -1 +0,0 @@\n-x\n"); // "deleted"
```

## License

Dual-licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option (`Apache-2.0 OR MIT`).