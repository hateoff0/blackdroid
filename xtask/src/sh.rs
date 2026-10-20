// SPDX-License-Identifier: GPL-3.0-or-later
//! Command helpers: every shell-out in xtask goes through here.

use std::error::Error;
use std::path::Path;
use std::process::Command;

pub type TaskResult = Result<(), Box<dyn Error>>;

pub fn run(program: &str, args: &[&str]) -> TaskResult {
    run_in(Path::new("."), program, args)
}

pub fn run_in(dir: &Path, program: &str, args: &[&str]) -> TaskResult {
    eprintln!("$ {program} {}", args.join(" "));
    let status = Command::new(program).current_dir(dir).args(args).status()?;
    if !status.success() {
        return Err(format!("`{program} {}` exited {status}", args.join(" ")).into());
    }
    Ok(())
}

pub fn capture(program: &str, args: &[&str]) -> Result<String, Box<dyn Error>> {
    let out = Command::new(program).args(args).output()?;
    if !out.status.success() {
        return Err(format!("`{program} {}` exited {}", args.join(" "), out.status).into());
    }
    Ok(String::from_utf8(out.stdout)?)
}

pub fn has(program: &str, args: &[&str]) -> bool {
    Command::new(program).args(args).output().is_ok()
}
