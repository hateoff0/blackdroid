// SPDX-License-Identifier: GPL-3.0-or-later
//! Doc-harness lint (AGENTS.md `## Appendix: long-form rules`, §2 Evidence rules, §3 Long
//! running commands): the agent's working
//! documents must stay small, and every "verified" must point at a real evidence file.
//!
//! `cargo xtask doclint [--state-dir <dir>]`. `ci` runs it only when a state dir is
//! configured (`--state-dir` or `$BDROID_STATE_DIR`), because the workbench state files
//! (STATE.md, FACTS.md, LOG.md, spikes/) live outside this repository.

use crate::sh::TaskResult;
use std::path::{Path, PathBuf};

const STATE_MAX_LINES: usize = 60;
const SLEEP_BUDGET: f64 = 120.0;
const VALID_STATUS: [&str; 3] = ["observed", "hypothesis", "falsified"];

pub fn run(args: &[String]) -> TaskResult {
    let dir = match state_dir(args) {
        Some(dir) => dir,
        None => {
            println!("doclint: no state dir (--state-dir <dir> or $BDROID_STATE_DIR); skipped");
            return Ok(());
        }
    };
    let explicit = args.iter().any(|a| a == "--state-dir");
    let mut problems: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    for name in ["STATE.md", "FACTS.md"] {
        if explicit && !dir.join(name).is_file() {
            problems.push(format!("`{}` is missing", dir.join(name).display()));
        }
    }

    if let Some(text) = read(&dir.join("STATE.md")) {
        let lines = text.lines().count();
        if lines > STATE_MAX_LINES {
            problems.push(format!(
                "STATE.md has {lines} lines (max {STATE_MAX_LINES}); move history to LOG.md"
            ));
        }
        check_verified("STATE.md", &text, &dir, &mut problems);
    }
    if let Some(text) = read(&dir.join("FACTS.md")) {
        check_facts(&text, &dir, &mut problems);
    }
    if let Some(text) = read(Path::new("docs/agent/CARDS.md")) {
        check_verified("docs/agent/CARDS.md", &text, &dir, &mut problems);
    }
    for file in shell_scripts(&dir) {
        let total = sleep_total(&read(&file).unwrap_or_default());
        if total > SLEEP_BUDGET {
            notes.push(format!(
                "{} sleeps {total:.0}s of literal sleeps in one script (>{SLEEP_BUDGET:.0}s per call: background + bounded poll)",
                file.display()
            ));
        }
    }

    for note in &notes {
        eprintln!("doclint: note: {note}");
    }
    if problems.is_empty() {
        println!("doclint: ok ({} notes)", notes.len());
        return Ok(());
    }
    for problem in &problems {
        eprintln!("doclint: FAIL: {problem}");
    }
    Err(format!("doclint: {} problem(s)", problems.len()).into())
}

fn state_dir(args: &[String]) -> Option<PathBuf> {
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--state-dir"
            && let Some(v) = it.next()
        {
            return Some(PathBuf::from(v));
        }
    }
    std::env::var("BDROID_STATE_DIR").ok().map(PathBuf::from)
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

/// A dated empirical claim (`observed 2026-10-22 …`, `verified …`) must cite `ev: <path>` and
/// that path must exist. Rule text, report templates and `hash-verified` prose carry no date,
/// so mentioning the word `verified` is not a claim and is not flagged.
fn check_verified(name: &str, text: &str, dir: &Path, problems: &mut Vec<String>) {
    for (idx, line) in text.lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        let is_claim = has_date(line) && (lower.contains("verified") || lower.contains("observed"));
        if !is_claim {
            continue;
        }
        let evidences = ev_paths(line);
        if evidences.is_empty() {
            problems.push(format!(
                "{name}:{}: dated claim needs `ev: <path>` (log, patch, installed source, FACTS.md)",
                idx + 1
            ));
            continue;
        }
        for path in evidences {
            if !resolve(&path, dir) {
                problems.push(format!("{name}:{}: `ev: {path}` does not exist", idx + 1));
            }
        }
    }
}

fn has_date(line: &str) -> bool {
    let bytes = line.as_bytes();
    bytes.windows(10).any(|w| {
        w[0] == b'2'
            && w[1] == b'0'
            && w[2].is_ascii_digit()
            && w[3].is_ascii_digit()
            && w[4] == b'-'
            && w[5].is_ascii_digit()
            && w[6].is_ascii_digit()
            && w[7] == b'-'
            && w[8].is_ascii_digit()
            && w[9].is_ascii_digit()
    })
}

fn check_facts(text: &str, dir: &Path, problems: &mut Vec<String>) {
    let mut seen: Vec<String> = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        if !line.trim_start().starts_with("- F-") {
            continue;
        }
        let n = idx + 1;
        let Some(id) = fact_id(line) else {
            problems.push(format!("FACTS.md:{n}: fact line has no `F-nnn` id"));
            continue;
        };
        if seen.contains(&id) {
            problems.push(format!("FACTS.md:{n}: duplicate fact id `{id}`"));
        }
        seen.push(id.clone());
        let Some(status) = field(line, "status") else {
            problems.push(format!(
                "FACTS.md:{n} {id}: no `status: observed|hypothesis|falsified`"
            ));
            continue;
        };
        if !VALID_STATUS.contains(&status.as_str()) {
            problems.push(format!("FACTS.md:{n} {id}: bad status `{status}`"));
        }
        if status == "hypothesis" {
            if field(line, "check").is_none() {
                problems.push(format!(
                    "FACTS.md:{n} {id}: hypothesis needs `check: <read-only command>`"
                ));
            }
            continue;
        }
        let evidences = ev_paths(line);
        if evidences.is_empty() {
            problems.push(format!("FACTS.md:{n} {id}: `{status}` needs `ev: <path>`"));
        }
        for path in evidences {
            if !resolve(&path, dir) {
                problems.push(format!("FACTS.md:{n} {id}: `ev: {path}` does not exist"));
            }
        }
    }
}

fn fact_id(line: &str) -> Option<String> {
    line.split_whitespace()
        .find(|w| w.starts_with("F-"))
        .map(|w| w.trim_end_matches(':').to_owned())
}

fn field(line: &str, key: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    while let Some(w) = words.next() {
        let w = w.trim_end_matches(',');
        if w == format!("{key}:") {
            return words
                .next()
                .map(|v| v.trim_matches(|c| c == ',' || c == ';').to_owned());
        }
        if let Some(rest) = w.strip_prefix(&format!("{key}:")) {
            let value = rest.trim_matches(|c| c == ',' || c == ';');
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
    }
    None
}

/// Evidence tokens are `ev: <path>` or `ev:<path>`; a path may repeat.
fn ev_paths(line: &str) -> Vec<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let mut out = Vec::new();
    for (i, w) in words.iter().enumerate() {
        let tok = w.trim_end_matches(',');
        let value = if tok == "ev:" {
            words.get(i + 1).copied()
        } else {
            tok.strip_prefix("ev:")
        };
        if let Some(value) = value {
            let path = value.trim_matches(|c: char| "=,.;)".contains(c));
            if !path.is_empty() {
                out.push(path.to_owned());
            }
        }
    }
    out
}

/// `ev:` is absolute, relative to the state dir, or relative to the repository root.
fn resolve(path: &str, dir: &Path) -> bool {
    let p = Path::new(path);
    if p.is_absolute() {
        return p.exists();
    }
    dir.join(p).exists() || p.exists()
}

/// Sum of literal `sleep N` in a script: AGENTS.md stop rule 5 caps one tool call at 120 s.
fn sleep_total(text: &str) -> f64 {
    let mut total = 0.0;
    let mut prev = "";
    for word in text.split_whitespace() {
        if prev == "sleep" {
            total += word.trim_end_matches(';').parse::<f64>().unwrap_or(0.0);
        }
        prev = word;
    }
    total
}

fn shell_scripts(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n == ".git") {
                    continue;
                }
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "sh") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_budget_sums_literals() {
        assert_eq!(
            sleep_total("sleep 30\nfor i in 1 2; do sleep 60; done\n"),
            90.0
        );
        assert_eq!(sleep_total("sleep 0.5\nsleep x\n"), 0.5);
        assert_eq!(sleep_total("no sleeping here\n"), 0.0);
    }

    #[test]
    fn verified_needs_evidence_token() {
        assert_eq!(ev_paths("claim verified ev: FACTS.md"), vec!["FACTS.md"]);
        assert_eq!(ev_paths("verified, no evidence"), Vec::<String>::new());
        assert_eq!(
            ev_paths("verified ev: a.md ev: /tmp/x"),
            vec!["a.md", "/tmp/x"]
        );
        assert!(has_date("observed 2026-10-22: supervisor idled 12 min"));
        assert!(!has_date("every criterion has a `verified` log line"));
    }

    #[test]
    fn fact_fields_parse() {
        let line = "- F-007 2026-10-22 supervisor is passive. status: observed ev: FACTS.md";
        assert_eq!(fact_id(line).as_deref(), Some("F-007"));
        assert_eq!(field(line, "status").as_deref(), Some("observed"));
        assert_eq!(field(line, "check"), None);
        let hypo = "- F-008 x status: hypothesis check: sh spikes/S2/s22-preflight.sh";
        assert!(field(hypo, "check").is_some());
        assert_eq!(field(line, "check"), None);
    }
}
