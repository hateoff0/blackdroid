// SPDX-License-Identifier: GPL-3.0-or-later
//! Translator install/verify/remove commands and printing.

use bdroid_client::Client;
use bdroid_proto::{ArmTranslator, TranslatorInstallParams, TranslatorResult};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

pub(crate) fn print_translator(result: TranslatorResult) {
    println!(
        "{} translator {} {}",
        result.id,
        translator_name(result.translator),
        result.state
    );
}

pub(crate) fn translator_name(translator: ArmTranslator) -> &'static str {
    match translator {
        ArmTranslator::None => "none",
        ArmTranslator::Libndk => "libndk",
        ArmTranslator::Libhoudini => "libhoudini",
    }
}

pub(crate) fn translator_install(
    socket: &Path,
    name: &str,
    translator: ArmTranslator,
    source: Option<PathBuf>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let params = TranslatorInstallParams {
        name: name.to_owned(),
        translator,
        source: source.map(|path| path.display().to_string()),
        source_home: String::new(),
    };
    let mut client = Client::connect(socket)?;
    let result = client.translator_apply(params)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_translator(result);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn translator_verify(
    socket: &Path,
    name: &str,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.adb_shell(
        name,
        vec!["getprop".to_owned(), "ro.product.cpu.abilist".to_owned()],
    )?;
    let abilist = result.output.trim();
    let ok = abilist.split(',').any(|abi| abi == "arm64-v8a")
        && abilist.split(',').any(|abi| abi == "armeabi-v7a");
    println!("{name} abilist: {abilist}");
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
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        print_translator(result);
    }
    Ok(ExitCode::SUCCESS)
}
