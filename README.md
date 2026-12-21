# toshi-patch

Apply text edits and preview multi-file patches in memory. You supply file
snapshots, decide which paths are allowed, and commit the resulting changes.
The crate performs no filesystem I/O and enforces `#![forbid(unsafe_code)]`.

## Modules

- `hashline` tags numbered lines and checks those tags before applying edits.
  Tags are process-local and short; they do not replace file version checks.
- `matching` locates text, handles typographic and whitespace differences,
  and preserves mixed LF and CRLF line endings during replacement.
- `v4a` parses `*** Begin Patch` envelopes and applies update hunks.
- `virtual_fs` checks adds, updates, moves, and deletes against a read-only
  `PatchSource`. Later operations see the results of earlier ones.
- `unified` detects unified diffs by inspecting the first 64 lines.

## Usage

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

## License

Dual-licensed under either of:

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT License ([LICENSE-MIT](LICENSE-MIT))

at your option (`Apache-2.0 OR MIT`).
