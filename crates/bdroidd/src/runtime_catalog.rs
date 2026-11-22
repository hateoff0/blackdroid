// SPDX-License-Identifier: GPL-3.0-or-later
//! The static runtime catalog and the unprivileged bundle cache.
//!
//! `runtimes.toml` lives on a release base (https mirror or a local `file://` tree). Each
//! entry points at a directory holding `runtime.toml` and `SHA256SUMS`; the daemon fetches
//! and verifies the same tree the installer will verify again, then promotes it to
//! `~/.local/share/bdroid/cache/runtimes/<id>`. Rootd never downloads anything.

use bdroid_core::{ensure_private_dir, partial_dir, runtime_cache_dir};
use bdroid_proto::{
    ErrorKind, RpcError, RuntimeCatalog, RuntimeCatalogEntry, RuntimeCatalogParams,
    RuntimeDownloadParams, RuntimeDownloadResult, RuntimeFamily,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::download::{curl_text, download_to, hash_file};
use crate::ops::OperationContext;
use crate::server::Server;

const CATALOG_SCHEMA_VERSION: u32 = 1;
const CATALOG_INDEX_VERSION: u32 = 1;

#[derive(serde::Deserialize)]
struct CatalogFile {
    schema_version: u32,
    /// `[[runtime]]` or `[[runtimes]]`; both spellings are accepted.
    #[serde(rename = "runtimes", alias = "runtime", default)]
    runtimes: Vec<CatalogRuntime>,
}

#[derive(serde::Deserialize)]
struct CatalogRuntime {
    id: String,
    family: RuntimeFamily,
    waydroid_version: String,
    #[serde(default)]
    features: BTreeMap<String, u32>,
    tree: String,
    #[serde(default)]
    modes: Vec<String>,
    #[serde(default)]
    size: u64,
    bundle_sha256: String,
    url: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct CatalogIndex {
    schema_version: u32,
    base: String,
    source: String,
    runtimes: Vec<RuntimeCatalogEntry>,
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id != "."
        && id != ".."
        && !id.starts_with('.')
        && !id.contains('/')
        && !id.contains('\\')
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit())
}

fn catalog_index_path(cache: &Path) -> PathBuf {
    cache.join(".catalog.json")
}

fn cache_root(home: &Path) -> PathBuf {
    runtime_cache_dir(home)
}

/// The base from the last successful catalog fetch, so a later `runtime list` or
/// `runtime download` works offline without repeating `--base-url`.
fn cached_base(cache: &Path) -> Option<String> {
    let text = std::fs::read_to_string(catalog_index_path(cache)).ok()?;
    let index: CatalogIndex = serde_json::from_str(&text).ok()?;
    (index.schema_version == CATALOG_INDEX_VERSION).then_some(index.base)
}

/// Requested base wins; otherwise `BDROID_CATALOG_DIR` names a local catalog tree, and
/// otherwise the last fetched base is reused. Without any of those the caller gets a remedy
/// instead of a silent empty list.
fn catalog_base(requested: Option<String>, cache: &Path) -> Result<String, RpcError> {
    let base = match requested {
        Some(base) => base,
        None => match std::env::var("BDROID_CATALOG_DIR") {
            Ok(dir) => {
                let path = PathBuf::from(dir);
                let path = if path.is_absolute() {
                    path
                } else {
                    std::env::current_dir()
                        .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
                        .join(path)
                };
                format!("file://{}", path.display())
            }
            Err(_) => cached_base(cache).ok_or_else(|| {
                RpcError::new(ErrorKind::NotFound, "no runtime catalog is configured").with_hint(
                    "pass --base-url with a mirror, or set BDROID_CATALOG_DIR to a directory containing runtimes.toml",
                )
            })?,
        },
    };
    let base = base.trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("file://")) {
        return Err(RpcError::new(
            ErrorKind::InvalidParams,
            "catalog base must be https:// or file://",
        )
        .with_hint("pass --base-url with a mirror URL or a local file:// tree"));
    }
    Ok(base.to_owned())
}

fn entry_url(base: &str, url: &str) -> Result<String, RpcError> {
    if url.starts_with("https://") || url.starts_with("file://") {
        return Ok(url.trim_end_matches('/').to_owned());
    }
    let path = Path::new(url);
    if url.is_empty()
        || path.is_absolute()
        || path.components().any(|part| part.as_os_str() == "..")
    {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!("runtime catalog entry {url:?} escapes the catalog base"),
        ));
    }
    Ok(format!("{base}/{}", url.trim_end_matches('/')))
}

fn read_index(cache: &Path, base: &str) -> Option<RuntimeCatalog> {
    let text = std::fs::read_to_string(catalog_index_path(cache)).ok()?;
    let mut index: CatalogIndex = serde_json::from_str(&text).ok()?;
    if index.schema_version != CATALOG_INDEX_VERSION || index.base != base {
        return None;
    }
    index.runtimes.retain(|entry| valid_id(&entry.id));
    for entry in &mut index.runtimes {
        entry.cached = cache.join(&entry.id).join("runtime.toml").is_file();
    }
    Some(RuntimeCatalog {
        source: index.source,
        from_cache: true,
        runtimes: index.runtimes,
    })
}

fn write_index(cache: &Path, base: &str, source: &str, runtimes: &[RuntimeCatalogEntry]) {
    let index = CatalogIndex {
        schema_version: CATALOG_INDEX_VERSION,
        base: base.to_owned(),
        source: source.to_owned(),
        runtimes: runtimes.to_vec(),
    };
    let Ok(text) = serde_json::to_vec(&index) else {
        return;
    };
    let path = catalog_index_path(cache);
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(&tmp, &path);
    }
}

fn parse_catalog(base: &str, text: &str) -> Result<RuntimeCatalog, RpcError> {
    let file: CatalogFile = toml::from_str(text).map_err(|e| {
        RpcError::new(
            ErrorKind::Precondition,
            format!("invalid runtimes.toml: {e}"),
        )
    })?;
    if file.schema_version != CATALOG_SCHEMA_VERSION {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "unsupported runtimes.toml schema {}; expected {CATALOG_SCHEMA_VERSION}",
                file.schema_version
            ),
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut runtimes = Vec::new();
    for entry in file.runtimes {
        if !valid_id(&entry.id) {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("invalid runtime id {:?} in the catalog", entry.id),
            ));
        }
        if !seen.insert(entry.id.clone()) {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("runtime {} appears twice in the catalog", entry.id),
            ));
        }
        if !valid_sha256(&entry.bundle_sha256) {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("runtime {} has no valid bundle_sha256", entry.id),
            ));
        }
        runtimes.push(RuntimeCatalogEntry {
            id: entry.id,
            family: entry.family,
            waydroid_version: entry.waydroid_version,
            features: entry.features,
            tree: entry.tree,
            modes: crate::runtime::mode_names(&entry.modes),
            size: entry.size,
            bundle_sha256: entry.bundle_sha256,
            url: entry_url(base, &entry.url)?,
            cached: false,
        });
    }
    Ok(RuntimeCatalog {
        source: base.to_owned(),
        from_cache: false,
        runtimes,
    })
}

/// Parse `SHA256SUMS` into `(hash, relative path)` pairs, rejecting anything that could
/// escape the bundle directory.
fn parse_sums(text: &str) -> Result<Vec<(String, String)>, RpcError> {
    const MAX_ENTRIES: usize = 10_000;
    let mut entries = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        if entries.len() >= MAX_ENTRIES {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                "SHA256SUMS lists too many files; refusing",
            ));
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next().unwrap_or_default();
        let relative = parts
            .next()
            .ok_or_else(|| RpcError::new(ErrorKind::Precondition, "malformed SHA256SUMS line"))?;
        if !valid_sha256(hash) {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("SHA256SUMS has an invalid hash for {relative:?}"),
            ));
        }
        let path = Path::new(relative);
        if path.is_absolute() || path.components().any(|part| part.as_os_str() == "..") {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("SHA256SUMS path {relative:?} escapes the bundle"),
            ));
        }
        entries.push((hash.to_owned(), relative.to_owned()));
    }
    Ok(entries)
}

impl Server {
    pub(crate) fn runtime_catalog(
        &self,
        params: RuntimeCatalogParams,
    ) -> Result<RuntimeCatalog, RpcError> {
        let cache = cache_root(&self.home);
        let base = catalog_base(params.base, &cache)?;
        ensure_private_dir(&cache)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        if !params.refresh
            && let Some(catalog) = read_index(&cache, &base)
        {
            return Ok(catalog);
        }
        let text = curl_text(&format!("{base}/runtimes.toml"))?;
        let mut catalog = parse_catalog(&base, &text)?;
        for entry in &mut catalog.runtimes {
            entry.cached = cache.join(&entry.id).join("runtime.toml").is_file();
        }
        write_index(&cache, &base, &catalog.source, &catalog.runtimes);
        Ok(catalog)
    }

    pub(crate) fn download_runtime(
        &self,
        params: RuntimeDownloadParams,
        context: &OperationContext,
    ) -> Result<RuntimeDownloadResult, RpcError> {
        if !valid_id(&params.id) {
            return Err(RpcError::new(
                ErrorKind::InvalidParams,
                format!("invalid runtime id {:?}", params.id),
            ));
        }
        let catalog = self.runtime_catalog(RuntimeCatalogParams {
            base: params.base,
            refresh: false,
        })?;
        let entry = catalog
            .runtimes
            .iter()
            .find(|entry| entry.id == params.id)
            .ok_or_else(|| {
                RpcError::new(
                    ErrorKind::NotFound,
                    format!("runtime {} is not in the catalog", params.id),
                )
                .with_hint("run `bdroid runtime list --refresh` and copy an id from it")
            })?;
        let cache = cache_root(&self.home);
        let target = cache.join(&entry.id);
        if target.join("runtime.toml").is_file() {
            return Ok(RuntimeDownloadResult {
                id: entry.id.clone(),
                bundle: target.display().to_string(),
            });
        }
        bdroid_core::ensure_disk_space(&cache, entry.size, &format!("runtime {}", entry.id))
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        let partial = partial_dir(&cache).join(&entry.id);
        std::fs::create_dir_all(&partial)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;

        let result = (|| {
            let manifest_text = curl_text(&format!("{}/runtime.toml", entry.url))?;
            let manifest: bdroid_core::RuntimeManifest = toml::from_str(&manifest_text)
                .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
            if manifest.schema_version != bdroid_core::RUNTIME_SCHEMA_VERSION {
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    "runtime.toml has an unsupported schema",
                ));
            }
            if manifest.id != entry.id {
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    format!(
                        "runtime.toml describes {} but the catalog entry is {}",
                        manifest.id, entry.id
                    ),
                ));
            }
            if manifest.bundle_sha256 != entry.bundle_sha256 {
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    format!(
                        "runtime {} hash differs from the catalog; refresh the catalog",
                        entry.id
                    ),
                ));
            }
            let sums_text = curl_text(&format!("{}/SHA256SUMS", entry.url))?;
            let sums_path = partial.join("SHA256SUMS");
            std::fs::write(&sums_path, &sums_text)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            let actual = hash_file(&sums_path)?;
            if actual != entry.bundle_sha256 {
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    format!(
                        "bundle hash mismatch: expected {}, got {actual}",
                        entry.bundle_sha256
                    ),
                )
                .with_hint("the release may have changed; refresh the catalog"));
            }
            for (expected, relative) in parse_sums(&sums_text)? {
                let path = partial.join(&relative);
                if let Some(parent) = path.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
                }
                download_to(
                    &format!("{}/{relative}", entry.url),
                    &path,
                    0,
                    context.cancel_flag(),
                    &mut |done, _| context.progress(&relative, done, 0),
                )?;
                let actual = hash_file(&path)?;
                if actual != expected {
                    return Err(RpcError::new(
                        ErrorKind::Precondition,
                        format!("hash mismatch for {relative}: expected {expected}, got {actual}"),
                    )
                    .with_hint("the download may be corrupt; re-run `bdroid runtime download`"));
                }
            }
            std::fs::write(partial.join("runtime.toml"), &manifest_text)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            if target.exists() {
                std::fs::remove_dir_all(&target)
                    .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            }
            std::fs::rename(&partial, &target)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            Ok(())
        })();
        if let Err(error) = &result
            && error.data.kind != ErrorKind::Cancelled
        {
            let _ = std::fs::remove_dir_all(&partial);
        }
        result?;
        Ok(RuntimeDownloadResult {
            id: entry.id.clone(),
            bundle: target.display().to_string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CatalogFile, RuntimeCatalogParams, cached_base, parse_catalog, parse_sums, write_index,
    };
    use std::path::Path;

    fn sha256(bytes: &[u8]) -> String {
        use sha2::Digest;
        format!("{:x}", sha2::Sha256::digest(bytes))
    }

    fn write_bundle(root: &Path, id: &str) -> String {
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("waydroid")).unwrap();
        let payload = b"print('ok')\n";
        std::fs::write(dir.join("waydroid/waydroid.py"), payload).unwrap();
        let sums = format!("{}  waydroid/waydroid.py\n", sha256(payload));
        std::fs::write(dir.join("SHA256SUMS"), &sums).unwrap();
        let bundle = sha256(sums.as_bytes());
        std::fs::write(
            dir.join("runtime.toml"),
            format!(
                r#"schema_version = 2
id = "{id}"
family = "mesa"
waydroid_version = "1.6.3"
base = "a33a5c0"
entry = "waydroid/waydroid.py"
python = "/usr/bin/python3"
bundle_sha256 = "{bundle}"
modes = ["M"]
[patch_set]
name = "test"
tree = "cec29ae"
features = {{ "instance-images" = 1 }}
"#
            ),
        )
        .unwrap();
        bundle
    }

    #[test]
    fn a_cached_index_remembers_the_catalog_base() {
        let dir = tempfile::tempdir().unwrap();
        write_index(dir.path(), "https://example.invalid/base", "release", &[]);
        assert_eq!(
            cached_base(dir.path()).as_deref(),
            Some("https://example.invalid/base")
        );
    }

    #[test]
    fn a_file_catalog_downloads_and_verifies_a_bundle() {
        let dir = tempfile::tempdir().unwrap();
        let catalog_dir = dir.path().join("catalog");
        std::fs::create_dir_all(&catalog_dir).unwrap();
        let bundle = write_bundle(&catalog_dir, "runtime-a");
        std::fs::write(
            catalog_dir.join("runtimes.toml"),
            format!(
                r#"schema_version = 1

[[runtimes]]
id = "runtime-a"
family = "mesa"
waydroid_version = "1.6.3"
features = {{ "instance-images" = 1 }}
tree = "cec29ae"
modes = ["M"]
size = 0
bundle_sha256 = "{bundle}"
url = "runtime-a"
"#
            ),
        )
        .unwrap();
        let server = crate::Server::with_root_home(
            dir.path().join("home"),
            dir.path().join("root"),
            dir.path().join("run/bdroidd.sock"),
            dir.path().join("run/rootd.sock"),
        )
        .with_config_path(dir.path().join("config.toml"));
        let base = format!("file://{}", catalog_dir.display());
        let catalog = server
            .runtime_catalog(RuntimeCatalogParams {
                base: Some(base.clone()),
                refresh: true,
            })
            .unwrap();
        assert_eq!(catalog.runtimes.len(), 1);
        assert_eq!(catalog.runtimes[0].id, "runtime-a");
        let downloaded = server
            .download_runtime(
                bdroid_proto::RuntimeDownloadParams {
                    id: "runtime-a".to_owned(),
                    base: Some(base),
                },
                &crate::ops::OperationContext::new(
                    server.clone(),
                    "test".to_owned(),
                    std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
                ),
            )
            .unwrap();
        assert!(Path::new(&downloaded.bundle).join("runtime.toml").is_file());
        assert!(
            Path::new(&downloaded.bundle)
                .join("waydroid/waydroid.py")
                .is_file()
        );
        let list = server.runtimes().unwrap();
        assert!(list.runtimes.iter().any(|runtime| runtime.cached));
    }

    const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn catalog(entry: &str) -> String {
        format!(
            r#"schema_version = 1

[[runtimes]]
id = "runtime-a"
family = "nvidia"
waydroid_version = "1.6.3"
features = {{ "instance-images" = 1 }}
tree = "cec29ae"
modes = ["A", "M"]
size = 42
bundle_sha256 = "{SHA_A}"
url = "{entry}"
"#
        )
    }

    #[test]
    fn a_catalog_maps_letters_to_product_modes_and_relative_urls() {
        let parsed = parse_catalog("https://example.invalid/base", &catalog("runtime-a")).unwrap();
        assert_eq!(parsed.runtimes.len(), 1);
        assert_eq!(parsed.runtimes[0].modes, vec!["nvidia-prolapse", "mesa"]);
        assert_eq!(
            parsed.runtimes[0].url,
            "https://example.invalid/base/runtime-a"
        );
        assert!(!parsed.from_cache);
    }

    #[test]
    fn a_catalog_rejects_escapes_and_bad_hashes() {
        let error = parse_catalog("https://example.invalid", &catalog("../runtime-a")).unwrap_err();
        assert!(error.message.contains("escapes"));
        let text = catalog("runtime-a").replace(SHA_A, "not-a-hash");
        let error = parse_catalog("https://example.invalid", &text).unwrap_err();
        assert!(error.message.contains("bundle_sha256"));
    }

    #[test]
    fn duplicate_ids_are_refused() {
        let text = format!(
            "{}\n[[runtimes]]\nid = \"runtime-a\"\nfamily = \"mesa\"\nwaydroid_version = \"1.6.3\"\nfeatures = {{ \"instance-images\" = 1 }}\ntree = \"t\"\nbundle_sha256 = \"{SHA_B}\"\nurl = \"b\"\n",
            catalog("runtime-a")
        );
        let error = parse_catalog("https://example.invalid", &text).unwrap_err();
        assert!(error.message.contains("twice"));
    }

    #[test]
    fn sums_reject_traversal_and_accept_regular_files() {
        let text = format!("{SHA_A}  waydroid/waydroid.py\n{SHA_B}  tools/x\n");
        let entries = parse_sums(&text).unwrap();
        assert_eq!(entries.len(), 2);
        let text = format!("{SHA_A}  ../etc/passwd\n");
        assert!(parse_sums(&text).unwrap_err().message.contains("escapes"));
    }

    #[test]
    fn catalog_schema_is_required() {
        let text = catalog("runtime-a").replace("schema_version = 1", "schema_version = 2");
        assert!(
            parse_catalog("https://example.invalid", &text)
                .unwrap_err()
                .message
                .contains("unsupported")
        );
        // The shape parses, even with an empty runtimes key.
        let empty: CatalogFile = toml::from_str("schema_version = 1\nruntimes = []\n").unwrap();
        assert!(empty.runtimes.is_empty());
    }
}
