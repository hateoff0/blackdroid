// SPDX-License-Identifier: GPL-3.0-or-later
//! Image catalog, binding and the persisted image view.

use bdroid_core::InstanceName;
use bdroid_proto::{ImageBindingResult, ImageUseParams, InstanceState};
use std::fs;

use crate::server::RootdServer;
use bdroid_core::set_cfg_value;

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
        for (kind, selected) in [("system", system), ("vendor", vendor)] {
            // A bound image's manifest tells whether it is the role (`official-a13`) the
            // runtime names; a missing manifest keeps the old exact-id check so a broken
            // binding still gets a clear refusal here.
            let meta = bdroid_core::load_image_manifest(&self.images_dir, selected)
                .map(|image| (image.android, image.channel))
                .ok();
            let meta = meta
                .as_ref()
                .map(|(android, channel)| (android.as_str(), channel.as_str()));
            if let Some(message) = manifest.reject_image(kind, selected, meta) {
                return Err(bdroid_core::CoreError::Config(message));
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
        let dir = bdroid_core::runtime_instance_dir(&self.home, name);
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
}

#[cfg(test)]
mod tests {
    use crate::RootdServer;
    use crate::install::install_runtime;
    use crate::test_support::*;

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
    fn an_any_vendor_requirement_accepts_the_bound_vendor() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let manifest = bundle.join("runtime.toml");
        let text = std::fs::read_to_string(&manifest)
            .unwrap()
            .replace("vendor = \"nvidia-a13\"", "vendor = \"any\"");
        std::fs::write(&manifest, text).unwrap();
        install_runtime(&bundle, &runtimes).unwrap();
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        )
        .with_runtimes_dir(runtimes);
        for vendor in ["official-a13", "nvidia-a13"] {
            server
                .check_runtime_images(Some("test-runtime"), "official-a13", vendor)
                .unwrap();
        }
    }

    #[test]
    fn an_alternative_vendor_requirement_accepts_each_listed_image() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let manifest = bundle.join("runtime.toml");
        let text = std::fs::read_to_string(&manifest).unwrap().replace(
            "vendor = \"nvidia-a13\"",
            "vendor = \"nvidia-a13|official-a13\"",
        );
        std::fs::write(&manifest, text).unwrap();
        install_runtime(&bundle, &runtimes).unwrap();
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        )
        .with_runtimes_dir(runtimes);
        for vendor in ["official-a13", "nvidia-a13"] {
            server
                .check_runtime_images(Some("test-runtime"), "official-a13", vendor)
                .unwrap();
        }
        let error = server
            .check_runtime_images(Some("test-runtime"), "official-a13", "local-a13")
            .unwrap_err();
        assert!(error.to_string().contains("requires vendor image"));
    }

    #[test]
    fn a_catalog_official_set_satisfies_the_short_runtime_requirement() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        let bundle = write_bundle(dir.path(), "test-runtime", false);
        let manifest = bundle.join("runtime.toml");
        let text = std::fs::read_to_string(&manifest).unwrap().replace(
            "vendor = \"nvidia-a13\"",
            "vendor = \"nvidia-a13|official-a13\"",
        );
        std::fs::write(&manifest, text).unwrap();
        install_runtime(&bundle, &runtimes).unwrap();
        let images = dir.path().join("images");
        for (id, channel) in [
            (
                "official-x86_64-GAPPS-MAINLINE-1d79df0b17ab-91663c337013",
                "official",
            ),
            (
                "local-x86_64-GAPPS-MAINLINE-1d79df0b17ab-91663c337013",
                "local",
            ),
        ] {
            let image = images.join(id);
            std::fs::create_dir_all(&image).unwrap();
            std::fs::write(
                image.join("image.toml"),
                format!(
                    "schema_version = 1\nid = \"{id}\"\nandroid = \"20.0\"\n\
                     variant = \"GAPPS\"\nchannel = \"{channel}\"\n\
                     system_sha256 = \"aa\"\nvendor_sha256 = \"bb\"\n"
                ),
            )
            .unwrap();
        }
        let server = RootdServer::new(
            dir.path().join("home"),
            dir.path().join("run/rootd.sock"),
            vec![1000],
        )
        .with_runtimes_dir(runtimes)
        .with_images_dir(images);
        server
            .check_runtime_images(
                Some("test-runtime"),
                "official-x86_64-GAPPS-MAINLINE-1d79df0b17ab-91663c337013",
                "official-x86_64-GAPPS-MAINLINE-1d79df0b17ab-91663c337013",
            )
            .unwrap();
        let error = server
            .check_runtime_images(
                Some("test-runtime"),
                "local-x86_64-GAPPS-MAINLINE-1d79df0b17ab-91663c337013",
                "local-x86_64-GAPPS-MAINLINE-1d79df0b17ab-91663c337013",
            )
            .unwrap_err();
        assert!(
            error.to_string().contains("requires system image"),
            "{error}"
        );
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
        let instance = home.join("gaming");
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
}
