// SPDX-License-Identifier: GPL-3.0-or-later
//! Instance preparation: validated `instance.toml`, adb port, dbus policy.

use bdroid_core::{InstanceName, default_config, instance_dir};
use bdroid_proto::{
    InstanceDeleteParams, InstanceOpResult, PrepareInstanceParams, PrepareInstanceResult,
};
use nix::unistd::{Uid, User};
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::server::RootdServer;
use crate::stale::{StaleMode, kill_stale};

fn write_dbus_policy(dir: &Path, name: &str) -> Result<(), bdroid_core::CoreError> {
    fs::create_dir_all(dir)?;
    fs::write(
        dir.join(format!("bdroid-{name}.conf")),
        bdroid_core::dbus_policy(name),
    )?;
    Ok(())
}

impl RootdServer {
    pub(crate) fn prepare(
        &self,
        params: &PrepareInstanceParams,
    ) -> Result<PrepareInstanceResult, bdroid_core::CoreError> {
        let name = InstanceName::new(&params.name)?;
        self.log("instance.prepare.start", name.as_str());
        self.ensure_base_cfg();
        let runtime_id = match params.runtime_id.as_deref() {
            Some(id) => {
                bdroid_core::load_runtime_manifest(&self.runtimes_dir, id).map_err(|e| {
                    bdroid_core::CoreError::Config(format!("runtime {id} is unavailable: {e}"))
                })?;
                Some(id.to_owned())
            }
            None => self.runtime.as_ref().and_then(|runtime| runtime.id.clone()),
        };
        let family = runtime_id
            .as_deref()
            .and_then(|id| bdroid_core::load_runtime_manifest(&self.runtimes_dir, id).ok())
            .map(|manifest| manifest.family);
        if let Some(mode) = params.waydroid.gpu_mode {
            self.check_gpu_assets(mode, params.waydroid.native_gl.unwrap_or(false), family)?;
        }
        if params.waydroid.native_gl == Some(true) && params.waydroid.gpu_mode.is_none() {
            return Err(bdroid_core::CoreError::Config(
                "native_gl needs an explicit gpu_mode; pass --gpu-mode nvidia-prolapse or glibc-shim"
                    .to_owned(),
            ));
        }
        let dir = instance_dir(&self.home, name.as_str());
        if let Ok(meta) = fs::symlink_metadata(&dir)
            && meta.file_type().is_symlink()
        {
            return Err(bdroid_core::CoreError::Config(format!(
                "{} is a symlink; refusing",
                dir.display()
            )));
        }
        fs::create_dir_all(&dir)?;
        // Re-prepare keeps the bindings it was not asked to change: image, translator,
        // previous runtime and the GPU mode/GL choice when the caller omitted them.
        let existing = bdroid_core::load_instance(&self.home, name.as_str())
            .ok()
            .map(|record| record.config);
        let mut config = existing.clone().unwrap_or_else(|| default_config(&name));
        config.schema_version = bdroid_core::SCHEMA_VERSION;
        if let Some(mode) = params.mode {
            config.display.mode = mode;
        }
        if let Some(scale) = params.scale {
            config.display.scale = scale;
        }
        let mut waydroid = params.waydroid.clone();
        if waydroid.gpu_mode.is_none() {
            waydroid.gpu_mode = existing
                .as_ref()
                .and_then(|existing| existing.waydroid.gpu_mode);
        }
        if waydroid.native_gl.is_none() {
            waydroid.native_gl = existing
                .as_ref()
                .and_then(|existing| existing.waydroid.native_gl);
        }
        if waydroid.gpu_mode.is_some() && waydroid.native_gl.is_none() {
            waydroid.native_gl = Some(false);
        }
        // A port belongs to a running guest, not to the instance file: create reserves
        // nothing, and the daemon allocates one when the container starts.
        config.adb.port = 0;
        config.adb.enabled = params.waydroid.adb.unwrap_or_else(|| {
            existing
                .as_ref()
                .map(|existing| existing.adb.enabled)
                .unwrap_or(true)
        });
        config.waydroid = waydroid;
        config.runtime_id = runtime_id;
        config.runtime = if config.runtime_id.is_none() {
            self.runtime
                .as_ref()
                .map(|runtime| bdroid_proto::RuntimeSection {
                    python: runtime.python.display().to_string(),
                    waydroid: runtime.waydroid.display().to_string(),
                })
        } else {
            None
        };
        if let Some(dbus_dir) = &self.dbus_dir {
            write_dbus_policy(dbus_dir, name.as_str())?;
            let _ = Command::new("systemctl").args(["reload", "dbus"]).status();
        }
        let text =
            toml::to_string(&config).map_err(|e| bdroid_core::CoreError::Toml(e.to_string()))?;
        let temporary = dir.join(".instance.toml.tmp");
        fs::write(&temporary, text)?;
        fs::rename(&temporary, dir.join(bdroid_core::INSTANCE_FILE))?;
        match self.runtime_for_config(&config) {
            Ok(runtime) => {
                self.log("instance.prepare.init", name.as_str());
                self.init_runtime(&runtime, name.as_str())?;
                // The host suspend must not freeze a guest; without a base cfg the tools
                // default is `freeze`, which looks exactly like a dead instance.
                let cfg = bdroid_core::runtime_instance_dir(&self.home, name.as_str())
                    .join("waydroid.cfg");
                if cfg.is_file() {
                    self.apply_waydroid_options(&cfg, &config.waydroid)?;
                    bdroid_core::set_cfg_value(&cfg, "waydroid", "suspend_action", "none")?;
                } else {
                    self.log("instance.suspend.no_cfg", name.as_str());
                }
                if let Some(size) = config.waydroid.data_size_mib {
                    self.prepare_data_image(name.as_str(), size)?;
                }
                // Regenerate the base prop and LXC config from the keys just written;
                // `upgrade -o` is offline and runs with the container stopped. Without it a
                // fresh guest keeps the stock ANGLE prop and the nvidia_native_gl=on request
                // is refused, and the cgroup caps never reach the first boot.
                self.upgrade_runtime(&runtime, name.as_str())?;
            }
            Err(e) if config.runtime_id.is_none() && self.runtime.is_none() => {
                let _ = e;
            }
            Err(e) => return Err(e),
        }
        self.log("instance.prepare.ok", name.as_str());
        Ok(PrepareInstanceResult {
            id: name.as_str().to_owned(),
            name: name.as_str().to_owned(),
        })
    }

    /// Describe the host NVIDIA deployment for a private root.
    ///
    /// A named instance inherits the mode from the base cfg; a fresh private root (the product
    /// uses /var/lib/bdroid) has none, so copy the stock root's base cfg once, pointing the
    /// paths at this root. The stock root is the host deployment written by waydroid-nvidia-setup.
    fn ensure_base_cfg(&self) {
        match bdroid_core::ensure_base_deployment(&self.home) {
            Ok(actions) => {
                for action in actions {
                    self.log("deployment.ensure", &action);
                }
            }
            Err(e) => self.log("deployment.ensure.failed", &e.to_string()),
        }
    }

    /// Refuse a renderer whose runtime family or host assets are absent before touching the
    /// instance tree. `family` is `None` for a legacy bootstrap runtime that has no manifest.
    fn check_gpu_assets(
        &self,
        mode: bdroid_proto::GpuMode,
        native_gl: bool,
        family: Option<bdroid_proto::RuntimeFamily>,
    ) -> Result<(), bdroid_core::CoreError> {
        use bdroid_proto::{GpuMode, RuntimeFamily};
        match (mode, family) {
            (GpuMode::Mesa, Some(RuntimeFamily::Nvidia)) => {
                return Err(bdroid_core::CoreError::Config(
                    "mesa needs a mesa runtime, but the bound runtime is an nvidia one; choose --gpu-mode nvidia-prolapse, glibc-shim or venus, or bind a mesa runtime"
                        .to_owned(),
                ));
            }
            (
                GpuMode::NvidiaProlapse | GpuMode::GlibcShim | GpuMode::Venus,
                Some(RuntimeFamily::Mesa),
            ) => {
                return Err(bdroid_core::CoreError::Config(format!(
                    "{} needs an nvidia runtime, but the bound runtime is mesa; choose --gpu-mode mesa or bind an nvidia runtime",
                    mode.as_str()
                )));
            }
            _ => {}
        }
        if native_gl && !mode.supports_native_gl() {
            return Err(bdroid_core::CoreError::Config(format!(
                "native GL is not available in {} mode; it needs nvidia-prolapse or glibc-shim",
                mode.as_str()
            )));
        }
        match mode {
            GpuMode::Mesa | GpuMode::NvidiaProlapse => Ok(()),
            GpuMode::GlibcShim => {
                self.require_guest("glibc-shim")?;
                let root = self.home.join(bdroid_core::NVIDIA_GLIBC_SHIM);
                if !root.is_dir() {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "glibc-shim needs the host root {}; run `sudo waydroid-nvidia-setup --mode glibc-shim` and then `bdroid setup` to link it, then check `bdroid gpu`",
                        root.display()
                    )));
                }
                if native_gl {
                    for relative in bdroid_core::NATIVE_GL_FRONT {
                        let path = root.join(relative);
                        if !path.is_file() {
                            return Err(bdroid_core::CoreError::Config(format!(
                                "glibc-shim native GL needs {}; re-run `sudo waydroid-nvidia-setup --mode glibc-shim`, then check `bdroid gpu`",
                                path.display()
                            )));
                        }
                    }
                }
                Ok(())
            }
            GpuMode::Venus => {
                self.require_guest("venus")?;
                let socket = Path::new(bdroid_core::VENUS_SOCKET);
                use std::os::unix::fs::FileTypeExt;
                let present = fs::metadata(socket)
                    .map(|meta| meta.file_type().is_socket())
                    .unwrap_or(false);
                if !present {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "venus needs the render socket {}; run `sudo waydroid-nvidia-setup --mode venus`, then check `bdroid gpu`",
                        socket.display()
                    )));
                }
                Ok(())
            }
        }
    }

    fn require_guest(&self, setup: &str) -> Result<(), bdroid_core::CoreError> {
        let guest = self.home.join(bdroid_core::NVIDIA_GUEST).join("guest");
        if guest.is_dir() {
            return Ok(());
        }
        Err(bdroid_core::CoreError::Config(format!(
            "{setup} GPU mode needs the guest payload {}; run `sudo waydroid-nvidia-setup --mode {setup}` and then `bdroid setup` to link it",
            guest.display()
        )))
    }

    /// Write the per-instance keys the patched runtime reads. Empty values unset a key so a
    /// re-prepare with fewer options does not keep the old cap.
    pub(crate) fn apply_waydroid_options(
        &self,
        cfg: &Path,
        options: &bdroid_proto::WaydroidOptions,
    ) -> Result<(), bdroid_core::CoreError> {
        if let Some(path) = &options.user_data
            && !path.starts_with('/')
        {
            return Err(bdroid_core::CoreError::Config(format!(
                "user_data must be an absolute path, got {path:?}"
            )));
        }
        if let Some(refresh) = options.refresh_hz
            && !(1..=1000).contains(&refresh)
        {
            return Err(bdroid_core::CoreError::Config(format!(
                "refresh must be between 1 and 1000 Hz, got {refresh}"
            )));
        }
        for (key, value) in [
            ("memory_limit", options.memory_limit_mib),
            ("memory_high", options.memory_high_mib),
            ("cpu_limit", options.cpu_limit),
            ("pids_limit", options.pids_limit),
            ("io_limit", options.io_limit_mib),
            ("width", options.width),
            ("height", options.height),
            ("lcd_density", options.lcd_density),
            ("refresh", options.refresh_hz),
            ("data_size", options.data_size_mib),
        ] {
            let value = match value {
                Some(0) => {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "{key} must be a positive integer"
                    )));
                }
                Some(value) => value.to_string(),
                None => String::new(),
            };
            bdroid_core::set_cfg_value(cfg, "waydroid", key, &value)?;
        }
        bdroid_core::set_cfg_value(
            cfg,
            "waydroid",
            "user_data",
            options.user_data.as_deref().unwrap_or(""),
        )?;
        if let Some(mode) = options.gpu_mode {
            use bdroid_proto::GpuMode;
            let native_gl = options.native_gl.unwrap_or(false);
            if native_gl && !mode.supports_native_gl() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "native GL is not available in {} mode",
                    mode.as_str()
                )));
            }
            match mode {
                GpuMode::Mesa => {
                    // No NVIDIA key at all is the stock runtime's signal for Mesa.
                    for key in [
                        "nvidia_driver_mode",
                        "nvidia_native_gl",
                        "nvidia_prolapse_install",
                        "nvidia_guest_layout",
                    ] {
                        bdroid_core::remove_cfg_value(cfg, "waydroid", key)?;
                    }
                }
                GpuMode::NvidiaProlapse | GpuMode::GlibcShim | GpuMode::Venus => {
                    let (driver, install, layout) = if mode == GpuMode::NvidiaProlapse {
                        ("nvidia-prolapse", "vendor-image", "")
                    } else if mode == GpuMode::GlibcShim {
                        ("glibc-shim", "", "2")
                    } else {
                        ("venus", "", "2")
                    };
                    for (key, value) in [
                        ("nvidia_driver_mode", driver),
                        ("nvidia_native_gl", if native_gl { "on" } else { "off" }),
                        ("nvidia_prolapse_install", install),
                        ("nvidia_guest_layout", layout),
                    ] {
                        bdroid_core::set_cfg_value(cfg, "waydroid", key, value)?;
                    }
                }
            }
        }
        // Every mode shows the whole Android display: the shell and headless sink need
        // hwcomposer's full-ui target, and direct mode needs the same target on the host
        // compositor. Without this, hwcomposer starts in closed mode (active_apps=none),
        // destroys its calibration window and never presents a frame.
        let active_apps = ("waydroid.active_apps", "Waydroid".to_owned());
        bdroid_core::update_cfg_properties(cfg, std::slice::from_ref(&active_apps), &[])?;
        // `upgrade -o` regenerates the boot props at prepare, but a plain start applies
        // the cfg without upgrading. Write the boot prop here so the next container start
        // sees full-ui even for an instance prepared by an older build.
        bdroid_core::update_prop_file(
            &cfg.with_file_name("waydroid_base.prop"),
            &[active_apps],
            &[],
        )?;
        Ok(())
    }

    pub(crate) fn delete_instance(
        &self,
        params: &InstanceDeleteParams,
        uid: u32,
    ) -> Result<InstanceOpResult, bdroid_core::CoreError> {
        let name = InstanceName::new(&params.name)?;
        let dir = instance_dir(&self.home, name.as_str());
        if !dir.is_dir() {
            return Err(bdroid_core::CoreError::NotFound(format!(
                "instance {} does not exist",
                name.as_str()
            )));
        }
        let status = self.status(name.as_str())?;
        if status.state != bdroid_proto::InstanceState::Stopped {
            if !params.force {
                return Err(bdroid_core::CoreError::Config(format!(
                    "instance {} is {:?}; stop it or pass force",
                    name.as_str(),
                    status.state
                )));
            }
            let _ = self.container(name.as_str(), false, 0, false);
        }
        let bridge = bdroid_core::instance_bridge(&self.home, name.as_str());
        if status.state == bdroid_proto::InstanceState::Stopped && bridge.is_some() {
            // A stopped instance can still have a bridge and its dnsmasq (for example after
            // an interrupted run). `container stop` runs waydroid-net.sh stop, which kills it.
            let _ = self.container(name.as_str(), false, 0, false);
        }
        // The container service is long-lived, so a stopped instance can still hold its bus
        // name. Its config is about to disappear, and the binderfs is unmounted below; retire
        // the process before either happens, and wait for the name to be released so the next
        // create does not meet a supervisor that belongs to a tree that no longer exists.
        kill_stale(self, name.as_str(), StaleMode::Delete);
        if !crate::lifecycle::wait_bus_released(name.as_str()) {
            self.log(
                "process.stale",
                &format!("{} still owns its bus name", name.as_str()),
            );
        }
        crate::shortcuts::remove(self, name.as_str(), uid);
        if bridge.is_some() {
            let _ = self.bridge_rules(name.as_str(), false);
        }
        if let Some(bridge) = bridge {
            let _ = Command::new("ip").args(["link", "del", &bridge]).status();
        }
        let binderfs = format!("/dev/binderfs-{}", name.as_str());
        let _ = Command::new("umount").args(["-l", &binderfs]).status();
        let _ = fs::remove_dir(&binderfs);
        if let Ok(entries) = fs::read_dir("/dev") {
            let suffix = format!("-{}", name.as_str());
            for entry in entries.flatten() {
                if entry.file_name().to_string_lossy().ends_with(&suffix) {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
        if let Some(dbus_dir) = &self.dbus_dir {
            let policy = dbus_dir.join(format!("bdroid-{}.conf", name.as_str()));
            if policy.exists() {
                fs::remove_file(policy)?;
                if nix::unistd::geteuid().is_root() {
                    let _ = Command::new("systemctl").args(["reload", "dbus"]).status();
                }
            }
        }
        let _ = fs::remove_file(self.home.join(".octets").join(name.as_str()));
        // A crash can leave the data image mounted after the guest is gone; clear it before
        // the tree (and the image inside it) is removed.
        let _ = self.unmount_data_image(name.as_str());
        fs::remove_dir_all(&dir)?;
        let runtime_dir = bdroid_core::runtime_instance_dir(&self.home, name.as_str());
        for mount in [
            runtime_dir.join("rootfs/vendor/waydroid.prop"),
            runtime_dir.join("rootfs/vendor"),
            runtime_dir.join("rootfs"),
        ] {
            let _ = Command::new("umount").arg("-l").arg(mount).status();
        }
        let _ = fs::remove_dir_all(&runtime_dir);
        if let Ok(Some(user)) = User::from_uid(Uid::from_raw(uid)) {
            let data = user
                .dir
                .join(".local/share")
                .join(format!("waydroid-{}", name.as_str()));
            let _ = fs::remove_dir_all(data);
        }
        self.log("instance.delete", name.as_str());
        Ok(InstanceOpResult {
            id: name.as_str().to_owned(),
            state: "deleted".to_owned(),
            warning: None,
        })
    }
    pub(crate) fn validate_instance_images(
        &self,
        config: &bdroid_proto::InstanceConfig,
    ) -> Result<(), bdroid_core::CoreError> {
        let (Some(system), Some(vendor)) = (
            config.image_system.as_deref(),
            config.image_vendor.as_deref(),
        ) else {
            return Ok(());
        };
        for id in [system, vendor] {
            bdroid_core::load_image_manifest(&self.images_dir, id)?;
            for file in ["system.img", "vendor.img"] {
                let path = self.images_dir.join(id).join(file);
                let meta = fs::symlink_metadata(&path)?;
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return Err(bdroid_core::CoreError::Config(format!(
                        "image {id} has no regular {file}"
                    )));
                }
            }
        }
        for file in ["system.img", "vendor.img"] {
            let view = bdroid_core::runtime_instance_dir(&self.home, &config.instance.name)
                .join(".bdroid-images")
                .join(file);
            if !view.is_file() {
                return Err(bdroid_core::CoreError::Config(format!(
                    "image view for {} is missing {file}; run bdroid image use again",
                    config.instance.name
                )));
            }
        }
        Ok(())
    }

    pub(crate) fn install_adb_key(&self, name: &str) -> Result<(), bdroid_core::CoreError> {
        let Some(uid) = self.allow.iter().copied().find(|uid| *uid != 0) else {
            return Ok(());
        };
        let Some(user) = User::from_uid(Uid::from_raw(uid)).ok().flatten() else {
            return Ok(());
        };
        let public = user.dir.join(".android/adbkey.pub");
        if !public.is_file() {
            self.generate_adb_key(&user)?;
        }
        let key = fs::read_to_string(&public)?;
        let data = user
            .dir
            .join(".local/share")
            .join(format!("waydroid-{name}"))
            .join("data/misc/adb");
        fs::create_dir_all(&data)?;
        let path = data.join("adb_keys");
        fs::write(&path, key)?;
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o640))?;
        let _ = Command::new("chown")
            .arg(format!("{uid}:2000"))
            .arg(&path)
            .status();
        self.log("adb.key", &format!("{}", path.display()));
        Ok(())
    }

    /// `adb keygen` runs as the seated user: the private key must stay user-owned because the
    /// CLI and Android tooling read it as that user. The guest sees only the public half.
    fn generate_adb_key(&self, user: &User) -> Result<(), bdroid_core::CoreError> {
        let dir = user.dir.join(".android");
        fs::create_dir_all(&dir)?;
        let _ = Command::new("chown")
            .arg(format!("{}:{}", user.uid.as_raw(), user.gid.as_raw()))
            .arg(&dir)
            .status();
        let status = Command::new("runuser")
            .args(["-u", user.name.as_str(), "--", "adb", "keygen"])
            .arg(dir.join("adbkey"))
            .status()
            .map_err(|error| {
                bdroid_core::CoreError::Config(format!(
                    "cannot generate an adb key: {error}; install android-tools (adb)"
                ))
            })?;
        if !status.success() {
            return Err(bdroid_core::CoreError::Config(
                "adb keygen failed; install android-tools (adb) so the host can authorize ADB"
                    .to_owned(),
            ));
        }
        self.log("adb.keygen", &format!("{}", dir.join("adbkey").display()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::install_runtime;
    use crate::test_support::*;
    use bdroid_proto::{DisplayMode, WindowScale};
    use bdroid_proto::{ErrorKind, PrepareInstanceResult, Request};

    #[test]
    fn seeds_a_private_base_cfg_from_the_host_deployment() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        let stock = dir.path().join("stock");
        std::fs::create_dir_all(stock.join("images")).unwrap();
        std::fs::create_dir_all(home.join("images")).unwrap();
        std::fs::write(
            stock.join("waydroid.cfg"),
            "[waydroid]\nimages_path = /var/lib/waydroid/images\nnvidia_driver_mode = nvidia-prolapse\n",
        )
        .unwrap();
        let actions = bdroid_core::ensure_base_deployment_from(&home, &stock).unwrap();
        let text = std::fs::read_to_string(home.join("waydroid.cfg")).unwrap();
        assert!(text.contains(&format!("images_path = {}/images", home.display())));
        assert!(text.contains("nvidia_driver_mode = nvidia-prolapse"));
        assert_eq!(actions.len(), 1);
    }

    #[test]
    fn prepare_writes_a_validated_instance_file() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "shell",
                    "scale": "fit"
                })),
            ),
            1000,
            &mut seen,
        );
        let prepared: PrepareInstanceResult = response.into_result().unwrap();
        assert_eq!(prepared.id, "gaming");
        let record = bdroid_core::load_instance(server.home(), "gaming").unwrap();
        assert_eq!(record.config.display.mode, DisplayMode::Shell);
        assert_eq!(record.config.display.scale, WindowScale::Fit);
        let list = bdroid_core::list_instances(server.home()).unwrap();
        assert_eq!(list.instances.len(), 1);
    }

    #[test]
    fn prepare_without_display_fields_keeps_them() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let first = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "headless",
                    "scale": "fit",
                    "waydroid": {"width": 1280, "height": 720, "lcd_density": 240}
                })),
            ),
            1000,
            &mut seen,
        );
        assert!(first.error.is_none());
        // Clients send the section they already hold when they only change display mode
        // or scale; the server replaces it as a whole.
        let second = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({
                    "name": "gaming",
                    "waydroid": {"width": 1280, "height": 720, "lcd_density": 240}
                })),
            ),
            1000,
            &mut seen,
        );
        assert!(second.error.is_none());
        let record = bdroid_core::load_instance(server.home(), "gaming").unwrap();
        assert_eq!(record.config.display.mode, DisplayMode::Headless);
        assert_eq!(record.config.display.scale, WindowScale::Fit);
        assert_eq!(record.config.waydroid.width, Some(1280));
        assert_eq!(record.config.waydroid.height, Some(720));
        assert_eq!(record.config.waydroid.lcd_density, Some(240));

        // A present section replaces the stored one, so clearing a field survives.
        let cleared = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({"name": "gaming", "waydroid": {}})),
            ),
            1000,
            &mut seen,
        );
        assert!(cleared.error.is_none());
        let record = bdroid_core::load_instance(server.home(), "gaming").unwrap();
        assert_eq!(record.config.waydroid, Default::default());
    }

    #[test]
    fn prepare_binds_the_requested_runtime() {
        let dir = tempfile::tempdir().unwrap();
        let runtimes = dir.path().join("runtimes");
        install_runtime(&write_bundle(dir.path(), "runtime-a", false), &runtimes).unwrap();
        let home = dir.path().join("home");
        let server = RootdServer::new(home.clone(), dir.path().join("run/rootd.sock"), vec![1000])
            .with_runtimes_dir(runtimes);
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "shell",
                    "scale": "fit",
                    "runtime_id": "runtime-a"
                })),
            ),
            1000,
            &mut seen,
        );
        // The host-only init step fails on this fixture; the binding is written first.
        assert!(response.error.is_some());
        let record = bdroid_core::load_instance(&home, "gaming").unwrap();
        assert_eq!(record.config.runtime_id.as_deref(), Some("runtime-a"));
        assert!(record.config.runtime.is_none());
    }

    #[test]
    fn delete_removes_the_instance_tree_and_policy() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path().join("home");
        let dbus = temp.path().join("dbus");
        std::fs::create_dir_all(&dbus).unwrap();
        let id = "gaming";
        let dir = bdroid_core::instance_dir(&home, id);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = bdroid_core::default_config(&bdroid_core::InstanceName::new(id).unwrap());
        std::fs::write(dir.join("instance.toml"), toml::to_string(&cfg).unwrap()).unwrap();
        std::fs::write(dbus.join("bdroid-gaming.conf"), "<busconfig/>").unwrap();
        let server = RootdServer::new(
            home.clone(),
            temp.path().join("run/rootd.sock"),
            vec![4_000_000],
        )
        .with_dbus_dir(dbus.clone());
        let mut seen = false;
        let hello = Request::new(
            1,
            "hello",
            Some(serde_json::json!({"client": "test", "protocol": bdroid_proto::PROTOCOL_VERSION})),
        );
        server.handle(&hello, 4_000_000, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.delete",
                Some(serde_json::json!({"name": "gaming", "force": false})),
            ),
            4_000_000,
            &mut seen,
        );
        let result: bdroid_proto::InstanceOpResult = response.into_result().unwrap();
        assert_eq!(result.state, "deleted");
        assert!(!dir.exists());
        assert!(!dbus.join("bdroid-gaming.conf").exists());
        let missing = server.handle(
            &Request::new(
                3,
                "instance.delete",
                Some(serde_json::json!({"name": "gaming"})),
            ),
            4_000_000,
            &mut seen,
        );
        assert!(missing.error.unwrap().message.contains("does not exist"));
    }

    #[test]
    fn prepare_refuses_an_unknown_runtime_id() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "shell",
                    "scale": "fit",
                    "runtime_id": "missing"
                })),
            ),
            1000,
            &mut seen,
        );
        let error = response.error.unwrap();
        assert_eq!(error.data.kind, ErrorKind::Precondition);
        assert!(error.message.contains("runtime missing is unavailable"));
        assert!(!bdroid_core::instance_dir(server.home(), "gaming").exists());
    }

    #[test]
    fn writes_a_dbus_policy_for_each_instance() {
        let dir = tempfile::tempdir().unwrap();
        write_dbus_policy(dir.path(), "live").unwrap();
        let policy = std::fs::read_to_string(dir.path().join("bdroid-live.conf")).unwrap();
        assert!(policy.contains("id.waydro.Container-live"));
        assert!(policy.contains("user=\"root\""));
    }

    #[test]
    fn applies_waydroid_options_to_the_instance_cfg() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("waydroid.cfg");
        let prop = dir.path().join("waydroid_base.prop");
        std::fs::write(&cfg, "[waydroid]\nfoo = 1\n").unwrap();
        std::fs::write(&prop, "ro.hardware.egl=angle\n").unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let server = crate::RootdServer::new(home, dir.path().join("run/sock"), vec![1000]);
        server
            .apply_waydroid_options(
                &cfg,
                &bdroid_proto::WaydroidOptions {
                    memory_limit_mib: Some(1024),
                    memory_high_mib: Some(768),
                    cpu_limit: Some(2),
                    pids_limit: Some(512),
                    io_limit_mib: Some(64),
                    width: Some(1280),
                    height: Some(720),
                    lcd_density: Some(240),
                    refresh_hz: Some(120),
                    data_size_mib: Some(2048),
                    user_data: None,
                    gpu_mode: Some(bdroid_proto::GpuMode::NvidiaProlapse),
                    native_gl: Some(true),
                    adb: None,
                },
            )
            .unwrap();
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(text.contains("waydroid.active_apps = Waydroid"), "{text}");
        for (key, value) in [
            ("memory_limit", "1024"),
            ("memory_high", "768"),
            ("cpu_limit", "2"),
            ("pids_limit", "512"),
            ("io_limit", "64"),
            ("width", "1280"),
            ("height", "720"),
            ("lcd_density", "240"),
            ("refresh", "120"),
            ("data_size", "2048"),
            ("nvidia_driver_mode", "nvidia-prolapse"),
            ("nvidia_native_gl", "on"),
            ("nvidia_prolapse_install", "vendor-image"),
        ] {
            assert!(text.contains(&format!("{key} = {value}")), "{text}");
        }
        assert!(text.contains("user_data ="));
        assert!(text.contains("foo = 1"));
        // A plain start applies the cfg without `upgrade -o`; the boot prop must already
        // carry full-ui or direct mode gets no window until the next prepare.
        let prop_text = std::fs::read_to_string(&prop).unwrap();
        assert!(
            prop_text.contains("waydroid.active_apps=Waydroid"),
            "{prop_text}"
        );
        assert!(prop_text.contains("ro.hardware.egl=angle"), "{prop_text}");
        for options in [
            bdroid_proto::WaydroidOptions {
                memory_limit_mib: Some(0),
                ..Default::default()
            },
            bdroid_proto::WaydroidOptions {
                memory_high_mib: Some(0),
                ..Default::default()
            },
            bdroid_proto::WaydroidOptions {
                refresh_hz: Some(1001),
                ..Default::default()
            },
        ] {
            assert!(server.apply_waydroid_options(&cfg, &options).is_err());
        }
        server
            .apply_waydroid_options(&cfg, &Default::default())
            .unwrap();
        let text = std::fs::read_to_string(&cfg).unwrap();
        assert!(text.contains("waydroid.active_apps = Waydroid"), "{text}");
    }

    #[test]
    fn writes_glibc_and_venus_cfg_keys() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("waydroid.cfg");
        std::fs::write(&cfg, "[waydroid]\nnvidia_prolapse_install = vendor-image\n").unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let server = crate::RootdServer::new(home, dir.path().join("run/sock"), vec![1000]);
        for (mode, native_gl, driver, gl) in [
            (bdroid_proto::GpuMode::GlibcShim, false, "glibc-shim", "off"),
            (bdroid_proto::GpuMode::GlibcShim, true, "glibc-shim", "on"),
            (bdroid_proto::GpuMode::Venus, false, "venus", "off"),
            (
                bdroid_proto::GpuMode::NvidiaProlapse,
                false,
                "nvidia-prolapse",
                "off",
            ),
            (
                bdroid_proto::GpuMode::NvidiaProlapse,
                true,
                "nvidia-prolapse",
                "on",
            ),
        ] {
            server
                .apply_waydroid_options(
                    &cfg,
                    &bdroid_proto::WaydroidOptions {
                        gpu_mode: Some(mode),
                        native_gl: Some(native_gl),
                        ..Default::default()
                    },
                )
                .unwrap();
            let text = std::fs::read_to_string(&cfg).unwrap();
            assert!(
                text.contains(&format!("nvidia_driver_mode = {driver}")),
                "{text}"
            );
            assert!(text.contains(&format!("nvidia_native_gl = {gl}")), "{text}");
            if mode == bdroid_proto::GpuMode::NvidiaProlapse {
                assert!(
                    text.contains("nvidia_prolapse_install = vendor-image"),
                    "{text}"
                );
                assert!(!text.contains("nvidia_guest_layout = 2"), "{text}");
            } else {
                assert!(
                    !text.contains("nvidia_prolapse_install = vendor-image"),
                    "{text}"
                );
                assert!(text.contains("nvidia_guest_layout = 2"), "{text}");
            }
        }
        // Mesa is the absence of every NVIDIA key, including one left by a previous mode.
        server
            .apply_waydroid_options(
                &cfg,
                &bdroid_proto::WaydroidOptions {
                    gpu_mode: Some(bdroid_proto::GpuMode::Mesa),
                    ..Default::default()
                },
            )
            .unwrap();
        let text = std::fs::read_to_string(&cfg).unwrap();
        for key in [
            "nvidia_driver_mode",
            "nvidia_native_gl",
            "nvidia_prolapse_install",
            "nvidia_guest_layout",
        ] {
            assert!(!text.contains(key), "{key}: {text}");
        }
        for mode in [bdroid_proto::GpuMode::Mesa, bdroid_proto::GpuMode::Venus] {
            let error = server
                .apply_waydroid_options(
                    &cfg,
                    &bdroid_proto::WaydroidOptions {
                        gpu_mode: Some(mode),
                        native_gl: Some(true),
                        ..Default::default()
                    },
                )
                .unwrap_err();
            assert!(error.to_string().contains("native GL"), "{error}");
        }
    }

    #[test]
    fn gpu_mode_must_match_the_runtime_family() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let server = crate::RootdServer::new(home, dir.path().join("run/sock"), vec![1000]);
        let error = server
            .check_gpu_assets(
                bdroid_proto::GpuMode::Mesa,
                false,
                Some(bdroid_proto::RuntimeFamily::Nvidia),
            )
            .unwrap_err();
        assert!(error.to_string().contains("mesa runtime"), "{error}");
        let error = server
            .check_gpu_assets(
                bdroid_proto::GpuMode::NvidiaProlapse,
                false,
                Some(bdroid_proto::RuntimeFamily::Mesa),
            )
            .unwrap_err();
        assert!(error.to_string().contains("nvidia runtime"), "{error}");
        server
            .check_gpu_assets(
                bdroid_proto::GpuMode::Mesa,
                false,
                Some(bdroid_proto::RuntimeFamily::Mesa),
            )
            .unwrap();
    }

    #[test]
    fn refuses_missing_gpu_mode_assets() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir_all(&home).unwrap();
        let server = crate::RootdServer::new(home.clone(), dir.path().join("run/sock"), vec![1000]);

        let error = server
            .check_gpu_assets(bdroid_proto::GpuMode::GlibcShim, false, None)
            .unwrap_err();
        assert!(error.to_string().contains("guest payload"), "{error}");
        std::fs::create_dir_all(home.join("nv/guest")).unwrap();
        let error = server
            .check_gpu_assets(bdroid_proto::GpuMode::GlibcShim, false, None)
            .unwrap_err();
        assert!(error.to_string().contains("nvidia-glibc-shim"), "{error}");
        std::fs::create_dir_all(home.join("nvidia-glibc-shim")).unwrap();
        server
            .check_gpu_assets(bdroid_proto::GpuMode::GlibcShim, false, None)
            .unwrap();
        let error = server
            .check_gpu_assets(bdroid_proto::GpuMode::GlibcShim, true, None)
            .unwrap_err();
        assert!(error.to_string().contains("libEGL_nvnative.so"), "{error}");
        for relative in bdroid_core::NATIVE_GL_FRONT {
            let path = home.join("nvidia-glibc-shim").join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        server
            .check_gpu_assets(bdroid_proto::GpuMode::GlibcShim, true, None)
            .unwrap();
        std::fs::remove_dir_all(home.join("nv/guest")).unwrap();
        let error = server
            .check_gpu_assets(bdroid_proto::GpuMode::Venus, false, None)
            .unwrap_err();
        assert!(error.to_string().contains("guest payload"), "{error}");
    }

    #[test]
    fn prepare_reserves_no_adb_port() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({"name": "gaming", "mode": "shell", "scale": "stretch"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none());
        let record = bdroid_core::load_instance(server.home(), "gaming").unwrap();
        assert!(record.config.adb.enabled);
        assert_eq!(record.config.adb.port, 0);
    }

    #[test]
    fn prepare_can_disable_adb() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({
                    "name": "gaming",
                    "mode": "shell",
                    "scale": "stretch",
                    "waydroid": {"adb": false}
                })),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none());
        let record = bdroid_core::load_instance(server.home(), "gaming").unwrap();
        assert!(!record.config.adb.enabled);
        assert_eq!(record.config.adb.port, 0);
    }

    #[test]
    fn prepare_keeps_bindings_it_was_not_asked_to_change() {
        let (server, _dir) = server();
        let mut config =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        config.waydroid.gpu_mode = Some(bdroid_proto::GpuMode::GlibcShim);
        config.waydroid.native_gl = Some(true);
        config.adb.enabled = false;
        config.translator = bdroid_proto::ArmTranslator::Libndk;
        config.image_system = Some("official-a13".to_owned());
        config.image_vendor = Some("nvidia-a13".to_owned());
        config.previous_runtime_id = Some("stock-multi-old".to_owned());
        let dir = bdroid_core::instance_dir(server.home(), "gaming");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join(bdroid_core::INSTANCE_FILE),
            toml::to_string(&config).unwrap(),
        )
        .unwrap();

        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({"name": "gaming", "mode": "shell", "scale": "stretch"})),
            ),
            1000,
            &mut seen,
        );
        assert!(response.error.is_none());
        let record = bdroid_core::load_instance(server.home(), "gaming").unwrap();
        assert_eq!(
            record.config.waydroid.gpu_mode,
            Some(bdroid_proto::GpuMode::GlibcShim)
        );
        assert_eq!(record.config.waydroid.native_gl, Some(true));
        assert!(!record.config.adb.enabled);
        assert_eq!(
            record.config.translator,
            bdroid_proto::ArmTranslator::Libndk
        );
        assert_eq!(record.config.image_system.as_deref(), Some("official-a13"));
        assert_eq!(record.config.image_vendor.as_deref(), Some("nvidia-a13"));
        assert_eq!(
            record.config.previous_runtime_id.as_deref(),
            Some("stock-multi-old")
        );
        assert_eq!(record.config.schema_version, bdroid_core::SCHEMA_VERSION);
    }

    #[test]
    fn prepare_rejects_path_like_names() {
        let (server, _dir) = server();
        let mut seen = false;
        hello(&server, &mut seen);
        let response = server.handle(
            &Request::new(
                2,
                "instance.prepare",
                Some(serde_json::json!({"name": "../escape", "mode": "shell", "scale": "stretch"})),
            ),
            1000,
            &mut seen,
        );
        assert_eq!(response.error.unwrap().data.kind, ErrorKind::Precondition);
        assert!(!server.home().join("escape").exists());
    }
}
