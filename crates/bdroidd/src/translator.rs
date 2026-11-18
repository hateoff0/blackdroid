// SPDX-License-Identifier: GPL-3.0-or-later
//! ARM translator download, verification and installation.

use bdroid_core::{ensure_private_dir, instances_dir, load_instance, translator_cache_dir};
use bdroid_proto::{
    ArmTranslator, ErrorKind, RpcError, TranslatorCacheResult, TranslatorInfo,
    TranslatorInstallParams, TranslatorList, TranslatorResult,
};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::server::Server;

struct TranslatorPin {
    translator: ArmTranslator,
    url: &'static str,
    sha256: &'static str,
    bytes: u64,
    revision: &'static str,
    detect: &'static str,
    props: &'static [(&'static str, &'static str)],
    init_rc: Option<&'static str>,
}

const HOUDINI_INIT_RC: &str = r#"on early-init
    mount binfmt_misc binfmt_misc /proc/sys/fs/binfmt_misc

on property:ro.enable.native.bridge.exec=1
    exec -- /system/bin/sh -c "echo ':arm_exe:M::\\x7f\\x45\\x4c\\x46\\x01\\x01\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x02\\x00\\x28::/system/bin/houdini:P' > /proc/sys/fs/binfmt_misc/register"
    exec -- /system/bin/sh -c "echo ':arm_dyn:M::\\x7f\\x45\\x4c\\x46\\x01\\x01\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x03\\x00\\x28::/system/bin/houdini:P' >> /proc/sys/fs/binfmt_misc/register"
    exec -- /system/bin/sh -c "echo ':arm64_exe:M::\\x7f\\x45\\x4c\\x46\\x02\\x01\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x02\\x00\\xb7::/system/bin/houdini64:P' >> /proc/sys/fs/binfmt_misc/register"
    exec -- /system/bin/sh -c "echo ':arm64_dyn:M::\\x7f\\x45\\x4c\\x46\\x02\\x01\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x00\\x03\\x00\\xb7::/system/bin/houdini64:P' >> /proc/sys/fs/binfmt_misc/register"
"#;

const LIBNDK_PIN: TranslatorPin = TranslatorPin {
    translator: ArmTranslator::Libndk,
    url: "https://github.com/supremegamers/vendor_google_proprietary_ndk_translation-prebuilt/archive/68734c52556d3d7a6db34c603dd9276915c29f2f.zip",
    sha256: "a142d1586c9eafb5edf62277110f2128bc03066179a6783bcaa33ee322e1cbd0",
    bytes: 17_827_087,
    revision: "68734c5",
    detect: "lib/libndk_translation.so",
    props: &[
        (
            "ro.product.cpu.abilist",
            "x86_64,arm64-v8a,x86,armeabi-v7a,armeabi",
        ),
        ("ro.product.cpu.abilist32", "x86,armeabi-v7a,armeabi"),
        ("ro.product.cpu.abilist64", "x86_64,arm64-v8a"),
        ("ro.dalvik.vm.native.bridge", "libndk_translation.so"),
        ("ro.enable.native.bridge.exec", "1"),
        ("ro.vendor.enable.native.bridge.exec", "1"),
        ("ro.vendor.enable.native.bridge.exec64", "1"),
        ("ro.ndk_translation.version", "0.2.3"),
        ("ro.dalvik.vm.isa.arm", "x86"),
        ("ro.dalvik.vm.isa.arm64", "x86_64"),
    ],
    init_rc: None,
};

const HOUDINI_PIN: TranslatorPin = TranslatorPin {
    translator: ArmTranslator::Libhoudini,
    url: "https://github.com/supremegamers/vendor_intel_proprietary_houdini/archive/debc3dc91cf12b5c5b8a1c546a5b0b7bf7f838a8.zip",
    sha256: "7c78abbcced1f7c5c1cc794a0afb4010a2e5bb0bb18eadd6de3af2fe13e9dc25",
    bytes: 75_100_163,
    revision: "debc3dc",
    detect: "lib/libhoudini.so",
    props: &[
        (
            "ro.product.cpu.abilist",
            "x86_64,arm64-v8a,x86,armeabi-v7a,armeabi",
        ),
        ("ro.product.cpu.abilist32", "x86,armeabi-v7a,armeabi"),
        ("ro.product.cpu.abilist64", "x86_64,arm64-v8a"),
        ("ro.dalvik.vm.native.bridge", "libhoudini.so"),
        ("ro.enable.native.bridge.exec", "1"),
        ("ro.dalvik.vm.isa.arm", "x86"),
        ("ro.dalvik.vm.isa.arm64", "x86_64"),
    ],
    init_rc: Some(HOUDINI_INIT_RC),
};

const TRANSLATOR_PINS: [&TranslatorPin; 2] = [&LIBNDK_PIN, &HOUDINI_PIN];

/// A translator archive is ~18–75 MiB; anything past this cap is not a pinned payload.
const MAX_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;

/// Intel's own bridge on Intel CPUs, Google's NDK translation otherwise; a non-x86_64 host
/// runs ARM code natively and needs neither.
pub(crate) fn auto_translator() -> (ArmTranslator, String) {
    if std::env::consts::ARCH != "x86_64" {
        return (
            ArmTranslator::None,
            format!("{} host runs ARM code natively", std::env::consts::ARCH),
        );
    }
    match host_cpu_vendor() {
        Some("GenuineIntel") => (ArmTranslator::Libhoudini, "Intel CPU".to_owned()),
        Some("AuthenticAMD") => (ArmTranslator::Libndk, "AMD CPU".to_owned()),
        _ => (ArmTranslator::Libndk, "non-Intel x86_64 CPU".to_owned()),
    }
}

fn host_cpu_vendor() -> Option<&'static str> {
    let text = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    text.lines().find_map(|line| {
        let value = line.strip_prefix("vendor_id")?.split_once(':')?.1.trim();
        match value {
            "GenuineIntel" => Some("GenuineIntel"),
            "AuthenticAMD" => Some("AuthenticAMD"),
            _ => Some("unknown"),
        }
    })
}

fn pin(translator: ArmTranslator) -> Result<&'static TranslatorPin, RpcError> {
    match translator {
        ArmTranslator::Libndk => Ok(&LIBNDK_PIN),
        ArmTranslator::Libhoudini => Ok(&HOUDINI_PIN),
        ArmTranslator::None => Err(RpcError::new(
            ErrorKind::InvalidParams,
            "translator is none",
        )),
    }
}

/// Reject archive entries that would escape the extraction directory (zip slip) before
/// `unzip` runs. The pinned archives are trusted by hash, but the check is cheap and keeps
/// the extraction boundary honest.
fn check_archive_entries(archive: &Path) -> Result<(), RpcError> {
    const MAX_ENTRIES: usize = 100_000;
    const MAX_ENTRY_LEN: usize = 1024;
    let listing = Command::new("unzip")
        .args(["-Z1"])
        .arg(archive)
        .output()
        .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("cannot run unzip: {e}")))?;
    if !listing.status.success() {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "translator archive is unreadable: {}",
                String::from_utf8_lossy(&listing.stderr).trim()
            ),
        ));
    }
    let text = String::from_utf8_lossy(&listing.stdout);
    for (index, entry) in text.lines().enumerate() {
        if index >= MAX_ENTRIES || entry.len() > MAX_ENTRY_LEN {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                "translator archive has too many or too long entries; refusing",
            ));
        }
        let unsafe_path = entry.starts_with('/') || entry.split('/').any(|part| part == "..");
        if unsafe_path {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("translator archive entry {entry:?} escapes the cache; refusing"),
            ));
        }
    }
    Ok(())
}

fn flatten_prebuilts(root: &Path) -> Result<(), String> {
    let entries = std::fs::read_dir(root).map_err(|e| e.to_string())?;
    let dirs: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    for dir in dirs {
        let payload = dir.join("prebuilts");
        if !payload.is_dir() {
            continue;
        }
        for entry in std::fs::read_dir(&payload).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let dest = root.join(entry.file_name());
            if dest.exists() {
                return Err(format!("extract target {} already exists", dest.display()));
            }
            std::fs::rename(entry.path(), dest).map_err(|e| e.to_string())?;
        }
        std::fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    }
    Ok(())
}

impl Server {
    pub(crate) fn translator_apply(
        &self,
        mut params: TranslatorInstallParams,
    ) -> Result<TranslatorResult, RpcError> {
        if params.translator != ArmTranslator::None && params.source.is_none() {
            params.source = Some(
                self.ensure_translator(params.translator)?
                    .display()
                    .to_string(),
            );
        }
        params.source_home = self.home.display().to_string();
        let mut client = self.rootd()?;
        client
            .translator_apply(params)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))
    }

    pub(crate) fn ensure_translator(&self, translator: ArmTranslator) -> Result<PathBuf, RpcError> {
        migrate_legacy_cache(&self.home);
        let pin = pin(translator)?;
        let cache = cache_root(&self.home).join(pin.translator.as_str());
        if cache.join(pin.detect).is_file() {
            return Ok(cache);
        }
        if let Some(parent) = cache.parent() {
            ensure_private_dir(parent)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        }
        let _ = std::fs::remove_dir_all(&cache);
        std::fs::create_dir_all(&cache)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let archive = cache.with_extension("zip");
        let curl = Command::new("curl")
            .args([
                "-fL",
                "--connect-timeout",
                "15",
                "--max-time",
                "300",
                "--max-filesize",
                &MAX_ARCHIVE_BYTES.to_string(),
                "-o",
            ])
            .arg(&archive)
            .arg(pin.url)
            .output()
            .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("cannot run curl: {e}")))?;
        if !curl.status.success() {
            let _ = std::fs::remove_file(&archive);
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "translator download failed: {}",
                    String::from_utf8_lossy(&curl.stderr).trim()
                ),
            ));
        }
        let size = std::fs::metadata(&archive)
            .map(|meta| meta.len())
            .unwrap_or(0);
        if size != pin.bytes {
            let _ = std::fs::remove_file(&archive);
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "translator archive is {size} bytes, the pinned payload is {}; refusing",
                    pin.bytes
                ),
            ));
        }
        let digest = Command::new("sha256sum")
            .arg(&archive)
            .output()
            .map_err(|e| {
                RpcError::new(
                    ErrorKind::Precondition,
                    format!("cannot run sha256sum: {e}"),
                )
            })?;
        let actual = String::from_utf8_lossy(&digest.stdout)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned();
        if actual != pin.sha256 {
            let _ = std::fs::remove_file(&archive);
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "translator sha256 mismatch: expected {}, got {actual}; run `bdroid translator download {}` to retry",
                    pin.sha256,
                    pin.translator.as_str()
                ),
            ));
        }
        check_archive_entries(&archive)?;
        let unzip = Command::new("unzip")
            .args(["-q", "-o"])
            .arg(&archive)
            .arg("-d")
            .arg(&cache)
            .output()
            .map_err(|e| {
                RpcError::new(ErrorKind::Precondition, format!("cannot run unzip: {e}"))
            })?;
        let _ = std::fs::remove_file(&archive);
        if !unzip.status.success() {
            let _ = std::fs::remove_dir_all(&cache);
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "translator unzip failed: {}",
                    String::from_utf8_lossy(&unzip.stderr).trim()
                ),
            ));
        }
        flatten_prebuilts(&cache).map_err(|e| RpcError::new(ErrorKind::Internal, e))?;
        let mut manifest = String::from("[properties]\n");
        for (key, value) in pin.props {
            manifest.push_str(&format!("\"{key}\" = \"{value}\"\n"));
        }
        std::fs::write(cache.join("translator.toml"), manifest)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        if let Some(rc) = pin.init_rc {
            let init = cache.join("etc/init");
            std::fs::create_dir_all(&init)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            std::fs::write(init.join("houdini.rc"), rc)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        }
        Ok(cache)
    }

    /// Whether the pinned payload is extracted and ready to apply; no network.
    pub(crate) fn translator_cached(&self, translator: ArmTranslator) -> bool {
        if translator == ArmTranslator::None {
            return false;
        }
        let Ok(pin) = pin(translator) else {
            return false;
        };
        cache_root(&self.home)
            .join(pin.translator.as_str())
            .join(pin.detect)
            .is_file()
    }

    pub(crate) fn translator_bytes(&self, translator: ArmTranslator) -> u64 {
        pin(translator).map(|pin| pin.bytes).unwrap_or(0)
    }

    /// Catalog + cache + instance bindings. This is local-only: the pin table is compiled in,
    /// so a list never touches the network.
    pub(crate) fn translators(&self) -> Result<TranslatorList, RpcError> {
        migrate_legacy_cache(&self.home);
        let usage = translator_usage(&instances_dir(self.root_home()))?;
        let cache_root = cache_root(&self.home);
        let translators = TRANSLATOR_PINS
            .iter()
            .map(|pin| {
                let name = pin.translator.as_str();
                let dir = cache_root.join(name);
                let cached = dir.join(pin.detect).is_file();
                TranslatorInfo {
                    translator: pin.translator,
                    name: name.to_owned(),
                    pin: pin.revision.to_owned(),
                    source: pin.url.to_owned(),
                    cached,
                    bytes: pin.bytes,
                    cached_bytes: if cached {
                        crate::cache::size_of(&dir)
                    } else {
                        0
                    },
                    instances: usage.get(name).cloned().unwrap_or_default(),
                }
            })
            .collect();
        let (auto, auto_reason) = auto_translator();
        Ok(TranslatorList {
            translators,
            auto,
            auto_reason,
        })
    }

    pub(crate) fn download_translator(
        &self,
        translator: ArmTranslator,
    ) -> Result<TranslatorCacheResult, RpcError> {
        let path = self.ensure_translator(translator)?;
        Ok(TranslatorCacheResult {
            translator,
            path: path.display().to_string(),
        })
    }

    pub(crate) fn translator_remove(&self, name: &str) -> Result<TranslatorResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .translator_remove(name)
            .map_err(|e| RpcError::new(ErrorKind::State, e.to_string()))
    }
}

fn cache_root(home: &Path) -> PathBuf {
    translator_cache_dir(home)
}

/// Older builds kept the extracted payload at `<home>/translators`. Adopt each entry once
/// so an upgrade does not re-download an archive that is already verified on disk.
pub(crate) fn migrate_legacy_cache(home: &Path) {
    let legacy = home.join("translators");
    let cache = cache_root(home);
    let Ok(entries) = std::fs::read_dir(&legacy) else {
        return;
    };
    for entry in entries.flatten() {
        let target = cache.join(entry.file_name());
        if target.exists() {
            continue;
        }
        if std::fs::create_dir_all(&cache).is_err() {
            return;
        }
        let _ = std::fs::rename(entry.path(), target);
    }
}

/// Instance name → translator, read from the on-disk registry. Unreadable instances are
/// skipped: `list` reports the artifacts it can see, not a failure for one foreign file.
fn translator_usage(
    instances: &Path,
) -> Result<std::collections::BTreeMap<String, Vec<String>>, RpcError> {
    let mut usage: std::collections::BTreeMap<String, Vec<String>> =
        std::collections::BTreeMap::new();
    let entries = match std::fs::read_dir(instances) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(usage),
        Err(e) => return Err(RpcError::new(ErrorKind::Internal, e.to_string())),
    };
    let home = instances.parent().unwrap_or(instances);
    for entry in entries.flatten() {
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(record) = load_instance(home, &id) else {
            continue;
        };
        let translator = record.config.translator;
        if translator != ArmTranslator::None {
            usage
                .entry(translator.as_str().to_owned())
                .or_default()
                .push(id);
        }
    }
    for names in usage.values_mut() {
        names.sort();
    }
    Ok(usage)
}

#[cfg(test)]
mod tests {
    use super::translator_usage;
    use bdroid_proto::ArmTranslator;

    fn write_instance(root: &std::path::Path, id: &str, translator: ArmTranslator) {
        let dir = root.join("instances").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let mut config = bdroid_core::default_config(&bdroid_core::InstanceName::new(id).unwrap());
        config.translator = translator;
        std::fs::write(dir.join("instance.toml"), toml::to_string(&config).unwrap()).unwrap();
    }

    #[test]
    fn translator_usage_reads_the_instance_registry() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        write_instance(&root, "gaming", ArmTranslator::Libndk);
        write_instance(&root, "work", ArmTranslator::Libndk);
        write_instance(&root, "stock", ArmTranslator::None);
        let usage = translator_usage(&root.join("instances")).unwrap();
        assert_eq!(usage.get("libndk").unwrap(), &["gaming", "work"]);
        assert!(!usage.contains_key("none"));
        assert!(
            translator_usage(&dir.path().join("missing"))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn list_marks_a_payload_cached_only_when_the_detected_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("root");
        let home = dir.path().join("home");
        write_instance(&root, "gaming", ArmTranslator::Libndk);
        std::fs::create_dir_all(home.join("translators/libndk/lib")).unwrap();
        std::fs::write(
            home.join("translators/libndk/lib/libndk_translation.so"),
            "",
        )
        .unwrap();
        let server = crate::Server::with_root_home(
            home.clone(),
            root,
            dir.path().join("run/bdroidd.sock"),
            dir.path().join("run/rootd.sock"),
        );
        let list = server.translators().unwrap();
        let libndk = list
            .translators
            .iter()
            .find(|info| info.translator == ArmTranslator::Libndk)
            .unwrap();
        assert!(libndk.cached);
        assert_eq!(libndk.instances, vec!["gaming"]);
        assert_eq!(libndk.pin, "68734c5");
        let houdini = list
            .translators
            .iter()
            .find(|info| info.translator == ArmTranslator::Libhoudini)
            .unwrap();
        assert!(!houdini.cached);
        assert!(houdini.instances.is_empty());
    }
}
