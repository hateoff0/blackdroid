// SPDX-License-Identifier: GPL-3.0-or-later
//! Local log tail: instance session/shell files and the rootd service log.

use bdroid_core::InstanceName;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Read at most this much from the end of a log. A rotated file is 8 MiB and a live one
/// can be larger; `--lines` must not make an agent load the whole thing.
const TAIL_BYTES: u64 = 2 * 1024 * 1024;

pub(crate) struct LogOptions {
    pub name: Option<String>,
    pub rootd: bool,
    pub shell: bool,
    pub lines: usize,
}

/// Path of an instance log under an explicit home, for callers that already resolved one.
pub(crate) fn instance_log_at(home: &Path, name: &str, shell: bool) -> PathBuf {
    let stream = if shell { "shell" } else { "session" };
    home.join("logs").join(format!("{name}-{stream}.log"))
}

/// Path of the per-instance log; `shell` selects the compositor stream.
pub(crate) fn instance_log(name: &str, shell: bool) -> PathBuf {
    instance_log_at(&bdroid_core::home(), name, shell)
}

/// Path of the privileged service log.
pub(crate) fn rootd_log() -> PathBuf {
    Path::new(bdroid_core::ROOT_HOME).join("logs/rootd.log")
}

fn resolve(options: &LogOptions) -> Result<(PathBuf, &'static str), Box<dyn std::error::Error>> {
    if options.rootd {
        return Ok((rootd_log(), "rootd"));
    }
    let name = options
        .name
        .as_deref()
        .ok_or_else(|| crate::invalid("pass an instance name or --rootd"))?;
    let name = InstanceName::new(name).map_err(|error| crate::invalid(error.to_string()))?;
    let stream = if options.shell { "shell" } else { "session" };
    Ok((instance_log(name.as_str(), options.shell), stream))
}

pub(crate) fn tail(
    path: &Path,
    limit: usize,
) -> Result<(Vec<String>, bool), Box<dyn std::error::Error>> {
    let mut file = File::open(path)
        .map_err(|error| crate::refused(format!("cannot read {}: {error}", path.display())))?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    // A read that starts mid-file may begin mid-line; drop that fragment. Then keep only
    // the requested lines so a log full of short lines cannot allocate them all.
    let text = if start > 0 {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        text.as_ref()
    };
    let total = text.lines().count();
    let truncated = start > 0 || total > limit;
    let mut lines: Vec<String> = text.lines().rev().take(limit).map(str::to_owned).collect();
    lines.reverse();
    Ok((lines, truncated))
}

pub(crate) fn logs(
    options: LogOptions,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if options.lines == 0 {
        return Err(crate::invalid("--lines must be at least 1"));
    }
    let (path, stream) = resolve(&options)?;
    if !path.is_file() {
        return Err(crate::refused(format!(
            "no {stream} log at {}; start the matching component first",
            path.display()
        )));
    }
    let (lines, truncated) = tail(&path, options.lines)?;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "path": path,
                "stream": stream,
                "lines": lines,
                "truncated": truncated,
            }))?
        );
    } else {
        eprintln!(
            "# {} ({} line{}{})",
            path.display(),
            lines.len(),
            if lines.len() == 1 { "" } else { "s" },
            if truncated {
                ", older output omitted"
            } else {
                ""
            }
        );
        for line in &lines {
            println!("{line}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::{LogOptions, logs, tail};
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
    }

    #[test]
    fn logs_refuses_a_missing_file_and_zero_lines() {
        let options = LogOptions {
            name: Some("gaming".to_owned()),
            rootd: false,
            shell: false,
            lines: 0,
        };
        assert!(logs(options, true).is_err());
        let options = LogOptions {
            name: Some("../escape".to_owned()),
            rootd: false,
            shell: false,
            lines: 10,
        };
        let error = logs(options, true).unwrap_err();
        assert!(error.to_string().contains("lowercase"));
    }
}
