use crate::test_support::*;
use bdroid_proto::{ImageCatalogParams, ImageDownloadParams};
use sha2::Digest;
use std::path::{Path, PathBuf};

fn source_bundle(dir: &Path, system: &[u8], vendor: &[u8]) -> PathBuf {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("system.img"), system).unwrap();
    std::fs::write(dir.join("vendor.img"), vendor).unwrap();
    let system_hash = format!("{:x}", sha2::Sha256::digest(system));
    let vendor_hash = format!("{:x}", sha2::Sha256::digest(vendor));
    std::fs::write(
        dir.join("image.toml"),
        format!(
            r#"schema_version = 1
id = "official-a13"
android = "13"
variant = "VANILLA"
channel = "official"
system_sha256 = "{system_hash}"
vendor_sha256 = "{vendor_hash}"
system_size = {}
vendor_size = {}
"#,
            system.len(),
            vendor.len()
        ),
    )
    .unwrap();
    dir.to_owned()
}

fn write_ota(dir: &Path, relative: &str, filename: &str, id: &str, variant: &str) {
    let path = dir.join(relative);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
            path,
            format!(
                r#"{{"response":[{{"datetime":1,"filename":"{filename}","id":"{id}","size":1,"url":"{filename}","version":"20.0","romtype":"{variant}"}}]}}"#
            ),
        )
        .unwrap();
}

#[test]
fn lists_installed_images_from_disk() {
    let (server, dir) = server();
    crate::test_support::write_image(server.root_home(), "official-a13");
    let list = server.images().unwrap();
    assert_eq!(list.images.len(), 1);
    assert_eq!(list.images[0].id, "official-a13");
    assert!(list.images[0].broken.is_none());
    assert!(dir.path().exists());
}

#[test]
fn downloads_an_image_bundle_and_verifies_hashes() {
    let (server, dir) = server();
    let source = source_bundle(&dir.path().join("source"), b"system", b"vendor");
    let result = server
        .download_image(ImageDownloadParams {
            url: format!("file://{}", source.display()),
        })
        .unwrap();
    assert_eq!(result.id, "official-a13");
    assert!(
        std::path::Path::new(&result.bundle)
            .join("system.img")
            .is_file()
    );
}

#[test]
fn resumes_a_partial_bundle_and_a_failed_transfer_keeps_it() {
    let (server, dir) = server();
    let source = source_bundle(&dir.path().join("source"), b"system", b"vendor");
    let partial = server.home.join("cache/images/.partial/official-a13");
    std::fs::create_dir_all(&partial).unwrap();
    std::fs::write(partial.join("system.img"), b"sys").unwrap();
    let result = server
        .download_image(ImageDownloadParams {
            url: format!("file://{}", source.display()),
        })
        .unwrap();
    assert_eq!(
        std::fs::read(Path::new(&result.bundle).join("system.img")).unwrap(),
        b"system"
    );

    // A missing vendor leaves the partial set in place for the next resume.
    let broken = dir.path().join("broken");
    source_bundle(&broken, b"other", b"vendor");
    std::fs::remove_file(broken.join("vendor.img")).unwrap();
    let partial = server.home.join("cache/images/.partial/official-a13");
    std::fs::create_dir_all(&partial).unwrap();
    std::fs::write(partial.join("vendor.img"), b"ven").unwrap();
    let error = server
        .download_image(ImageDownloadParams {
            url: format!("file://{}", broken.display()),
        })
        .unwrap_err();
    assert!(!error.message.is_empty());
    assert_eq!(
        std::fs::read(partial.join("vendor.img")).unwrap(),
        b"ven",
        "the partial file must survive a transfer failure"
    );
}

#[test]
fn a_failed_verification_does_not_replace_a_cached_image() {
    let (server, dir) = server();
    let source = source_bundle(&dir.path().join("source"), b"system", b"vendor");
    std::fs::write(
        source.join("image.toml"),
        std::fs::read_to_string(source.join("image.toml"))
            .unwrap()
            .replace("system_sha256 = \"", "system_sha256 = \"bad"),
    )
    .unwrap();
    let cached = server.home.join("cache/images/official-a13");
    std::fs::create_dir_all(&cached).unwrap();
    std::fs::write(cached.join("marker"), b"keep").unwrap();
    let error = server
        .download_image(ImageDownloadParams {
            url: format!("file://{}", source.display()),
        })
        .unwrap_err();
    assert!(error.message.contains("hash mismatch"));
    assert!(cached.join("marker").is_file());
    assert!(
        !server
            .home
            .join("cache/images/.partial/official-a13")
            .exists()
    );
}

#[test]
fn lists_the_catalog_from_a_file_mirror() {
    let (server, dir) = server();
    let mirror = dir.path().join("mirror");
    write_ota(
        &mirror,
        "system/lineage/waydroid_x86_64/VANILLA.json",
        "system.zip",
        "aaaaaaaaaaaaaaaa",
        "VANILLA",
    );
    write_ota(
        &mirror,
        "system/lineage/waydroid_x86_64/GAPPS.json",
        "system-gapps.zip",
        "bbbbbbbbbbbbbbbb",
        "GAPPS",
    );
    write_ota(
        &mirror,
        "vendor/waydroid_x86_64/MAINLINE.json",
        "vendor.zip",
        "cccccccccccccccc",
        "VANILLA",
    );
    let catalog = server
        .official_catalog(ImageCatalogParams {
            android_version: Some("13".to_owned()),
            arch: Some("x86_64".to_owned()),
            base: Some(format!("file://{}", mirror.display())),
        })
        .unwrap();
    assert!(catalog.source.starts_with("file://"));
    assert_eq!(catalog.images.len(), 2);
    assert_eq!(catalog.images[0].android, "13");
    assert!(
        catalog
            .images
            .iter()
            .any(|image| image.variant == "VANILLA")
    );
    assert!(catalog.images.iter().any(|image| image.variant == "GAPPS"));
}
