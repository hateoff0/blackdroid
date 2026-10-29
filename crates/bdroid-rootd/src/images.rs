// SPDX-License-Identifier: GPL-3.0-or-later
//! Image catalog, binding and the persisted image view.

use bdroid_core::{InstanceName, instance_dir, list_image_manifests};
use bdroid_proto::{ImageBindingResult, ImageInfo, ImageList, ImageUseParams, InstanceState};
use std::fs;

use crate::guest_cfg::set_cfg_value;
use crate::server::RootdServer;

impl RootdServer {
    pub(crate) fn check_runtime_images(
        &self,
        runtime_id: Option<&str>,
        system: &str,
        vendor: &str,
    ) -> Result<(), bdroid_core::CoreError> {
        let Some(id) = runtime_id else {
            return Ok(());
        };
        let manifest = bdroid_core::load_runtime_manifest(&self.runtimes_dir, id)?;
        for (kind, selected, wanted) in [
            ("system", system, manifest.images.get("system")),
            ("vendor", vendor, manifest.images.get("vendor")),
        ] {
            if let Some(wanted) = wanted
                && wanted != selected
            {
                return Err(bdroid_core::CoreError::Config(format!(
                    "runtime {id} requires {kind} image {wanted}, not {selected}"
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn use_image(
        &self,
        params: &ImageUseParams,
    ) -> Result<ImageBindingResult, bdroid_core::CoreError> {
        let name = InstanceName::new(&params.name)?;
        let status = self.status(name.as_str())?;
        if status.state != InstanceState::Stopped {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {} must be stopped before an image change",
                name.as_str()
            )));
        }
        let vendor = params
            .vendor
            .clone()
            .unwrap_or_else(|| params.system.clone());
        for id in [&params.system, &vendor] {
            bdroid_core::load_image_manifest(&self.images_dir, id)?;
            for image in ["system.img", "vendor.img"] {
                let path = self.images_dir.join(id).join(image);
                let meta = fs::symlink_metadata(&path)?;
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "image {id} has no regular {image}"
                    )));
                }
            }
        }
        let mut record = bdroid_core::load_instance(&self.home, name.as_str())?;
        self.check_runtime_images(record.config.runtime_id.as_deref(), &params.system, &vendor)?;
        self.apply_image_view(name.as_str(), &params.system, &vendor)?;
        record.config.image_system = Some(params.system.clone());
        record.config.image_vendor = Some(vendor.clone());
        let text = toml::to_string(&record.config)
            .map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
        let path = bdroid_core::instance_file(&self.home, name.as_str());
        let temporary = path.with_extension("toml.tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, &path)?;
        Ok(ImageBindingResult {
            name: name.as_str().to_owned(),
            image_system: params.system.clone(),
            image_vendor: vendor,
        })
    }

    pub(crate) fn apply_image_view(
        &self,
        name: &str,
        system: &str,
        vendor: &str,
    ) -> Result<(), bdroid_core::CoreError> {
        let dir = instance_dir(&self.home, name);
        let cfg = dir.join("waydroid.cfg");
        if !cfg.is_file() {
            return Err(bdroid_core::CoreError::Config(format!(
                "instance {name} has no waydroid.cfg; recreate it"
            )));
        }
        let view = dir.join(".bdroid-images");
        let staging = dir.join(".bdroid-images.tmp");
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging)?;
        for (file, id) in [("system.img", system), ("vendor.img", vendor)] {
            std::os::unix::fs::symlink(self.images_dir.join(id).join(file), staging.join(file))?;
        }
        let _ = fs::remove_dir_all(&view);
        fs::rename(&staging, &view)?;
        set_cfg_value(&cfg, "waydroid", "images_path", &view.display().to_string())
    }

    pub(crate) fn images(&self) -> Result<ImageList, bdroid_core::CoreError> {
        let manifests = list_image_manifests(&self.images_dir)?;
        let mut images = Vec::new();
        for (id, result) in manifests {
            match result {
                Ok(manifest) => images.push(ImageInfo {
                    id: manifest.id,
                    android: manifest.android,
                    variant: manifest.variant,
                    channel: manifest.channel,
                    system_sha256: manifest.system_sha256,
                    vendor_sha256: manifest.vendor_sha256,
                    system_size: manifest.system_size,
                    vendor_size: manifest.vendor_size,
                    broken: None,
                }),
                Err(e) => images.push(ImageInfo {
                    id,
                    android: String::new(),
                    variant: String::new(),
                    channel: String::new(),
                    system_sha256: String::new(),
                    vendor_sha256: String::new(),
                    system_size: 0,
                    vendor_size: 0,
                    broken: Some(e),
                }),
            }
        }
        Ok(ImageList { images })
    }
}

#[cfg(test)]
mod tests {
    use crate::RootdServer;
    use crate::install::install_runtime;
    use crate::test_support::*;
    use bdroid_proto::{ImageList, Request};

    #[test]
    fn rejects_an_image_that_the_runtime_does_not_require() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        install_runtime(&write_bundle(dir.path(), "test-runtime", false), &runtimes).unwrap();
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        )
        .with_runtimes_dir(runtimes);
        server
            .check_runtime_images(Some("test-runtime"), "official-a13", "nvidia-a13")
            .unwrap();
        let error = server
            .check_runtime_images(Some("test-runtime"), "official-a13", "official-a13")
            .unwrap_err();
        assert!(error.to_string().contains("requires vendor image"));
    }

    #[test]
    fn image_view_links_the_bound_images_and_updates_the_cfg() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let images = dir.path().join("images");
        for (id, system, vendor) in [
            ("system-a", b"s".as_slice(), b"v".as_slice()),
            ("vendor-b", b"v2".as_slice(), b"v2".as_slice()),
        ] {
            let image = images.join(id);
            std::fs::create_dir_all(&image).unwrap();
            std::fs::write(image.join("system.img"), system).unwrap();
            std::fs::write(image.join("vendor.img"), vendor).unwrap();
        }
        let instance = home.join("instances/gaming");
        std::fs::create_dir_all(&instance).unwrap();
        std::fs::write(instance.join("waydroid.cfg"), "[waydroid]\narch = x86_64\n").unwrap();
        let server = RootdServer::new(home.clone(), dir.path().join("run/rootd.sock"), vec![1000])
            .with_images_dir(images);
        server
            .apply_image_view("gaming", "system-a", "vendor-b")
            .unwrap();
        let view = instance.join(".bdroid-images");
        assert_eq!(
            std::fs::read_link(view.join("system.img")).unwrap(),
            dir.path().join("images/system-a/system.img")
        );
        assert_eq!(
            std::fs::read_link(view.join("vendor.img")).unwrap(),
            dir.path().join("images/vendor-b/vendor.img")
        );
        let cfg = std::fs::read_to_string(instance.join("waydroid.cfg")).unwrap();
        assert!(cfg.contains(&format!("images_path = {}", view.display())));
    }

    #[test]
    fn lists_image_manifests_and_broken_entries() {
        let dir = tempfile::tempdir().unwrap();
        let images = dir.path().join("images");
        let good = images.join("official-a13");
        std::fs::create_dir_all(&good).unwrap();
        std::fs::write(
            good.join("image.toml"),
            r#"schema_version = 1
    id = "official-a13"
    android = "13"
    variant = "VANILLA"
    channel = "official"
    system_sha256 = "aaa"
    vendor_sha256 = "bbb"
    system_size = 100
    vendor_size = 200
    "#,
        )
        .unwrap();
        std::fs::create_dir_all(images.join("broken")).unwrap();
        std::fs::write(images.join("broken/image.toml"), "schema_version = 1\n").unwrap();
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        )
        .with_images_dir(images);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(&Request::new(2, "image.list", None), 1000, &mut seen);
        let list: ImageList = response.into_result().unwrap();
        assert_eq!(list.images.len(), 2);
        let good = list
            .images
            .iter()
            .find(|image| image.id == "official-a13")
            .unwrap();
        assert_eq!(good.android, "13");
        assert!(good.broken.is_none());
        let broken = list
            .images
            .iter()
            .find(|image| image.id == "broken")
            .unwrap();
        assert!(broken.broken.is_some());
    }
}
