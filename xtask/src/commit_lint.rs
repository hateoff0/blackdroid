// SPDX-License-Identifier: GPL-3.0-or-later
//! Conventional Commits linter: `type(scope)!: subject`.
//! Closed type/scope lists; scope is optional.

use crate::sh::{self, TaskResult};

const TYPES: &[&str] = &[
    "feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert",
];
const SCOPES: &[&str] = &[
    "proto",
    "core",
    "client",
    "daemon",
    "rootd",
    "cli",
    "shell",
    "desktop",
    "runtime",
    "images",
    "translators",
    "gpu",
    "install",
    "xtask",
    "data",
    "docs",
    "ci",
    "deps",
    "release",
];
const SUBJECT_MAX: usize = 72;

pub fn run(args: &[String]) -> TaskResult {
    let subjects: Vec<String> = match args.first().map(String::as_str) {
        Some("--commit-msg") => {
            let path = args
                .get(1)
                .ok_or("usage: commit-lint --commit-msg <path>")?;
            let text = std::fs::read_to_string(path)?;
            vec![text.lines().next().map_or(String::new(), |l| l.to_owned())]
        }
        Some("--range") => {
            let range = args.get(1).ok_or("usage: commit-lint --range <a..b>")?;
            sh::capture("git", &["log", "--format=%s", range])?
                .lines()
                .map(str::to_owned)
                .collect()
        }
        Some("--title") => {
            vec![
                args.get(1)
                    .cloned()
                    .ok_or("usage: commit-lint --title <text>")?,
            ]
        }
        _ => {
            return Err(
                "usage: commit-lint --commit-msg <path> | --range <a..b> | --title <text>".into(),
            );
        }
    };
    let errors: Vec<String> = subjects
        .iter()
        .map(String::as_str)
        .filter_map(lint_subject)
        .collect();
    for e in &errors {
        eprintln!("commit-lint: {e}");
    }
    if errors.is_empty() {
        println!("commit-lint: {} subject(s) ok", subjects.len());
        Ok(())
    } else {
        Err(format!("commit-lint: {} bad subject(s)", errors.len()).into())
    }
}

/// `Some(message)` = violation. Git's own subjects (merge/revert) are exempt.
fn lint_subject(s: &str) -> Option<String> {
    if s.is_empty() {
        return Some("empty subject".to_owned());
    }
    if s.starts_with("Merge ") || s.starts_with("Revert \"") || s == "Initial commit" {
        return None;
    }
    let Some((header, subject)) = s.split_once(": ") else {
        return Some(format!(
            "expected `type(scope)!: subject` (colon + space): {s:?}"
        ));
    };
    let core = header.strip_suffix('!').map_or(header, |c| c);
    let (ty, scope) = match core.split_once('(') {
        Some((t, rest)) => match rest.strip_suffix(')') {
            Some(sc) => (t, Some(sc)),
            None => return Some(format!("unbalanced scope: {s:?}")),
        },
        None => (core, None),
    };
    if !TYPES.contains(&ty) {
        return Some(format!(
            "unknown type {ty:?} (closed list, see CONTRIBUTING.md): {s:?}"
        ));
    }
    if let Some(sc) = scope
        && !SCOPES.contains(&sc)
    {
        return Some(format!(
            "unknown scope {sc:?} (closed list, see CONTRIBUTING.md): {s:?}"
        ));
    }
    if subject.is_empty() {
        return Some(format!("empty subject: {s:?}"));
    }
    if !subject
        .chars()
        .next()
        .is_some_and(|c| c.is_alphabetic() && c.is_lowercase())
    {
        return Some(format!("subject must start with a lowercase letter: {s:?}"));
    }
    if subject.ends_with('.') {
        return Some(format!("subject must not end with '.': {s:?}"));
    }
    if subject.chars().count() > SUBJECT_MAX {
        return Some(format!("subject longer than {SUBJECT_MAX} chars: {s:?}"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid() {
        assert!(lint_subject("feat(daemon): add instance.start sequence with rollback").is_none());
        assert!(lint_subject("docs: add adr-0001").is_none());
        assert!(lint_subject("feat(proto)!: rename op.progress fields").is_none());
        assert!(lint_subject("chore: bootstrap workspace").is_none());
        assert!(lint_subject("Merge branch 'main' into shell-s3").is_none());
        assert!(lint_subject("Revert \"feat(cli): add ls\"").is_none());
        assert!(lint_subject("Initial commit").is_none());
    }

    #[test]
    fn rejects_bad() {
        assert!(lint_subject("add stuff").is_some());
        assert!(lint_subject("feat(unknown): x").is_some());
        assert!(lint_subject("Feat(cli): x").is_some());
        assert!(lint_subject("feat(cli): X").is_some());
        assert!(lint_subject("feat(cli): fix it.").is_some());
        assert!(lint_subject("feat(cli):no space").is_some());
        assert!(lint_subject("feat(cli(a)): x").is_some());
        assert!(lint_subject("feat(cli): ").is_some());
        assert!(lint_subject(&format!("feat(cli): {}", "a".repeat(73))).is_some());
    }
}
