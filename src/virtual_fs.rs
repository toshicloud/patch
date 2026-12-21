//! Read-only patch preflight. The source supplies snapshots; only the overlay is mutated.

use std::collections::BTreeMap;

use crate::v4a::{Kind, Op, hunks};

/// Maximum size in bytes of an individual source file.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 32 * 1024 * 1024;

/// Metadata used to reject directories and oversized files before reading.
pub struct SourceStat {
    /// Whether the path names a directory.
    pub dir: bool,
    /// Reported file length in bytes.
    pub size: u64,
}

/// A snapshot returned by [`PatchSource::read`].
pub struct SourceFile {
    /// File contents, checked for UTF-8 validity and NUL bytes on load.
    pub bytes: Vec<u8>,
    /// Caller-supplied version identifier passed through to [`Change::before`].
    pub digest: String,
}

/// Read-only access to the caller's files. A missing path has no stat.
pub trait PatchSource {
    /// Failure reported by the underlying source.
    type Error;

    /// Return metadata or `None` if the path does not exist.
    fn stat(&self, path: &str) -> Result<Option<SourceStat>, Self::Error>;
    /// Read a file and its version identifier from the same snapshot.
    fn read(&self, path: &str) -> Result<SourceFile, Self::Error>;
}

/// Keep source failures distinct from refused edits. Missing files can be
/// annotated with suggestions by the caller, within its own access policy.
#[derive(Debug)]
pub enum PatchError<E> {
    /// The source could not provide metadata or content.
    Source(E),
    /// The path resolver or overlay rejected the operation.
    Refused(String),
    /// A delete or update named a file that does not exist.
    Missing { path: String, message: String },
}

/// One file's net change after VirtualFs preflight: its preflight snapshot `(text, digest)` and
/// final target content; `None` means no file.
pub struct Change {
    /// Resolved path.
    pub path: String,
    /// Original text and digest, or `None` for a new file.
    pub before: Option<(String, String)>,
    /// Final text, or `None` for a deleted file.
    pub after: Option<String>,
}

/// Check a source file against the 16 MiB file and 32 MiB aggregate limits.
/// `total_bytes` excludes this file.
pub fn check_size(path: &str, size: u64, total_bytes: u64) -> Result<(), String> {
    if size > MAX_FILE_BYTES {
        return Err(format!(
            "{path}: exceeds {MAX_FILE_BYTES} byte limit ({size} bytes)"
        ));
    }
    if total_bytes.saturating_add(size) > MAX_TOTAL_BYTES {
        return Err(format!(
            "{path}: patch exceeds {MAX_TOTAL_BYTES} byte preflight limit"
        ));
    }
    Ok(())
}

/// What `path` holds now on disk, as text, with its content digest; `None` when nothing is there.
fn current<S: PatchSource>(
    source: &S,
    path: &str,
    total_bytes: &mut u64,
) -> Result<Option<(String, String)>, PatchError<S::Error>> {
    match source.stat(path).map_err(PatchError::Source)? {
        None => Ok(None),
        Some(stat) if stat.dir => Err(PatchError::Refused(format!("{path}: a folder, not a file"))),
        Some(stat) => {
            check_size(path, stat.size, *total_bytes).map_err(PatchError::Refused)?;
            let contents = source.read(path).map_err(PatchError::Source)?;
            let len = contents.bytes.len() as u64;
            check_size(path, len, *total_bytes).map_err(PatchError::Refused)?;
            if contents.bytes.contains(&0) {
                return Err(PatchError::Refused(format!(
                    "{path}: contains NUL bytes, which patch can't change"
                )));
            }
            match String::from_utf8(contents.bytes) {
                Ok(text) => {
                    *total_bytes = total_bytes.saturating_add(len);
                    Ok(Some((text, contents.digest)))
                }
                Err(_) => Err(PatchError::Refused(format!(
                    "{path}: not UTF-8 text, which patch can't change"
                ))),
            }
        }
    }
}

/// One path's state inside the in-memory `VirtualFs` overlay.
pub struct VirtualEntry {
    /// Original on-disk `(text, digest)` loaded once on first access.
    original: Option<(String, String)>,
    /// Current virtual content after preceding operations in this patch.
    current: Option<String>,
    /// Whether this path was explicitly deleted by an earlier op in this patch.
    deleted_in_patch: bool,
}

impl VirtualEntry {
    /// Original text and digest, or `None` if absent from the source.
    pub fn original(&self) -> Option<(&str, &str)> {
        self.original
            .as_ref()
            .map(|(text, digest)| (text.as_str(), digest.as_str()))
    }
}

/// In-memory overlay that applies operations in order without writing to the source.
/// Discard the overlay if any operation fails.
pub struct VirtualFs<S: PatchSource> {
    source: S,
    entries: BTreeMap<String, VirtualEntry>,
    order: Vec<String>,
    /// Case-folded path -> first canonical path seen (prevents APFS/Windows collisions).
    case_folded: BTreeMap<String, String>,
    total_bytes: u64,
}

impl<S: PatchSource> VirtualFs<S> {
    /// Start with an empty overlay and load snapshots on demand.
    pub fn new(source: S) -> Self {
        Self {
            source,
            entries: BTreeMap::new(),
            order: Vec::new(),
            case_folded: BTreeMap::new(),
            total_bytes: 0,
        }
    }

    /// Replace the virtual text of an already loaded path. Unloaded paths are ignored.
    pub fn set_current(&mut self, path: &str, content: String) {
        if let Some(entry) = self.entries.get_mut(path) {
            entry.current = Some(content);
            entry.deleted_in_patch = false;
        }
    }

    /// Load a resolved path once, rejecting NULs and ASCII case collisions.
    pub fn ensure_loaded(&mut self, path: &str) -> Result<&mut VirtualEntry, PatchError<S::Error>> {
        if path.contains('\0') {
            return Err(PatchError::Refused(format!(
                "{path}: path must not contain NUL bytes"
            )));
        }
        let folded = path.to_ascii_lowercase();
        if let Some(existing) = self.case_folded.get(&folded) {
            if existing != path {
                return Err(PatchError::Refused(format!(
                    "{path}: case-folded path collision with {existing}"
                )));
            }
        } else {
            self.case_folded.insert(folded, path.to_owned());
        }

        if !self.entries.contains_key(path) {
            let original = current(&self.source, path, &mut self.total_bytes)?;
            let cur = original.as_ref().map(|(text, _)| text.clone());
            self.order.push(path.to_owned());
            self.entries.insert(
                path.to_owned(),
                VirtualEntry {
                    original,
                    current: cur,
                    deleted_in_patch: false,
                },
            );
        }
        Ok(self.entries.get_mut(path).expect("inserted above"))
    }

    /// Apply one operation. The resolver must validate each source and destination
    /// path and return its canonical name in the caller's namespace.
    pub fn apply_op(
        &mut self,
        op: &Op,
        resolve: impl Fn(&str) -> Result<String, String>,
    ) -> Result<(), PatchError<S::Error>> {
        let path = resolve(&op.path).map_err(PatchError::Refused)?;
        match op.kind {
            Kind::Add => {
                if op.body.iter().any(|line| !line.starts_with('+')) {
                    return Err(PatchError::Refused(format!(
                        "every line of an added file is a + line: {path}"
                    )));
                }
                let content: String = op
                    .body
                    .iter()
                    .map(|line| format!("{}\n", &line[1..]))
                    .collect();
                if content.contains('\0') {
                    return Err(PatchError::Refused(format!(
                        "{path}: added content must not contain NUL bytes"
                    )));
                }
                let entry = self.ensure_loaded(&path)?;
                if entry.current.is_some() {
                    return Err(PatchError::Refused(format!(
                        "{path}: file already exists (duplicate add)"
                    )));
                }
                entry.current = Some(content);
                entry.deleted_in_patch = false;
            }
            Kind::Delete => {
                let entry = self.ensure_loaded(&path)?;
                if entry.current.is_none() {
                    if entry.deleted_in_patch {
                        return Err(PatchError::Refused(format!(
                            "{path}: already deleted (the patch names it twice)"
                        )));
                    }
                    return Err(PatchError::Missing {
                        message: format!("{path}: no such file to delete"),
                        path,
                    });
                }
                entry.current = None;
                entry.deleted_in_patch = true;
            }
            Kind::Update => {
                let text = {
                    let entry = self.ensure_loaded(&path)?;
                    match &entry.current {
                        Some(text) => text.clone(),
                        None => {
                            return Err(PatchError::Missing {
                                message: format!("{path}: no such file to update"),
                                path,
                            });
                        }
                    }
                };
                let after = hunks(&text, &op.body, &path).map_err(PatchError::Refused)?;
                if after.contains('\0') {
                    return Err(PatchError::Refused(format!(
                        "{path}: updated content must not contain NUL bytes"
                    )));
                }
                match op
                    .dest
                    .as_deref()
                    .map(resolve)
                    .transpose()
                    .map_err(PatchError::Refused)?
                {
                    Some(dest) if dest != path => {
                        self.ensure_loaded(&dest)?;
                        if let Some(src_entry) = self.entries.get_mut(&path) {
                            src_entry.current = None;
                            src_entry.deleted_in_patch = true;
                        }
                        if let Some(dst_entry) = self.entries.get_mut(&dest) {
                            dst_entry.current = Some(after);
                            dst_entry.deleted_in_patch = false;
                        }
                    }
                    _ => {
                        if after == text {
                            return Err(PatchError::Refused(format!(
                                "{path}: update produced no change"
                            )));
                        }
                        if let Some(entry) = self.entries.get_mut(&path) {
                            entry.current = Some(after);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Return snapshots in first-access order, skipping paths absent both
    /// before and after the patch.
    pub fn into_changes(mut self) -> Vec<Change> {
        let mut changes = Vec::new();
        for path in self.order {
            if let Some(entry) = self.entries.remove(&path) {
                // Skip temporary intermediate paths that neither existed before nor exist after
                // (e.g. a temp path used in an A <-> B swap).
                if entry.original.is_none() && entry.current.is_none() {
                    continue;
                }
                changes.push(Change {
                    path,
                    before: entry.original,
                    after: entry.current,
                });
            }
        }
        changes
    }
}
