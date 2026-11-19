// SPDX-License-Identifier: GPL-3.0-or-later
//! Generate the TypeScript bindings for the RPC DTOs (ADR-0041).

use crate::sh::TaskResult;
use std::io::Write as _;

const OUTPUT: &str = "apps/desktop/src/api/generated";
const CHECK_DIR: &str = "target/ts-bindings";

pub fn run(args: &[String]) -> TaskResult {
    let check = args.iter().any(|arg| arg == "--check");
    let root = std::env::current_dir()?;
    let out = if check {
        root.join(CHECK_DIR)
    } else {
        root.join(OUTPUT)
    };
    if out.exists() {
        std::fs::remove_dir_all(&out)?;
    }
    let mut command = std::process::Command::new("cargo");
    command
        .args([
            "test",
            "--quiet",
            "--package",
            "bdroid-proto",
            "--features",
            "ts",
            "export_typescript_bindings",
            "--",
            "--ignored",
            "--nocapture",
        ])
        .env("BDROID_TS_OUT", &out);
    if check {
        command.env("BDROID_TS_CHECK", root.join(OUTPUT));
    }
    let output = command.output()?;
    std::io::stdout().write_all(&output.stdout)?;
    std::io::stderr().write_all(&output.stderr)?;
    if !output.status.success() {
        return Err("TypeScript export failed".into());
    }
    if !String::from_utf8_lossy(&output.stdout).contains("types: exported") {
        return Err("TypeScript export did not run".into());
    }
    println!(
        "types: {}",
        if check {
            format!("{OUTPUT} is current")
        } else {
            format!("wrote {OUTPUT}")
        }
    );
    Ok(())
}
