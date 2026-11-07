// SPDX-License-Identifier: GPL-3.0-or-later
//! Per-instance data image: creation, fsck, grow and crash cleanup.

use crate::RootdServer;
use nix::unistd::{Uid, User};
use std::fs;
use std::process::Command;

/// `(source, target)` pairs from `/proc/self/mounts`, with the space escape decoded.
fn parse_mounts(table: &str) -> impl Iterator<Item = (&str, String)> {
    table.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let source = words.next()?;
        let target = words.next()?.replace("\\040", " ");
        Some((source, target))
    })
}

/// The file behind `/dev/loopN`, or `None` for a non-loop source.
fn loop_backing_file(source: &str) -> Option<String> {
    let name = std::path::Path::new(source).file_name()?.to_str()?;
    if !name.starts_with("loop") {
        return None;
    }
    std::fs::read_to_string(format!("/sys/block/{name}/loop/backing_file"))
        .ok()
        .map(|file| file.trim().to_owned())
}

/// Mount targets served from `image`, found through the loop backing file rather than the
/// runtime's state file: a crash leaves the mount but not the state or the guest.
fn mounts_from_image(
    image: &std::path::Path,
    table: &str,
    backing: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let real = fs::canonicalize(image).unwrap_or_else(|_| image.to_path_buf());
    parse_mounts(table)
        .filter_map(|(source, target)| {
            let file = backing(source)?;
            let file = fs::canonicalize(&file).unwrap_or_else(|_| std::path::PathBuf::from(file));
            (file == real).then_some(target)
        })
        .collect()
}

/// Is the filesystem at least one block short of the file? 64 KiB is the largest ext4
/// block, so a smaller gap is alignment slack, not a resize that never happened.
fn needs_resize(have: u64, fs_bytes: Option<u64>) -> bool {
    fs_bytes.is_none_or(|bytes| have.saturating_sub(bytes) > 65_536)
}

/// The ext4 size in bytes reported by `dumpe2fs -h`, or `None` if it cannot be read.
fn parse_dumpe2fs(text: &str) -> Option<u64> {
    let mut blocks = None;
    let mut size = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "Block count" => blocks = value.trim().parse::<u64>().ok(),
            "Block size" => size = value.trim().parse::<u64>().ok(),
            _ => {}
        }
    }
    Some(blocks? * size?)
}

/// The filesystem's own size; a failed resize leaves the file larger than the filesystem.
fn filesystem_bytes(image: &std::path::Path) -> Option<u64> {
    let output = Command::new("dumpe2fs")
        .arg("-h")
        .arg(image)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_dumpe2fs(&String::from_utf8_lossy(&output.stdout))
}

impl RootdServer {
    /// Clear loop mounts served from the instance's data image. A host crash leaves the
    /// mount but not the guest, and the next start must not fail on it.
    pub(crate) fn unmount_data_image(&self, name: &str) -> Result<(), bdroid_core::CoreError> {
        let image = bdroid_core::runtime_instance_dir(&self.home, name).join("data.img");
        let Ok(table) = fs::read_to_string("/proc/self/mounts") else {
            return Ok(());
        };
        for mountpoint in mounts_from_image(&image, &table, loop_backing_file) {
            let mut detached = false;
            for lazy in [false, true] {
                let mut command = Command::new("umount");
                if lazy {
                    command.arg("-l");
                }
                let _ = command.arg(&mountpoint).status();
                let table = fs::read_to_string("/proc/self/mounts").unwrap_or_default();
                if mounts_from_image(&image, &table, loop_backing_file).is_empty() {
                    detached = true;
                    break;
                }
            }
            if !detached {
                return Err(bdroid_core::CoreError::Config(format!(
                    "cannot unmount data image {} from {}",
                    image.display(),
                    mountpoint
                )));
            }
        }
        Ok(())
    }

    /// `e2fsck -p`; 0 is clean and 1 means the check corrected errors.
    fn fsck_data_image(&self, image: &std::path::Path) -> Result<(), bdroid_core::CoreError> {
        let status = Command::new("e2fsck")
            .arg("-p")
            .arg(image)
            .status()
            .map_err(bdroid_core::CoreError::Io)?;
        if matches!(status.code(), Some(0) | Some(1)) {
            return Ok(());
        }
        Err(bdroid_core::CoreError::Config(format!(
            "e2fsck failed for {} (exit {:?}); back up the image or remove it to start fresh",
            image.display(),
            status.code()
        )))
    }

    /// Force a check before a resize: `resize2fs` refuses a filesystem that was mounted
    /// after its last check, and a preen check does not refresh that timestamp. 1 means
    /// errors were corrected.
    fn force_fsck_data_image(&self, image: &std::path::Path) -> Result<(), bdroid_core::CoreError> {
        let status = Command::new("e2fsck")
            .args(["-f", "-p"])
            .arg(image)
            .status()
            .map_err(bdroid_core::CoreError::Io)?;
        if matches!(status.code(), Some(0) | Some(1)) {
            return Ok(());
        }
        Err(bdroid_core::CoreError::Config(format!(
            "e2fsck -f failed for {} (exit {:?}); back up the image or remove it to start fresh",
            image.display(),
            status.code()
        )))
    }

    /// Grow the image and its filesystem. ext4 cannot shrink online, so a smaller
    /// `data_size` only warns; truncating the file would corrupt the filesystem. The
    /// filesystem is measured rather than assumed to fill the file, because a failed
    /// resize leaves the file at the new size with the old filesystem.
    fn grow_data_image(
        &self,
        image: &std::path::Path,
        size_mb: u32,
    ) -> Result<(), bdroid_core::CoreError> {
        let want = u64::from(size_mb) * 1024 * 1024;
        let mut have = fs::metadata(image)?.len();
        if have < want {
            fs::OpenOptions::new()
                .write(true)
                .open(image)?
                .set_len(want)?;
            have = want;
        } else if have > want {
            self.log(
                "container",
                &format!(
                    "data image {} is {} MiB, larger than data_size {size_mb} MiB; keeping it",
                    image.display(),
                    have / (1024 * 1024)
                ),
            );
        }
        if !needs_resize(have, filesystem_bytes(image)) {
            return Ok(());
        }
        self.force_fsck_data_image(image)?;
        let status = Command::new("resize2fs")
            .arg(image)
            .status()
            .map_err(bdroid_core::CoreError::Io)?;
        if !status.success() {
            return Err(bdroid_core::CoreError::Config(format!(
                "resize2fs failed for {}",
                image.display()
            )));
        }
        self.log(
            "container",
            &format!(
                "grew data image {} to {} MiB",
                image.display(),
                have / (1024 * 1024)
            ),
        );
        Ok(())
    }

    /// Create the fixed-size data image and put the ADB key inside it before the runtime
    /// starts: the runtime mounts the image over the data dir, so a key written to the dir
    /// first would be hidden. A pre-existing non-empty data dir is not hidden silently
    /// (only this product's own ADB key staging is replaced). A crash-time mount is cleared
    /// first, and an existing image is checked and grown to `data_size`.
    pub(crate) fn prepare_data_image(
        &self,
        name: &str,
        size_mb: u32,
    ) -> Result<(), bdroid_core::CoreError> {
        let Some(uid) = self.allow.iter().copied().find(|uid| *uid != 0) else {
            return Ok(());
        };
        let Some(user) = User::from_uid(Uid::from_raw(uid)).ok().flatten() else {
            return Ok(());
        };
        let data = user
            .dir
            .join(".local/share")
            .join(format!("waydroid-{name}"))
            .join("data");
        let image = bdroid_core::runtime_instance_dir(&self.home, name).join("data.img");
        self.unmount_data_image(name)?;
        if image.is_file() && fs::metadata(&image)?.len() == 0 {
            // A crash during creation leaves an empty file; there is no filesystem to check.
            let _ = fs::remove_file(&image);
        }
        if image.is_file() {
            self.fsck_data_image(&image)?;
            self.grow_data_image(&image, size_mb)?;
        } else {
            if data.is_dir() && !data_dir_only_has_adb_staging(&data) {
                return Err(bdroid_core::CoreError::Config(format!(
                    "refusing to mount a fresh data image over non-empty {}; \
                     move the data or unset data_size",
                    data.display()
                )));
            }
            let _ = fs::remove_dir_all(&data);
            fs::create_dir_all(&data)?;
            let file = fs::File::create(&image)?;
            file.set_len(u64::from(size_mb) * 1024 * 1024)?;
            let status = Command::new("mkfs.ext4")
                .args(["-q", "-F"])
                .arg(&image)
                .status()
                .map_err(bdroid_core::CoreError::Io)?;
            if !status.success() {
                let _ = fs::remove_file(&image);
                return Err(bdroid_core::CoreError::Config(format!(
                    "mkfs.ext4 failed for {}",
                    image.display()
                )));
            }
        }
        fs::create_dir_all(&data)?;
        let status = Command::new("mount")
            .arg("-o")
            .arg("loop")
            .arg(&image)
            .arg(&data)
            .status()
            .map_err(bdroid_core::CoreError::Io)?;
        if !status.success() {
            return Err(bdroid_core::CoreError::Config(format!(
                "cannot mount {} at {}",
                image.display(),
                data.display()
            )));
        }
        let installed = self.install_adb_key(name);
        let _ = Command::new("umount").arg(&data).status();
        installed
    }
}

/// True for an empty dir or one holding only the key file this product stages at
/// `<data>/misc/adb/adb_keys`; anything else is user data that must not be hidden.
fn data_dir_only_has_adb_staging(data: &std::path::Path) -> bool {
    fn names(path: &std::path::Path) -> Option<Vec<String>> {
        let mut names: Vec<String> = std::fs::read_dir(path)
            .ok()?
            .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
            .collect();
        names.sort();
        Some(names)
    }
    let Some(top) = names(data) else {
        return false;
    };
    if top.is_empty() {
        return true;
    }
    if top != ["misc"] || !data.join("misc").is_dir() {
        return false;
    }
    let Some(misc) = names(&data.join("misc")) else {
        return false;
    };
    if misc != ["adb"] || !data.join("misc/adb").is_dir() {
        return false;
    }
    names(&data.join("misc/adb")).is_some_and(|names| names == ["adb_keys"])
}

#[cfg(test)]
mod tests {
    use crate::test_support::server;

    #[test]
    fn only_the_product_adb_staging_may_be_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        assert!(super::data_dir_only_has_adb_staging(&data));
        std::fs::create_dir_all(data.join("misc/adb")).unwrap();
        std::fs::write(data.join("misc/adb/adb_keys"), b"k").unwrap();
        assert!(super::data_dir_only_has_adb_staging(&data));
        std::fs::write(data.join("misc/userdata"), b"x").unwrap();
        assert!(!super::data_dir_only_has_adb_staging(&data));
    }

    #[test]
    fn a_data_image_mount_is_found_by_its_loop_backing_file() {
        let table = concat!(
            "/dev/loop0 /home/alice/.local/share/waydroid-gaming/data ext4 rw 0 0\n",
            "/dev/loop1 /home/alice/.local/share/waydroid-other/data ext4 rw 0 0\n",
            "tmpfs /run tmpfs rw 0 0\n",
        );
        let image = std::path::Path::new("/var/lib/bdroid/gaming/data.img");
        let backing = |source: &str| match source {
            "/dev/loop0" => Some("/var/lib/bdroid/gaming/data.img".to_owned()),
            "/dev/loop1" => Some("/var/lib/bdroid/other/data.img".to_owned()),
            _ => None,
        };
        assert_eq!(
            super::mounts_from_image(image, table, backing),
            vec!["/home/alice/.local/share/waydroid-gaming/data".to_owned()]
        );
    }

    #[test]
    fn a_space_escape_in_a_data_image_mountpoint_is_decoded() {
        let table = "/dev/loop0 /home/alice/My\\040Data ext4 rw 0 0\n";
        let image = std::path::Path::new("/var/lib/bdroid/gaming/data.img");
        let backing = |source: &str| (source == "/dev/loop0").then(|| image.display().to_string());
        assert_eq!(
            super::mounts_from_image(image, table, backing),
            vec!["/home/alice/My Data".to_owned()]
        );
    }

    #[test]
    fn a_larger_data_image_is_not_truncated() {
        let (server, dir) = server();
        let image = dir.path().join("data.img");
        std::fs::write(&image, vec![0u8; 2 * 1024 * 1024]).unwrap();
        let made = std::process::Command::new("mkfs.ext4")
            .args(["-q", "-F"])
            .arg(&image)
            .status()
            .is_ok_and(|status| status.success());
        if !made {
            return;
        }
        server.grow_data_image(&image, 1).unwrap();
        assert_eq!(std::fs::metadata(&image).unwrap().len(), 2 * 1024 * 1024);
    }

    #[test]
    fn the_filesystem_size_is_read_from_dumpe2fs() {
        let text = "Filesystem features: has_journal ext_attr\n\
                    Block count:              32768\n\
                    Reserved block count:     1638\n\
                    Block size:               1024\n";
        assert_eq!(super::parse_dumpe2fs(text), Some(32768 * 1024));
        assert_eq!(super::parse_dumpe2fs("Block count: 10\n"), None);
        assert_eq!(super::parse_dumpe2fs("not a superblock"), None);
    }

    #[test]
    fn a_short_filesystem_needs_a_resize() {
        let mib = 1024 * 1024;
        assert!(!super::needs_resize(2 * mib, Some(2 * mib)));
        assert!(super::needs_resize(2 * mib, Some(mib)));
        assert!(!super::needs_resize(2 * mib, Some(2 * mib - 65_536)));
        assert!(super::needs_resize(2 * mib, Some(2 * mib - 65_537)));
        assert!(super::needs_resize(2 * mib, None));
    }
}
