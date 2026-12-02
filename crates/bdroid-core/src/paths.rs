// SPDX-License-Identifier: GPL-3.0-or-later
//! Default home/runtime/socket paths and private-directory creation.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::error::CoreError;
use crate::instance::INSTANCE_FILE;

pub fn user_home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn home() -> PathBuf {
    if let Some(value) = std::env::var_os("BDROID_HOME") {
        return PathBuf::from(value);
    }
    user_home().join(".local/share/bdroid")
}

/// User-owned Waydroid data root for one instance (`/data` inside the guest).
pub fn waydroid_data_dir(user_home: &Path, name: &str) -> PathBuf {
    user_home
        .join(".local/share")
        .join(format!("waydroid-{name}"))
        .join("data")
}

/// Native tombstones written by the guest; readable without root.
pub fn waydroid_tombstones_dir(user_home: &Path, name: &str) -> PathBuf {
    waydroid_data_dir(user_home, name).join("tombstones")
}

/// dnsmasq lease file for the instance bridge. The path is fixed by the guest
/// network script, so it is readable while the daemon is down.
///
/// shortcut: the daemon's `--lease-dir` test override is not reflected here;
/// thread it through the daemon if it ever becomes product configuration.
pub fn waydroid_lease_file(name: &str) -> PathBuf {
    PathBuf::from("/var/lib/misc").join(format!("dnsmasq.waydroid-{name}.leases"))
}

pub fn runtime_dir() -> PathBuf {
    if let Some(value) = std::env::var_os("BDROID_RUNTIME_DIR") {
        return PathBuf::from(value);
    }
    if let Some(value) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(value).join("bdroid");
    }
    home().join("run")
}

pub fn socket_path() -> PathBuf {
    std::env::var_os("BDROID_SOCKET")
        .map(PathBuf::from)
        .unwrap_or_else(|| runtime_dir().join("bdroidd.sock"))
}

/// Per-instance relative-pointer socket owned by rootd's helper; the shell writes
/// fixed `dx/dy/buttons` datagrams here.
pub fn pointer_socket_path(name: &str) -> PathBuf {
    PathBuf::from("/run/bdroid/pointer").join(format!("{name}.sock"))
}

pub fn instances_dir(home: &Path) -> PathBuf {
    home.join("instances")
}

/// Root-owned stores holding installed bundles.
pub fn runtimes_dir(home: &Path) -> PathBuf {
    home.join("runtimes")
}

pub fn images_dir(home: &Path) -> PathBuf {
    home.join("images")
}

/// Unprivileged artifacts downloaded by the daemon, one directory per kind.
pub fn cache_dir(home: &Path) -> PathBuf {
    home.join("cache")
}

pub fn image_cache_dir(home: &Path) -> PathBuf {
    cache_dir(home).join("images")
}

pub fn runtime_cache_dir(home: &Path) -> PathBuf {
    cache_dir(home).join("runtimes")
}

pub fn translator_cache_dir(home: &Path) -> PathBuf {
    cache_dir(home).join("translators")
}

/// Interrupted transfers live under each cache root and are safe to resume or delete.
pub fn partial_dir(cache: &Path) -> PathBuf {
    cache.join(".partial")
}

/// Root-owned runtime state for a named instance (`$WAYDROID_ROOT/<name>`: cfg, lxc,
/// rootfs, logs). Product metadata (`instance.toml`) stays under `instances_dir`.
pub fn runtime_instance_dir(home: &Path, id: &str) -> PathBuf {
    home.join(id)
}

pub fn instance_dir(home: &Path, id: &str) -> PathBuf {
    instances_dir(home).join(id)
}

pub fn instance_file(home: &Path, id: &str) -> PathBuf {
    instance_dir(home, id).join(INSTANCE_FILE)
}

/// Whether an installed image or runtime id is safe to join to a directory.
/// Hidden ids are refused because the catalog listings skip them.
pub fn valid_artifact_id(id: &str) -> bool {
    !id.is_empty() && !id.starts_with('.') && !id.contains('/') && !id.contains('\\')
}

/// Root-owned product store: installed runtimes/images and the per-instance roots.
pub const ROOT_HOME: &str = "/var/lib/bdroid";

/// Host GPU inventory read by `doctor`, `preflight` and `gpu` without root.
pub const HOST_DRI: &str = "/dev/dri";
pub const HOST_DRM: &str = "/sys/class/drm";
pub const NVIDIA_VERSION: &str = "/proc/driver/nvidia/version";

/// Rootd publishes the installed per-bridge rules next to its socket so unprivileged
/// `doctor` can read them without netfilter access.
pub fn firewall_status_path(run_dir: &Path) -> PathBuf {
    run_dir.join("firewall.json")
}

/// Host-staged NVIDIA assets seeded into a private root: the glibc-shim link and the
/// waydroid-nvidia guest payload (`nv/guest`).
pub const NVIDIA_GLIBC_SHIM: &str = "nvidia-glibc-shim";
pub const NVIDIA_GUEST: &str = "nv";
/// Relative native-GL front files under the glibc-shim root, for both ABIs.
pub const NATIVE_GL_FRONT: [&str; 4] = [
    "vendor/lib/egl/libEGL_nvnative.so",
    "vendor/lib/egl/libGLESv2_nvnative.so",
    "vendor/lib64/egl/libEGL_nvnative.so",
    "vendor/lib64/egl/libGLESv2_nvnative.so",
];
/// The host Venus render server socket (fixed by waydroid-nvidia).
pub const VENUS_SOCKET: &str = "/run/waydroid-venus/venus.sock";
/// The waydroid-nvidia installation root: packaged tools, release bundle and assets.
pub const NVIDIA_SETUP: &str = "/usr/lib/waydroid-nvidia";
/// Host-wide vendor-image state; `install.json` is the record `vendor_image.py` writes.
pub const NVIDIA_VENDOR_STATE: &str = "/var/lib/waydroid-nvidia/vendor-image";
/// The user unit that runs the Venus render server.
pub const VENUS_SERVICE: &str = "/usr/lib/systemd/user/wd-venus.service";

pub fn free_space(path: &Path) -> Result<u64, CoreError> {
    let stats = nix::sys::statvfs::statvfs(path).map_err(|e| {
        CoreError::Config(format!("cannot read free space of {}: {e}", path.display()))
    })?;
    Ok(stats
        .blocks_available()
        .saturating_mul(stats.fragment_size()))
}

/// Refuse an install that cannot fit on the target filesystem.
pub fn ensure_disk_space(path: &Path, needed: u64, what: &str) -> Result<(), CoreError> {
    let available = free_space(path)?;
    if needed > available {
        return Err(CoreError::Config(format!(
            "not enough disk space for {what}: need {needed} bytes, {available} available at {}",
            path.display()
        )));
    }
    Ok(())
}

/// Create `dir` with mode 0700. The caller is responsible for the parent layout.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{ensure_disk_space, free_space, valid_artifact_id};

    #[test]
    fn artifact_ids_cannot_escape_their_store() {
        for id in ["official-a13", "blackdroid-nvidia-0.0.0"] {
            assert!(valid_artifact_id(id), "{id}");
        }
        for id in ["", ".", "..", ".staging", "../escape", "a/b", "a\\b"] {
            assert!(!valid_artifact_id(id), "{id:?}");
        }
    }

    #[test]
    fn disk_space_preflight_compares_need_with_available() {
        let dir = tempfile::tempdir().unwrap();
        assert!(free_space(dir.path()).unwrap() > 0);
        ensure_disk_space(dir.path(), 1, "test image").unwrap();
        let error = ensure_disk_space(dir.path(), u64::MAX, "test image").unwrap_err();
        assert!(error.to_string().contains("not enough disk space"));
    }
}
