// SPDX-License-Identifier: GPL-3.0-or-later
//! Instance listing, session start and container operations.

use bdroid_client::Client;
use bdroid_proto::{
    DisplayMode, InstanceList, InstancePlan, InstancePlanParams, InstanceState, InstanceSummary,
    PrepareInstanceParams, TranslatorChoice, WaydroidOptions, WindowScale,
};
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use crate::emit;
use crate::images::{ImageDownloadOptions, cache_image};
use crate::progress::Progress;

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
    warn(&result.warning);
    emit(json, &result, || println!("{} {}", result.id, result.state))?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn session(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.start_session(name)?;
    warn(&result.warning);
    emit(json, &result, || println!("{} {}", result.id, result.state))?;
    Ok(ExitCode::SUCCESS)
}

fn warn(warning: &Option<String>) {
    if let Some(text) = warning {
        eprintln!("warning: {text}");
    }
}

pub(crate) fn ensure_instance(
    socket: &Path,
    name: &str,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let result = client.ensure_instance(name)?;
    warn(&result.warning);
    emit(json, &result, || {
        println!(
            "{} {} adb {} ({}, {})",
            result.id,
            state_name(result.state),
            adb_port_text(result.adb_port),
            result.action,
            result.adb
        )
    })?;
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
    /// None lets the daemon apply `user.default_mode`.
    pub(crate) mode: Option<DisplayMode>,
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

/// `prepare` flags are a patch: a flag the caller omitted keeps the stored value.
fn merge_waydroid(mut base: WaydroidOptions, patch: &WaydroidOptions) -> WaydroidOptions {
    base.memory_limit_mib = patch.memory_limit_mib.or(base.memory_limit_mib);
    base.memory_high_mib = patch.memory_high_mib.or(base.memory_high_mib);
    base.cpu_limit = patch.cpu_limit.or(base.cpu_limit);
    base.pids_limit = patch.pids_limit.or(base.pids_limit);
    base.io_limit_mib = patch.io_limit_mib.or(base.io_limit_mib);
    base.width = patch.width.or(base.width);
    base.height = patch.height.or(base.height);
    base.lcd_density = patch.lcd_density.or(base.lcd_density);
    base.refresh_hz = patch.refresh_hz.or(base.refresh_hz);
    base.data_size_mib = patch.data_size_mib.or(base.data_size_mib);
    base.user_data = patch.user_data.clone().or(base.user_data);
    base.gpu_mode = patch.gpu_mode.or(base.gpu_mode);
    base.native_gl = patch.native_gl.or(base.native_gl);
    base.adb = patch.adb.or(base.adb);
    base
}

fn confirm(prompt: &str) -> Result<bool, Box<dyn std::error::Error>> {
    if !std::io::stdin().is_terminal() {
        return Err(crate::refused(format!(
            "{prompt}: re-run with --yes to confirm non-interactively"
        )));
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

/// Gate a destructive action before any daemon or privileged call. `--yes` is the only
/// consent an agent can give; a terminal gets a prompt and a non-terminal gets a refusal.
pub(crate) fn confirm_destructive(
    json: bool,
    yes: bool,
    action: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    if yes {
        return Ok(());
    }
    if json {
        return Err(crate::refused(format!(
            "{action} needs --yes in --json mode"
        )));
    }
    if !confirm(&format!("{action}?"))? {
        return Err(crate::cancelled("cancelled before any change"));
    }
    Ok(())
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
        return Err(crate::refused(error.clone()));
    }
    if options.dry_run {
        return Ok(ExitCode::SUCCESS);
    }
    let needs_download = !plan.downloads.is_empty();
    let needs_root = !plan.installs.is_empty();
    if needs_download && options.offline {
        return Err(crate::refused(format!(
            "offline: {} artifact(s) are missing; run the matching `bdroid … download` command while online",
            plan.downloads.len()
        )));
    }
    if needs_download || needs_root {
        let what = if needs_download && needs_root {
            "download the missing artifacts and run the privileged install"
        } else if needs_download {
            "download the missing artifacts"
        } else {
            "run the privileged install for cached artifacts"
        };
        confirm_destructive(json, options.yes, &format!("{what} for {}", options.name))?;
    }
    let mut progress = Progress::new(!json);
    for item in &plan.downloads {
        match item.kind.as_str() {
            "translator" => {
                let translator = plan
                    .translator
                    .ok_or("the plan asked for a translator download without a translator")?;
                client.download_translator_with_progress(translator, |phase, done, total| {
                    progress.update(phase, done, total);
                })?;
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
                    |phase, done, total| {
                        progress.update(phase, done, total);
                    },
                )?;
            }
            "runtime" => {
                client.download_runtime_with_progress(
                    &item.id,
                    options.base_url.clone(),
                    |phase, done, total| {
                        progress.update(phase, done, total);
                    },
                )?;
            }
            other => return Err(format!("unknown plan download kind {other}").into()),
        }
    }
    progress.finish();
    for item in &plan.installs {
        match item.kind.as_str() {
            // The daemon calls rootd over its already-running socket. That keeps `create`
            // to one privileged prompt (the setup pass) instead of one pkexec per artifact.
            "image" => {
                client.install_image_id(&item.id)?;
            }
            "runtime" => {
                client.install_runtime_id(&item.id)?;
            }
            "translator" => continue,
            other => return Err(format!("unknown plan install kind {other}").into()),
        }
    }
    let result = client.create_instance(prepare_params(
        options.name,
        options.mode,
        Some(options.scale),
        Bindings {
            runtime: plan.runtime_id,
            translator: plan.translator.map(concrete_choice),
            image: plan.image_system,
            image_vendor: plan.image_vendor,
        },
        options.waydroid,
    ))?;
    emit(json, &result, || println!("created {}", result.id))?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn prepare_instance(
    socket: &Path,
    options: PrepareOptions<'_>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut client = Client::connect(socket)?;
    let stored = client
        .instance_status(options.name)?
        .waydroid
        .unwrap_or_default();
    let waydroid = merge_waydroid(stored, options.waydroid);
    let result = client.prepare_instance(prepare_params(
        options.name,
        options.mode,
        options.scale,
        options.bindings,
        &waydroid,
    ))?;
    emit(json, &result, || println!("prepared {}", result.id))?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn delete_instance(
    socket: &Path,
    name: &str,
    force: bool,
    yes: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    confirm_destructive(json, yes, &format!("delete {name} and its user data"))?;
    let mut client = Client::connect(socket)?;
    let result = client.delete_instance(name, force)?;
    emit(json, &result, || println!("deleted {}", result.id))?;
    Ok(ExitCode::SUCCESS)
}

pub(crate) fn reset_instance(
    socket: &Path,
    name: &str,
    yes: bool,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    confirm_destructive(json, yes, &format!("erase Android user data for {name}"))?;
    let mut client = Client::connect(socket)?;
    let result = client.reset_instance(name)?;
    emit(json, &result, || println!("{} user data erased", result.id))?;
    Ok(ExitCode::SUCCESS)
}

fn display_mode_name(mode: DisplayMode) -> &'static str {
    match mode {
        DisplayMode::Shell => "shell",
        DisplayMode::Direct => "direct",
        DisplayMode::Headless => "headless",
    }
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

fn adb_port_text(port: u16) -> String {
    if port == 0 {
        "off".to_owned()
    } else {
        port.to_string()
    }
}

fn adb_text(instance: &InstanceSummary) -> String {
    adb_port_text(instance.adb_port)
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
                display_mode_name(instance.display_mode),
                format!("{} {}", adb_text(instance), broken).trim_end()
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Poll the cached foreground value until the requested package appears.
///
/// The shell monitor writes it every two seconds; a headless instance has no
/// monitor, so this helper is for display modes with a shell.
pub(crate) fn wait_foreground(
    socket: &Path,
    name: &str,
    package: &str,
    timeout_secs: u64,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let timeout = timeout_secs.clamp(1, 3600);
    let deadline = Instant::now() + Duration::from_secs(timeout);
    let mut client = Client::connect(socket)?;
    loop {
        let status = client.instance_status(name)?;
        if status.foreground.as_deref() == Some(package) {
            let elapsed = timeout
                .saturating_sub(deadline.saturating_duration_since(Instant::now()).as_secs());
            emit(
                json,
                &serde_json::json!({"id": name, "foreground": package, "waited_secs": elapsed}),
                || println!("{name} foreground {package}"),
            )?;
            return Ok(ExitCode::SUCCESS);
        }
        if Instant::now() >= deadline {
            return Err(crate::refused(format!(
                "{name} did not foreground {package} within {timeout}s; the value comes from the shell monitor"
            )));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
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
        return Err(crate::refused(format!(
            "instance {name} not found; run `bdroid ls`"
        )));
    };
    // `instance.list` reconciles state and the live ADB port; this adds rootd's
    // boot flag. A rootd hiccup must not hide the instance file details.
    let live = client.instance_status(&instance.id).ok();
    if json {
        let mut value = serde_json::to_value(instance)?;
        if let (Some(live), Some(object)) = (&live, value.as_object_mut()) {
            object.insert("state".to_owned(), serde_json::to_value(live.state)?);
            object.insert("adb_port".to_owned(), serde_json::json!(live.adb_port));
            object.insert(
                "boot_completed".to_owned(),
                serde_json::json!(live.boot_completed),
            );
            if let Some(mode) = live.display_mode {
                object.insert("display_mode".to_owned(), serde_json::to_value(mode)?);
            }
            if let Some(ip) = &live.adb_ip {
                object.insert("adb_ip".to_owned(), serde_json::json!(ip));
            }
            if let Some(serial) = &live.adb_serial {
                object.insert("adb_serial".to_owned(), serde_json::json!(serial));
            }
            if let Some(package) = &live.foreground {
                object.insert("foreground".to_owned(), serde_json::json!(package));
            }
        }
        println!("{}", serde_json::to_string_pretty(&value)?);
    } else {
        let state = live.as_ref().map_or(instance.state, |live| live.state);
        let adb_port = live
            .as_ref()
            .map_or(instance.adb_port, |live| live.adb_port);
        println!("id:         {}", instance.id);
        println!("state:      {}", state_name(state));
        println!(
            "runtime:    {}",
            instance.runtime_id.as_deref().unwrap_or("-")
        );
        println!("image:      {}", image_text(instance));
        println!("translator: {}", instance.translator.as_str());
        println!("gpu:        {}", gpu_text(instance));
        println!("mode:       {}", display_mode_name(instance.display_mode));
        println!("adb:        {}", adb_port_text(adb_port));
        if let Some(live) = &live {
            println!(
                "boot:       {}",
                if live.boot_completed { "yes" } else { "no" }
            );
            if let Some(serial) = &live.adb_serial {
                println!("serial:     {serial}");
            }
            if let Some(package) = &live.foreground {
                println!("foreground: {package}");
            }
        }
        if let Some(broken) = &instance.broken {
            println!("broken:     {broken}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::merge_waydroid;
    use bdroid_proto::{GpuMode, WaydroidOptions};

    #[test]
    fn prepare_patches_only_the_options_it_was_given() {
        let stored = WaydroidOptions {
            width: Some(1280),
            height: Some(720),
            lcd_density: Some(240),
            gpu_mode: Some(GpuMode::Mesa),
            adb: Some(false),
            ..WaydroidOptions::default()
        };
        let patch = WaydroidOptions {
            width: Some(1920),
            adb: Some(true),
            ..WaydroidOptions::default()
        };
        let merged = merge_waydroid(stored, &patch);
        assert_eq!(merged.width, Some(1920));
        assert_eq!(merged.height, Some(720));
        assert_eq!(merged.lcd_density, Some(240));
        assert_eq!(merged.gpu_mode, Some(GpuMode::Mesa));
        assert_eq!(merged.adb, Some(true));
    }
}
