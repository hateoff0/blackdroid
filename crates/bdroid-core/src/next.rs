// SPDX-License-Identifier: GPL-3.0-or-later
//! The remaining first-run commands for this host.
//!
//! Shared by rootd's setup output and the CLI after it provisions a runtime, so both name the
//! same product-owned path. A step whose prerequisite is already present is omitted.

use std::path::Path;

/// The remaining first-run commands.
///
/// An existing instance already implies a runtime and image were chosen, so only the launch
/// command is printed for it. Without a runtime, setup did not finish; retrying setup is the
/// only useful step. With a runtime, `create` resolves the image requirement, downloads the
/// missing image and installs it, so there is no separate image step.
pub fn next_steps(home: &Path, runtimes: &Path) -> Vec<String> {
    if let Some(name) = first_instance(home) {
        return vec![format!("bdroid start {name}")];
    }
    let Some(runtime) = first_manifest(crate::list_runtime_manifests(runtimes).unwrap_or_default())
    else {
        return vec!["bdroid setup".to_owned()];
    };
    // Create resolves the runtime's image requirement itself, downloads and installs a
    // missing image, so an extra `image download`/`image use` would only repeat the work.
    vec![
        format!("bdroid create android --runtime {runtime}"),
        "bdroid start android".to_owned(),
    ]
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
    fn a_host_without_a_runtime_retries_setup() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let steps = next_steps(&home, &home.join("runtimes"));
        assert_eq!(steps, ["bdroid setup"]);
    }

    #[test]
    fn create_fetches_the_image_in_the_same_step() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let runtime = write_runtime(&home);
        assert_eq!(runtime, "runtime-a");
        let steps = next_steps(&home, &home.join("runtimes"));
        assert_eq!(
            steps,
            [
                "bdroid create android --runtime runtime-a",
                "bdroid start android",
            ]
        );
    }

    #[test]
    fn an_existing_instance_only_needs_up() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        write_instance(&home, "gaming");
        let steps = next_steps(&home, &home.join("runtimes"));
        assert_eq!(steps, ["bdroid start gaming"]);
        std::fs::create_dir_all(home.join("instances/broken")).unwrap();
        std::fs::write(
            home.join("instances/broken/instance.toml"),
            "schema_version = 1\n",
        )
        .unwrap();
        let steps = next_steps(&home, &home.join("runtimes"));
        assert_eq!(steps, ["bdroid start gaming"]);
    }
}
