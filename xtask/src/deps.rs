// SPDX-License-Identifier: GPL-3.0-or-later
//! Transitive dependency counts vs budgets (plan 08 §4), via `cargo tree`.
//! CI fails above 150 % of budget.

use crate::crates::CRATES;
use crate::sh::{self, TaskResult};
use std::collections::BTreeSet;
use std::path::Path;

pub fn run(_args: &[String]) -> TaskResult {
    println!("crate            deps  budget");
    let mut failed: Vec<String> = Vec::new();
    for c in CRATES {
        if !Path::new(c.path).is_dir() {
            println!(
                "{:<16}    -  {:>6}  (not created)",
                c.name,
                budget_text(c.dep_budget)
            );
            continue;
        }
        let manifest = format!("{}/Cargo.toml", c.path);
        let out = sh::capture(
            "cargo",
            &[
                "tree",
                "--manifest-path",
                &manifest,
                "-e",
                "normal",
                "--prefix",
                "none",
                "--quiet",
            ],
        )?;
        let mut deps: BTreeSet<String> = BTreeSet::new();
        for line in out.lines() {
            if let Some(name) = line.split_whitespace().next() {
                deps.insert(name.to_owned());
            }
        }
        deps.remove(c.name);
        let count = deps.len();
        println!(
            "{:<16} {:>4}  {:>6}",
            c.name,
            count,
            budget_text(c.dep_budget)
        );
        if let Some(b) = c.dep_budget
            && count > b as usize * 3 / 2
        {
            println!("FAIL: {} at {count} deps > 150% of budget {b}", c.name);
            failed.push(c.name.to_owned());
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!("dependency budget exceeded: {}", failed.join(", ")).into())
    }
}

fn budget_text(b: Option<u32>) -> String {
    b.map_or("-".to_owned(), |v| v.to_string())
}
