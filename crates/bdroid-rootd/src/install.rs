// SPDX-License-Identifier: GPL-3.0-or-later
//! Runtime and image bundle installation with hash checks.

use std::fs;
use std::path::{Path, PathBuf};

pub fn install_runtime(bundle: &Path, runtimes: &Path) -> Result<(), bdroid_core::CoreError> {
    let source = fs::canonicalize(bundle)?;
    if !source.is_dir() {
        return Err(bdroid_core::CoreError::Config(
            "runtime bundle is not a directory".to_owned(),
        ));
    }
    let manifest_text = fs::read_to_string(source.join("runtime.toml"))?;
    let manifest: bdroid_core::RuntimeManifest =
        toml::from_str(&manifest_text).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
    bdroid_core::validate_runtime_manifest(&manifest, &manifest.id)?;
    validate_runtime_files(&source, &manifest)?;
    bdroid_core::preflight_runtime(&source, &manifest)?;
    fs::create_dir_all(runtimes)?;
    let target = runtimes.join(&manifest.id);
    if target.exists() {
        let same = bdroid_core::load_runtime_manifest(runtimes, &manifest.id)
            .map(|installed| installed.bundle_sha256 == manifest.bundle_sha256)
            .unwrap_or(false);
        return Err(bdroid_core::CoreError::Config(if same {
            format!("runtime {} is already installed", manifest.id)
        } else {
            format!(
                "runtime {} is installed with a different bundle; remove it first",
                manifest.id
            )
        }));
    }
    let staging_root = runtimes.join(".staging");
    fs::create_dir_all(&staging_root)?;
    let staging = staging_root.join(format!("{}-{}", manifest.id, std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let result = (|| {
        copy_runtime_tree(&source, &staging)?;
        if !staging.join(&manifest.entry).is_file() {
            return Err(bdroid_core::CoreError::Config(format!(
                "runtime entry {} is missing",
                manifest.entry
            )));
        }
        fs::rename(&staging, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

fn validate_runtime_files(
    source: &Path,
    manifest: &bdroid_core::RuntimeManifest,
) -> Result<(), bdroid_core::CoreError> {
    use sha2::Digest;
    let sums_path = source.join("SHA256SUMS");
    let sums = fs::read(&sums_path)?;
    let actual_bundle = format!("{:x}", sha2::Sha256::digest(&sums));
    if actual_bundle != manifest.bundle_sha256 {
        return Err(bdroid_core::CoreError::Config(format!(
            "bundle hash mismatch: expected {}, got {actual_bundle}",
            manifest.bundle_sha256
        )));
    }
    let text = String::from_utf8(sums)
        .map_err(|e| bdroid_core::CoreError::Config(format!("SHA256SUMS is not UTF-8: {e}")))?;
    let mut listed = std::collections::BTreeSet::new();
    for line in text.lines() {
        let mut parts = line.split_whitespace();
        let expected = parts
            .next()
            .ok_or_else(|| bdroid_core::CoreError::Config("malformed SHA256SUMS".to_owned()))?;
        let relative = parts
            .next()
            .ok_or_else(|| bdroid_core::CoreError::Config("malformed SHA256SUMS".to_owned()))?;
        let path = Path::new(relative);
        if path.is_absolute() || path.components().any(|c| c.as_os_str() == "..") {
            return Err(bdroid_core::CoreError::Config(format!(
                "SHA256SUMS path {relative:?} escapes the bundle"
            )));
        }
        let file = source.join(path);
        let meta = fs::symlink_metadata(&file)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(bdroid_core::CoreError::Config(format!(
                "runtime file {relative:?} is missing or not a regular file"
            )));
        }
        let actual = format!("{:x}", sha2::Sha256::digest(fs::read(&file)?));
        if actual != expected {
            return Err(bdroid_core::CoreError::Config(format!(
                "hash mismatch for {relative}: expected {expected}, got {actual}"
            )));
        }
        listed.insert(relative.to_owned());
    }
    for entry in walk_files(source)? {
        let relative = entry
            .strip_prefix(source)
            .map_err(|_| bdroid_core::CoreError::Config("bundle path escaped".to_owned()))?
            .display()
            .to_string();
        if relative == "SHA256SUMS" || relative == "runtime.toml" {
            continue;
        }
        if !listed.contains(&relative) {
            return Err(bdroid_core::CoreError::Config(format!(
                "SHA256SUMS does not cover {relative}"
            )));
        }
    }
    Ok(())
}

fn walk_files(root: &Path) -> Result<Vec<PathBuf>, bdroid_core::CoreError> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.file_type().is_symlink() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "runtime bundle contains a symlink: {}",
                    entry.path().display()
                )));
            }
            if meta.is_dir() {
                stack.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

fn copy_runtime_tree(source: &Path, destination: &Path) -> Result<(), bdroid_core::CoreError> {
    fs::create_dir_all(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let meta = fs::symlink_metadata(entry.path())?;
        let target = destination.join(entry.file_name());
        if meta.file_type().is_symlink() {
            return Err(bdroid_core::CoreError::Config(
                "runtime bundle contains a symlink".to_owned(),
            ));
        }
        if meta.is_dir() {
            copy_runtime_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

pub fn install_image(bundle: &Path, images: &Path) -> Result<(), bdroid_core::CoreError> {
    let source = fs::canonicalize(bundle)?;
    if !source.is_dir() {
        return Err(bdroid_core::CoreError::Config(
            "image bundle is not a directory".to_owned(),
        ));
    }
    let text = fs::read_to_string(source.join("image.toml"))?;
    let manifest: bdroid_core::ImageManifest =
        toml::from_str(&text).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
    if manifest.schema_version != bdroid_core::IMAGE_SCHEMA_VERSION {
        return Err(bdroid_core::CoreError::Config(format!(
            "image schema_version {} is not {}",
            manifest.schema_version,
            bdroid_core::IMAGE_SCHEMA_VERSION
        )));
    }
    if manifest.id.is_empty()
        || manifest.id == "."
        || manifest.id == ".."
        || manifest.id.contains('/')
        || manifest.id.contains('\\')
    {
        return Err(bdroid_core::CoreError::Config(
            "invalid image id".to_owned(),
        ));
    }
    if image_manifest_for(&source.join("image.toml"))?.id != manifest.id {
        return Err(bdroid_core::CoreError::Config(
            "image manifest id does not match".to_owned(),
        ));
    }
    for (name, expected, size) in [
        ("system.img", &manifest.system_sha256, manifest.system_size),
        ("vendor.img", &manifest.vendor_sha256, manifest.vendor_size),
    ] {
        let path = source.join(name);
        let meta = fs::symlink_metadata(&path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(bdroid_core::CoreError::Config(format!(
                "image file {name} is missing or not a regular file"
            )));
        }
        if size != 0 && meta.len() != size {
            return Err(bdroid_core::CoreError::Config(format!(
                "image file {name} has size {}, expected {size}",
                meta.len()
            )));
        }
        let actual = sha256_file(&path)?;
        if actual != *expected {
            return Err(bdroid_core::CoreError::Config(format!(
                "hash mismatch for {name}: expected {expected}, got {actual}"
            )));
        }
    }
    fs::create_dir_all(images)?;
    let need = fs::metadata(source.join("system.img"))?.len()
        + fs::metadata(source.join("vendor.img"))?.len();
    bdroid_core::ensure_disk_space(images, need, &format!("image {}", manifest.id))?;
    let target = images.join(&manifest.id);
    if target.exists() {
        return Err(bdroid_core::CoreError::Config(format!(
            "image {} is already installed",
            manifest.id
        )));
    }
    let staging_root = images.join(".staging");
    fs::create_dir_all(&staging_root)?;
    let staging = staging_root.join(format!("{}-{}", manifest.id, std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let result = (|| {
        copy_runtime_tree(&source, &staging)?;
        fs::rename(&staging, &target)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&staging);
    }
    result
}

pub(crate) fn sha256_file(path: &Path) -> Result<String, bdroid_core::CoreError> {
    use sha2::Digest;
    let mut file = fs::File::open(path)?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

fn image_manifest_for(path: &Path) -> Result<bdroid_core::ImageManifest, bdroid_core::CoreError> {
    let text = fs::read_to_string(path)?;
    toml::from_str(&text).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))
}

#[cfg(test)]
mod tests {
    use crate::admin::{remove_image, remove_runtime};
    use crate::test_support::*;
    use crate::{install_image, install_runtime};
    use std::path::Path;

    #[test]
    fn installs_and_removes_an_unreferenced_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let runtimes = dir.path().join("runtimes");
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        install_runtime(&bundle, &runtimes).unwrap();
        install_runtime(&write_bundle(dir.path(), "other-runtime", false), &runtimes).unwrap();
        assert!(runtimes.join("test-runtime/waydroid/waydroid.py").is_file());
        assert!(
            !runtimes
                .join(".staging")
                .read_dir()
                .map(|mut d| d.next().is_some())
                .unwrap_or(false)
        );
        remove_runtime("test-runtime", &runtimes, &home).unwrap();
        assert!(!runtimes.join("test-runtime").exists());
    }

    #[test]
    fn refuses_a_tampered_runtime_and_leaves_no_partial_install() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", true);
        let runtimes = dir.path().join("runtimes");
        let error = install_runtime(&bundle, &runtimes).unwrap_err();
        assert!(error.to_string().contains("hash mismatch"));
        assert!(!runtimes.join("test-runtime").exists());
    }

    #[test]
    fn refuses_a_runtime_whose_version_differs_from_the_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let manifest = std::fs::read_to_string(bundle.join("runtime.toml"))
            .unwrap()
            .replace(
                "waydroid_version = \"1.6.3\"",
                "waydroid_version = \"9.9.9\"",
            );
        std::fs::write(bundle.join("runtime.toml"), manifest).unwrap();
        let runtimes = dir.path().join("runtimes");
        let error = install_runtime(&bundle, &runtimes).unwrap_err();
        assert!(error.to_string().contains("does not match manifest"));
        assert!(!runtimes.join("test-runtime").exists());
    }

    /// Preflight the bundle in place; the install path's hash checks are tested separately.
    fn preflight(bundle: &Path) -> bdroid_core::CoreError {
        let manifest =
            bdroid_core::load_runtime_manifest(bundle.parent().unwrap(), "test-runtime").unwrap();
        bdroid_core::preflight_runtime(bundle, &manifest).unwrap_err()
    }

    #[test]
    fn refuses_a_runtime_without_a_patch_set() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        std::fs::remove_file(bundle.join("waydroid/patches.json")).unwrap();
        let error = preflight(&bundle);
        assert!(error.to_string().contains("patches.json"), "{error}");
    }

    fn set_features(bundle: &Path, features: &[(&str, u32)]) {
        let toml = features
            .iter()
            .map(|(name, version)| format!("\"{name}\" = {version}"))
            .collect::<Vec<_>>()
            .join(", ");
        let manifest = std::fs::read_to_string(bundle.join("runtime.toml")).unwrap();
        let start = manifest.find("features = {").unwrap();
        let end = start + manifest[start..].find('}').unwrap() + 1;
        let manifest = format!(
            "{}features = {{ {toml} }}{}",
            &manifest[..start],
            &manifest[end..]
        );
        std::fs::write(bundle.join("runtime.toml"), manifest).unwrap();
        let json = features
            .iter()
            .map(|(name, version)| format!("\"{name}\":{version}"))
            .collect::<Vec<_>>()
            .join(",");
        std::fs::write(
            bundle.join("waydroid/patches.json"),
            format!(
                r#"{{"schema_version":1,"set":"test","base":"a33a5c0","tree":"cec29ae","waydroid_version":"1.6.3","features":{{{json}}}}}"#
            ),
        )
        .unwrap();
    }

    #[test]
    fn refuses_a_feature_older_than_the_daemon_needs() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        set_features(
            &bundle,
            &[
                ("instance-images", 1),
                ("private-root", 1),
                ("data-image", 1),
            ],
        );
        let error = preflight(&bundle);
        assert!(
            error.to_string().contains("data-image v1"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn refuses_a_runtime_that_disagrees_with_its_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let patches = bundle.join("waydroid/patches.json");
        let text = std::fs::read_to_string(&patches)
            .unwrap()
            .replace("\"data-image\":2", "\"data-image\":1");
        std::fs::write(&patches, text).unwrap();
        let error = preflight(&bundle);
        assert!(
            error.to_string().contains("features do not match"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn refuses_a_second_bundle_with_the_same_id() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let first = write_bundle(dir.path(), "test-runtime", false);
        install_runtime(&first, &runtimes).unwrap();
        let error = install_runtime(&first, &runtimes).unwrap_err();
        assert!(error.to_string().contains("already installed"));

        let other_root = dir.path().join("other");
        std::fs::create_dir_all(&other_root).unwrap();
        let other = write_bundle_with(
            &other_root,
            "test-runtime",
            "print('other')\n",
            TEST_CONFIG,
            TEST_IMAGES,
        );
        let error = install_runtime(&other, &runtimes).unwrap_err();
        assert!(error.to_string().contains("different bundle"));
        let installed =
            std::fs::read_to_string(runtimes.join("test-runtime/waydroid/waydroid.py")).unwrap();
        assert_eq!(installed, "print('ok')\n");
    }

    #[test]
    fn installs_and_removes_an_image_bundle() {
        use sha2::Digest;
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("bundle");
        std::fs::create_dir_all(&source).unwrap();
        std::fs::write(source.join("system.img"), b"system").unwrap();
        std::fs::write(source.join("vendor.img"), b"vendor").unwrap();
        let system = format!("{:x}", sha2::Sha256::digest(b"system"));
        let vendor = format!("{:x}", sha2::Sha256::digest(b"vendor"));
        std::fs::write(
            source.join("image.toml"),
            format!(
                r#"schema_version = 1
    id = "official-a13"
    android = "13"
    variant = "VANILLA"
    channel = "official"
    system_sha256 = "{system}"
    vendor_sha256 = "{vendor}"
    system_size = 6
    vendor_size = 6
    "#
            ),
        )
        .unwrap();
        let images = dir.path().join("images");
        install_image(&source, &images).unwrap();
        assert!(images.join("official-a13/system.img").is_file());
        remove_image("official-a13", &images, &dir.path().join("home")).unwrap();
        assert!(!images.join("official-a13").exists());
    }
}
