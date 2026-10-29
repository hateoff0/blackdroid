// SPDX-License-Identifier: GPL-3.0-or-later
//! ARM translator download, verification and installation.

use bdroid_core::ensure_private_dir;
use bdroid_proto::{ArmTranslator, ErrorKind, RpcError, TranslatorInstallParams, TranslatorResult};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::server::Server;

struct TranslatorPin {
    name: &'static str,
    url: &'static str,
    md5: &'static str,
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
        if params.source.is_none() {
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
        let pin = match translator {
            ArmTranslator::Libndk => TranslatorPin {
                name: "libndk",
                url: "https://github.com/supremegamers/vendor_google_proprietary_ndk_translation-prebuilt/archive/68734c52556d3d7a6db34c603dd9276915c29f2f.zip",
                md5: "0b2207c490fcb400aa5c87fcf0d52d38",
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
            },
            ArmTranslator::Libhoudini => TranslatorPin {
                name: "libhoudini",
                url: "https://github.com/supremegamers/vendor_intel_proprietary_houdini/archive/debc3dc91cf12b5c5b8a1c546a5b0b7bf7f838a8.zip",
                md5: "cb7ffac26d47ec7c89df43818e126b47",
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
            },
            ArmTranslator::None => {
                return Err(RpcError::new(
                    ErrorKind::InvalidParams,
                    "translator is none",
                ));
            }
        };
        let cache = self.home.join("translators").join(pin.name);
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
            .args(["-fL", "--connect-timeout", "15", "--max-time", "300", "-o"])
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
        let digest = Command::new("md5sum").arg(&archive).output().map_err(|e| {
            RpcError::new(ErrorKind::Precondition, format!("cannot run md5sum: {e}"))
        })?;
        let actual = String::from_utf8_lossy(&digest.stdout)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned();
        if actual != pin.md5 {
            let _ = std::fs::remove_file(&archive);
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "translator md5 mismatch: expected {}, got {actual}",
                    pin.md5
                ),
            ));
        }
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

    pub(crate) fn translator_remove(&self, name: &str) -> Result<TranslatorResult, RpcError> {
        let mut client = self.rootd()?;
        client
            .translator_remove(name)
            .map_err(|e| RpcError::new(ErrorKind::State, e.to_string()))
    }
}
