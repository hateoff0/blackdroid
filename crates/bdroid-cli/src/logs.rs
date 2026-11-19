// SPDX-License-Identifier: GPL-3.0-or-later
//! Local log tail: instance session/shell files and the rootd service log.

use bdroid_core::{InstanceName, instance_log, rootd_log, tail};
use std::path::PathBuf;
use std::process::ExitCode;

pub(crate) struct LogOptions {
    pub name: Option<String>,
    pub rootd: bool,
    pub shell: bool,
    pub lines: usize,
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
    Ok((
        instance_log(&bdroid_core::home(), name.as_str(), options.shell),
        stream,
    ))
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
    let (lines, truncated) = tail(&path, options.lines)
        .map_err(|error| crate::refused(format!("cannot read {}: {error}", path.display())))?;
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
    use super::{LogOptions, logs};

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
