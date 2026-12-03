// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded log tail shared by `bdroid logs`, `bugreport` and the daemon's `logs.tail`.

use crate::ROOT_HOME;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Read at most this much from the end of a log. A rotated file is 8 MiB and a live one
/// can be larger; a caller asking for lines must not load the whole thing.
pub const TAIL_BYTES: u64 = 2 * 1024 * 1024;

/// Path of one instance log under an explicit home; `shell` selects the compositor stream.
pub fn instance_log(home: &Path, name: &str, shell: bool) -> PathBuf {
    let stream = if shell { "shell" } else { "session" };
    home.join("logs").join(format!("{name}-{stream}.log"))
}

/// Path of the privileged service log.
pub fn rootd_log() -> PathBuf {
    Path::new(ROOT_HOME).join("logs/rootd.log")
}

/// The newest `limit` lines of `path`. The bool is `true` when older output was omitted.
pub fn tail(path: &Path, limit: usize) -> std::io::Result<(Vec<String>, bool)> {
    let (lines, truncated, _) = tail_with_offset(path, limit)?;
    Ok((lines, truncated))
}

/// Same as [`tail`], plus the byte offset just past the returned output. A follower can
/// reopen there without skipping bytes that were appended while the tail was read.
pub fn tail_with_offset(path: &Path, limit: usize) -> std::io::Result<(Vec<String>, bool, u64)> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let end = file.stream_position()?;
    let text = String::from_utf8_lossy(&bytes);
    // A read that starts mid-file may begin mid-line; drop that fragment.
    let text = if start > 0 {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        text.as_ref()
    };
    let total = text.lines().count();
    let truncated = start > 0 || total > limit;
    let mut lines: Vec<String> = text.lines().rev().take(limit).map(str::to_owned).collect();
    lines.reverse();
    Ok((lines, truncated, end))
}

#[cfg(test)]
mod tests {
    use super::{instance_log, tail};
    use std::io::Write;

    #[test]
    fn tail_keeps_the_newest_lines_and_reports_omissions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.log");
        let mut file = std::fs::File::create(&path).unwrap();
        for index in 0..10 {
            writeln!(file, "line {index}").unwrap();
        }
        drop(file);
        let (lines, truncated) = tail(&path, 3).unwrap();
        assert_eq!(lines, ["line 7", "line 8", "line 9"]);
        assert!(truncated);
        let (all, truncated) = tail(&path, 10).unwrap();
        assert_eq!(all.len(), 10);
        assert!(!truncated);
        let (lines, _, end) = super::tail_with_offset(&path, 3).unwrap();
        assert_eq!(lines, ["line 7", "line 8", "line 9"]);
        assert_eq!(end, std::fs::metadata(&path).unwrap().len());
    }

    #[test]
    fn a_log_path_stays_under_the_given_home() {
        let home = std::path::Path::new("/home/user/.local/share/bdroid");
        assert_eq!(
            instance_log(home, "gaming", true),
            home.join("logs/gaming-shell.log")
        );
        assert_eq!(
            instance_log(home, "gaming", false),
            home.join("logs/gaming-session.log")
        );
    }
}
