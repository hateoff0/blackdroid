// SPDX-License-Identifier: GPL-3.0-or-later
//! Parse Android tombstones and `logcat -b crash` blocks for `bdroid crash`.
//!
//! Tombstones are written by the guest's `tombstoned` into the user-owned data
//! root, so they are readable while the daemon is down. The crash buffer is the
//! fallback for Java crashes, which do not produce a native tombstone.

/// Header fields of one tombstone.
#[derive(Debug, Clone, PartialEq)]
pub struct Tombstone {
    /// Process name from `>>> ... <<<`, e.g. `com.example.game`.
    pub process: String,
    /// `Cmdline:` value, e.g. `com.example.game:remote`.
    pub cmdline: String,
    pub pid: Option<u32>,
    pub timestamp: Option<String>,
    /// The `signal ...` line without the leading `signal `.
    pub signal: Option<String>,
    pub cause: Option<String>,
    /// First `#00` backtrace frame.
    pub top_frame: Option<String>,
}

impl Tombstone {
    /// Whether this tombstone belongs to `package`, including its subprocesses.
    pub fn matches(&self, package: &str) -> bool {
        process_matches(&self.process, package) || process_matches(&self.cmdline, package)
    }
}

fn process_matches(value: &str, package: &str) -> bool {
    let first = value.split_whitespace().next().unwrap_or("");
    first
        .strip_prefix(package)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
}

/// Parses the header of one tombstone. Memory dumps after the backtrace are
/// ignored, so the caller can pass a bounded head of the file.
pub fn parse_tombstone(text: &str) -> Option<Tombstone> {
    let mut process = String::new();
    let mut cmdline = String::new();
    let mut pid = None;
    let mut timestamp = None;
    let mut signal = None;
    let mut cause = None;
    let mut top_frame = None;
    for line in text.lines() {
        let line = line.trim_end();
        if let Some(value) = line.strip_prefix("Cmdline:") {
            cmdline = value.trim().to_owned();
        } else if let Some(value) = line.strip_prefix("pid:") {
            pid = value
                .trim()
                .split(',')
                .next()
                .and_then(|v| v.trim().parse().ok());
            if let Some(start) = line.find(">>>")
                && let Some(end) = line[start + 3..].find("<<<")
            {
                process = line[start + 3..start + 3 + end].trim().to_owned();
            }
        } else if let Some(value) = line.strip_prefix("Timestamp:") {
            timestamp = Some(value.trim().to_owned());
        } else if let Some(value) = line.strip_prefix("signal ") {
            signal = Some(value.trim().to_owned());
        } else if let Some(value) = line.strip_prefix("Cause:") {
            cause = Some(value.trim().to_owned());
        } else if top_frame.is_none() && line.trim_start().starts_with("#00 ") {
            top_frame = Some(line.trim_start().to_owned());
        }
    }
    if process.is_empty() && cmdline.is_empty() {
        return None;
    }
    Some(Tombstone {
        process,
        cmdline,
        pid,
        timestamp,
        signal,
        cause,
        top_frame,
    })
}

/// Finds the last crash block for `package` in `logcat -b crash` output.
///
/// With no package, returns the last crash block in the buffer.
pub fn crash_block(raw: &str, package: Option<&str>) -> Option<Vec<String>> {
    let lines: Vec<&str> = raw.lines().collect();
    let at = match package {
        Some(package) => lines
            .iter()
            .rposition(|line| process_line_matches(line, package))?,
        None => lines.iter().rposition(|line| is_crash_start(line))?,
    };
    let start = lines[..=at]
        .iter()
        .rposition(|line| is_crash_start(line))
        .unwrap_or(at.saturating_sub(2));
    let limit = (start + 60).min(lines.len());
    // Do not swallow the next crash block from the same buffer.
    let end = lines[start + 1..limit]
        .iter()
        .position(|line| is_crash_start(line))
        .map(|offset| start + 1 + offset)
        .unwrap_or(limit);
    Some(
        lines[start..end]
            .iter()
            .map(|line| (*line).to_owned())
            .collect(),
    )
}

fn is_crash_start(line: &str) -> bool {
    line.contains("FATAL EXCEPTION") || line.contains("*** *** ***")
}

fn process_line_matches(line: &str, package: &str) -> bool {
    ["Process: ", "Cmdline: "].iter().any(|prefix| {
        line.split(prefix).nth(1).is_some_and(|rest| {
            let value = rest.split(',').next().unwrap_or(rest).trim();
            process_matches(value, package)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOMBSTONE: &str = "\
*** *** *** *** *** *** *** *** *** *** *** *** *** *** *** ***
Build fingerprint: 'example/device:13/TQ3A/eng:userdebug/test-keys'
ABI: 'x86_64'
Timestamp: 2026-12-02 10:00:00.000000000+0000
Cmdline: com.example.game
pid: 4242, tid: 4243, name: RenderThread  >>> com.example.game <<<
uid: 10123
signal 11 (SIGSEGV), code 1 (SEGV_MAPERR), fault addr --------
Cause: null pointer dereference
    rax 0000000000000000
backtrace:
      #00 pc 0000000000012345  /system/lib64/libc.so (abort+1)
      #01 pc 0000000000067890  /system/lib64/libhwui.so (foo+2)
";

    const CRASH_LOG: &str = "\
--------- beginning of crash
12-02 10:00:00.000  100  100 E AndroidRuntime: FATAL EXCEPTION: main
12-02 10:00:00.000  100  100 E AndroidRuntime: Process: com.example.game, PID: 100
12-02 10:00:00.000  100  100 E AndroidRuntime: java.lang.RuntimeException: boom
12-02 10:00:00.000  100  100 E AndroidRuntime: \tat com.example.game.Main.main(Main.java:1)
12-02 10:00:01.000  200  200 E AndroidRuntime: FATAL EXCEPTION: main
12-02 10:00:01.000  200  200 E AndroidRuntime: Process: com.other.app, PID: 200
";

    #[test]
    fn tombstone_header_is_parsed() {
        let tombstone = parse_tombstone(TOMBSTONE).unwrap();
        assert_eq!(tombstone.process, "com.example.game");
        assert_eq!(tombstone.cmdline, "com.example.game");
        assert_eq!(tombstone.pid, Some(4242));
        assert_eq!(
            tombstone.timestamp.as_deref(),
            Some("2026-12-02 10:00:00.000000000+0000")
        );
        assert!(tombstone.signal.as_deref().unwrap().contains("SIGSEGV"));
        assert_eq!(tombstone.cause.as_deref(), Some("null pointer dereference"));
        assert!(tombstone.top_frame.as_deref().unwrap().contains("libc.so"));
    }

    #[test]
    fn package_matching_includes_subprocesses_only() {
        assert!(process_matches("com.example.game", "com.example.game"));
        assert!(process_matches(
            "com.example.game:remote",
            "com.example.game"
        ));
        assert!(!process_matches("com.example.gamepad", "com.example.game"));
        let tombstone = parse_tombstone(TOMBSTONE).unwrap();
        assert!(tombstone.matches("com.example.game"));
        assert!(!tombstone.matches("com.example.gamepad"));
    }

    #[test]
    fn a_tombstone_without_a_process_is_rejected() {
        assert!(parse_tombstone("signal 11 (SIGSEGV)\nCause: boom\n").is_none());
        assert!(parse_tombstone("").is_none());
    }

    #[test]
    fn crash_block_is_found_for_the_package() {
        let block = crash_block(CRASH_LOG, Some("com.example.game")).unwrap();
        let text = block.join("\n");
        assert!(text.contains("FATAL EXCEPTION"));
        assert!(text.contains("Process: com.example.game"));
        assert!(text.contains("RuntimeException: boom"));
        assert!(!text.contains("com.other.app"));
    }

    #[test]
    fn another_package_is_not_reported() {
        assert!(crash_block(CRASH_LOG, Some("com.example.gamepad")).is_none());
    }

    #[test]
    fn no_package_takes_the_last_crash_block() {
        let block = crash_block(CRASH_LOG, None).unwrap();
        let text = block.join("\n");
        assert!(text.contains("FATAL EXCEPTION"));
        assert!(text.contains("com.other.app"));
        assert!(!text.contains("com.example.game"));
    }

    #[test]
    fn empty_crash_buffer_is_none() {
        assert!(crash_block("", None).is_none());
        assert!(crash_block("--------- beginning of crash\n", None).is_none());
    }
}
