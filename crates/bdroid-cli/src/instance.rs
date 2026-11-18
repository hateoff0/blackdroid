// SPDX-License-Identifier: GPL-3.0-or-later
//! Instance listing, session start and container operations.

use bdroid_client::Client;
use bdroid_core::{image_cache_dir, runtime_cache_dir};
use bdroid_proto::{
    DisplayMode, InstanceList, InstancePlan, InstancePlanParams, InstanceState, InstanceSummary,
    PrepareInstanceParams, TranslatorChoice, WaydroidOptions, WindowScale,
};
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;

use crate::admin::admin_operation;
use crate::images::{ImageDownloadOptions, cache_image};

pub(crate) fn container_op(
    socket: &Path,
    name: &str,
    start: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = if start {
        client.start_container(name)?
    } else {
        client.stop_container(name)?
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} {}", result.id, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn session(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.start_session(name)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("{} {}", result.id, result.state);
    }
    Ok(ExitCode::SUCCESS)
}

fn concrete_choice(translator: bdroid_proto::ArmTranslator) -> TranslatorChoice {
    match translator {
        bdroid_proto::ArmTranslator::None => TranslatorChoice::None,
        bdroid_proto::ArmTranslator::Libndk => TranslatorChoice::Libndk,
        bdroid_proto::ArmTranslator::Libhoudini => TranslatorChoice::Libhoudini,
    }
}

/// Artifact bindings shared by `create` and `prepare`.
pub(crate) struct Bindings {
    pub(crate) runtime: Option<String>,
    pub(crate) translator: Option<TranslatorChoice>,
    /// An installed/available image id, or `auto` to follow the runtime requirements.
    pub(crate) image: Option<String>,
    pub(crate) image_vendor: Option<String>,
}

pub(crate) struct PrepareOptions<'a> {
    pub(crate) name: &'a str,
    pub(crate) mode: Option<DisplayMode>,
    pub(crate) scale: Option<WindowScale>,
    pub(crate) bindings: Bindings,
    pub(crate) waydroid: &'a WaydroidOptions,
}

pub(crate) struct CreateOptions<'a> {
    pub(crate) name: &'a str,
    pub(crate) mode: DisplayMode,
    pub(crate) scale: WindowScale,
    pub(crate) bindings: Bindings,
    pub(crate) waydroid: &'a WaydroidOptions,
    pub(crate) dry_run: bool,
    pub(crate) yes: bool,
    pub(crate) offline: bool,
    pub(crate) base_url: Option<String>,
}

fn prepare_params(
    name: &str,
    mode: Option<DisplayMode>,
    scale: Option<WindowScale>,
    bindings: Bindings,
    waydroid: &WaydroidOptions,
) -> PrepareInstanceParams {
    PrepareInstanceParams {
        name: name.to_owned(),
        mode,
        scale,
        runtime_id: bindings.runtime,
        translator: bindings.translator,
        image_system: bindings.image,
        image_vendor: bindings.image_vendor,
        waydroid: waydroid.clone(),
    }
}

fn confirm(prompt: &str) -> Result<bool, Box<dyn std::error::Error>> {
    if !std::io::stdin().is_terminal() {
        return Err(format!("{prompt}: re-run with --yes to confirm non-interactively").into());
    }
    print!("{prompt} [y/N] ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}

fn print_plan(plan: &InstancePlan, dry_run: bool) {
    println!("runtime:    {}", plan.runtime_id.as_deref().unwrap_or("-"));
    println!("            {}", plan.runtime_note);
    match (&plan.image_system, &plan.image_vendor) {
        (Some(system), Some(vendor)) if system != vendor => {
            println!("image:      system {system}, vendor {vendor}");
        }
        (Some(system), _) => println!("image:      {system}"),
        _ => println!("image:      none"),
    }
    println!("            {}", plan.image_note);
    match plan.translator {
        Some(translator) => println!("translator: {}", translator.as_str()),
        None => println!("translator: keep"),
    }
    println!("            {}", plan.translator_reason);
    match plan.gpu_mode {
        Some(gpu) => println!("gpu:        {}", gpu.as_str()),
        None => println!("gpu:        runtime default"),
    }
    if plan.native_gl {
        println!("            native-gl");
    }
    for error in &plan.errors {
        println!("error:      {error}");
    }
    if plan.downloads.is_empty() {
        println!("downloads:  none");
    } else {
        let items: Vec<String> = plan
            .downloads
            .iter()
            .map(|item| {
                format!(
                    "{}/{} ({})",
                    item.kind,
                    item.id,
                    crate::cache::human_size(item.bytes)
                )
            })
            .collect();
        println!("downloads:  {}", items.join(", "));
    }
    if !plan.installs.is_empty() {
        let items: Vec<String> = plan
            .installs
            .iter()
            .map(|item| format!("{}/{}", item.kind, item.id))
            .collect();
        println!("admin:      {}", items.join(", "));
    }
    println!(
        "result:     {} {}",
        if dry_run { "would create" } else { "creates" },
        plan.name
    );
}

pub(crate) fn create_instance(
    socket: &Path,
    options: CreateOptions<'_>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let image = options
        .bindings
        .image
        .clone()
        .filter(|value| value != "auto");
    let plan = client.plan_instance(InstancePlanParams {
        name: options.name.to_owned(),
        runtime_id: options.bindings.runtime.clone(),
        translator: options.bindings.translator,
        image_system: image.clone(),
        image_vendor: options.bindings.image_vendor.clone(),
        gpu_mode: options.waydroid.gpu_mode,
        native_gl: options.waydroid.native_gl.unwrap_or(false),
    })?;
    if json && options.dry_run {
        println!("{}", serde_json::to_string_pretty(&plan)?);
    } else if !json {
        print_plan(&plan, options.dry_run);
    }
    if let Some(error) = plan.errors.first() {
        return Err(error.clone().into());
    }
    if options.dry_run {
        return Ok(ExitCode::SUCCESS);
    }
    let needs_download = !plan.downloads.is_empty();
    let needs_root = !plan.installs.is_empty();
    if needs_download && options.offline {
        return Err(format!(
            "offline: {} artifact(s) are missing; run the matching `bdroid … download` command while online",
            plan.downloads.len()
        )
        .into());
    }
    if (needs_download || needs_root) && !options.yes {
        if json {
            return Err("missing artifacts need --yes in --json mode".into());
        }
        let what = if needs_download && needs_root {
            "download the missing artifacts and run the privileged install"
        } else if needs_download {
            "download the missing artifacts"
        } else {
            "run the privileged install for cached artifacts"
        };
        if !confirm(&format!("{what} for {}?", options.name))? {
            return Err("cancelled before any change".into());
        }
    }
    for item in &plan.downloads {
        match item.kind.as_str() {
            "translator" => {
                let translator = plan
                    .translator
                    .ok_or("the plan asked for a translator download without a translator")?;
                client.download_translator(translator)?;
            }
            "image" => {
                cache_image(
                    socket,
                    ImageDownloadOptions {
                        id: Some(item.id.clone()),
                        url: None,
                        official: false,
                        android_version: None,
                        variant: "vanilla".to_owned(),
                        vendor: "MAINLINE".to_owned(),
                        arch: None,
                        base_url: options.base_url.clone(),
                    },
                )?;
            }
            "runtime" => {
                client.download_runtime(&item.id, options.base_url.clone())?;
            }
            other => return Err(format!("unknown plan download kind {other}").into()),
        }
    }
    for item in &plan.installs {
        let path = match item.kind.as_str() {
            "image" => image_cache_dir(&bdroid_core::home()).join(&item.id),
            "runtime" => runtime_cache_dir(&bdroid_core::home()).join(&item.id),
            "translator" => continue,
            other => return Err(format!("unknown plan install kind {other}").into()),
        };
        let code = admin_operation(
            if item.kind == "image" {
                "image.install"
            } else {
                "runtime.install"
            },
            &path.display().to_string(),
        )?;
        if code != ExitCode::SUCCESS {
            return Ok(code);
        }
    }
    let result = client.create_instance(prepare_params(
        options.name,
        Some(options.mode),
        Some(options.scale),
        Bindings {
            runtime: plan.runtime_id,
            translator: plan.translator.map(concrete_choice),
            image: plan.image_system,
            image_vendor: plan.image_vendor,
        },
        options.waydroid,
    ))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("created {}", result.id);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn prepare_instance(
    socket: &Path,
    options: PrepareOptions<'_>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.prepare_instance(prepare_params(
        options.name,
        options.mode,
        options.scale,
        options.bindings,
        options.waydroid,
    ))?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("prepared {}", result.id);
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn delete_instance(
    socket: &Path,
    name: &str,
    force: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.delete_instance(name, force)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&result)?);
    } else {
        println!("deleted {}", result.id);
    }
    Ok(ExitCode::SUCCESS)
}

fn state_name(state: InstanceState) -> &'static str {
    match state {
        InstanceState::Stopped => "stopped",
        InstanceState::Starting => "starting",
        InstanceState::Running => "running",
        InstanceState::Stopping => "stopping",
        InstanceState::Frozen => "frozen",
        InstanceState::Broken => "broken",
    }
}

fn image_text(instance: &InstanceSummary) -> String {
    match (&instance.image_system, &instance.image_vendor) {
        (Some(system), Some(vendor)) if system != vendor => format!("{system} / {vendor}"),
        (Some(system), _) => system.clone(),
        (None, _) => "-".to_owned(),
    }
}

fn gpu_text(instance: &InstanceSummary) -> String {
    match instance.gpu_mode {
        Some(mode) if instance.native_gl == Some(true) => {
            format!("{} +native-gl", mode.as_str())
        }
        Some(mode) => mode.as_str().to_owned(),
        None => "auto".to_owned(),
    }
}

fn adb_text(instance: &InstanceSummary) -> String {
    if instance.adb_port == 0 {
        "off".to_owned()
    } else {
        instance.adb_port.to_string()
    }
}

pub(crate) fn list_instances(
    socket: &Path,
    wide: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let list: InstanceList = client.list_instances()?;
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
    } else if wide {
        println!(
            "{:<20} {:<9} {:<26} {:<26} {:<11} {:<22} ADB",
            "ID", "STATE", "RUNTIME", "IMAGE", "TRANSLATOR", "GPU"
        );
        for instance in &list.instances {
            println!(
                "{:<20} {:<9} {:<26} {:<26} {:<11} {:<22} {}",
                instance.id,
                state_name(instance.state),
                instance.runtime_id.as_deref().unwrap_or("-"),
                image_text(instance),
                instance.translator.as_str(),
                gpu_text(instance),
                adb_text(instance)
            );
        }
    } else {
        for instance in &list.instances {
            let broken = instance.broken.as_deref().unwrap_or("");
            println!(
                "{:<32} {:<9} {:<8} {}",
                instance.id,
                state_name(instance.state),
                format!("{:?}", instance.display_mode).to_lowercase(),
                format!("{} {}", adb_text(instance), broken).trim_end()
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn instance_info(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let list: InstanceList = client.list_instances()?;
    let Some(instance) = list
        .instances
        .iter()
        .find(|instance| instance.id == name || instance.name == name)
    else {
        return Err(format!("instance {name} not found; run `bdroid ls`").into());
    };
    if json {
        println!("{}", serde_json::to_string_pretty(instance)?);
    } else {
        println!("id:         {}", instance.id);
        println!("state:      {}", state_name(instance.state));
        println!(
            "runtime:    {}",
            instance.runtime_id.as_deref().unwrap_or("-")
        );
        println!("image:      {}", image_text(instance));
        println!("translator: {}", instance.translator.as_str());
        println!("gpu:        {}", gpu_text(instance));
        println!("adb:        {}", adb_text(instance));
        if let Some(broken) = &instance.broken {
            println!("broken:     {broken}");
        }
    }
    Ok(ExitCode::SUCCESS)
}
