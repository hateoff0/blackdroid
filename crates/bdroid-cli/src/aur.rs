//! AUR-assisted host installs. bdroid never builds PKGBUILDs as root: `bdroid setup` proposes
//! the AUR packages it can see and the user consents on the terminal. install.sh asks once
//! for the whole host setup and passes `--yes`, so the one-line install does not stop again.
//! The work runs as the invoking user through yay/paru when one exists, or through the
//! official AUR snapshot plus `makepkg -si` when none does. Every decline leaves setup
//! running and prints the exact manual command.
//! shortcut: Arch only, no PKGBUILD review before the first build; upgrade to reviewable
//! diffs when a signed package channel exists.

use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::Command;

pub(crate) const BINDER: &str = "binder_linux-dkms";
pub(crate) const WDN: &str = "waydroid-nvidia-bin";
const SNAPSHOT: &str = "https://aur.archlinux.org/cgit/aur.git/snapshot";

/// Resolve which AUR packages setup can offer right now.
fn candidates(binder_missing: bool, wdn_missing: bool) -> Vec<&'static str> {
    let mut packages = Vec::new();
    if binder_missing {
        packages.push(BINDER);
    }
    if wdn_missing {
        packages.push(WDN);
    }
    packages
}

fn helper() -> Option<&'static str> {
    ["yay", "paru"]
        .into_iter()
        .find(|program| crate::preflight::command_exists(program))
}

fn secure_boot_enabled() -> bool {
    if !crate::preflight::command_exists("mokutil") {
        return false;
    }
    Command::new("mokutil")
        .arg("--sb-state")
        .stderr(std::process::Stdio::null())
        .output()
        .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "SecureBoot enabled")
}

fn manual_commands(packages: &[&'static str]) -> String {
    match helper() {
        Some(program) => format!("{program} -S --noconfirm --needed {}", packages.join(" ")),
        None => packages
            .iter()
            .map(|package| {
                format!(
                    "curl -fsSL {SNAPSHOT}/{package}.tar.gz | tar xz && cd {package} && makepkg -si --noconfirm"
                )
            })
            .collect::<Vec<_>>()
            .join(" && "),
    }
}

fn install_with_helper(program: &str, packages: &[&'static str]) -> bool {
    println!(
        "aur: {program} -S --noconfirm --needed {}",
        packages.join(" ")
    );
    Command::new(program)
        .args(["-S", "--noconfirm", "--needed"])
        .args(packages)
        .status()
        .is_ok_and(|status| status.success())
}

fn install_builtin(package: &str) -> bool {
    let build = std::env::temp_dir().join(format!("bdroid-aur-{}", std::process::id()));
    let source = build.join(package);
    let outcome = (|| -> Result<(), ()> {
        std::fs::create_dir_all(&build).map_err(|_| ())?;
        let url = format!("{SNAPSHOT}/{package}.tar.gz");
        let fetched = Command::new("curl")
            .args(["-fsSL", "-o"])
            .arg(build.join(format!("{package}.tar.gz")))
            .arg(&url)
            .status()
            .is_ok_and(|status| status.success());
        if !fetched {
            eprintln!("aur: cannot download {url}");
            return Err(());
        }
        Command::new("tar")
            .args(["xz"])
            .current_dir(&build)
            .arg(build.join(format!("{package}.tar.gz")))
            .status()
            .is_ok_and(|status| status.success())
            .then_some(())
            .ok_or(())?;
        println!("aur: makepkg -si --noconfirm {package} (kernel modules build locally)");
        Command::new("makepkg")
            .args(["-si", "--noconfirm"])
            .current_dir(&source)
            .status()
            .is_ok_and(|status| status.success())
            .then_some(())
            .ok_or(())
    })();
    let _ = std::fs::remove_dir_all(&build);
    outcome.is_ok()
}

fn report(packages: &[&'static str]) {
    if packages.contains(&BINDER) {
        println!(
            "binder: {}",
            if crate::doctor::binder_ready() {
                "ok"
            } else {
                "still missing; build a matching kernel module first (dkms build may need linux headers)"
            }
        );
    }
    if packages.contains(&WDN) {
        println!(
            "wdn: {}",
            if crate::preflight::wdn_staged() {
                "staged"
            } else {
                "package installed, no staged root yet; `bdroid gpu` runs the first staging"
            }
        );
    }
}

/// Offer and, on consent, install the missing AUR-backed host pieces. `assume_yes` is used by
/// install.sh after its single host-setup question. Never fails setup: every decline or
/// failure prints the manual command and lets setup continue.
pub(crate) fn offer(allow_wdn: bool, nvidia: bool, json: bool, assume_yes: bool) {
    // install.sh sets this in its root pass; the following user pass runs the offer again
    // as the invoking uid, where yay/makepkg are allowed to build.
    if std::env::var_os("BDROID_NO_AUR").is_some() {
        return;
    }
    if !Path::new("/usr/bin/pacman").is_file() {
        return;
    }
    let wdn_missing = allow_wdn && nvidia && !crate::preflight::wdn_staged();
    let packages = candidates(!crate::doctor::binder_ready(), wdn_missing);
    if packages.is_empty() {
        return;
    }
    if json {
        eprintln!(
            "aur: not offered in --json mode: {}; re-run without --json or run the manual command",
            packages.join(", ")
        );
        return;
    }
    println!(
        "aur: candidates {}",
        packages
            .iter()
            .map(|package| (*package).to_owned())
            .collect::<Vec<_>>()
            .join(", ")
    );
    if packages.contains(&WDN) {
        println!("aur: {WDN} pulls in the NVIDIA driver as its dependency");
    }
    if secure_boot_enabled() {
        println!(
            "aur: Secure Boot is enabled; dkms modules need MOK enrollment (reboot), so setup will not build them"
        );
        println!("  → {}", manual_commands(&packages));
        return;
    }
    if !assume_yes {
        if !std::io::stdin().is_terminal() {
            println!("aur: no terminal; not installed. Run manually:");
            println!("  → {}", manual_commands(&packages));
            return;
        }
        print!("aur: install from AUR as the current user? [Y/n] ");
        let _ = std::io::stdout().flush();
        let mut answer = String::new();
        if std::io::stdin().read_line(&mut answer).unwrap_or(0) == 0
            || matches!(answer.trim().to_ascii_lowercase().as_str(), "n" | "no")
        {
            println!("aur: skipped. Run manually:");
            println!("  → {}", manual_commands(&packages));
            return;
        }
    }
    let ok = match helper() {
        Some(program) => install_with_helper(program, &packages),
        None if crate::preflight::command_exists("makepkg") => {
            packages.iter().all(|package| install_builtin(package))
        }
        None => {
            println!(
                "aur: no yay/paru and no makepkg; install an AUR helper or base-devel, then: {cmd}",
                cmd = manual_commands(&packages)
            );
            return;
        }
    };
    if !ok {
        println!("aur: the install did not finish; setup continues without these packages");
    }
    report(&packages);
}

#[cfg(test)]
mod tests {
    use super::{BINDER, WDN, candidates};

    #[test]
    fn candidates_only_name_what_is_missing() {
        assert!(candidates(false, false).is_empty());
        assert_eq!(candidates(true, false), [BINDER]);
        assert_eq!(candidates(false, true), [WDN]);
        assert_eq!(candidates(true, true), [BINDER, WDN]);
    }
}
