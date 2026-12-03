// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid setup`: pick and provision the runtime that matches the host GPU.
//!
//! Host setup stays in rootd. The daemon downloads the bundle, rootd installs it into the
//! root-owned store and the daemon makes it the default. A catalog or network failure does not
//! undo host setup; the exact retry command is printed instead.

use bdroid_client::Client;
use bdroid_core::gpu;
use bdroid_proto::{
    GpuMode, RuntimeCatalogEntry, RuntimeCatalogParams, RuntimeFamily, RuntimeInfo,
};
use std::path::Path;
use std::process::ExitCode;

use crate::progress::Progress;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Family {
    Mesa,
    Nvidia,
}

impl Family {
    pub(crate) fn runtime(self) -> RuntimeFamily {
        match self {
            Self::Mesa => RuntimeFamily::Mesa,
            Self::Nvidia => RuntimeFamily::Nvidia,
        }
    }
}

pub(crate) fn family_name(family: RuntimeFamily) -> &'static str {
    match family {
        RuntimeFamily::Mesa => "mesa",
        RuntimeFamily::Nvidia => "nvidia",
    }
}

/// Print where setup would take the runtime, without touching the network.
pub(crate) fn plan(no_runtime: bool, family: Option<Family>, runtime: Option<&str>, json: bool) {
    if no_runtime {
        say(json, "runtime: skipped (--no-runtime)");
        return;
    }
    if let Some(id) = runtime {
        if installed_ids().iter().any(|installed| installed == id) {
            say(
                json,
                &format!("runtime: {id} already installed; setup would make it default"),
            );
        } else {
            say(
                json,
                &format!("runtime: would install {id} and make it default"),
            );
        }
        return;
    }
    let Some(family) = family.map(Family::runtime).or_else(detected_family) else {
        say(json, "runtime: no GPU renderer detected; skipped");
        say(json, "next: bdroid doctor");
        return;
    };
    let installed = installed_family(family);
    let default = bdroid_core::load_user_config(&bdroid_core::config_path())
        .ok()
        .and_then(|config| config.runtime_default);
    if let Some(id) = default
        .as_ref()
        .filter(|id| installed.iter().any(|(installed, _)| &installed == id))
    {
        say(
            json,
            &format!("runtime: {id} already installed and default"),
        );
        return;
    }
    if let Some((id, _)) = installed.iter().max_by_key(|(id, _)| version_key(id)) {
        say(
            json,
            &format!("runtime: {id} already installed; setup would make it default"),
        );
        return;
    }
    say(
        json,
        &format!(
            "runtime: would download the newest {} runtime and make it default",
            family_name(family)
        ),
    );
}

/// Install the matching runtime and make it the default. Explicit ids fail; automatic
/// selection warns and prints a retry command so host setup stays successful.
pub(crate) fn provision(
    socket: &Path,
    family: Option<Family>,
    runtime: Option<&str>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = match Client::connect(socket) {
        Ok(client) => client,
        Err(error) => {
            say(json, &format!("runtime: daemon is not reachable: {error}"));
            say(json, "next: systemctl --user enable --now bdroidd.service");
            say(json, "next: bdroid setup");
            next_steps(json);
            return Ok(ExitCode::SUCCESS);
        }
    };
    if let Some(id) = runtime {
        provision_id(&mut client, id, json)?;
        next_steps(json);
        return Ok(ExitCode::SUCCESS);
    }
    let Some(family) = family.map(Family::runtime).or_else(detected_family) else {
        say(json, "runtime: no GPU renderer detected; skipped");
        say(json, "next: bdroid doctor");
        next_steps(json);
        return Ok(ExitCode::SUCCESS);
    };
    if let Err(error) = provision_family(&mut client, family, json) {
        say(json, &format!("runtime: {error}"));
        say(json, "next: bdroid setup");
    }
    next_steps(json);
    Ok(ExitCode::SUCCESS)
}

fn provision_family(
    client: &mut Client,
    family: RuntimeFamily,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let local = client.list_runtimes()?;
    if let Some(runtime) = local
        .runtimes
        .iter()
        .filter(|runtime| runtime.installed && runtime.family == family && runtime.broken.is_none())
        .find(|runtime| runtime.default)
    {
        say(
            json,
            &format!("runtime: {} already installed and default", runtime.id),
        );
        nvidia_prerequisite(family, json);
        return Ok(());
    }
    if let Some(runtime) = newest(local.runtimes.iter().filter(|runtime| {
        runtime.installed && runtime.family == family && runtime.broken.is_none()
    })) {
        say(
            json,
            &format!(
                "runtime: {} already installed; making it the default",
                runtime.id
            ),
        );
        client.set_runtime_default(&runtime.id)?;
        nvidia_prerequisite(family, json);
        return Ok(());
    }
    let entry = catalog_entry(client, family)?;
    install(client, &entry, json)?;
    nvidia_prerequisite(family, json);
    Ok(())
}

fn provision_id(
    client: &mut Client,
    id: &str,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let local = client.list_runtimes()?;
    if let Some(runtime) = local.runtimes.iter().find(|runtime| runtime.id == id)
        && runtime.installed
    {
        say(json, &format!("runtime: {id} already installed"));
        if runtime.default {
            say(json, &format!("runtime: {id} is the default"));
        } else {
            client.set_runtime_default(id)?;
            say(json, &format!("runtime: {id} is now the default"));
        }
        return Ok(());
    }
    let catalog = client.list_runtime_catalog(RuntimeCatalogParams {
        base: None,
        refresh: false,
    })?;
    let entry = catalog
        .runtimes
        .into_iter()
        .find(|entry| entry.id == id)
        .ok_or_else(|| {
            crate::refused(format!(
                "runtime {id} is not in the catalog; run `bdroid runtime list --available`"
            ))
        })?;
    install(client, &entry, json)
}

fn catalog_entry(
    client: &mut Client,
    family: RuntimeFamily,
) -> Result<RuntimeCatalogEntry, Box<dyn std::error::Error>> {
    let catalog = client.list_runtime_catalog(RuntimeCatalogParams {
        base: None,
        refresh: false,
    })?;
    newest(
        catalog
            .runtimes
            .iter()
            .filter(|entry| entry.family == family),
    )
    .cloned()
    .ok_or_else(|| {
        crate::refused(format!(
            "the catalog has no {} runtime; run `bdroid runtime list --available`",
            family_name(family)
        ))
    })
}

fn install(
    client: &mut Client,
    entry: &RuntimeCatalogEntry,
    json: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    say(json, &format!("runtime: downloading {}", entry.id));
    let mut progress = Progress::new(!json);
    let downloaded =
        client.download_runtime_with_progress(&entry.id, None, |phase, done, total| {
            progress.update(phase, done, total);
        })?;
    progress.finish();
    say(json, &format!("runtime: downloaded {}", downloaded.bundle));
    // Setup already activated rootd; its socket is the privileged path. Spawning pkexec a
    // second time here was the reason a fresh install asked for the password twice.
    let installed = client.install_runtime_id(&entry.id)?;
    say(json, &format!("runtime: installed {}", installed.id));
    client.set_runtime_default(&entry.id)?;
    say(
        json,
        &format!("runtime: {} installed and default", entry.id),
    );
    Ok(())
}

trait HasId {
    fn id(&self) -> &str;
}

impl HasId for RuntimeInfo {
    fn id(&self) -> &str {
        &self.id
    }
}

impl HasId for RuntimeCatalogEntry {
    fn id(&self) -> &str {
        &self.id
    }
}

fn newest<'a, T: HasId>(items: impl Iterator<Item = &'a T>) -> Option<&'a T> {
    items.max_by_key(|item| version_key(item.id()))
}

/// Runtime ids end in their bundle version (`blackdroid-nvidia-0.1.0`); compare numeric
/// segments so `0.10.0` sorts above `0.9.0`.
pub(crate) fn version_key(id: &str) -> Vec<u64> {
    id.rsplit('-')
        .next()
        .unwrap_or(id)
        .split('.')
        .map(|part| part.parse().unwrap_or(0))
        .collect()
}

fn installed_ids() -> Vec<String> {
    let runtimes = Path::new(bdroid_core::ROOT_HOME).join("runtimes");
    bdroid_core::list_runtime_manifests(&runtimes)
        .unwrap_or_default()
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

pub(crate) fn installed_family(
    family: RuntimeFamily,
) -> Vec<(String, bdroid_core::RuntimeManifest)> {
    let runtimes = Path::new(bdroid_core::ROOT_HOME).join("runtimes");
    bdroid_core::list_runtime_manifests(&runtimes)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(id, manifest)| manifest.ok().map(|manifest| (id, manifest)))
        .filter(|(_, manifest)| manifest.family == family)
        .collect()
}

pub(crate) fn detected_family() -> Option<RuntimeFamily> {
    match gpu::default_mode() {
        Ok(GpuMode::NvidiaProlapse | GpuMode::GlibcShim) => Some(RuntimeFamily::Nvidia),
        Ok(_) => Some(RuntimeFamily::Mesa),
        Err(_) => None,
    }
}

fn nvidia_prerequisite(family: RuntimeFamily, json: bool) {
    if family != RuntimeFamily::Nvidia {
        return;
    }
    let report = gpu::report();
    if let Some(status) = report
        .modes
        .iter()
        .find(|status| status.mode == GpuMode::NvidiaProlapse)
        && status.state != "ready"
    {
        say(
            json,
            &format!(
                "runtime: NVIDIA vendor image is not ready: {}",
                status.detail
            ),
        );
    }
}

pub(crate) fn next_steps(json: bool) {
    let home = Path::new(bdroid_core::ROOT_HOME);
    for step in bdroid_core::next_steps(home, &home.join("runtimes")) {
        say(json, &format!("next: {step}"));
    }
}

fn say(json: bool, message: &str) {
    if json {
        eprintln!("{message}");
    } else {
        println!("{message}");
    }
}

#[cfg(test)]
mod tests {
    use super::{Family, HasId, newest, version_key};
    use bdroid_proto::RuntimeFamily;

    struct Item(&'static str);

    impl HasId for Item {
        fn id(&self) -> &str {
            self.0
        }
    }

    #[test]
    fn bundle_versions_compare_numerically() {
        assert!(version_key("blackdroid-nvidia-0.10.0") > version_key("blackdroid-nvidia-0.9.0"));
        assert!(version_key("blackdroid-mesa-0.1.0") > version_key("blackdroid-mesa-0.0.9"));
        assert_eq!(version_key("runtime-a"), vec![0]);
    }

    #[test]
    fn newest_skips_older_installed_bundles() {
        let items = [
            Item("blackdroid-nvidia-0.0.9"),
            Item("blackdroid-nvidia-0.10.0"),
            Item("blackdroid-nvidia-0.1.0"),
        ];
        assert_eq!(
            newest(items.iter()).map(|item| item.0),
            Some("blackdroid-nvidia-0.10.0")
        );
    }

    #[test]
    fn family_flag_maps_to_the_catalog_family() {
        assert_eq!(Family::Mesa.runtime(), RuntimeFamily::Mesa);
        assert_eq!(Family::Nvidia.runtime(), RuntimeFamily::Nvidia);
    }
}
