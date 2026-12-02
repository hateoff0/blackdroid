// SPDX-License-Identifier: GPL-3.0-or-later
//! Instance registry queries, prepare/start and container operations.

use bdroid_core::{
    InstanceLimitMode, InstanceName, ensure_private_dir, list_instances, load_instance,
    runtime_cache_dir, runtimes_dir,
};
use bdroid_proto::{
    DisplayMode, EnsureResult, ErrorKind, InstanceList, InstanceLiveStatus, InstanceOpResult,
    InstanceResetResult, InstanceState, InstanceStatus, PrepareInstanceParams,
    PrepareInstanceResult, RpcError, RuntimeList, RuntimeSection, WindowState,
};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::limit::Slot;
use crate::server::Server;

pub(crate) fn rotate_log(path: &Path) {
    const LIMIT: u64 = 8 * 1024 * 1024;
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() <= LIMIT {
        return;
    }
    let backup = path.with_extension("log.1");
    let _ = std::fs::remove_file(&backup);
    let _ = std::fs::rename(path, backup);
}

fn adb_warning(previous: Option<String>, message: &str) -> String {
    let note = format!("adb: {message}");
    match previous {
        Some(previous) => format!("{previous}; {note}"),
        None => note,
    }
}

fn profile_uses_mouse(path: &Path) -> bool {
    bdroid_core::keymap::KeymapProfile::load(path).is_ok_and(|profile| profile.uses_mouse_fps())
}

/// Resolve a runtime requirement (`official-a13`, `nvidia-a13|official-a13`) to a concrete
/// image id. Pools are tried in order (installed, cached, last catalog) and, within a pool,
/// alternatives keep their manifest order, so a dedicated set still beats the official
/// fallback. A set-role token matches a catalog build by channel and Android major, because
/// its id also carries the arch, variant and build hashes. No fallback: a requirement that
/// matches nothing must be reported, not turned into a download the catalog cannot resolve.
fn pick_image(alternatives: &str, pools: &[&bdroid_proto::ImageList]) -> Option<String> {
    let required: Vec<&str> = alternatives
        .split('|')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .collect();
    for pool in pools {
        for required in &required {
            if let Some(image) = pool.images.iter().find(|image| {
                image.broken.is_none()
                    && bdroid_core::image_satisfies(
                        required,
                        &image.id,
                        &image.android,
                        &image.channel,
                    )
            }) {
                return Some(image.id.clone());
            }
        }
    }
    None
}

fn image_ready(list: &bdroid_proto::ImageList, id: &str) -> bool {
    list.images
        .iter()
        .any(|image| image.id == id && image.broken.is_none())
}

fn image_bytes(list: &bdroid_proto::ImageList, id: &str) -> u64 {
    list.images
        .iter()
        .find(|image| image.id == id)
        .map(|image| image.system_size.saturating_add(image.vendor_size))
        .unwrap_or(0)
}

fn resolve_translator(
    choice: Option<bdroid_proto::TranslatorChoice>,
) -> Option<bdroid_proto::ArmTranslator> {
    use bdroid_proto::{ArmTranslator, TranslatorChoice};
    match choice? {
        TranslatorChoice::Auto => Some(crate::translator::auto_translator().0),
        TranslatorChoice::None => Some(ArmTranslator::None),
        TranslatorChoice::Libndk => Some(ArmTranslator::Libndk),
        TranslatorChoice::Libhoudini => Some(ArmTranslator::Libhoudini),
    }
}

fn default_from_list(list: &RuntimeList, id: &str) -> Result<Option<String>, RpcError> {
    match list.runtimes.iter().find(|runtime| runtime.id == id) {
        None => Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "default runtime {id} is not installed; set another with `bdroid runtime default <id>`"
            ),
        )),
        Some(runtime) if !runtime.installed => Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "default runtime {id} is only downloaded; run `bdroid runtime install {id}` first"
            ),
        )),
        Some(runtime) => match &runtime.broken {
            Some(broken) => Err(RpcError::new(
                ErrorKind::Precondition,
                format!("default runtime {id} is broken: {broken}"),
            )),
            None => Ok(Some(id.to_owned())),
        },
    }
}

/// A new instance without an explicit mode takes the user default; `prepare`
/// without a mode keeps the instance's own.
fn resolved_mode(
    create: bool,
    requested: Option<DisplayMode>,
    default: impl FnOnce() -> Result<DisplayMode, RpcError>,
) -> Result<Option<DisplayMode>, RpcError> {
    match (create, requested) {
        (true, None) => default().map(Some),
        (_, mode) => Ok(mode),
    }
}

impl Server {
    pub(crate) fn instances(&self) -> Result<InstanceList, RpcError> {
        match self.rootd() {
            Ok(mut client) => client
                .list_instances()
                .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string())),
            // Instance files live under rootd's home (`/var/lib/bdroid`), never the
            // user's home; this fallback keeps readers working when rootd is down.
            Err(_) => list_instances(self.root_home())
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string())),
        }
    }

    /// Live names of guests that count against `max_running_instances`.
    fn running_instances(&self) -> Result<Vec<String>, RpcError> {
        let list = self.instances()?;
        let mut running = Vec::new();
        for instance in list.instances {
            if instance.broken.is_some() {
                continue;
            }
            let live = self
                .container_status(&instance.id)
                .map(|status| status.state)
                .or_else(|_| self.state(&instance.id).ok_or(()))
                .unwrap_or(InstanceState::Stopped);
            if matches!(
                live,
                InstanceState::Running | InstanceState::Starting | InstanceState::Frozen
            ) {
                running.push(instance.id);
            }
        }
        Ok(running)
    }

    /// Reserve a start slot before rootd boots the guest; the guard is released
    /// when the start finishes. `None` means the limit is off or the target is live.
    fn acquire_slot(&self, name: &str) -> Result<Option<Slot>, RpcError> {
        let config = self.user_config()?;
        if config.instance_limit_mode == InstanceLimitMode::Off || config.max_running_instances == 0
        {
            return Ok(None);
        }
        let live = self.running_instances()?;
        self.slots.acquire(
            name,
            config.instance_limit_mode,
            config.max_running_instances,
            &live,
        )
    }

    pub(crate) fn prepare_instance(
        &self,
        params: PrepareInstanceParams,
        create: bool,
    ) -> Result<PrepareInstanceResult, RpcError> {
        let runtime_id = self.resolve_runtime_id(params.runtime_id.clone())?;
        let mode = resolved_mode(create, params.mode, || {
            self.user_config().map(|user| user.default_mode)
        })?;
        let translator = resolve_translator(params.translator);
        // A missing payload fails before any root work; `create` is then a no-op.
        if let Some(translator) = translator
            && translator != bdroid_proto::ArmTranslator::None
        {
            self.ensure_translator(translator)?;
        }
        self.check_image_installed(
            params.image_system.as_deref(),
            params.image_vendor.as_deref(),
        )?;
        let mut client = self.rootd()?;
        let result = client
            .prepare_instance(PrepareInstanceParams {
                name: params.name.clone(),
                mode,
                scale: params.scale,
                runtime_id,
                // Bindings are applied by the daemon after `upgrade -o`, through the
                // dedicated `image.use` and `translator.apply` rootd calls.
                translator: None,
                image_system: None,
                image_vendor: None,
                waydroid: params.waydroid.clone(),
            })
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))?;
        let bindings = self.apply_bindings(&result.id, &params, translator);
        if let Err(error) = bindings {
            // A half-created instance is worse than no instance: remove it before returning.
            if create {
                let _ = client.delete_instance(&result.id, true);
            }
            return Err(error);
        }
        Ok(result)
    }

    /// Resolve runtime, image and translator without touching root or the network. The CLI
    /// prints this for `--dry-run` and uses it to decide what to fetch and install first.
    pub(crate) fn plan_instance(
        &self,
        params: bdroid_proto::InstancePlanParams,
    ) -> Result<bdroid_proto::InstancePlan, RpcError> {
        use bdroid_proto::{ArmTranslator, InstancePlan, PlanItem, TranslatorChoice};
        let runtime_id = self.resolve_runtime_id(params.runtime_id.clone())?;
        let runtimes = self.runtimes()?;
        let mut downloads = Vec::new();
        let mut installs = Vec::new();
        let mut errors = Vec::new();

        let runtime_note = match runtime_id.as_deref() {
            Some(id) => match runtimes.runtimes.iter().find(|runtime| runtime.id == id) {
                Some(runtime) if runtime.broken.is_some() => {
                    let broken = runtime.broken.clone().unwrap_or_default();
                    errors.push(format!("runtime {id} is broken: {broken}"));
                    format!("{id} (broken)")
                }
                Some(runtime) if runtime.installed => format!("{id} (installed)"),
                Some(runtime) if runtime.cached => {
                    installs.push(PlanItem {
                        kind: "runtime".to_owned(),
                        id: id.to_owned(),
                        bytes: runtime.size,
                    });
                    format!("{id} (cached) -> install")
                }
                Some(_) => {
                    errors.push(format!(
                        "runtime {id} is neither installed nor cached; run `bdroid runtime download {id}`"
                    ));
                    format!("{id} (missing)")
                }
                None => {
                    errors.push(format!(
                        "runtime {id} is not available; run `bdroid runtime list`"
                    ));
                    format!("{id} (missing)")
                }
            },
            None => "rootd bootstrap runtime".to_owned(),
        };

        let installed = self.images()?;
        let cached = self.cached_images()?;
        // Read-only: the last catalog fetch is enough to name the downloadable id for a
        // requirement on a host that has not downloaded anything yet.
        let catalog = crate::images::cached_catalog_images(&self.home);
        let pools = [&installed, &cached, &catalog];
        let requirements = runtime_id
            .as_deref()
            .and_then(|id| self.runtime_manifest(id))
            .map(|manifest| manifest.images)
            .filter(|images| !images.is_empty());
        let explicit = params
            .image_system
            .as_deref()
            .filter(|value| *value != "auto")
            .map(str::to_owned);
        let explicit_set = explicit.is_some();
        let (system, vendor) = match explicit {
            Some(system) => {
                // `any` is a runtime wildcard, not an image id; the set's own vendor
                // satisfies it.
                let vendor = params
                    .image_vendor
                    .clone()
                    .filter(|value| value != "any")
                    .unwrap_or_else(|| system.clone());
                (Some(system), Some(vendor))
            }
            None => match &requirements {
                Some(images) => {
                    let system = images.get("system").and_then(|value| {
                        // Keep the literal so the wildcard error below still fires.
                        if value == "any" {
                            Some(value.clone())
                        } else {
                            pick_image(value, &pools)
                        }
                    });
                    let vendor = match images.get("vendor") {
                        // A bundle with no pinned vendor accepts the set's own vendor.
                        Some(value) if value == "any" => system.clone(),
                        Some(value) => pick_image(value, &pools),
                        None => None,
                    };
                    (system, vendor)
                }
                None => (None, None),
            },
        };
        if system.as_deref() == Some("any") || vendor.as_deref() == Some("any") {
            errors.push(
                "`any` is a runtime wildcard, not an image id; pass an installed image".to_owned(),
            );
        } else if let Some(manifest) = runtime_id
            .as_deref()
            .and_then(|id| self.runtime_manifest(id))
        {
            for (kind, selected) in [("system", system.as_deref()), ("vendor", vendor.as_deref())] {
                let Some(selected) = selected else {
                    if let Some(required) =
                        requirements.as_ref().and_then(|images| images.get(kind))
                        && required != "any"
                    {
                        errors.push(format!(
                            "no installed or catalog {kind} image matches runtime {} requirement {required}; run `bdroid image list --refresh`",
                            manifest.id
                        ));
                    }
                    continue;
                };
                let meta = installed
                    .images
                    .iter()
                    .chain(cached.images.iter())
                    .chain(catalog.images.iter())
                    .find(|image| image.id == selected)
                    .map(|image| (image.android.as_str(), image.channel.as_str()));
                if let Some(message) = manifest.reject_image(kind, selected, meta) {
                    errors.push(message);
                }
            }
        }
        let image_note = if explicit_set {
            "explicit".to_owned()
        } else if requirements.is_some() {
            "runtime manifest requirements".to_owned()
        } else {
            "no runtime requirement; base images".to_owned()
        };
        let mut seen = std::collections::BTreeSet::new();
        for id in [system.as_deref(), vendor.as_deref()].into_iter().flatten() {
            // The error above already refuses a literal `any`; never plan it as a download.
            if id == "any" || !seen.insert(id.to_owned()) {
                continue;
            }
            if image_ready(&installed, id) {
                continue;
            }
            let bytes = image_bytes(&installed, id).max(image_bytes(&cached, id));
            if image_ready(&cached, id) {
                installs.push(PlanItem {
                    kind: "image".to_owned(),
                    id: id.to_owned(),
                    bytes,
                });
            } else {
                downloads.push(PlanItem {
                    kind: "image".to_owned(),
                    id: id.to_owned(),
                    bytes,
                });
                installs.push(PlanItem {
                    kind: "image".to_owned(),
                    id: id.to_owned(),
                    bytes,
                });
            }
        }

        let translator = resolve_translator(params.translator);
        let translator_reason = match params.translator {
            Some(TranslatorChoice::Auto) => crate::translator::auto_translator().1,
            Some(TranslatorChoice::None) => "disabled".to_owned(),
            Some(TranslatorChoice::Libndk) => "explicit".to_owned(),
            Some(TranslatorChoice::Libhoudini) => "explicit".to_owned(),
            None => "keep the current binding".to_owned(),
        };
        if let Some(translator) = translator
            && translator != ArmTranslator::None
            && !self.translator_cached(translator)
        {
            downloads.push(PlanItem {
                kind: "translator".to_owned(),
                id: translator.as_str().to_owned(),
                bytes: self.translator_bytes(translator),
            });
        }

        Ok(InstancePlan {
            name: params.name,
            runtime_id,
            runtime_note,
            image_system: system,
            image_vendor: vendor,
            image_note,
            translator,
            translator_reason,
            gpu_mode: params.gpu_mode,
            native_gl: params.native_gl,
            downloads,
            installs,
            errors,
        })
    }

    fn runtime_manifest(&self, id: &str) -> Option<bdroid_core::RuntimeManifest> {
        for dir in [
            runtimes_dir(self.root_home()),
            runtime_cache_dir(&self.home),
        ] {
            if let Ok(manifest) = bdroid_core::load_runtime_manifest(&dir, id) {
                return Some(manifest);
            }
        }
        None
    }

    /// Bind the requested image and translator after `prepare` ran `upgrade -o`.
    fn apply_bindings(
        &self,
        name: &str,
        params: &PrepareInstanceParams,
        translator: Option<bdroid_proto::ArmTranslator>,
    ) -> Result<(), RpcError> {
        if let Some(system) = params.image_system.as_deref() {
            let vendor = params.image_vendor.as_deref().unwrap_or(system);
            self.use_image(bdroid_proto::ImageUseParams {
                name: name.to_owned(),
                system: system.to_owned(),
                vendor: Some(vendor.to_owned()),
            })?;
        }
        if let Some(translator) = translator {
            self.translator_apply(bdroid_proto::TranslatorInstallParams {
                name: name.to_owned(),
                translator,
                source: None,
                source_home: self.home.display().to_string(),
            })?;
        }
        Ok(())
    }

    fn check_image_installed(
        &self,
        system: Option<&str>,
        vendor: Option<&str>,
    ) -> Result<(), RpcError> {
        let Some(system) = system else {
            return Ok(());
        };
        let installed = self.images()?;
        for id in [Some(system), vendor.or(Some(system))]
            .into_iter()
            .flatten()
        {
            if !installed
                .images
                .iter()
                .any(|image| image.id == id && image.broken.is_none())
            {
                return Err(RpcError::new(
                    ErrorKind::NotFound,
                    format!("image {id} is not installed"),
                )
                .with_hint(format!("run `bdroid image install {id}` first")));
            }
        }
        Ok(())
    }

    /// Requested runtime wins; otherwise the user default, if it is still healthy.
    fn resolve_runtime_id(&self, requested: Option<String>) -> Result<Option<String>, RpcError> {
        if requested.is_some() {
            return Ok(requested);
        }
        let Some(id) = self.user_config()?.runtime_default else {
            return Ok(None);
        };
        let list = self.runtimes()?;
        default_from_list(&list, &id)
    }

    fn bindings(&self, name: &str) -> Result<bdroid_proto::RuntimeSection, RpcError> {
        let record = load_instance(self.root_home(), name)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        let runtimes = runtimes_dir(self.root_home());
        if let Some(id) = &record.config.runtime_id {
            let manifest = bdroid_core::load_runtime_manifest(&runtimes, id)
                .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
            return Ok(bdroid_proto::RuntimeSection {
                python: manifest.python,
                waydroid: runtimes
                    .join(id)
                    .join(&manifest.entry)
                    .display()
                    .to_string(),
            });
        }
        if let Some(runtime) = record.config.runtime {
            return Ok(runtime);
        }
        Err(RpcError::new(
            ErrorKind::Precondition,
            format!("instance {name} has no runtime binding"),
        ))
    }

    /// Erase the guest's Android user data, keeping the instance and its bindings.
    ///
    /// The daemon checks the state before touching its own ADB server, so a refused reset
    /// leaves a running guest exactly as it was; rootd checks again before erasing.
    pub(crate) fn reset_instance(&self, name: &str) -> Result<InstanceResetResult, RpcError> {
        let status = self.container_status(name)?;
        if status.state != InstanceState::Stopped {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!(
                    "instance {name} is {:?}; stop it before erasing user data",
                    status.state
                ),
            )
            .with_hint(format!("bdroid stop {name}")));
        }
        self.stop_adb(name);
        self.stop_shell(name);
        let mut client = self.rootd()?;
        client
            .reset_instance(name)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))
    }

    pub(crate) fn delete_instance(
        &self,
        params: bdroid_proto::InstanceDeleteParams,
    ) -> Result<InstanceOpResult, RpcError> {
        // The per-instance server outlives the guest; kill it before rootd removes the
        // instance file that still names a legacy fixed port.
        self.stop_adb(&params.name);
        let mut client = self.rootd()?;
        let result = client
            .delete_instance(&params.name, params.force)
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        self.stop_shell(&params.name);
        Ok(result)
    }

    pub(crate) fn start_session(&self, name: &str) -> Result<InstanceOpResult, RpcError> {
        let name = InstanceName::new(name)
            .map_err(|e| RpcError::new(ErrorKind::InvalidParams, e.to_string()))?;
        let record = load_instance(self.root_home(), name.as_str())
            .map_err(|e| RpcError::new(ErrorKind::Precondition, e.to_string()))?;
        let slot = self.acquire_slot(name.as_str())?;
        let warning = slot.as_ref().and_then(Slot::warning);
        let runtime = self.bindings(name.as_str())?;
        let log_dir = self.home.join("logs");
        ensure_private_dir(&log_dir)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        let log = log_dir.join(format!("{}-session.log", name.as_str()));
        rotate_log(&log);

        // `session` boots Android, so it cannot run twice on one guest: the
        // running Waydroid session stays on the current shell's Wayland socket,
        // and replacing the shell leaves it on a dead socket (a black window).
        // Winit 0.30 refuses a second event loop in the same process, so the
        // shell cannot reattach; restart the guest like `stop` + `session`
        // (ADR-0035).
        if let InstanceStatus {
            state: InstanceState::Running | InstanceState::Starting | InstanceState::Frozen,
            ..
        } = self.container_status(name.as_str())?
        {
            eprintln!(
                "bdroidd: {} is already running; restarting the guest for the new session",
                name.as_str()
            );
            self.container_op(name.as_str(), false)?;
        }

        // The instance file is the source of truth for its mode; the user default
        // only picks the mode for new instances.
        let mode = record.config.display.mode;

        // The session is the operation that actually boots Android, so it must
        // also bring up the supervisor, the per-instance bridge rules and the
        // optional pointer helper. Without this, `bdroid session` alone boots a
        // guest whose DHCP is blocked by the host firewall.
        {
            let mut client = self.rootd()?;
            if let Err(error) = client
                .start_container_with_pointer(name.as_str(), self.pointer_requested(name.as_str()))
            {
                self.refresh_state(name.as_str());
                return Err(RpcError::new(ErrorKind::StartFailed, error.to_string()));
            }
        }

        self.set_state(name.as_str(), InstanceState::Starting);
        let shell = match mode {
            DisplayMode::Shell | DisplayMode::Headless => {
                match self.start_shell(name.as_str(), &record.config) {
                    Ok(shell) => Some(shell),
                    Err(error) => {
                        self.refresh_state(name.as_str());
                        return Err(error);
                    }
                }
            }
            DisplayMode::Direct => {
                self.stop_shell(name.as_str());
                None
            }
        };

        let child = match self.spawn_session(name.as_str(), &runtime, shell.as_deref(), &log) {
            Ok(child) => child,
            Err(error) => {
                self.stop_shell(name.as_str());
                self.refresh_state(name.as_str());
                return Err(error);
            }
        };
        let mut result = match self.wait_for_boot(name.as_str(), child.id()) {
            Ok(result) => result,
            Err(error) => {
                self.stop_shell(name.as_str());
                self.refresh_state(name.as_str());
                return Err(error);
            }
        };
        result.warning = warning;
        Ok(result)
    }

    fn spawn_session(
        &self,
        name: &str,
        runtime: &RuntimeSection,
        shell: Option<&str>,
        log: &Path,
    ) -> Result<Child, RpcError> {
        let out = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        self.session_command(runtime, name, shell)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| RpcError::new(ErrorKind::StartFailed, e.to_string()))
    }

    /// The guest session joins these variables and bind mounts the socket into the
    /// container. `Direct` keeps the inherited host display instead.
    pub(crate) fn session_command(
        &self,
        runtime: &RuntimeSection,
        name: &str,
        shell: Option<&str>,
    ) -> Command {
        let mut command = Command::new(&runtime.python);
        command
            .arg(&runtime.waydroid)
            .arg("-n")
            .arg(name)
            .arg("session")
            .arg("start")
            .env("WAYDROID_ROOT", self.root_home());
        if let Some(socket) = shell {
            command
                .env("XDG_RUNTIME_DIR", &self.shell_runtime)
                .env("WAYLAND_DISPLAY", socket);
        }
        // Waydroid's clipboard manager imports pyclip in this process. The shim
        // reads the host display from BDROID_HOST_* because WAYLAND_DISPLAY now
        // names the per-instance shell socket.
        if let Some(dir) = &self.python_dir {
            let mut paths = vec![dir.clone()];
            if let Some(existing) = std::env::var_os("PYTHONPATH") {
                paths.extend(std::env::split_paths(&existing));
            }
            if let Ok(paths) = std::env::join_paths(paths) {
                command.env("PYTHONPATH", paths);
            }
        }
        if let Some(display) = &self.host_wayland {
            command.env("BDROID_HOST_WAYLAND_DISPLAY", display);
        }
        if let Some(host_runtime) = &self.host_runtime {
            command.env("BDROID_HOST_XDG_RUNTIME_DIR", host_runtime);
        }
        command
    }

    fn wait_for_boot(&self, name: &str, pid: u32) -> Result<InstanceOpResult, RpcError> {
        let deadline = Instant::now() + Duration::from_secs(600);
        let started = Instant::now();
        loop {
            let status = self.container_status(name)?;
            match status.state {
                InstanceState::Running => {
                    // The guest container is up; Android may still be booting. Publish
                    // Running now so the launcher stops showing a start spinner while
                    // the window is already live, and keep waiting for the boot flag.
                    self.set_state(name, InstanceState::Running);
                    if status.boot_completed {
                        return Ok(InstanceOpResult {
                            id: name.to_owned(),
                            state: format!("running pid {pid}"),
                            warning: None,
                        });
                    }
                }
                InstanceState::Stopped | InstanceState::Frozen | InstanceState::Broken => {
                    if started.elapsed() < Duration::from_secs(15) {
                        std::thread::sleep(Duration::from_secs(1));
                        continue;
                    }
                    return Err(RpcError::new(
                        ErrorKind::StartFailed,
                        format!("session {name} is {:?}", status.state),
                    ));
                }
                _ => {}
            }
            if Instant::now() >= deadline {
                return Err(RpcError::new(
                    ErrorKind::StartFailed,
                    format!("{name} did not boot within 600s"),
                ));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn pointer_requested(&self, name: &str) -> bool {
        if self
            .keymap_path(name)
            .is_some_and(|path| profile_uses_mouse(&path))
        {
            return true;
        }
        // A per-app profile may switch in at any time; start the helper if any of
        // them needs the native relative pointer.
        self.keymap_profiles_dir(name).is_some_and(|dir| {
            std::fs::read_dir(dir).is_ok_and(|entries| {
                entries.flatten().any(|entry| {
                    let path = entry.path();
                    path.extension().and_then(|ext| ext.to_str()) == Some("json")
                        && profile_uses_mouse(&path)
                })
            })
        })
    }

    pub(crate) fn container_op(
        &self,
        name: &str,
        start: bool,
    ) -> Result<InstanceOpResult, RpcError> {
        let mut client = self.rootd()?;
        let slot = if start {
            self.acquire_slot(name)?
        } else {
            None
        };
        let warning = slot.as_ref().and_then(Slot::warning);
        self.set_state(
            name,
            if start {
                InstanceState::Starting
            } else {
                InstanceState::Stopping
            },
        );
        if start {
            let pointer = self.pointer_requested(name);
            let mut result = match client.start_container_with_pointer(name, pointer) {
                Ok(result) => result,
                Err(error) => {
                    self.refresh_state(name);
                    return Err(RpcError::new(ErrorKind::StartFailed, error.to_string()));
                }
            };
            if self.adb_enabled(name)
                && let Err(e) = self.start_adb(name)
            {
                // ADB is auxiliary: a missing binary or a full port range must not fail the
                // guest start. The user can retry with `bdroid adb start`.
                eprintln!("bdroidd: adb for {name}: {e:?}");
            }
            result.warning = warning;
            Ok(result)
        } else {
            let result = client
                .stop_container(name)
                .map_err(|e| RpcError::new(ErrorKind::State, e.to_string()))?;
            self.stop_shell(name);
            self.stop_adb(name);
            self.set_state(name, InstanceState::Stopped);
            Ok(result)
        }
    }

    pub(crate) fn container_status(&self, name: &str) -> Result<InstanceStatus, RpcError> {
        let mut client = self.rootd()?;
        client
            .container_status(name)
            .map_err(|e| RpcError::new(ErrorKind::RootdUnavailable, e.to_string()))
    }

    /// Live state for one instance: rootd's container state plus the runtime ADB port.
    pub(crate) fn instance_status(&self, name: &str) -> Result<InstanceLiveStatus, RpcError> {
        let status = self.container_status(name)?;
        let adb_port = self.read_adb_port(name).unwrap_or(0);
        let adb_ip = if adb_port == 0 {
            None
        } else {
            self.guest_ip(name).ok()
        };
        let adb_serial = adb_ip.as_ref().map(|ip| format!("{ip}:5555"));
        let record = load_instance(self.root_home(), name).ok();
        let display_mode = record.as_ref().map(|record| record.config.display.mode);
        let waydroid = record.as_ref().map(|record| record.config.waydroid.clone());
        let foreground = std::fs::read_to_string(self.foreground_path(name))
            .ok()
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty());
        Ok(InstanceLiveStatus {
            id: status.id,
            state: status.state,
            boot_completed: status.boot_completed,
            adb_port,
            display_mode,
            waydroid,
            window: self.window(name),
            adb_ip,
            adb_serial,
            foreground,
        })
    }

    /// Reopen the host window of a running, detached `shell` instance (ADR-0046).
    ///
    /// This is not `session.start`: the guest keeps running and the shell only
    /// recreates its winit window and EGL surface.
    pub(crate) fn open_window(&self, name: &str) -> Result<InstanceOpResult, RpcError> {
        let name = InstanceName::new(name)
            .map_err(|e| RpcError::new(ErrorKind::InvalidParams, e.to_string()))?;
        let name = name.as_str();
        let record = load_instance(self.root_home(), name)
            .map_err(|e| RpcError::new(ErrorKind::NotFound, e.to_string()))?;
        if record.config.display.mode != DisplayMode::Shell {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("{name} does not own a host window"),
            )
            .with_hint("only shell mode can reopen a detached window"));
        }
        let status = self.container_status(name)?;
        if status.state != InstanceState::Running {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("{name} is {:?}, not running", status.state),
            )
            .with_hint("start the instance, then open its window"));
        }
        match self.window(name) {
            Some(WindowState::Open) => {
                return Ok(InstanceOpResult {
                    id: name.to_owned(),
                    state: "open".to_owned(),
                    warning: None,
                });
            }
            Some(WindowState::Detached) => {}
            _ => {
                return Err(RpcError::new(
                    ErrorKind::Precondition,
                    format!("{name} has no detached window"),
                )
                .with_hint("only a closed shell window can be reopened"));
            }
        }
        self.open_shell_window(name)?;
        self.set_window(name, WindowState::Open);
        Ok(InstanceOpResult {
            id: name.to_owned(),
            state: "open".to_owned(),
            warning: None,
        })
    }

    /// The shell reports that the user closed its host window (ADR-0033). Open and headless
    /// states come from the daemon; this only moves a tracked window to `Detached`.
    pub(crate) fn report_window_detached(&self, name: &str) -> Result<InstanceOpResult, RpcError> {
        let name = InstanceName::new(name)
            .map_err(|e| RpcError::new(ErrorKind::InvalidParams, e.to_string()))?;
        if self.window(name.as_str()).is_none() {
            return Err(RpcError::new(
                ErrorKind::Precondition,
                format!("no host window is tracked for {}", name.as_str()),
            )
            .with_hint("the instance stopped or never had a window"));
        }
        self.set_window(name.as_str(), WindowState::Detached);
        Ok(InstanceOpResult {
            id: name.as_str().to_owned(),
            state: "detached".to_owned(),
            warning: None,
        })
    }

    /// Bring an instance to "booted, ADB connected" without restarting a live guest.
    ///
    /// `session.start` restarts a running guest (ADR-0035), so retries must not call it
    /// blindly. A stopped guest is started; a booting one is waited for; a booted one is
    /// left alone. ADB is then started and connected, which is also safe to repeat.
    pub(crate) fn ensure_instance(&self, name: &str) -> Result<EnsureResult, RpcError> {
        let status = self.container_status(name)?;
        let mut warning = None;
        let action = match status.state {
            InstanceState::Running if status.boot_completed => "already-running",
            InstanceState::Running | InstanceState::Starting => {
                self.wait_until_booted(name, Duration::from_secs(600))?;
                "waited"
            }
            _ => {
                warning = self.start_session(name)?.warning;
                "started"
            }
        };
        // The guest is up once it booted; ADB is auxiliary. A pending authorization
        // dialog or a missing adb must not turn a successful start into a failure.
        let (mut adb_port, mut adb) = (0, "disabled".to_owned());
        if self.adb_enabled(name) {
            adb = match self.start_adb(name) {
                Ok(port) => {
                    adb_port = port;
                    match self.adb_connect(name) {
                        Ok(result) => result.state,
                        Err(error) => {
                            warning = Some(adb_warning(warning, &error.message));
                            "unavailable".to_owned()
                        }
                    }
                }
                Err(error) => {
                    warning = Some(adb_warning(warning, &error.message));
                    "unavailable".to_owned()
                }
            };
        }
        let live = self.instance_status(name)?;
        Ok(EnsureResult {
            id: live.id,
            state: live.state,
            boot_completed: live.boot_completed,
            adb_port,
            action: action.to_owned(),
            adb,
            adb_ip: live.adb_ip,
            adb_serial: live.adb_serial,
            warning,
        })
    }

    fn wait_until_booted(&self, name: &str, max: Duration) -> Result<(), RpcError> {
        let deadline = Instant::now() + max;
        loop {
            let status = self.container_status(name)?;
            if status.state == InstanceState::Running && status.boot_completed {
                self.set_state(name, InstanceState::Running);
                return Ok(());
            }
            if matches!(
                status.state,
                InstanceState::Stopped | InstanceState::Frozen | InstanceState::Broken
            ) {
                self.refresh_state(name);
                return Err(RpcError::new(
                    ErrorKind::StartFailed,
                    format!("{name} became {:?} while waiting for boot", status.state),
                ));
            }
            if Instant::now() >= deadline {
                self.refresh_state(name);
                return Err(RpcError::new(
                    ErrorKind::StartFailed,
                    format!("{name} did not boot within {}s", max.as_secs()),
                ));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// Drop a failed transition from the cache: rootd is the source of truth, and a
    /// cached `Starting` would otherwise outlive the failure forever.
    fn refresh_state(&self, name: &str) {
        let state = self
            .container_status(name)
            .map(|status| status.state)
            .unwrap_or(InstanceState::Stopped);
        self.set_state(name, state);
    }

    /// The in-memory states are a cache, not the source of truth. After a daemon
    /// restart the cache is empty; ask rootd once per instance instead of
    /// reporting every running guest as stopped. In-flight transitions win, and a
    /// failed lookup stays uncached so the next list retries it.
    pub(crate) fn reconcile_states(&self, list: &mut InstanceList) {
        for instance in &mut list.instances {
            if instance.broken.is_some() {
                continue;
            }
            // The live port lives in the daemon's state file (ADR-0007); the instance
            // file keeps `port = 0` and must not be reported as the current binding.
            instance.adb_port = self.read_adb_port(&instance.id).unwrap_or(0);
            if let Some(state) = self.state(&instance.id) {
                instance.state = state;
            } else if let Ok(status) = self.container_status(&instance.id) {
                instance.state = status.state;
                self.set_state(&instance.id, status.state);
            }
            // Resolve the state first: the window fallback only trusts a live shell.
            instance.window = self.window(&instance.id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::default_from_list;
    use crate::test_support::*;
    use bdroid_proto::{
        DaemonStatus, DisplayMode, InstanceList, InstanceState, Request, RuntimeFamily,
        RuntimeInfo, RuntimeList,
    };
    use std::sync::atomic::Ordering;

    #[test]
    fn status_and_empty_list_work() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let status = server.handle(&Request::new(2, "daemon.status", None), &mut seen);
        let status: DaemonStatus = status.into_result().unwrap();
        assert_eq!(status.instances, 0);
        assert!(
            status
                .features
                .iter()
                .map(String::as_str)
                .eq(crate::FEATURES.iter().copied())
        );
        let list = server.handle(&Request::new(3, "instance.list", None), &mut seen);
        let list: InstanceList = list.into_result().unwrap();
        assert!(list.instances.is_empty());
    }

    #[test]
    fn translator_auto_resolves_once_and_none_is_explicit() {
        use bdroid_proto::{ArmTranslator, TranslatorChoice};
        let (auto, _) = crate::translator::auto_translator();
        assert_eq!(
            super::resolve_translator(Some(TranslatorChoice::Auto)),
            Some(auto)
        );
        assert_eq!(super::resolve_translator(None), None);
        assert_eq!(
            super::resolve_translator(Some(TranslatorChoice::None)),
            Some(ArmTranslator::None)
        );
    }

    #[test]
    fn explicit_modes_win_and_create_falls_back_to_the_user_default() {
        assert_eq!(
            super::resolved_mode(true, None, || Ok(DisplayMode::Direct)).unwrap(),
            Some(DisplayMode::Direct)
        );
        assert_eq!(
            super::resolved_mode(true, Some(DisplayMode::Headless), || Ok(
                DisplayMode::Direct
            ))
            .unwrap(),
            Some(DisplayMode::Headless)
        );
        assert_eq!(
            super::resolved_mode(false, None, || Ok(DisplayMode::Direct)).unwrap(),
            None
        );
    }

    #[test]
    fn create_binds_the_requested_image_and_translator() {
        use std::sync::{Arc, Mutex};
        let (server, _dir) = server();
        write_image(server.root_home(), "official-a13");
        let cache = server.home.join("cache/translators/libndk");
        std::fs::create_dir_all(cache.join("lib")).unwrap();
        std::fs::write(cache.join("lib/libndk_translation.so"), b"").unwrap();
        std::fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (stop, handle) =
            fake_rootd_calls(server.rootd_socket(), server.root_home(), calls.clone());
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.create",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "shell",
                    "scale": "stretch",
                    "translator": "libndk",
                    "image_system": "official-a13",
                    "waydroid": {},
                })),
            ),
            &mut seen,
        );
        let result: bdroid_proto::PrepareInstanceResult = response.into_result().unwrap();
        assert_eq!(result.id, "gaming");
        {
            let calls = calls.lock().unwrap();
            assert!(calls.iter().any(|call| call == "instance.prepare"));
            assert!(calls.iter().any(|call| call == "image.use"));
            assert!(calls.iter().any(|call| call == "translator.apply"));
        }
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    #[test]
    fn reset_refuses_a_running_instance_without_touching_rootd() {
        use std::sync::{Arc, Mutex};
        let (server, dir) = server();
        std::fs::create_dir_all(dir.path().join("run")).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (stop, handle) =
            fake_rootd_calls(server.rootd_socket(), server.root_home(), calls.clone());
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.reset",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            &mut seen,
        );
        let error = response.error.unwrap();
        assert_eq!(error.data.kind, bdroid_proto::ErrorKind::Precondition);
        assert!(error.message.contains("stop it before erasing"));
        assert!(
            !calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| call == "instance.reset")
        );
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    #[test]
    fn create_rolls_back_when_a_binding_fails() {
        use std::sync::{Arc, Mutex};
        let (server, _dir) = server();
        write_image(server.root_home(), "official-a13");
        std::fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (stop, handle) = fake_rootd_failing(
            server.rootd_socket(),
            server.root_home(),
            calls.clone(),
            "image.use",
        );
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.create",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "shell",
                    "scale": "stretch",
                    "image_system": "official-a13",
                    "waydroid": {},
                })),
            ),
            &mut seen,
        );
        let error = response.error.unwrap();
        assert_eq!(error.data.kind, bdroid_proto::ErrorKind::Precondition);
        assert!(error.message.contains("refused by the test rootd"));
        {
            let calls = calls.lock().unwrap();
            assert!(calls.iter().any(|call| call == "instance.prepare"));
            assert!(calls.iter().any(|call| call == "image.use"));
            assert!(calls.iter().any(|call| call == "instance.delete"));
        }
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    #[test]
    fn plan_reports_missing_images_and_cached_translators() {
        use bdroid_proto::{ArmTranslator, InstancePlanParams, TranslatorChoice};
        let (server, _dir) = server();
        write_runtime(server.root_home(), "runtime-a");
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.plan",
                Some(serde_json::json!({
                    "name": "gaming",
                    "runtime_id": "runtime-a",
                    "translator": "none",
                    "image_system": "official-a13",
                    "image_vendor": "official-a13",
                })),
            ),
            &mut seen,
        );
        let plan: bdroid_proto::InstancePlan = response.into_result().unwrap();
        assert_eq!(plan.runtime_id.as_deref(), Some("runtime-a"));
        assert_eq!(plan.translator, Some(ArmTranslator::None));
        assert_eq!(plan.downloads.len(), 1);
        assert_eq!(plan.downloads[0].kind, "image");
        assert!(plan.installs.iter().any(|item| item.id == "official-a13"));
        assert!(plan.errors.is_empty());
        let _ = InstancePlanParams::default();
        let _ = TranslatorChoice::None;
    }

    #[test]
    fn plan_resolves_an_any_vendor_to_the_system_image() {
        let (server, _dir) = server();
        write_runtime(server.root_home(), "runtime-a");
        let manifest = server.root_home().join("runtimes/runtime-a/runtime.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str("\n[images]\nsystem = \"official-a13\"\nvendor = \"any\"\n");
        std::fs::write(&manifest, text).unwrap();
        write_image(server.root_home(), "official-a13");
        let mut seen = false;
        hello(&server, &mut seen);

        for explicit in [false, true] {
            let response = server.handle(
                &Request::new(
                    2,
                    "instance.plan",
                    Some(serde_json::json!({
                        "name": "gaming",
                        "runtime_id": "runtime-a",
                        "translator": "none",
                        "image_system": if explicit { Some("official-a13") } else { None },
                        "image_vendor": if explicit { Some("any") } else { None },
                    })),
                ),
                &mut seen,
            );
            let plan: bdroid_proto::InstancePlan = response.into_result().unwrap();
            assert_eq!(plan.image_system.as_deref(), Some("official-a13"));
            assert_eq!(plan.image_vendor.as_deref(), Some("official-a13"));
            assert!(plan.downloads.is_empty(), "{:?}", plan.downloads);
            assert!(plan.installs.is_empty(), "{:?}", plan.installs);
        }
    }

    fn runtime_with_image_requirements(server: &crate::server::Server) {
        write_runtime(server.root_home(), "runtime-a");
        let manifest = server.root_home().join("runtimes/runtime-a/runtime.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str(
            "\n[images]\nsystem = \"official-a13\"\nvendor = \"nvidia-a13|official-a13\"\n",
        );
        std::fs::write(&manifest, text).unwrap();
    }

    #[test]
    fn plan_resolves_a_catalog_build_for_the_runtime_requirements() {
        let (server, _dir) = server();
        runtime_with_image_requirements(&server);
        let id = "official-x86_64-GAPPS-MAINLINE-1d79df0b17ab-91663c337013";
        write_image(server.root_home(), id);
        let mut seen = false;
        hello(&server, &mut seen);

        for explicit in [false, true] {
            let response = server.handle(
                &Request::new(
                    2,
                    "instance.plan",
                    Some(serde_json::json!({
                        "name": "gaming",
                        "runtime_id": "runtime-a",
                        "translator": "none",
                        "image_system": if explicit { Some(id) } else { None },
                        "image_vendor": if explicit { Some(id) } else { None },
                    })),
                ),
                &mut seen,
            );
            let plan: bdroid_proto::InstancePlan = response.into_result().unwrap();
            assert_eq!(plan.image_system.as_deref(), Some(id));
            assert_eq!(plan.image_vendor.as_deref(), Some(id));
            assert!(plan.errors.is_empty(), "{:?}", plan.errors);
            assert!(plan.downloads.is_empty(), "{:?}", plan.downloads);
            assert!(plan.installs.is_empty(), "{:?}", plan.installs);
        }
    }

    #[test]
    fn plan_installs_a_cached_catalog_build() {
        let (server, _dir) = server();
        runtime_with_image_requirements(&server);
        let id = "official-x86_64-VANILLA-MAINLINE-053552725bf4-91663c337013";
        write_image(&server.home.join("cache"), id);
        let mut seen = false;
        hello(&server, &mut seen);

        let response = server.handle(
            &Request::new(
                2,
                "instance.plan",
                Some(serde_json::json!({
                    "name": "gaming",
                    "runtime_id": "runtime-a",
                    "translator": "none",
                })),
            ),
            &mut seen,
        );
        let plan: bdroid_proto::InstancePlan = response.into_result().unwrap();
        assert_eq!(plan.image_system.as_deref(), Some(id));
        assert_eq!(plan.image_vendor.as_deref(), Some(id));
        assert!(plan.errors.is_empty(), "{:?}", plan.errors);
        assert!(plan.downloads.is_empty(), "{:?}", plan.downloads);
        assert_eq!(plan.installs.len(), 1, "{:?}", plan.installs);
        assert_eq!(plan.installs[0].id, id);
    }

    #[test]
    fn plan_names_a_catalog_build_before_anything_is_downloaded() {
        let (server, _dir) = server();
        runtime_with_image_requirements(&server);
        let id = "official-x86_64-GAPPS-MAINLINE-1d79df0b17ab-91663c337013";
        let cache = server.home.join("cache/images");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(
            cache.join(".catalog.json"),
            serde_json::json!({
                "schema_version": 1,
                "base": "https://ota.waydro.id",
                "arch": crate::images::host_arch(),
                "android_version": "13",
                "source": "test",
                "images": [{
                    "id": id,
                    "android": "13",
                    "variant": "GAPPS",
                    "channel": "official",
                    "size": 123,
                    "cached": false,
                }],
            })
            .to_string(),
        )
        .unwrap();
        let mut seen = false;
        hello(&server, &mut seen);

        let response = server.handle(
            &Request::new(
                2,
                "instance.plan",
                Some(serde_json::json!({
                    "name": "gaming",
                    "runtime_id": "runtime-a",
                    "translator": "none",
                })),
            ),
            &mut seen,
        );
        let plan: bdroid_proto::InstancePlan = response.into_result().unwrap();
        assert_eq!(plan.image_system.as_deref(), Some(id));
        assert_eq!(plan.image_vendor.as_deref(), Some(id));
        assert!(plan.errors.is_empty(), "{:?}", plan.errors);
        assert_eq!(plan.downloads.len(), 1, "{:?}", plan.downloads);
        assert_eq!(plan.downloads[0].id, id);
        assert_eq!(plan.installs.len(), 1, "{:?}", plan.installs);
        assert_eq!(plan.installs[0].id, id);
    }

    #[test]
    fn plan_refuses_an_image_the_runtime_does_not_accept() {
        let (server, _dir) = server();
        write_runtime(server.root_home(), "runtime-a");
        let manifest = server.root_home().join("runtimes/runtime-a/runtime.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str(
            "\n[images]\nsystem = \"official-a13\"\nvendor = \"nvidia-a13|official-a13\"\n",
        );
        std::fs::write(&manifest, text).unwrap();
        for id in ["official-a13", "nvidia-a13", "local-a13"] {
            write_image(server.root_home(), id);
        }
        // The fixture writes every set as official; make the local one actually local so the
        // test still proves that an unrelated channel is refused.
        std::fs::write(
            server.root_home().join("images/local-a13/image.toml"),
            "schema_version = 1\nid = \"local-a13\"\nandroid = \"13\"\n\
             variant = \"VANILLA\"\nchannel = \"local\"\n\
             system_sha256 = \"aa\"\nvendor_sha256 = \"bb\"\n",
        )
        .unwrap();
        let mut seen = false;
        hello(&server, &mut seen);

        for (vendor, accepted) in [
            ("nvidia-a13", true),
            ("official-a13", true),
            ("local-a13", false),
        ] {
            let response = server.handle(
                &Request::new(
                    2,
                    "instance.plan",
                    Some(serde_json::json!({
                        "name": "gaming",
                        "runtime_id": "runtime-a",
                        "translator": "none",
                        "image_system": "official-a13",
                        "image_vendor": vendor,
                    })),
                ),
                &mut seen,
            );
            let plan: bdroid_proto::InstancePlan = response.into_result().unwrap();
            assert_eq!(plan.errors.is_empty(), accepted, "{:?}", plan.errors);
            if !accepted {
                assert!(plan.errors[0].contains("requires vendor image"));
            }
        }

        let response = server.handle(
            &Request::new(
                2,
                "instance.plan",
                Some(serde_json::json!({
                    "name": "gaming",
                    "runtime_id": "runtime-a",
                    "translator": "none",
                    "image_system": "any",
                })),
            ),
            &mut seen,
        );
        let plan: bdroid_proto::InstancePlan = response.into_result().unwrap();
        assert!(
            plan.errors.iter().any(|error| error.contains("wildcard")),
            "{:?}",
            plan.errors
        );
        assert!(plan.downloads.iter().all(|item| item.id != "any"));
    }

    #[test]
    fn create_refuses_an_uninstalled_image_before_root_work() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.create",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "shell",
                    "scale": "stretch",
                    "image_system": "official-a13",
                    "waydroid": {},
                })),
            ),
            &mut seen,
        );
        let error = response.error.unwrap();
        assert_eq!(error.data.kind, bdroid_proto::ErrorKind::NotFound);
        assert!(error.hint.unwrap_or_default().contains("image install"));
    }

    #[test]
    fn instance_registry_is_read_from_disk() {
        let (server, _dir) = server();
        let id = "gaming";
        let dir = bdroid_core::instance_dir(server.root_home(), id);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new(id).unwrap());
        std::fs::write(dir.join("instance.toml"), toml::to_string(&cfg).unwrap()).unwrap();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(&Request::new(2, "instance.list", None), &mut seen);
        let list: InstanceList = response.into_result().unwrap();
        assert_eq!(list.instances.len(), 1);
        assert_eq!(list.instances[0].id, id);
    }

    #[test]
    fn the_instance_limit_counts_live_guests_and_exempts_the_target() {
        let (server, _dir) = server();
        for id in ["alpha", "beta"] {
            let dir = bdroid_core::instance_dir(server.root_home(), id);
            std::fs::create_dir_all(&dir).unwrap();
            let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new(id).unwrap());
            std::fs::write(
                dir.join(bdroid_core::INSTANCE_FILE),
                toml::to_string(&cfg).unwrap(),
            )
            .unwrap();
        }
        std::fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
        let (stop, handle) = fake_rootd(server.rootd_socket(), server.root_home());

        let mut config = bdroid_core::UserConfig {
            max_running_instances: 2,
            instance_limit_mode: bdroid_core::InstanceLimitMode::Hard,
            ..Default::default()
        };
        bdroid_core::save_user_config(&server.config, &config).unwrap();

        // Both guests are live; a third start is refused at the limit.
        let error = server.acquire_slot("gamma").unwrap_err();
        assert_eq!(error.data.kind, bdroid_proto::ErrorKind::Precondition);
        assert!(error.message.contains("2 instances"));

        // Lowering the limit below the current count blocks new starts only.
        config.max_running_instances = 1;
        bdroid_core::save_user_config(&server.config, &config).unwrap();
        assert!(server.acquire_slot("gamma").is_err());

        // The running target itself needs no new slot.
        assert!(server.acquire_slot("alpha").unwrap().is_none());

        config.max_running_instances = 2;
        config.instance_limit_mode = bdroid_core::InstanceLimitMode::Soft;
        bdroid_core::save_user_config(&server.config, &config).unwrap();
        let slot = server.acquire_slot("gamma").unwrap().unwrap();
        assert!(slot.warning().is_some());

        config.instance_limit_mode = bdroid_core::InstanceLimitMode::Off;
        bdroid_core::save_user_config(&server.config, &config).unwrap();
        assert!(server.acquire_slot("gamma").unwrap().is_none());

        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    #[test]
    fn a_per_app_mouse_profile_starts_the_pointer_helper() {
        let (server, dir) = server();
        let profiles = dir.path().join("keymaps/gaming");
        std::fs::create_dir_all(&profiles).unwrap();
        std::fs::write(
            profiles.join("com.example.game.json"),
            r#"{"version": "0.0.1", "original_size": {"width": 1280, "height": 720},
                "mappings": [{"type": "Fps", "pointer_id": 9,
                    "position": {"x": 640, "y": 360},
                    "sensitivity_x": 1.0, "sensitivity_y": 1.0,
                    "pointer": "mouse", "bind": ["KeyF"]}]}"#,
        )
        .unwrap();

        assert!(server.pointer_requested("gaming"));
    }

    #[test]
    fn list_adopts_a_running_container_after_a_restart() {
        let (server, _dir) = server();
        let id = "gaming";
        let dir = bdroid_core::instance_dir(server.root_home(), id);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new(id).unwrap());
        std::fs::write(
            dir.join(bdroid_core::INSTANCE_FILE),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();

        std::fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
        let (stop, handle) = fake_rootd(server.rootd_socket(), server.root_home());

        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(&Request::new(2, "instance.list", None), &mut seen);
        let list: InstanceList = response.into_result().unwrap();

        assert_eq!(list.instances.len(), 1);
        assert_eq!(list.instances[0].state, InstanceState::Running);
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    fn runtime(id: &str, broken: Option<&str>) -> RuntimeInfo {
        RuntimeInfo {
            id: id.to_owned(),
            family: RuntimeFamily::Nvidia,
            waydroid_version: "1.6.3".to_owned(),
            features: std::collections::BTreeMap::from([("instance-images".to_owned(), 1)]),
            tree: "cec29ae".to_owned(),
            wdn: None,
            modes: vec!["A".to_owned()],
            capabilities: vec![],
            default: false,
            instances: 0,
            installed: true,
            cached: false,
            size: 0,
            broken: broken.map(str::to_owned),
        }
    }

    #[test]
    fn resolves_the_instance_runtime_from_disk() {
        let (server, _dir) = server();
        crate::test_support::write_runtime(server.root_home(), "runtime-a");
        let instance = bdroid_core::instance_dir(server.root_home(), "gaming");
        std::fs::create_dir_all(&instance).unwrap();
        let mut cfg =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        cfg.runtime_id = Some("runtime-a".to_owned());
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let runtime = server.bindings("gaming").unwrap();
        assert!(
            runtime
                .waydroid
                .ends_with("runtimes/runtime-a/waydroid/waydroid.py")
        );
        cfg.runtime_id = None;
        cfg.runtime = Some(bdroid_proto::RuntimeSection {
            python: "/usr/bin/python3".to_owned(),
            waydroid: "/legacy/waydroid.py".to_owned(),
        });
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        assert_eq!(
            server.bindings("gaming").unwrap().waydroid,
            "/legacy/waydroid.py"
        );
        cfg.runtime = None;
        std::fs::write(
            instance.join("instance.toml"),
            toml::to_string(&cfg).unwrap(),
        )
        .unwrap();
        let error = server.bindings("gaming").unwrap_err();
        assert!(error.message.contains("no runtime binding"));
    }

    #[test]
    fn a_failed_container_start_does_not_leave_the_cached_state_starting() {
        use std::sync::{Arc, Mutex};
        let (server, _dir) = server();
        std::fs::create_dir_all(server.rootd_socket().parent().unwrap()).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let (stop, handle) = fake_rootd_failing(
            server.rootd_socket(),
            server.root_home(),
            calls,
            "container.start",
        );

        let error = server.container_op("gaming", true).unwrap_err();

        assert!(error.message.contains("refused by the test rootd"));
        assert_eq!(server.state("gaming"), Some(InstanceState::Running));
        stop.store(true, Ordering::Relaxed);
        handle.join().unwrap();
    }

    #[test]
    fn default_runtime_must_exist_and_be_healthy() {
        let list = RuntimeList {
            runtimes: vec![runtime("a", None), runtime("b", Some("bad manifest"))],
        };
        assert_eq!(default_from_list(&list, "a").unwrap(), Some("a".to_owned()));
        let missing = default_from_list(&list, "gone").unwrap_err();
        assert!(missing.message.contains("not installed"));
        let broken = default_from_list(&list, "b").unwrap_err();
        assert!(broken.message.contains("broken"));
    }
}
