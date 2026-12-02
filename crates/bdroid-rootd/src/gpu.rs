// SPDX-License-Identifier: GPL-3.0-or-later
//! Host-wide GPU mode switch through the installed `waydroid-nvidia` tools.
//!
//! One vendor image and the staged roots are shared by every instance, so a switch stops
//! every guest (the caller does that through the daemon), runs the packaged tool sequence,
//! then updates the base cfg and every NVIDIA instance to the new mode. Nothing is started.

use crate::config::Runtime;
use crate::server::RootdServer;
use bdroid_core::{
    CoreError, HOST_DRI, HOST_DRM, NVIDIA_GUEST, NVIDIA_SETUP, STOCK_ROOT, VENUS_SERVICE,
    cfg_value, ensure_base_deployment, gpu::write_mode_cfg, set_cfg_value, update_prop_file,
};
use bdroid_proto::{GpuMode, RuntimeFamily};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const STOCK_CFG: &str = "/var/lib/waydroid/waydroid.cfg";
const STOCK_LXC: &str = "/var/lib/waydroid/lxc";
const STOCK_CONTAINER: &str = "waydroid";

const GUEST_LIBS: [&str; 10] = [
    "vendor/lib/hw/vulkan.virtio.so",
    "vendor/lib/egl/libEGL_angle.so",
    "vendor/lib/egl/libGLESv1_CM_angle.so",
    "vendor/lib/egl/libGLESv2_angle.so",
    "vendor/lib64/hw/vulkan.virtio.so",
    "vendor/lib64/egl/libEGL_angle.so",
    "vendor/lib64/egl/libGLESv1_CM_angle.so",
    "vendor/lib64/egl/libGLESv2_angle.so",
    "vendor/lib64/libgbm_mesa_wrapper.so",
    "vendor/lib64/hw/hwcomposer.waydroid.so",
];
const GUEST_BINS: [&str; 1] = ["system/bin/surfaceflinger"];

/// A refused precondition (exit 3) or a tool/filesystem failure (exit 1).
#[derive(Debug)]
pub enum SwitchError {
    Refused(String),
    Failed(String),
}

impl fmt::Display for SwitchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(message) | Self::Failed(message) => f.write_str(message),
        }
    }
}

impl From<CoreError> for SwitchError {
    fn from(value: CoreError) -> Self {
        Self::Failed(value.to_string())
    }
}

impl From<std::io::Error> for SwitchError {
    fn from(value: std::io::Error) -> Self {
        Self::Failed(value.to_string())
    }
}

fn refused(message: impl Into<String>) -> SwitchError {
    SwitchError::Refused(message.into())
}

fn failed(message: impl Into<String>) -> SwitchError {
    SwitchError::Failed(message.into())
}

/// Switch the shared vendor image/staged roots and every configured NVIDIA instance.
pub fn switch(
    home: &Path,
    runtimes: &Path,
    images: &Path,
    mode: GpuMode,
    native_gl: Option<bool>,
) -> Result<Vec<String>, SwitchError> {
    if mode == GpuMode::Mesa {
        return Err(refused(
            "mesa is a per-instance runtime family, not a host-wide waydroid-nvidia mode; \
             create the instance with --gpu-mode mesa instead",
        ));
    }
    require_host()?;
    require_stopped(home)?;
    ensure_base_deployment(home)?;
    require_shared_vendor(home)?;

    let native_gl = match mode {
        GpuMode::Venus if native_gl == Some(true) => {
            return Err(refused(
                "venus has no GL driver of its own (GLES is ANGLE on Venus); use --native-gl off",
            ));
        }
        GpuMode::Venus => false,
        _ => native_gl.unwrap_or_else(|| {
            cfg_value(&home.join("waydroid.cfg"), "waydroid", "nvidia_native_gl").as_deref()
                == Some("on")
        }),
    };

    let targets = targets(home, runtimes, images, mode)?;
    run_mode(mode, native_gl)?;

    let gl = match cfg_value(Path::new(STOCK_CFG), "waydroid", "nvidia_native_gl").as_deref() {
        Some("on") => true,
        Some("off") => false,
        _ => native_gl,
    };
    let base = home.join("waydroid.cfg");
    let original_base = fs::read_to_string(&base).ok();
    write_mode_cfg(&base, mode, gl)?;
    if let Some(node) = cfg_value(Path::new(STOCK_CFG), "waydroid", "drm_device") {
        set_cfg_value(&base, "waydroid", "drm_device", &node)?;
    }

    let server = RootdServer::new(home.to_path_buf(), PathBuf::new(), Vec::new())
        .with_runtimes_dir(runtimes.to_path_buf())
        .with_images_dir(images.to_path_buf());
    if let Err(error) = apply_targets(&server, &targets, home, mode, gl) {
        if let Some(text) = original_base {
            let _ = fs::write(&base, text);
        }
        return Err(error);
    }

    Ok(vec![
        format!("host gpu mode: {}", mode.as_str()),
        format!("updated {} nvidia instance(s)", targets.len()),
    ])
}

/// The NVIDIA host, the package and the target mode's assets.
fn require_host() -> Result<(), SwitchError> {
    let report = bdroid_core::gpu::report();
    if !report
        .renderers
        .iter()
        .any(|renderer| renderer.driver.as_deref() == Some("nvidia"))
    {
        return Err(refused(
            "no NVIDIA render node under /dev/dri; the waydroid-nvidia modes need the NVIDIA driver",
        ));
    }
    let modeset =
        fs::read_to_string("/sys/module/nvidia_drm/parameters/modeset").unwrap_or_default();
    if modeset.trim() != "Y" {
        return Err(refused(format!(
            "nvidia-drm.modeset is not enabled (got: {}); add nvidia_drm.modeset=1 and reboot",
            if modeset.trim().is_empty() {
                "missing"
            } else {
                modeset.trim()
            }
        )));
    }
    let native = Path::new(NVIDIA_SETUP).join("native");
    for (path, what) in [
        (
            native.join("packaging/native/vendor_image.py"),
            "vendor_image.py",
        ),
        (
            native.join("packaging/native/glibc_shim.py"),
            "glibc_shim.py",
        ),
        (native.join("dev/driver-mode"), "driver-mode"),
        (
            native.join("release/BUILD-RECORD.json"),
            "the release bundle",
        ),
        (Path::new(NVIDIA_SETUP).join("guest"), "the guest payload"),
    ] {
        if !path.exists() {
            return Err(refused(format!(
                "{what} is missing at {}; reinstall the waydroid-nvidia package",
                path.display()
            )));
        }
    }
    if !Path::new(STOCK_CFG).is_file() {
        return Err(refused(format!(
            "{STOCK_CFG} is missing; initialize Waydroid and install waydroid-nvidia first"
        )));
    }
    if !Path::new(VENUS_SERVICE).is_file() {
        return Err(failed(format!(
            "{VENUS_SERVICE} is missing; reinstall the waydroid-nvidia package"
        )));
    }
    Ok(())
}

/// The tools swap the stock vendor file; every unbound instance must resolve that same file.
fn require_shared_vendor(home: &Path) -> Result<(), SwitchError> {
    let live = home.join("images/vendor.img");
    if !live.exists() {
        return Ok(());
    }
    let stock = cfg_value(Path::new(STOCK_CFG), "waydroid", "images_path")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(STOCK_ROOT).join("images"))
        .join("vendor.img");
    if same_file(&live, &stock) {
        return Ok(());
    }
    Err(refused(format!(
        "{} is not the shared vendor image ({}); remove it and run `bdroid setup` to link \
         the host image again",
        live.display(),
        stock.display()
    )))
}

fn same_file(left: &Path, right: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(left), fs::metadata(right)) {
        (Ok(left), Ok(right)) => left.dev() == right.dev() && left.ino() == right.ino(),
        _ => false,
    }
}

/// The tools refuse a running container; check both the stock install and every bdroid one.
fn require_stopped(home: &Path) -> Result<(), SwitchError> {
    if let Some(state) = lxc_state(Path::new(STOCK_LXC), STOCK_CONTAINER)?
        && state != "STOPPED"
    {
        return Err(refused(format!(
            "the stock Waydroid container is {state}; stop it first \
             (waydroid session stop; sudo systemctl stop waydroid-container)"
        )));
    }
    let entries = match fs::read_dir(bdroid_core::instances_dir(home)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') || !bdroid_core::instance_file(home, &name).is_file() {
            continue;
        }
        let dir = bdroid_core::runtime_instance_dir(home, &name).join("lxc");
        if let Some(state) = lxc_state(&dir, &format!("waydroid-{name}"))?
            && state != "STOPPED"
        {
            return Err(refused(format!(
                "instance {name} is {state}; stop it first (bdroid stop {name})"
            )));
        }
    }
    Ok(())
}

fn lxc_state(dir: &Path, container: &str) -> Result<Option<String>, SwitchError> {
    let output = match Command::new("lxc-info")
        .arg("-P")
        .arg(dir)
        .arg("-n")
        .arg(container)
        .arg("-sH")
        .output()
    {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(failed("lxc-info is required; install lxc"));
        }
        Err(error) => return Err(error.into()),
    };
    Ok(output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned()))
}

/// One instance file and its runtime cfg, with the text needed to put it back.
#[derive(Debug)]
struct Target {
    name: String,
    config: bdroid_proto::InstanceConfig,
    runtime: Runtime,
    toml: PathBuf,
    cfg: PathBuf,
    original_toml: String,
    original_cfg: Option<String>,
}

fn targets(
    home: &Path,
    runtimes: &Path,
    images: &Path,
    mode: GpuMode,
) -> Result<Vec<Target>, SwitchError> {
    let server = RootdServer::new(home.to_path_buf(), PathBuf::new(), Vec::new())
        .with_runtimes_dir(runtimes.to_path_buf())
        .with_images_dir(images.to_path_buf());
    let shared_vendor = home.join("images/vendor.img");
    let entries = match fs::read_dir(bdroid_core::instances_dir(home)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut targets = Vec::new();
    for entry in entries {
        let entry = entry?;
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        let Ok(record) = bdroid_core::load_instance(home, &name) else {
            continue;
        };
        let family = record
            .config
            .runtime_id
            .as_deref()
            .and_then(|id| bdroid_core::load_runtime_manifest(runtimes, id).ok())
            .map(|manifest| manifest.family);
        let explicit = record.config.waydroid.gpu_mode;
        let nvidia_mode = explicit.is_some_and(|mode| mode != GpuMode::Mesa);
        if family == Some(RuntimeFamily::Mesa) && nvidia_mode {
            return Err(refused(format!(
                "instance {name} requests an NVIDIA mode but binds a mesa runtime; fix its binding first"
            )));
        }
        if family == Some(RuntimeFamily::Nvidia) && explicit == Some(GpuMode::Mesa) {
            return Err(refused(format!(
                "instance {name} binds an nvidia runtime but requests mesa; fix its binding first"
            )));
        }
        let affected = family == Some(RuntimeFamily::Nvidia)
            || (family != Some(RuntimeFamily::Mesa) && nvidia_mode);
        let cfg = bdroid_core::runtime_instance_dir(home, &name).join("waydroid.cfg");
        if !affected {
            if mode == GpuMode::NvidiaProlapse && shares_vendor(&cfg, &shared_vendor) {
                return Err(refused(format!(
                    "instance {name} is not an NVIDIA instance but uses the shared vendor image; \
                     bind it to its own image (bdroid image use) before switching the host to nvidia-prolapse"
                )));
            }
            continue;
        }
        if record.config.image_vendor.is_some() {
            return Err(refused(format!(
                "instance {name} has its own vendor image binding; a host-wide switch only \
                 changes the shared vendor image. Rebind it to the shared image first"
            )));
        }
        let runtime = server.runtime_for_config(&record.config).map_err(|error| {
            refused(format!(
                "instance {name} has no usable runtime ({error}); fix it before switching"
            ))
        })?;
        let toml = bdroid_core::instance_file(home, &name);
        let original_toml = fs::read_to_string(&toml)?;
        let original_cfg = cfg
            .is_file()
            .then(|| fs::read_to_string(&cfg))
            .transpose()?;
        targets.push(Target {
            name,
            config: record.config,
            runtime,
            toml,
            cfg,
            original_toml,
            original_cfg,
        });
    }
    Ok(targets)
}

fn shares_vendor(cfg: &Path, shared_vendor: &Path) -> bool {
    let Some(images) = cfg_value(cfg, "waydroid", "images_path") else {
        return false;
    };
    let vendor = Path::new(&images).join("vendor.img");
    match (fs::canonicalize(&vendor), fs::canonicalize(shared_vendor)) {
        (Ok(vendor), Ok(shared)) => vendor == shared,
        _ => false,
    }
}

/// The per-mode sequence from `waydroid-nvidia-setup`, minus starting any container.
fn run_mode(mode: GpuMode, native_gl: bool) -> Result<(), SwitchError> {
    let native = Path::new(NVIDIA_SETUP).join("native");
    let bundle = native.join("release");
    let gl = if native_gl { "on" } else { "off" };
    match mode {
        GpuMode::NvidiaProlapse => {
            let (zip, channel) = prolapse_assets()?;
            let mut tool = python(&native.join("packaging/native/vendor_image.py"), true);
            tool.arg("install")
                .arg("--zip")
                .arg(zip)
                .arg("--channel")
                .arg(channel)
                .args(["--native-gl", gl]);
            run(tool, "vendor_image.py install")
        }
        GpuMode::GlibcShim => {
            check_guest()?;
            let mut check = python(&native.join("packaging/native/glibc_shim.py"), true);
            check
                .arg("check")
                .arg("--bundle")
                .arg(&bundle)
                .args(["--native-gl", gl]);
            run(check, "glibc_shim.py check")?;
            restore_official(&native)?;
            copy_guest()?;
            let mut stage = python(&native.join("packaging/native/glibc_shim.py"), true);
            stage
                .arg("stage")
                .arg("--bundle")
                .arg(&bundle)
                .args(["--native-gl", gl]);
            if let Some(tag) = package_tag(&native) {
                stage.args(["--tag", &tag]);
            }
            run(stage, "glibc_shim.py stage")?;
            let mut apply = python(&native.join("dev/driver-mode"), false);
            apply.args(["apply", "glibc-shim", "--native-gl", gl]);
            run(apply, "driver-mode apply glibc-shim")
        }
        GpuMode::Venus => {
            check_guest()?;
            restore_official(&native)?;
            venus_vendor_ready()?;
            copy_guest()?;
            let mut apply = python(&native.join("dev/driver-mode"), false);
            apply.args(["apply", "venus", "--native-gl", "off"]);
            run(apply, "driver-mode apply venus")
        }
        GpuMode::Mesa => Ok(()),
    }
}

fn prolapse_assets() -> Result<(PathBuf, PathBuf), SwitchError> {
    let dir = Path::new(NVIDIA_SETUP).join("vendor");
    let mut zips = Vec::new();
    let mut channels = Vec::new();
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) => {
            return Err(refused(format!(
                "{} is unreadable ({error}); reinstall the waydroid-nvidia package",
                dir.display()
            )));
        }
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("waydroid-nvidia-vendor-x86_64-") && name.ends_with(".zip") {
            zips.push(entry.path());
        }
        if name.starts_with("waydroid-nvidia-vendor-ota-") && name.ends_with(".json") {
            channels.push(entry.path());
        }
    }
    if zips.len() == 1 && channels.len() == 1 {
        return Ok((zips.remove(0), channels.remove(0)));
    }
    Err(refused(format!(
        "{} must hold exactly one vendor image zip and one channel JSON (has {} and {}); \
         reinstall the waydroid-nvidia package",
        dir.display(),
        zips.len(),
        channels.len()
    )))
}

fn restore_official(native: &Path) -> Result<(), SwitchError> {
    let mut tool = python(&native.join("packaging/native/vendor_image.py"), true);
    tool.arg("restore-official");
    run(tool, "vendor_image.py restore-official")
}

fn check_guest() -> Result<(), SwitchError> {
    let guest = Path::new(NVIDIA_SETUP).join("guest");
    for relative in GUEST_LIBS.into_iter().chain(GUEST_BINS) {
        let path = guest.join(relative);
        if !path.is_file() {
            return Err(failed(format!(
                "the guest payload is missing {}; reinstall the waydroid-nvidia package",
                path.display()
            )));
        }
    }
    Ok(())
}

fn copy_guest() -> Result<(), SwitchError> {
    let guest = Path::new(NVIDIA_SETUP).join("guest");
    let target = Path::new(STOCK_ROOT).join(NVIDIA_GUEST).join("guest");
    for relative in GUEST_LIBS.into_iter().chain(GUEST_BINS) {
        let destination = target.join(relative);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(guest.join(relative), &destination)?;
    }
    Ok(())
}

fn venus_vendor_ready() -> Result<(), SwitchError> {
    let images = cfg_value(Path::new(STOCK_CFG), "waydroid", "images_path")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(STOCK_ROOT).join("images"));
    let vendor = images.join("vendor.img");
    let output = match Command::new("debugfs")
        .args(["-R", "stat /lib64/hw/gralloc.minigbm_gbm_mesa.so"])
        .arg(&vendor)
        .output()
    {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(failed("debugfs is required; install e2fsprogs"));
        }
        Err(error) => return Err(error.into()),
    };
    if String::from_utf8_lossy(&output.stdout).contains("Inode:") {
        return Ok(());
    }
    Err(refused(format!(
        "{} has no minigbm AIDL gralloc; run `sudo waydroid init -f` (apps and data are kept), \
         then retry",
        vendor.display()
    )))
}

fn package_tag(native: &Path) -> Option<String> {
    let text = fs::read_to_string(native.join("PACKAGED")).ok()?;
    text.lines().find_map(|line| {
        line.strip_prefix("waydroid-nvidia packaged install ")
            .map(str::to_owned)
    })
}

fn python(script: &Path, isolated: bool) -> Command {
    let mut command = Command::new("python3");
    if isolated {
        command.arg("-I");
    }
    command.arg(script).env("LC_ALL", "C");
    command.env_remove("LANGUAGE");
    command
}

fn run(mut command: Command, what: &str) -> Result<(), SwitchError> {
    let status = command.status()?;
    if status.success() {
        return Ok(());
    }
    Err(failed(format!(
        "{what} failed (exit {status}); the reason is in its output above"
    )))
}

fn apply_targets(
    server: &RootdServer,
    targets: &[Target],
    home: &Path,
    mode: GpuMode,
    native_gl: bool,
) -> Result<(), SwitchError> {
    let images = home.join("images");
    for (index, target) in targets.iter().enumerate() {
        let mut config = target.config.clone();
        config.waydroid.gpu_mode = Some(mode);
        config.waydroid.native_gl = Some(native_gl);
        let text = toml::to_string(&config).map_err(|error| CoreError::Toml(error.to_string()))?;
        let write = || -> Result<(), CoreError> {
            let temporary = target.toml.with_extension("toml.tmp");
            fs::write(&temporary, text)?;
            fs::rename(&temporary, &target.toml)?;
            if target.original_cfg.is_some() {
                set_cfg_value(
                    &target.cfg,
                    "waydroid",
                    "images_path",
                    &images.display().to_string(),
                )?;
                write_mode_cfg(&target.cfg, mode, native_gl)?;
                if let Some(node) = cfg_value(Path::new(STOCK_CFG), "waydroid", "drm_device") {
                    set_cfg_value(&target.cfg, "waydroid", "drm_device", &node)?;
                }
                server.upgrade_runtime(&target.runtime, &target.name)?;
            }
            Ok(())
        };
        if let Err(error) = write() {
            for target in &targets[..=index] {
                let _ = fs::write(&target.toml, &target.original_toml);
                if let Some(original) = &target.original_cfg {
                    let _ = fs::write(&target.cfg, original);
                    let _ = server.upgrade_runtime(&target.runtime, &target.name);
                }
            }
            return Err(failed(format!(
                "instance {} was not updated: {error}",
                target.name
            )));
        }
    }
    Ok(())
}

/// Keep the node the guest allocates on in step with the host. A driver reload or a GPU
/// swap can renumber renderD*; the cfg and the boot prop would keep the old path, and the
/// runtime trusts an explicit `drm_device` instead of resolving it by vendor. Resolve by
/// the runtime family, keep a current match, and write both the cfg key and the prop that
/// gralloc reads. Returns the key and old/new value when something changed.
pub(crate) fn pin_render_node(
    cfg: &Path,
    family: Option<RuntimeFamily>,
) -> Result<Option<(&'static str, String, String)>, CoreError> {
    let nodes = bdroid_core::gpu::renderers(Path::new(HOST_DRI), Path::new(HOST_DRM));
    pin_render_node_with(cfg, family, &nodes)
}

fn pin_render_node_with(
    cfg: &Path,
    family: Option<RuntimeFamily>,
    nodes: &[bdroid_proto::GpuRenderer],
) -> Result<Option<(&'static str, String, String)>, CoreError> {
    if !cfg.is_file() {
        return Ok(None);
    }
    let Some(family) = family else {
        return Ok(None);
    };
    let current = cfg_value(cfg, "waydroid", "drm_device");
    let Some(node) = bdroid_core::gpu::render_node(family, current.as_deref(), nodes) else {
        return Ok(None);
    };
    let target = format!("/dev/dri/{node}");
    let mut change = None;
    if current.as_deref() != Some(target.as_str()) {
        set_cfg_value(cfg, "waydroid", "drm_device", &target)?;
        change = Some((
            "drm_device",
            current.unwrap_or_else(|| "unset".to_owned()),
            target.clone(),
        ));
    }
    let prop = cfg.with_file_name("waydroid_base.prop");
    if prop.is_file() {
        let text = fs::read_to_string(&prop)?;
        let prop_current = text
            .lines()
            .find_map(|line| line.strip_prefix("gralloc.gbm.device="))
            .map(str::to_owned);
        if prop_current.as_deref() != Some(target.as_str()) {
            update_prop_file(&prop, &[("gralloc.gbm.device", target.clone())], &[])?;
            if change.is_none() {
                change = Some((
                    "gralloc.gbm.device",
                    prop_current.unwrap_or_else(|| "unset".to_owned()),
                    target,
                ));
            }
        }
    }
    Ok(change)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::install_runtime;
    use crate::test_support::write_bundle;
    use bdroid_proto::GpuRenderer;

    fn plan(dir: &Path, image_vendor: Option<&str>) -> Result<Vec<Target>, SwitchError> {
        let runtimes = dir.join("runtimes");
        let home = dir.join("home");
        install_runtime(&write_bundle(dir, "test-runtime", false), &runtimes).unwrap();
        let mut config =
            bdroid_core::default_config(&bdroid_core::InstanceName::new("gaming").unwrap());
        config.runtime_id = Some("test-runtime".to_owned());
        config.image_vendor = image_vendor.map(str::to_owned);
        let instance = bdroid_core::instance_dir(&home, "gaming");
        fs::create_dir_all(&instance).unwrap();
        fs::write(
            instance.join(bdroid_core::INSTANCE_FILE),
            toml::to_string(&config).unwrap(),
        )
        .unwrap();
        targets(&home, &runtimes, &home.join("images"), GpuMode::GlibcShim)
    }

    #[test]
    fn an_nvidia_instance_is_a_switch_target() {
        let dir = tempfile::tempdir().unwrap();
        let targets = plan(dir.path(), None).unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].name, "gaming");
    }

    #[test]
    fn an_isolated_vendor_image_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let error = plan(dir.path(), Some("official-a13")).unwrap_err();
        assert!(
            error.to_string().contains("vendor image binding"),
            "{error}"
        );
    }

    #[test]
    fn a_stale_render_node_is_repinned_in_the_cfg_and_boot_prop() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("waydroid.cfg");
        let prop = dir.path().join("waydroid_base.prop");
        fs::write(&cfg, "[waydroid]\ndrm_device = /dev/dri/renderD199\n").unwrap();
        fs::write(&prop, "gralloc.gbm.device=/dev/dri/renderD199\n").unwrap();
        let nodes = [
            GpuRenderer {
                node: "renderD128".to_owned(),
                driver: Some("i915".to_owned()),
            },
            GpuRenderer {
                node: "renderD129".to_owned(),
                driver: Some("nvidia".to_owned()),
            },
        ];
        let change = pin_render_node_with(&cfg, Some(RuntimeFamily::Nvidia), &nodes).unwrap();
        assert_eq!(
            change,
            Some((
                "drm_device",
                "/dev/dri/renderD199".to_owned(),
                "/dev/dri/renderD129".to_owned()
            ))
        );
        let text = fs::read_to_string(&cfg).unwrap();
        assert!(text.contains("drm_device = /dev/dri/renderD129"), "{text}");
        let prop_text = fs::read_to_string(&prop).unwrap();
        assert!(
            prop_text.contains("gralloc.gbm.device=/dev/dri/renderD129"),
            "{prop_text}"
        );
    }

    #[test]
    fn a_current_render_node_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = dir.path().join("waydroid.cfg");
        let prop = dir.path().join("waydroid_base.prop");
        fs::write(&cfg, "[waydroid]\ndrm_device = /dev/dri/renderD128\n").unwrap();
        fs::write(&prop, "gralloc.gbm.device=/dev/dri/renderD128\n").unwrap();
        let nodes = [GpuRenderer {
            node: "renderD128".to_owned(),
            driver: Some("nvidia".to_owned()),
        }];
        assert_eq!(
            pin_render_node_with(&cfg, Some(RuntimeFamily::Nvidia), &nodes).unwrap(),
            None
        );
        let text = fs::read_to_string(&cfg).unwrap();
        assert!(text.contains("drm_device = /dev/dri/renderD128"), "{text}");
    }
}
