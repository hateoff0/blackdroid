// SPDX-License-Identifier: GPL-3.0-or-later
//! LOC table vs per-crate budgets (plan 08 §4, ADR-0022). Counts production lines of
//! `*.rs`: `#[cfg(test)]` items are excluded. CI fails above 150 % of budget; files over
//! 500 lines get a soft warning.

use crate::crates::CRATES;
use crate::sh::TaskResult;
use std::error::Error;
use std::path::Path;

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
        let mut total = 0usize;
        let mut big: Vec<String> = Vec::new();
        for f in &files {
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
            println!("warn: `{f}` is over 500 lines (soft limit, plan 08 §4)");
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
    use super::production_lines;

    #[test]
    fn test_modules_and_items_are_not_counted() {
        let text = "fn a() {\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn b() {\n        assert!(true);\n    }\n}\n\nfn c() {\n}\n";
        assert_eq!(production_lines(text), 6);
        let inline = "#[cfg(test)]\npub(crate) mod support;\n\nfn d() {}\n";
        assert_eq!(production_lines(inline), 2);
    }
}
