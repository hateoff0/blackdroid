// SPDX-License-Identifier: GPL-3.0-or-later
//! Unprivileged artifact cache: list what is on disk and remove it safely.

use bdroid_core::{image_cache_dir, partial_dir, runtime_cache_dir, translator_cache_dir};
use bdroid_proto::{
    CacheCleanParams, CacheCleanResult, CacheEntry, CacheList, ErrorKind, RpcError,
};
use std::path::Path;

use crate::server::Server;

type RootFn = fn(&Path) -> std::path::PathBuf;
const KINDS: [(&str, RootFn); 3] = [
    ("image", image_cache_dir),
    ("runtime", runtime_cache_dir),
    ("translator", translator_cache_dir),
];

pub(crate) fn size_of(path: &Path) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries.flatten().map(|entry| size_of(&entry.path())).sum()
}

fn entry(kind: &str, id: impl Into<String>, path: &Path, partial: bool) -> CacheEntry {
    CacheEntry {
        kind: kind.to_owned(),
        id: id.into(),
        bytes: size_of(path),
        partial,
    }
}

/// Hidden entries are daemon bookkeeping (`.catalog.json`, `.partial`), not payloads.
fn collect_payloads(root: &Path, kind: &str, entries: &mut Vec<CacheEntry>) {
    let Ok(children) = std::fs::read_dir(root) else {
        return;
    };
    for child in children.flatten() {
        let Some(id) = child.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if id.starts_with('.') {
            continue;
        }
        let path = child.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.is_dir() {
            entries.push(entry(kind, id, &path, false));
        } else if kind == "translator" && id.ends_with(".zip") {
            entries.push(entry(kind, id, &path, true));
        }
    }
}

fn collect_partials(root: &Path, kind: &str, entries: &mut Vec<CacheEntry>) {
    let Ok(children) = std::fs::read_dir(partial_dir(root)) else {
        return;
    };
    for child in children.flatten() {
        let Some(id) = child.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        entries.push(entry(kind, id, &child.path(), true));
    }
}

/// Remove one payload if it is a plain directory (or file) directly under `root`.
fn remove_one(root: &Path, id: &str) -> (usize, u64) {
    if id.is_empty() || id == "." || id == ".." || id.contains('/') || id.starts_with('.') {
        return (0, 0);
    }
    let path = root.join(id);
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return (0, 0);
    };
    if meta.file_type().is_symlink() {
        return (0, 0);
    }
    let bytes = size_of(&path);
    let removed = if meta.is_dir() {
        std::fs::remove_dir_all(&path).is_ok()
    } else {
        std::fs::remove_file(&path).is_ok()
    };
    (usize::from(removed), bytes)
}

/// Remove one id, or every complete payload plus interrupted transfers with `all`.
fn clean_root(root: &Path, id: Option<&str>, all: bool) -> (usize, u64) {
    let mut removed = 0;
    let mut bytes = 0;
    if let Some(id) = id {
        let payload = remove_one(root, id);
        let partial = remove_one(&partial_dir(root), id);
        return (payload.0 + partial.0, payload.1 + partial.1);
    }
    if all && let Ok(children) = std::fs::read_dir(root) {
        for child in children.flatten() {
            let Some(id) = child.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if id.starts_with('.') {
                continue;
            }
            let result = remove_one(root, &id);
            removed += result.0;
            bytes += result.1;
        }
    }
    let partials = partial_dir(root);
    if let Ok(children) = std::fs::read_dir(&partials) {
        for child in children.flatten() {
            let Some(id) = child.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let result = remove_one(&partials, &id);
            removed += result.0;
            bytes += result.1;
        }
    }
    (removed, bytes)
}

impl Server {
    pub(crate) fn cache_list(&self) -> Result<CacheList, RpcError> {
        crate::translator::migrate_legacy_cache(&self.home);
        let mut entries = Vec::new();
        for (kind, root) in KINDS {
            let root = root(&self.home);
            collect_payloads(&root, kind, &mut entries);
            collect_partials(&root, kind, &mut entries);
        }
        entries.sort_by(|left, right| {
            left.kind
                .cmp(&right.kind)
                .then_with(|| left.id.cmp(&right.id))
                .then_with(|| left.partial.cmp(&right.partial))
        });
        let total_bytes = entries.iter().map(|entry| entry.bytes).sum();
        Ok(CacheList {
            entries,
            total_bytes,
        })
    }

    pub(crate) fn cache_clean(
        &self,
        params: CacheCleanParams,
    ) -> Result<CacheCleanResult, RpcError> {
        if let Some(kind) = params.kind.as_deref()
            && !KINDS.iter().any(|(name, _)| *name == kind)
        {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                format!("cache kind must be image, runtime or translator, not {kind}"),
            ));
        }
        crate::translator::migrate_legacy_cache(&self.home);
        let mut removed = 0;
        let mut bytes = 0;
        for (kind, root) in KINDS {
            if params.kind.as_deref().is_some_and(|wanted| wanted != kind) {
                continue;
            }
            let (count, size) = clean_root(&root(&self.home), params.id.as_deref(), params.all);
            removed += count;
            bytes += size;
        }
        Ok(CacheCleanResult { removed, bytes })
    }
}

#[cfg(test)]
mod tests {
    use super::{KINDS, clean_root};
    use bdroid_core::partial_dir;

    #[test]
    fn every_artifact_kind_is_cleanable() {
        let names: Vec<&str> = KINDS.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, vec!["image", "runtime", "translator"]);
    }

    #[test]
    fn clean_all_removes_payloads_archives_and_partials() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("libndk/lib")).unwrap();
        std::fs::write(root.join("libndk/lib/libndk.so"), b"x").unwrap();
        std::fs::write(root.join("libndk.zip"), b"zip").unwrap();
        std::fs::create_dir_all(partial_dir(root).join("halted")).unwrap();
        let (removed, bytes) = clean_root(root, None, true);
        assert_eq!(removed, 3);
        assert_eq!(bytes, 4);
        assert!(!root.join("libndk").exists());
        assert!(!root.join("libndk.zip").exists());
        assert!(!partial_dir(root).join("halted").exists());
    }

    #[test]
    fn clean_one_removes_the_payload_and_its_partial_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("runtime-a")).unwrap();
        std::fs::create_dir_all(partial_dir(root).join("runtime-a")).unwrap();
        std::fs::create_dir_all(root.join("runtime-b")).unwrap();
        let (removed, _) = clean_root(root, Some("runtime-a"), false);
        assert_eq!(removed, 2);
        assert!(!root.join("runtime-a").exists());
        assert!(root.join("runtime-b").exists());
    }
}
