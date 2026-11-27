// SPDX-License-Identifier: GPL-3.0-or-later
//! The remaining first-run commands for this host.
//!
//! Shared by rootd's setup output and the CLI after it provisions a runtime, so both name the
//! same product-owned path. A step whose prerequisite is already present is omitted.

use std::path::Path;

/// The remaining first-run commands.
///
/// An existing instance already implies a runtime and image were chosen, so only the launch
/// command is printed for it. Otherwise the runtime, image and instance steps are printed in
/// order, using the installed ids when they exist and a placeholder when the user still has to
/// choose the bundle or image.
pub fn next_steps(home: &Path, runtimes: &Path, images: &Path) -> Vec<String> {
    if let Some(name) = first_instance(home) {
        return vec![format!("bdroid start {name}")];
    }
    let runtime = first_manifest(crate::list_runtime_manifests(runtimes).unwrap_or_default());
    let image = first_manifest(crate::list_image_manifests(images).unwrap_or_default());
    let mut steps = Vec::new();
    if runtime.is_none() {
        steps.push("bdroid runtime install ./runtime-bundle".to_owned());
    }
    if image.is_none() {
        steps.push("bdroid image download --official --android-version 13".to_owned());
    }
    let runtime = runtime.unwrap_or_else(|| "<runtime-id>".to_owned());
    steps.push(format!("bdroid create android --runtime {runtime}"));
    let image = image.unwrap_or_else(|| "<image-id>".to_owned());
    steps.push(format!("bdroid image use android {image}"));
    steps.push("bdroid start android".to_owned());
    steps
}

fn first_manifest<T>(entries: Vec<(String, Result<T, String>)>) -> Option<String> {
    entries
        .into_iter()
        .find(|(_, manifest)| manifest.is_ok())
        .map(|(id, _)| id)
}

fn first_instance(home: &Path) -> Option<String> {
    crate::list_instances(home)
        .ok()?
        .instances
        .into_iter()
        .find(|instance| instance.broken.is_none())
        .map(|instance| instance.id)
}

#[cfg(test)]
mod tests {
    use super::next_steps;
    use std::path::Path;

    fn write_instance(home: &Path, name: &str) {
        let dir = home.join("instances").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let name = crate::InstanceName::new(name).unwrap();
        let config = crate::default_config(&name);
        std::fs::write(dir.join("instance.toml"), toml::to_string(&config).unwrap()).unwrap();
    }

    fn write_image(home: &Path, id: &str) {
        let dir = home.join("images").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("image.toml"),
            format!(
                "schema_version = 1\nid = \"{id}\"\nandroid = \"13\"\nvariant = \"VANILLA\"\n\
                 channel = \"local\"\nsystem_sha256 = \"s\"\nvendor_sha256 = \"v\"\n"
            ),
        )
        .unwrap();
    }

    fn write_runtime(home: &Path) -> String {
        let id = "runtime-a";
        let dir = home.join("runtimes").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("runtime.toml"),
            "schema_version = 2\n\
             id = \"runtime-a\"\n\
             family = \"mesa\"\n\
             waydroid_version = \"1.6.3\"\n\
             base = \"a\"\n\
             entry = \"waydroid/waydroid.py\"\n\
             python = \"/usr/bin/python3\"\n\
             bundle_sha256 = \"b\"\n\
             capabilities = []\n\
             modes = [\"M\"]\n\
             [patch_set]\n\
             name = \"test\"\n\
             tree = \"t\"\n\
             features = { \"instance-images\" = 1 }\n",
        )
        .unwrap();
        id.to_owned()
    }

    #[test]
    fn empty_host_gets_the_full_first_run_sequence() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let steps = next_steps(&home, &home.join("runtimes"), &home.join("images"));
        assert_eq!(
            steps,
            [
                "bdroid runtime install ./runtime-bundle",
                "bdroid image download --official --android-version 13",
                "bdroid create android --runtime <runtime-id>",
                "bdroid image use android <image-id>",
                "bdroid start android",
            ]
        );
    }

    #[test]
    fn installed_runtime_and_image_are_not_repeated() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let runtime = write_runtime(&home);
        assert_eq!(runtime, "runtime-a");
        write_image(&home, "image-a");
        let steps = next_steps(&home, &home.join("runtimes"), &home.join("images"));
        assert_eq!(
            steps,
            [
                "bdroid create android --runtime runtime-a",
                "bdroid image use android image-a",
                "bdroid start android",
            ]
        );
    }

    #[test]
    fn an_existing_instance_only_needs_up() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        write_instance(&home, "gaming");
        let steps = next_steps(&home, &home.join("runtimes"), &home.join("images"));
        assert_eq!(steps, ["bdroid start gaming"]);
        std::fs::create_dir_all(home.join("instances/broken")).unwrap();
        std::fs::write(
            home.join("instances/broken/instance.toml"),
            "schema_version = 1\n",
        )
        .unwrap();
        let steps = next_steps(&home, &home.join("runtimes"), &home.join("images"));
        assert_eq!(steps, ["bdroid start gaming"]);
    }
}
