// SPDX-License-Identifier: GPL-3.0-or-later
//! LOC table vs per-crate budgets (ADR-0022). Counts production lines of
//! `*.rs`: `#[cfg(test)]` items and the files they declare are excluded. CI fails above
//! 150 % of budget; files over 500 lines get a soft warning.

use crate::crates::CRATES;
use crate::sh::TaskResult;
use std::error::Error;
use std::path::{Path, PathBuf};

pub fn run(_args: &[String]) -> TaskResult {
    println!("crate            loc  budget  used");
    let mut failed: Vec<String> = Vec::new();
    for c in CRATES {
        let dir = Path::new(c.path);
        if !dir.is_dir() {
            println!(
                "{:<16}    -  {:>6}     -  (not created)",
                c.name, c.loc_budget
            );
            continue;
        }
        let mut files: Vec<std::path::PathBuf> = Vec::new();
        collect_rs(dir, &mut files)?;
        let test_only = test_only_files(&files);
        let mut total = 0usize;
        let mut big: Vec<String> = Vec::new();
        for f in &files {
            if test_only.contains(f) {
                continue;
            }
            let text = std::fs::read_to_string(f)?;
            let lines = text.lines().count();
            total += production_lines(&text);
            if lines > 500 {
                big.push(f.display().to_string());
            }
        }
        let used = total * 100 / c.loc_budget as usize;
        println!(
            "{:<16} {:>4}  {:>6}  {:>3}%",
            c.name, total, c.loc_budget, used
        );
        for f in &big {
            println!("warn: `{f}` is over 500 lines (soft limit)");
        }
        if total > c.loc_budget as usize * 3 / 2 {
            println!("FAIL: {} at {used}% of LOC budget (limit 150%)", c.name);
            failed.push(c.name.to_owned());
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("LOC budget exceeded: {}", failed.join(", ")).into())
    }
}

/// Lines of code outside `#[cfg(test)]` items. Test modules start at column 0 (or a module's
/// indent) and end at their closing brace, so indentation is enough; no parser needed.
fn production_lines(text: &str) -> usize {
    let mut kept = 0usize;
    let mut skipping: Option<usize> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        if let Some(open_indent) = skipping {
            if indent == open_indent && (trimmed == "}" || trimmed.ends_with(';')) {
                skipping = None;
            }
            continue;
        }
        if trimmed.starts_with("#[cfg(test)]") {
            if !trimmed.ends_with(';') {
                skipping = Some(indent);
            }
            continue;
        }
        kept += 1;
    }
    kept
}

/// Files reachable only through a `#[cfg(test)] mod name;` declaration. The file itself
/// carries no attribute, so `production_lines` alone would count a test module as product.
fn test_only_files(files: &[PathBuf]) -> std::collections::HashSet<PathBuf> {
    let mut declared: Vec<(PathBuf, String)> = Vec::new();
    let mut declared_usually: std::collections::HashSet<(PathBuf, String)> =
        std::collections::HashSet::new();
    for file in files {
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        let Some(dir) = file.parent() else {
            continue;
        };
        let (tests, others) = mod_declarations(&text);
        declared.extend(tests.into_iter().map(|name| (dir.to_path_buf(), name)));
        declared_usually.extend(others.into_iter().map(|name| (dir.to_path_buf(), name)));
    }
    let mut out = std::collections::HashSet::new();
    for (dir, name) in declared {
        if declared_usually.contains(&(dir.clone(), name.clone())) {
            continue;
        }
        out.insert(dir.join(format!("{name}.rs")));
        out.insert(dir.join(&name).join("mod.rs"));
    }
    out
}

/// Module names one file declares, split by whether the declaration is `#[cfg(test)]`.
fn mod_declarations(text: &str) -> (Vec<String>, Vec<String>) {
    let mut tests = Vec::new();
    let mut others = Vec::new();
    let mut pending = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("#[cfg(test)]") {
            if trimmed.ends_with(';') {
                tests.extend(mod_name(trimmed));
            } else {
                pending = true;
            }
            continue;
        }
        if pending {
            if trimmed.is_empty() || trimmed.starts_with("//!") || trimmed.starts_with("///") {
                continue;
            }
            if trimmed.ends_with(';') {
                tests.extend(mod_name(trimmed));
            }
            pending = false;
            continue;
        }
        if trimmed.ends_with(';') && !trimmed.starts_with('#') && !trimmed.starts_with('/') {
            others.extend(mod_name(trimmed));
        }
    }
    (tests, others)
}

fn mod_name(declaration: &str) -> Option<String> {
    let words: Vec<&str> = declaration.split_whitespace().collect();
    let name = *words.iter().skip_while(|w| *w != &"mod").nth(1)?;
    let name = name.trim_end_matches(';').trim();
    (!name.is_empty()).then(|| name.to_owned())
}

fn collect_rs(dir: &Path, out: &mut Vec<std::path::PathBuf>) -> Result<(), Box<dyn Error>> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|n| n == "target" || n == "generated")
            {
                continue;
            }
            collect_rs(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{mod_declarations, production_lines};

    #[test]
    fn test_module_declarations_are_split_from_ordinary_ones() {
        let text = "#[cfg(test)]\nmod tests;\n#[cfg(test)]\n/// docs\npub(crate) mod support;\n\
                    #[cfg(test)] mod one;\nmod util;\nuse std::fs;\n#[cfg(test)]\nmod inline {\n\
                    fn b() {}\n}\n";
        let (tests, others) = mod_declarations(text);
        // `inline` has no file of its own; production_lines skips that block.
        assert_eq!(tests, ["tests", "support", "one"]);
        assert_eq!(others, ["util"]);
    }

    #[test]
    fn test_modules_and_items_are_not_counted() {
        let text = "fn a() {\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn b() {\n        assert!(true);\n    }\n}\n\nfn c() {\n}\n";
        assert_eq!(production_lines(text), 6);
        let inline = "#[cfg(test)]\npub(crate) mod support;\n\nfn d() {}\n";
        assert_eq!(production_lines(inline), 2);
    }
}
