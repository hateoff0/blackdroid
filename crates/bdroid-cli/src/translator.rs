// SPDX-License-Identifier: GPL-3.0-or-later
//! Translator list/download/use/remove/verify commands and printing.

use crate::emit;
use bdroid_client::Client;
use bdroid_proto::{ArmTranslator, TranslatorChoice, TranslatorInstallParams, TranslatorResult};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub(crate) fn print_translator(result: &TranslatorResult) {
    println!(
        "{} translator {} {}",
        result.id,
        result.translator.as_str(),
        result.state
    );
}

pub(crate) fn translator_list(
    socket: &Path,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let list = client.list_translators()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
        return Ok(ExitCode::SUCCESS);
    }
    println!(
        "{:<12} {:<9} {:<8} {:<9} INSTANCES",
        "NAME", "PIN", "CACHE", "SIZE"
    );
    for info in &list.translators {
        let instances = if info.instances.is_empty() {
            "-".to_owned()
        } else {
            info.instances.join(", ")
        };
        let bytes = if info.cached_bytes > 0 {
            info.cached_bytes
        } else {
            info.bytes
        };
        println!(
            "{:<12} {:<9} {:<8} {:<9} {}",
            info.name,
            info.pin,
            if info.cached { "cached" } else { "missing" },
            crate::cache::human_size(bytes),
            instances
        );
    }
    println!();
    println!(
        "auto on this host: {} ({})",
        list.auto.as_str(),
        list.auto_reason
    );
    println!("`bdroid translator download NAME` fetches a missing payload");
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn translator_download(
    socket: &Path,
    translator: ArmTranslator,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.download_translator(translator)?;
    emit(json, &result, || {
        println!("{} cached at {}", result.translator.as_str(), result.path)
    })?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn translator_use(
    socket: &Path,
    name: &str,
    translator: TranslatorChoice,
    source: Option<PathBuf>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    if translator == TranslatorChoice::Auto && source.is_some() {
        return Err(crate::invalid(
            "--source needs an explicit translator: libndk or libhoudini",
        ));
    }
    let mut client = Client::connect(socket)?;
    let translator = match translator {
        TranslatorChoice::Auto => client.list_translators()?.auto,
        TranslatorChoice::None => ArmTranslator::None,
        TranslatorChoice::Libndk => ArmTranslator::Libndk,
        TranslatorChoice::Libhoudini => ArmTranslator::Libhoudini,
    };
    let params = TranslatorInstallParams {
        name: name.to_owned(),
        translator,
        source: source.map(|path| path.display().to_string()),
        source_home: String::new(),
    };
    let result = client.translator_apply(params)?;
    emit(json, &result, || print_translator(&result))?;
    Ok(ExitCode::SUCCESS)
}

fn supports_arm(abilist: &str) -> bool {
    abilist.split(',').any(|abi| abi == "arm64-v8a")
        && abilist.split(',').any(|abi| abi == "armeabi-v7a")
}

pub(crate) fn translator_verify(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.adb_shell(
        name,
        vec!["getprop".to_owned(), "ro.product.cpu.abilist".to_owned()],
    )?;
    let abilist = result.output.trim();
    let ok = supports_arm(abilist);
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "name": name,
                "abilist": abilist,
                "ok": ok,
            }))?
        );
    } else {
        println!("{name} abilist: {abilist}");
    }
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

pub(crate) fn translator_remove(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.translator_remove(name)?;
    emit(json, &result, || print_translator(&result))?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::supports_arm;

    #[test]
    fn arm_support_requires_both_guest_abis() {
        assert!(supports_arm("x86_64,arm64-v8a,armeabi-v7a"));
        assert!(!supports_arm("x86_64,arm64-v8a"));
        assert!(!supports_arm("x86_64,armeabi-v7a"));
    }
}
