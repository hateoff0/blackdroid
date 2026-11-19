// SPDX-License-Identifier: GPL-3.0-or-later
//! Resumable transfers, the OTA base and the network remedies.
//!
//! Downloads write into a caller-owned partial path. A transfer interrupted by the network
//! keeps the bytes it received; a re-run resumes with `curl -C -`. A completed file is
//! verified by the caller before it is promoted, so an unverified partial never becomes an
//! image.

use bdroid_proto::{ErrorKind, RpcError};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub(crate) const PUBLIC_OTA: &str = "https://ota.waydro.id";

fn cancelled() -> RpcError {
    RpcError::new(ErrorKind::Cancelled, "download cancelled")
        .with_hint("the partial file is kept; the same download resumes from it")
}

/// Resolve the OTA base. Only `https://` and `file://` are accepted, so a typo cannot
/// silently fall back to the public endpoint.
pub(crate) fn download_base(base: Option<String>) -> Result<String, RpcError> {
    let base = base.unwrap_or_else(|| PUBLIC_OTA.to_owned());
    let base = base.trim_end_matches('/');
    if !(base.starts_with("https://") || base.starts_with("file://")) {
        return Err(RpcError::new(
            ErrorKind::InvalidParams,
            "download base must be https:// or file://",
        )
        .with_hint("pass --base-url with a mirror URL or a local file:// tree"));
    }
    Ok(base.to_owned())
}

/// Download `url` to `path`, resuming an existing partial file. A size of 0 skips the size
/// check and reports received bytes as the total. `progress` receives the current and
/// expected byte counts; `cancel` is checked every 100 ms and kills curl.
pub(crate) fn download_to(
    url: &str,
    path: &Path,
    size: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), RpcError> {
    let current = |path: &Path| std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let mut existing = current(path);
    if size != 0 && existing == size {
        return Ok(());
    }
    if size != 0 && existing > size {
        std::fs::remove_file(path)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        existing = 0;
    }
    let mut restarted = false;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(cancelled());
        }
        let mut child = Command::new("curl")
            .args(curl_args(url, path, size, existing > 0))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                RpcError::new(ErrorKind::Precondition, format!("cannot run curl: {e}"))
                    .with_hint("install curl or make it available in PATH")
            })?;
        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(cancelled());
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => {
                    progress(current(path), size);
                    std::thread::sleep(Duration::from_millis(100));
                }
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(RpcError::new(ErrorKind::Internal, e.to_string()));
                }
            }
        };
        let mut stderr = String::new();
        if let Some(mut pipe) = child.stderr.take() {
            let _ = pipe.read_to_string(&mut stderr);
        }
        if status.success() {
            break;
        }
        let stderr = stderr.trim().to_owned();
        let code = status.code();
        if !restarted && existing > 0 && matches!(code, Some(33 | 36)) {
            // The server cannot resume this file. Start over once instead of leaving a
            // partial that every re-run would reject.
            std::fs::remove_file(path)
                .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
            existing = 0;
            restarted = true;
            continue;
        }
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!("download failed: {stderr}"),
        )
        .with_hint(transfer_hint(code, path)));
    }
    let actual = std::fs::metadata(path)
        .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?
        .len();
    if size != 0 && actual != size {
        let _ = std::fs::remove_file(path);
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!("downloaded size {actual}, expected {size}"),
        )
        .with_hint("the source may have changed; re-run the download"));
    }
    progress(actual, if size == 0 { actual } else { size });
    Ok(())
}

fn curl_args(url: &str, path: &Path, size: u64, resume: bool) -> Vec<String> {
    let mut args = vec![
        "-fL".to_owned(),
        "--silent".to_owned(),
        "--show-error".to_owned(),
        "--connect-timeout".to_owned(),
        "20".to_owned(),
        "--max-time".to_owned(),
        "3600".to_owned(),
        "--retry".to_owned(),
        "3".to_owned(),
        "--retry-delay".to_owned(),
        "2".to_owned(),
        "--retry-connrefused".to_owned(),
    ];
    if resume {
        args.push("-C".to_owned());
        args.push("-".to_owned());
    }
    if size != 0 {
        args.push("--max-filesize".to_owned());
        args.push(size.to_string());
    }
    args.push("-o".to_owned());
    args.push(path.display().to_string());
    args.push(url.to_owned());
    args
}

fn transfer_hint(code: Option<i32>, path: &Path) -> String {
    match code {
        Some(6) => "DNS lookup failed; check the network or pass --base-url with a reachable mirror"
            .to_owned(),
        Some(7) => "cannot connect; check the network, proxy or --base-url mirror".to_owned(),
        Some(22) => {
            "the server returned an HTTP error; check the URL or pass --base-url with another mirror"
                .to_owned()
        }
        Some(28) => format!(
            "the transfer timed out; re-run the same command to resume {}",
            path.display()
        ),
        Some(33 | 36) => "the server rejected the resume; re-run the download".to_owned(),
        _ => format!(
            "re-run the same command to resume {}; an offline bundle installs with `bdroid image install <dir>`",
            path.display()
        ),
    }
}

/// Fetch a small text document (an OTA JSON or an image manifest) with a hard 1 MiB limit.
pub(crate) fn curl_text(url: &str) -> Result<String, RpcError> {
    let output = Command::new("curl")
        .args([
            "-fL",
            "--silent",
            "--show-error",
            "--connect-timeout",
            "20",
            "--max-time",
            "60",
            "--retry",
            "2",
            "--retry-delay",
            "2",
            "--retry-connrefused",
            "--max-filesize",
            "1048576",
        ])
        .arg(url)
        .output()
        .map_err(|e| {
            RpcError::new(ErrorKind::Precondition, format!("cannot run curl: {e}"))
                .with_hint("install curl or make it available in PATH")
        })?;
    if !output.status.success() {
        return Err(RpcError::new(
            ErrorKind::Precondition,
            format!(
                "cannot fetch {url}: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        )
        .with_hint(
            "check the network and the URL; use --base-url with a mirror or install a local bundle offline",
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|e| RpcError::new(ErrorKind::Precondition, format!("{url} is not UTF-8: {e}")))
}

pub(crate) fn hash_file(path: &Path) -> Result<String, RpcError> {
    use sha2::Digest;
    let mut file =
        std::fs::File::open(path).map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)
            .map_err(|e| RpcError::new(ErrorKind::Internal, e.to_string()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::{PUBLIC_OTA, download_base, download_to, transfer_hint};
    use bdroid_proto::ErrorKind;

    #[test]
    fn a_base_must_be_https_or_file_and_defaults_to_the_public_ota() {
        assert_eq!(download_base(None).unwrap(), PUBLIC_OTA);
        assert_eq!(
            download_base(Some("file:///tmp/mirror/".to_owned())).unwrap(),
            "file:///tmp/mirror"
        );
        let error = download_base(Some("http://mirror.example".to_owned())).unwrap_err();
        assert!(error.message.contains("https:// or file://"));
        assert!(error.hint.unwrap().contains("--base-url"));
    }

    #[test]
    fn transfer_hints_name_dns_http_and_resume() {
        let path = std::path::Path::new("/tmp/system.img");
        assert!(transfer_hint(Some(6), path).contains("DNS"));
        assert!(transfer_hint(Some(22), path).contains("HTTP"));
        assert!(transfer_hint(Some(28), path).contains("resume /tmp/system.img"));
        assert!(transfer_hint(None, path).contains("offline bundle"));
    }

    #[test]
    fn a_complete_partial_is_not_downloaded_again_and_a_short_one_resumes() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.img");
        std::fs::write(&source, b"0123456789").unwrap();
        let target = dir.path().join("target.img");
        std::fs::write(&target, b"0123").unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut updates = Vec::new();
        let mut progress = |done: u64, total: u64| updates.push((done, total));
        download_to(
            &format!("file://{}", source.display()),
            &target,
            10,
            &cancel,
            &mut progress,
        )
        .unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"0123456789");
        // A complete file is accepted without a transfer, so a missing source cannot fail.
        let complete = dir.path().join("complete.img");
        std::fs::write(&complete, b"0123456789").unwrap();
        download_to(
            "file:///does/not/exist",
            &complete,
            10,
            &cancel,
            &mut progress,
        )
        .unwrap();
        assert_eq!(std::fs::read(&complete).unwrap(), b"0123456789");
        assert_eq!(updates.last(), Some(&(10, 10)));
    }

    #[test]
    fn a_cancel_before_the_transfer_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("source.img");
        std::fs::write(&source, b"0123456789").unwrap();
        let target = dir.path().join("target.img");
        let cancel = std::sync::atomic::AtomicBool::new(true);
        let error = download_to(
            &format!("file://{}", source.display()),
            &target,
            10,
            &cancel,
            &mut |_, _| {},
        )
        .unwrap_err();
        assert_eq!(error.data.kind, ErrorKind::Cancelled);
        assert!(!target.exists());
    }
}
