// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid apk inspect`: read the binary AndroidManifest.xml without aapt.

use bdroid_core::{InstanceName, ROOT_HOME, load_instance, valid_package};
use bdroid_proto::ArmTranslator;
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process::ExitCode;

/// A real manifest is tens of kilobytes; the limit also bounds a forged entry.
const MANIFEST_LIMIT: u64 = 8 << 20;
/// A large APK has thousands of entries; 16 MiB of names is already implausible.
const DIRECTORY_LIMIT: u64 = 16 << 20;
/// Deflate cannot expand a manifest by more than this, so cap the read as well.
const COMPRESSED_LIMIT: u64 = MANIFEST_LIMIT * 2;

const EOCD_SIGNATURE: u32 = 0x0605_4b50;
const CENTRAL_SIGNATURE: u32 = 0x0201_4b50;
const LOCAL_SIGNATURE: u32 = 0x0403_4b50;

const RES_XML_TYPE: u16 = 0x0003;
const RES_STRING_POOL: u16 = 0x0001;
const RES_XML_RESOURCE_MAP: u16 = 0x0180;
const RES_XML_START_ELEMENT: u16 = 0x0102;
const RES_XML_END_ELEMENT: u16 = 0x0103;

const ATTR_NAME: u32 = 0x0101_0003;
const ATTR_ENABLED: u32 = 0x0101_000e;
const ATTR_TARGET_ACTIVITY: u32 = 0x0101_0202;
const ATTR_VERSION_CODE: u32 = 0x0101_021b;
const ATTR_VERSION_NAME: u32 = 0x0101_021c;

const TYPE_STRING: u8 = 0x03;
const TYPE_INT_DEC: u8 = 0x10;
const TYPE_INT_HEX: u8 = 0x11;
const TYPE_INT_BOOLEAN: u8 = 0x12;

#[derive(Debug)]
struct ApkError(String);

impl std::fmt::Display for ApkError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ApkError {}

fn bad(message: impl Into<String>) -> ApkError {
    ApkError(message.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AbiCompat {
    /// No native code: runs on any ABI.
    Universal,
    /// Ships native code for the host ABI.
    Native,
    /// Only ARM native code on an x86 host: needs libhoudini or libndk.
    NeedsTranslation,
    /// Only ARM native code, and the instance already has a translator.
    Translated,
    /// Native code for no ABI the guest can run.
    Incompatible,
}

impl AbiCompat {
    fn as_str(self) -> &'static str {
        match self {
            Self::Universal => "universal",
            Self::Native => "native",
            Self::NeedsTranslation => "needs_translation",
            Self::Translated => "translated",
            Self::Incompatible => "incompatible",
        }
    }
}

#[derive(Debug)]
struct Apk {
    package: String,
    version_name: Option<String>,
    version_code: Option<u64>,
    launch_activity: Option<String>,
    native_abis: Vec<String>,
    abi: AbiCompat,
}

#[derive(Debug, Default)]
struct Manifest {
    package: Option<String>,
    version_name: Option<String>,
    version_code: Option<u64>,
    launch_activity: Option<String>,
    /// A disabled launcher alias is not startable, but its target usually is.
    fallback_activity: Option<String>,
}

struct Component {
    name: String,
    enabled: bool,
    target: Option<String>,
    main: bool,
    launcher: bool,
}

enum Value {
    Str(String),
    Int(u64),
    Bool(bool),
    Other,
}

pub(crate) fn run(
    file: &Path,
    instance: Option<&str>,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let instance = match instance {
        Some(name) => {
            let name = InstanceName::new(name).map_err(|e| crate::refused(e.to_string()))?;
            let record = load_instance(Path::new(ROOT_HOME), name.as_str()).map_err(|e| {
                crate::refused(format!("cannot read instance {}: {e}", name.as_str()))
            })?;
            Some((name.as_str().to_owned(), record.config.translator))
        }
        None => None,
    };
    let translator = instance
        .as_ref()
        .map_or(ArmTranslator::None, |(_, translator)| *translator);
    let host = host_abi();
    let apk = inspect_apk(file, host, translator)?;

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "path": file.display().to_string(),
                "package": apk.package,
                "version_name": apk.version_name,
                "version_code": apk.version_code,
                "launch_activity": apk.launch_activity,
                "native_abis": apk.native_abis,
                "abi": apk.abi.as_str(),
                "instance": instance.as_ref().map(|(name, _)| name.as_str()),
                "translator": instance.as_ref().map(|(_, translator)| translator.as_str()),
            }))?
        );
    } else {
        println!("package: {}", apk.package);
        match (&apk.version_name, apk.version_code) {
            (Some(name), Some(code)) => println!("version: {name} ({code})"),
            (Some(name), None) => println!("version: {name}"),
            (None, Some(code)) => println!("version code: {code}"),
            (None, None) => {}
        }
        println!(
            "launcher: {}",
            apk.launch_activity.as_deref().unwrap_or("(none)")
        );
        println!(
            "native ABIs: {}",
            if apk.native_abis.is_empty() {
                "(none)".to_owned()
            } else {
                apk.native_abis.join(", ")
            }
        );
        let verdict = match apk.abi {
            AbiCompat::Universal => "no native code; runs on any ABI".to_owned(),
            AbiCompat::Native => format!("native for {host}"),
            AbiCompat::NeedsTranslation => {
                "ARM-only; needs an ARM translator (libhoudini or libndk)".to_owned()
            }
            AbiCompat::Translated => {
                let translator = instance
                    .as_ref()
                    .map_or("an ARM translator", |(_, translator)| translator.as_str());
                format!("ARM-only; translated by {translator}")
            }
            AbiCompat::Incompatible => format!("no native code for {host}"),
        };
        println!("verdict: {verdict}");
    }
    Ok(ExitCode::SUCCESS)
}

fn inspect_apk(path: &Path, host: &str, translator: ArmTranslator) -> Result<Apk, ApkError> {
    let mut file =
        File::open(path).map_err(|e| bad(format!("cannot read {}: {e}", path.display())))?;
    let entries = read_directory(&mut file)?;

    let mut abis = BTreeSet::new();
    for entry in &entries {
        if let Some(rest) = entry.name.strip_prefix("lib/")
            && let Some((abi, file)) = rest.split_once('/')
            && file.ends_with(".so")
            && !abi.is_empty()
        {
            abis.insert(abi.to_owned());
        }
    }

    let manifest_entry = entries
        .iter()
        .filter(|entry| entry.name == "AndroidManifest.xml")
        .collect::<Vec<_>>();
    let manifest_entry = match manifest_entry.as_slice() {
        [] => {
            return Err(bad(
                "AndroidManifest.xml is missing; .apks and .xapk bundles are not supported",
            ));
        }
        [entry] => *entry,
        _ => return Err(bad("APK has more than one AndroidManifest.xml entry")),
    };
    let data = read_entry(&mut file, manifest_entry)?;
    let manifest = parse_manifest(&data)?;
    let package = manifest
        .package
        .ok_or_else(|| bad("AndroidManifest.xml has no package attribute"))?;
    if !valid_package(&package) || !package.contains('.') {
        return Err(bad(format!(
            "AndroidManifest.xml has an invalid package name: {package}"
        )));
    }
    let native_abis: Vec<String> = abis.into_iter().collect();
    let abi = abi_compat(&native_abis, host, translator);
    Ok(Apk {
        package,
        version_name: manifest.version_name,
        version_code: manifest.version_code,
        launch_activity: manifest.launch_activity,
        native_abis,
        abi,
    })
}

struct ZipEntry {
    name: String,
    flags: u16,
    method: u16,
    compressed: u64,
    uncompressed: u64,
    offset: u64,
}

/// Read the central directory only: local-header names are never trusted, and
/// the archive is never extracted, so a name mismatch cannot escape anywhere.
fn read_directory(file: &mut File) -> Result<Vec<ZipEntry>, ApkError> {
    let length = file
        .metadata()
        .map_err(|e| bad(format!("cannot read APK metadata: {e}")))?
        .len();
    if length < 22 {
        return Err(bad("not a valid APK archive: too short"));
    }
    let tail_len = length.min(65_557);
    let mut tail = vec![0u8; tail_len as usize];
    file.seek(SeekFrom::Start(length - tail_len))
        .map_err(|e| bad(format!("cannot read APK: {e}")))?;
    file.read_exact(&mut tail)
        .map_err(|e| bad(format!("cannot read APK: {e}")))?;

    let mut eocd = None;
    for index in (0..=tail.len() - 22).rev() {
        if u32_at(&tail, index) != Some(EOCD_SIGNATURE) {
            continue;
        }
        let comment = u16_at(&tail, index + 20).unwrap_or(0) as usize;
        if index + 22 + comment <= tail.len() {
            eocd = Some(index);
            break;
        }
    }
    let index =
        eocd.ok_or_else(|| bad("not a valid APK archive: end of central directory not found"))?;
    let disk = u16_at(&tail, index + 4).unwrap_or(0);
    let directory_disk = u16_at(&tail, index + 6).unwrap_or(0);
    let disk_entries = u16_at(&tail, index + 8).unwrap_or(0);
    let entries = u16_at(&tail, index + 10).unwrap_or(0);
    let directory_size = u32_at(&tail, index + 12).unwrap_or(0);
    let directory_offset = u32_at(&tail, index + 16).unwrap_or(0);
    if disk != 0 || directory_disk != 0 || disk_entries != entries {
        return Err(bad("multi-disk ZIP archives are not supported"));
    }
    if entries == u16::MAX || directory_size == u32::MAX || directory_offset == u32::MAX {
        // shortcut: ZIP64 APKs are refused; a >4 GiB APK is rare and the manifest
        // is still inspectable from the split APK that carries it.
        return Err(bad("ZIP64 APKs are not supported"));
    }
    let directory_size = directory_size as u64;
    let directory_offset = directory_offset as u64;
    if directory_size > DIRECTORY_LIMIT {
        return Err(bad("APK central directory is implausibly large"));
    }
    match directory_offset.checked_add(directory_size) {
        Some(end) if end <= length => {}
        _ => return Err(bad("APK central directory is out of bounds")),
    }
    let mut directory = vec![0u8; directory_size as usize];
    file.seek(SeekFrom::Start(directory_offset))
        .map_err(|e| bad(format!("cannot read APK: {e}")))?;
    file.read_exact(&mut directory)
        .map_err(|e| bad(format!("cannot read APK: {e}")))?;

    let mut parsed = Vec::with_capacity(entries as usize);
    let mut offset = 0usize;
    for _ in 0..entries {
        if offset + 46 > directory.len() || u32_at(&directory, offset) != Some(CENTRAL_SIGNATURE) {
            return Err(bad("invalid APK central directory entry"));
        }
        let flags = u16_at(&directory, offset + 8).unwrap_or(0);
        let method = u16_at(&directory, offset + 10).unwrap_or(0);
        let compressed = u32_at(&directory, offset + 20).unwrap_or(0) as u64;
        let uncompressed = u32_at(&directory, offset + 24).unwrap_or(0) as u64;
        let name_len = u16_at(&directory, offset + 28).unwrap_or(0) as usize;
        let extra_len = u16_at(&directory, offset + 30).unwrap_or(0) as usize;
        let comment_len = u16_at(&directory, offset + 32).unwrap_or(0) as usize;
        let disk_start = u16_at(&directory, offset + 34).unwrap_or(0);
        let local = u32_at(&directory, offset + 42).unwrap_or(0) as u64;
        let name_start = offset + 46;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| bad("APK central directory overflow"))?;
        let name = directory
            .get(name_start..name_end)
            .ok_or_else(|| bad("truncated APK central directory"))?;
        if disk_start != 0 {
            return Err(bad("multi-disk ZIP archives are not supported"));
        }
        if compressed == u32::MAX as u64
            || uncompressed == u32::MAX as u64
            || local == u32::MAX as u64
        {
            return Err(bad("ZIP64 APKs are not supported"));
        }
        parsed.push(ZipEntry {
            name: String::from_utf8_lossy(name).into_owned(),
            flags,
            method,
            compressed,
            uncompressed,
            offset: local,
        });
        offset = name_end
            .checked_add(extra_len)
            .and_then(|value| value.checked_add(comment_len))
            .ok_or_else(|| bad("APK central directory overflow"))?;
    }
    Ok(parsed)
}

fn read_entry(file: &mut File, entry: &ZipEntry) -> Result<Vec<u8>, ApkError> {
    if entry.flags & 1 != 0 {
        return Err(bad("encrypted APK entries are not supported"));
    }
    if entry.uncompressed > MANIFEST_LIMIT || entry.compressed > COMPRESSED_LIMIT {
        return Err(bad("AndroidManifest.xml is implausibly large"));
    }
    file.seek(SeekFrom::Start(entry.offset))
        .map_err(|e| bad(format!("cannot read AndroidManifest.xml: {e}")))?;
    let mut header = [0u8; 30];
    file.read_exact(&mut header)
        .map_err(|e| bad(format!("cannot read AndroidManifest.xml: {e}")))?;
    if u32_at(&header, 0) != Some(LOCAL_SIGNATURE) {
        return Err(bad("invalid APK local header"));
    }
    let name_len = u16_at(&header, 26).unwrap_or(0) as u64;
    let extra_len = u16_at(&header, 28).unwrap_or(0) as u64;
    let data_offset = entry
        .offset
        .checked_add(30)
        .and_then(|value| value.checked_add(name_len))
        .and_then(|value| value.checked_add(extra_len))
        .ok_or_else(|| bad("APK entry offset overflow"))?;
    file.seek(SeekFrom::Start(data_offset))
        .map_err(|e| bad(format!("cannot read AndroidManifest.xml: {e}")))?;
    let compressed_len = usize::try_from(entry.compressed)
        .map_err(|_| bad("AndroidManifest.xml is implausibly large"))?;
    let mut compressed = vec![0u8; compressed_len];
    file.read_exact(&mut compressed)
        .map_err(|e| bad(format!("cannot read AndroidManifest.xml: {e}")))?;
    let data = match entry.method {
        0 => compressed,
        8 => {
            miniz_oxide::inflate::decompress_to_vec_with_limit(&compressed, MANIFEST_LIMIT as usize)
                .map_err(|_| bad("invalid deflate stream in AndroidManifest.xml"))?
        }
        other => return Err(bad(format!("unsupported APK compression method {other}"))),
    };
    if data.len() as u64 != entry.uncompressed {
        return Err(bad(
            "AndroidManifest.xml size does not match the archive directory",
        ));
    }
    Ok(data)
}

fn host_abi() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "x86_64",
        "x86" => "x86",
        "aarch64" => "arm64-v8a",
        "arm" => "armeabi-v7a",
        other => other,
    }
}

fn abi_compat(abis: &[String], host: &str, translator: ArmTranslator) -> AbiCompat {
    if abis.is_empty() {
        return AbiCompat::Universal;
    }
    let has = |abi: &str| abis.iter().any(|entry| entry == abi);
    let native = match host {
        "x86_64" => has("x86_64") || has("x86"),
        "x86" => has("x86"),
        "arm64-v8a" => has("arm64-v8a") || has("armeabi-v7a") || has("armeabi"),
        "armeabi-v7a" => has("armeabi-v7a") || has("armeabi"),
        other => has(other),
    };
    if native {
        return AbiCompat::Native;
    }
    let arm = has("arm64-v8a") || has("armeabi-v7a") || has("armeabi");
    if arm {
        return if translator == ArmTranslator::None {
            AbiCompat::NeedsTranslation
        } else {
            AbiCompat::Translated
        };
    }
    AbiCompat::Incompatible
}

fn parse_manifest(data: &[u8]) -> Result<Manifest, ApkError> {
    if data.len() < 8 || u16_at(data, 0) != Some(RES_XML_TYPE) {
        return Err(bad(
            "AndroidManifest.xml is not binary AXML (text or encrypted manifest?)",
        ));
    }
    let header = u16_at(data, 2).ok_or_else(|| bad("truncated AXML header"))? as usize;
    let total = u32_at(data, 4).ok_or_else(|| bad("truncated AXML header"))? as usize;
    let end = total.min(data.len());

    let mut strings: Vec<String> = Vec::new();
    let mut res_ids: Vec<u32> = Vec::new();
    let mut path: Vec<String> = Vec::new();
    let mut component: Option<Component> = None;
    let mut manifest = Manifest::default();
    let mut off = header;

    while off + 8 <= end {
        let kind = u16_at(data, off).ok_or_else(|| bad("truncated AXML chunk"))?;
        let header_size =
            u16_at(data, off + 2).ok_or_else(|| bad("truncated AXML chunk"))? as usize;
        let size = u32_at(data, off + 4).ok_or_else(|| bad("truncated AXML chunk"))? as usize;
        if size < 8 || header_size < 8 || header_size > size || off + size > end {
            return Err(bad("invalid AXML chunk size"));
        }
        let chunk = &data[off..off + size];
        match kind {
            RES_STRING_POOL => strings = parse_string_pool(chunk)?,
            RES_XML_RESOURCE_MAP => {
                res_ids = (header_size..size)
                    .step_by(4)
                    .filter_map(|offset| u32_at(chunk, offset))
                    .collect();
            }
            RES_XML_START_ELEMENT => {
                let name = element_name(chunk, header_size, &strings)?;
                let attrs = read_attributes(chunk, header_size, &strings, &res_ids)?;
                start_element(&name, &attrs, &path, &mut component, &mut manifest);
                path.push(name);
            }
            RES_XML_END_ELEMENT => {
                let name = element_name(chunk, header_size, &strings)?;
                let closes_component = component.is_some()
                    && (name == "activity" || name == "activity-alias")
                    && path.len() == 3
                    && path[0] == "manifest"
                    && path[1] == "application";
                if closes_component && let Some(current) = component.take() {
                    finish_component(current, &mut manifest);
                }
                if path.pop().as_deref() != Some(name.as_str()) {
                    return Err(bad("unbalanced AXML elements"));
                }
            }
            _ => {}
        }
        off += size;
    }

    if !path.is_empty() {
        return Err(bad("truncated AXML: unclosed elements"));
    }
    if let Some(fallback) = manifest.fallback_activity.take()
        && manifest.launch_activity.is_none()
    {
        manifest.launch_activity = Some(fallback);
    }
    Ok(manifest)
}

fn start_element(
    name: &str,
    attrs: &[(String, Value)],
    path: &[String],
    component: &mut Option<Component>,
    manifest: &mut Manifest,
) {
    if name == "manifest" && path.is_empty() {
        if let Some(package) = attr_str(attrs, "package") {
            manifest.package.get_or_insert(package);
        }
        if let Some(version) = attr_str(attrs, "versionName") {
            manifest.version_name = Some(version);
        }
        if let Some(code) = attr_int(attrs, "versionCode") {
            manifest.version_code = Some(code);
        }
    }

    let under_application = path.len() == 2 && path[0] == "manifest" && path[1] == "application";
    if (name == "activity" || name == "activity-alias") && under_application {
        *component = None;
        if let Some(component_name) = attr_str(attrs, "name") {
            *component = Some(Component {
                name: component_name,
                // shortcut: a resource reference for android:enabled is treated as
                // enabled; resolve resources.arsc only if a real APK needs it.
                enabled: attr_bool(attrs, "enabled").unwrap_or(true),
                target: (name == "activity-alias")
                    .then(|| attr_str(attrs, "targetActivity"))
                    .flatten(),
                main: false,
                launcher: false,
            });
        }
        return;
    }

    let in_filter = path.len() == 4
        && path[0] == "manifest"
        && path[1] == "application"
        && path[3] == "intent-filter";
    if name == "intent-filter"
        && path.len() == 3
        && path[0] == "manifest"
        && path[1] == "application"
    {
        if let Some(current) = component.as_mut() {
            current.main = false;
            current.launcher = false;
        }
        return;
    }
    if !in_filter {
        return;
    }
    match name {
        "action" => {
            if attr_str(attrs, "name").as_deref() == Some("android.intent.action.MAIN")
                && let Some(current) = component.as_mut()
            {
                current.main = true;
            }
        }
        "category" => {
            if let Some(value) = attr_str(attrs, "name")
                && (value == "android.intent.category.LAUNCHER"
                    || value == "android.intent.category.LEANBACK_LAUNCHER")
                && let Some(current) = component.as_mut()
            {
                current.launcher = true;
            }
        }
        _ => {}
    }
}

fn finish_component(component: Component, manifest: &mut Manifest) {
    if !(component.main && component.launcher) {
        return;
    }
    let Some(package) = manifest.package.as_deref() else {
        return;
    };
    let activity = full_activity(package, &component.name);
    if !valid_activity(&activity) {
        return;
    }
    if component.enabled {
        if manifest.launch_activity.is_none() {
            manifest.launch_activity = Some(activity);
        }
    } else if manifest.fallback_activity.is_none() {
        let target = component
            .target
            .as_deref()
            .map(|target| full_activity(package, target))
            .filter(|target| valid_activity(target))
            .unwrap_or(activity);
        manifest.fallback_activity = Some(target);
    }
}

fn full_activity(package: &str, name: &str) -> String {
    if name.starts_with('.') {
        format!("{package}{name}")
    } else if name.contains('.') {
        name.to_owned()
    } else {
        format!("{package}.{name}")
    }
}

fn valid_activity(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '$'))
}

fn element_name(chunk: &[u8], header: usize, strings: &[String]) -> Result<String, ApkError> {
    let index = u32_at(chunk, header + 4).ok_or_else(|| bad("truncated AXML element"))?;
    Ok(strings.get(index as usize).cloned().unwrap_or_default())
}

fn read_attributes(
    chunk: &[u8],
    header: usize,
    strings: &[String],
    res_ids: &[u32],
) -> Result<Vec<(String, Value)>, ApkError> {
    let start = u16_at(chunk, header + 8).ok_or_else(|| bad("truncated AXML element"))? as usize;
    let size = u16_at(chunk, header + 10).ok_or_else(|| bad("truncated AXML element"))? as usize;
    let count = u16_at(chunk, header + 12).ok_or_else(|| bad("truncated AXML element"))? as usize;
    if size < 20 {
        return Err(bad("invalid AXML attribute size"));
    }
    let mut attrs = Vec::with_capacity(count);
    for index in 0..count {
        let Some(base) = index
            .checked_mul(size)
            .and_then(|offset| offset.checked_add(start))
            .and_then(|offset| offset.checked_add(header))
        else {
            return Err(bad("AXML attribute offset overflow"));
        };
        let name_index = u32_at(chunk, base + 4).ok_or_else(|| bad("truncated AXML attribute"))?;
        let raw = u32_at(chunk, base + 8).ok_or_else(|| bad("truncated AXML attribute"))?;
        let data_type = *chunk
            .get(base + 15)
            .ok_or_else(|| bad("truncated AXML attribute"))?;
        let data = u32_at(chunk, base + 16).ok_or_else(|| bad("truncated AXML attribute"))?;
        let name = attribute_name(strings, res_ids, name_index);
        if name.is_empty() {
            continue;
        }
        let value = match data_type {
            TYPE_STRING => {
                let index = if (data as usize) < strings.len() {
                    data
                } else {
                    raw
                };
                strings
                    .get(index as usize)
                    .cloned()
                    .map_or(Value::Other, Value::Str)
            }
            TYPE_INT_DEC | TYPE_INT_HEX => Value::Int(data as u64),
            TYPE_INT_BOOLEAN => Value::Bool(data != 0),
            _ => Value::Other,
        };
        attrs.push((name, value));
    }
    Ok(attrs)
}

fn attribute_name(strings: &[String], res_ids: &[u32], index: u32) -> String {
    if index == u32::MAX {
        return String::new();
    }
    let name = strings.get(index as usize).cloned().unwrap_or_default();
    if !name.is_empty() {
        return name;
    }
    res_ids
        .get(index as usize)
        .and_then(|id| known_attr(*id))
        .unwrap_or_default()
        .to_owned()
}

fn known_attr(id: u32) -> Option<&'static str> {
    match id {
        ATTR_NAME => Some("name"),
        ATTR_ENABLED => Some("enabled"),
        ATTR_TARGET_ACTIVITY => Some("targetActivity"),
        ATTR_VERSION_CODE => Some("versionCode"),
        ATTR_VERSION_NAME => Some("versionName"),
        _ => None,
    }
}

fn attr_str(attrs: &[(String, Value)], name: &str) -> Option<String> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, value)| match value {
            Value::Str(text) => Some(text.clone()),
            _ => None,
        })
}

fn attr_int(attrs: &[(String, Value)], name: &str) -> Option<u64> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, value)| match value {
            Value::Int(number) => Some(*number),
            Value::Str(text) => text.parse().ok(),
            _ => None,
        })
}

fn attr_bool(attrs: &[(String, Value)], name: &str) -> Option<bool> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .and_then(|(_, value)| match value {
            Value::Bool(flag) => Some(*flag),
            Value::Int(0) => Some(false),
            Value::Int(_) => Some(true),
            Value::Str(text) if text == "false" => Some(false),
            Value::Str(text) if text == "true" => Some(true),
            _ => None,
        })
}

fn parse_string_pool(chunk: &[u8]) -> Result<Vec<String>, ApkError> {
    let header_size = u16_at(chunk, 2).ok_or_else(|| bad("truncated AXML string pool"))? as usize;
    let count = u32_at(chunk, 8).ok_or_else(|| bad("truncated AXML string pool"))? as usize;
    let flags = u32_at(chunk, 16).ok_or_else(|| bad("truncated AXML string pool"))?;
    let strings_start =
        u32_at(chunk, 20).ok_or_else(|| bad("truncated AXML string pool"))? as usize;
    let utf8 = flags & 0x100 != 0;
    if header_size < 28 || count > chunk.len().saturating_sub(header_size) / 4 {
        return Err(bad("invalid AXML string pool"));
    }

    let mut strings = Vec::with_capacity(count);
    for index in 0..count {
        let offset = u32_at(chunk, header_size + index * 4)
            .ok_or_else(|| bad("truncated AXML string pool"))? as usize;
        let position = strings_start
            .checked_add(offset)
            .ok_or_else(|| bad("AXML string offset overflow"))?;
        if position >= chunk.len() {
            return Err(bad("AXML string offset out of bounds"));
        }
        let text = if utf8 {
            let (_, position) = read_utf8_len(chunk, position)?;
            let (bytes, position) = read_utf8_len(chunk, position)?;
            let end = position
                .checked_add(bytes)
                .ok_or_else(|| bad("AXML string length overflow"))?;
            let slice = chunk
                .get(position..end)
                .ok_or_else(|| bad("truncated AXML string"))?;
            String::from_utf8_lossy(slice).into_owned()
        } else {
            let mut position = position;
            let mut units =
                u16_at(chunk, position).ok_or_else(|| bad("truncated AXML string"))? as usize;
            position += 2;
            if units & 0x8000 != 0 {
                let low =
                    u16_at(chunk, position).ok_or_else(|| bad("truncated AXML string"))? as usize;
                units = ((units & 0x7fff) << 16) | low;
                position += 2;
            }
            let bytes = units
                .checked_mul(2)
                .ok_or_else(|| bad("AXML string length overflow"))?;
            let end = position
                .checked_add(bytes)
                .ok_or_else(|| bad("AXML string length overflow"))?;
            let slice = chunk
                .get(position..end)
                .ok_or_else(|| bad("truncated AXML string"))?;
            let units: Vec<u16> = slice
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            String::from_utf16_lossy(&units)
        };
        strings.push(text);
    }
    Ok(strings)
}

fn read_utf8_len(chunk: &[u8], position: usize) -> Result<(usize, usize), ApkError> {
    let first = *chunk
        .get(position)
        .ok_or_else(|| bad("truncated AXML string"))?;
    if first & 0x80 == 0 {
        return Ok((first as usize, position + 1));
    }
    let second = *chunk
        .get(position + 1)
        .ok_or_else(|| bad("truncated AXML string"))?;
    Ok((
        (((first & 0x7f) as usize) << 8) | second as usize,
        position + 2,
    ))
}

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RES: &[(&str, u32)] = &[
        ("name", ATTR_NAME),
        ("enabled", ATTR_ENABLED),
        ("targetActivity", ATTR_TARGET_ACTIVITY),
        ("versionCode", ATTR_VERSION_CODE),
        ("versionName", ATTR_VERSION_NAME),
    ];

    enum TValue {
        Str(&'static str),
        Int(u32),
        Bool(bool),
    }

    struct Attr(&'static str, TValue);

    enum Event {
        Start(&'static str, Vec<Attr>),
        End(&'static str),
    }

    fn index(strings: &mut Vec<String>, value: &str) -> u32 {
        if let Some(index) = strings.iter().position(|entry| entry == value) {
            return index as u32;
        }
        strings.push(value.to_owned());
        (strings.len() - 1) as u32
    }

    fn build_axml(events: &[Event], utf8: bool) -> Vec<u8> {
        let mut strings: Vec<String> = RES.iter().map(|(name, _)| (*name).to_owned()).collect();
        for event in events {
            match event {
                Event::Start(name, attrs) => {
                    index(&mut strings, name);
                    for Attr(name, value) in attrs {
                        index(&mut strings, name);
                        if let TValue::Str(value) = value {
                            index(&mut strings, value);
                        }
                    }
                }
                Event::End(name) => {
                    index(&mut strings, name);
                }
            }
        }

        let mut data = Vec::new();
        let mut offsets = Vec::new();
        for text in &strings {
            offsets.push(data.len() as u32);
            if utf8 {
                data.push(text.encode_utf16().count() as u8);
                data.push(text.len() as u8);
                data.extend(text.as_bytes());
                data.push(0);
            } else {
                let units: Vec<u16> = text.encode_utf16().collect();
                data.extend((units.len() as u16).to_le_bytes());
                for unit in units {
                    data.extend(unit.to_le_bytes());
                }
                data.extend(0u16.to_le_bytes());
            }
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
        let strings_start = 28 + offsets.len() * 4;
        let mut pool = Vec::new();
        pool.extend(RES_STRING_POOL.to_le_bytes());
        pool.extend(28u16.to_le_bytes());
        pool.extend(((strings_start + data.len()) as u32).to_le_bytes());
        pool.extend((strings.len() as u32).to_le_bytes());
        pool.extend(0u32.to_le_bytes());
        pool.extend((if utf8 { 0x100u32 } else { 0 }).to_le_bytes());
        pool.extend((strings_start as u32).to_le_bytes());
        pool.extend(0u32.to_le_bytes());
        for offset in offsets {
            pool.extend(offset.to_le_bytes());
        }
        pool.extend(data);

        let mut map = Vec::new();
        map.extend(RES_XML_RESOURCE_MAP.to_le_bytes());
        map.extend(8u16.to_le_bytes());
        map.extend(((8 + RES.len() * 4) as u32).to_le_bytes());
        for (_, id) in RES {
            map.extend(id.to_le_bytes());
        }

        let find = |value: &str| -> u32 {
            strings
                .iter()
                .position(|entry| entry == value)
                .expect("test string") as u32
        };
        let mut body = Vec::new();
        for event in events {
            match event {
                Event::Start(name, attrs) => {
                    let mut chunk = Vec::new();
                    chunk.extend(RES_XML_START_ELEMENT.to_le_bytes());
                    chunk.extend(16u16.to_le_bytes());
                    chunk.extend(0u32.to_le_bytes());
                    chunk.extend(1u32.to_le_bytes());
                    chunk.extend(u32::MAX.to_le_bytes());
                    chunk.extend(u32::MAX.to_le_bytes());
                    chunk.extend(find(name).to_le_bytes());
                    chunk.extend(20u16.to_le_bytes());
                    chunk.extend(20u16.to_le_bytes());
                    chunk.extend((attrs.len() as u16).to_le_bytes());
                    chunk.extend([0u8; 6]);
                    for Attr(name, value) in attrs {
                        let name = find(name);
                        let (raw, kind, data) = match value {
                            TValue::Str(value) => {
                                let value = find(value);
                                (value, TYPE_STRING, value)
                            }
                            TValue::Int(value) => (u32::MAX, TYPE_INT_DEC, *value),
                            TValue::Bool(value) => (u32::MAX, TYPE_INT_BOOLEAN, *value as u32),
                        };
                        chunk.extend(u32::MAX.to_le_bytes());
                        chunk.extend(name.to_le_bytes());
                        chunk.extend(raw.to_le_bytes());
                        chunk.extend(8u16.to_le_bytes());
                        chunk.push(0);
                        chunk.push(kind);
                        chunk.extend(data.to_le_bytes());
                    }
                    let size = chunk.len() as u32;
                    chunk[4..8].copy_from_slice(&size.to_le_bytes());
                    body.extend(chunk);
                }
                Event::End(name) => {
                    let mut chunk = Vec::new();
                    chunk.extend(RES_XML_END_ELEMENT.to_le_bytes());
                    chunk.extend(16u16.to_le_bytes());
                    chunk.extend(24u32.to_le_bytes());
                    chunk.extend(1u32.to_le_bytes());
                    chunk.extend(u32::MAX.to_le_bytes());
                    chunk.extend(u32::MAX.to_le_bytes());
                    chunk.extend(find(name).to_le_bytes());
                    body.extend(chunk);
                }
            }
        }

        let mut out = Vec::new();
        out.extend(RES_XML_TYPE.to_le_bytes());
        out.extend(8u16.to_le_bytes());
        out.extend(((8 + pool.len() + map.len() + body.len()) as u32).to_le_bytes());
        out.extend(pool);
        out.extend(map);
        out.extend(body);
        out
    }

    fn launcher(package: &'static str, activity: &'static str) -> Vec<Event> {
        vec![
            Event::Start(
                "manifest",
                vec![
                    Attr("package", TValue::Str(package)),
                    Attr("versionCode", TValue::Int(42)),
                    Attr("versionName", TValue::Str("1.2.3")),
                ],
            ),
            Event::Start("application", vec![]),
            Event::Start("activity", vec![Attr("name", TValue::Str(activity))]),
            Event::Start("intent-filter", vec![]),
            Event::Start(
                "action",
                vec![Attr("name", TValue::Str("android.intent.action.MAIN"))],
            ),
            Event::End("action"),
            Event::Start(
                "category",
                vec![Attr(
                    "name",
                    TValue::Str("android.intent.category.LAUNCHER"),
                )],
            ),
            Event::End("category"),
            Event::End("intent-filter"),
            Event::End("activity"),
            Event::End("application"),
            Event::End("manifest"),
        ]
    }

    /// Minimal deflated ZIP writer: the reader is tested against a real archive,
    /// and the `zip` crate is avoided because its 2.x line is under advisories.
    fn write_apk(path: &Path, manifest: &[u8], libs: &[&str]) {
        let mut body = Vec::new();
        let mut directory = Vec::new();
        let mut files: Vec<(&str, &[u8])> = vec![
            ("AndroidManifest.xml", manifest),
            ("classes.dex", b"dex\n035\0"),
        ];
        files.extend(libs.iter().map(|lib| (*lib, &b"\x7fELF"[..])));
        let mut count = 0u16;
        for (name, data) in files {
            let offset = body.len() as u32;
            let compressed = miniz_oxide::deflate::compress_to_vec(data, 6);
            let crc = crc32(data);
            body.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            body.extend_from_slice(&20u16.to_le_bytes());
            body.extend_from_slice(&0u16.to_le_bytes());
            body.extend_from_slice(&8u16.to_le_bytes());
            body.extend_from_slice(&[0u8; 4]);
            body.extend_from_slice(&crc.to_le_bytes());
            body.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
            body.extend_from_slice(&(data.len() as u32).to_le_bytes());
            body.extend_from_slice(&(name.len() as u16).to_le_bytes());
            body.extend_from_slice(&0u16.to_le_bytes());
            body.extend_from_slice(name.as_bytes());
            body.extend_from_slice(&compressed);

            directory.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            directory.extend_from_slice(&20u16.to_le_bytes());
            directory.extend_from_slice(&20u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&8u16.to_le_bytes());
            directory.extend_from_slice(&[0u8; 4]);
            directory.extend_from_slice(&crc.to_le_bytes());
            directory.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
            directory.extend_from_slice(&(data.len() as u32).to_le_bytes());
            directory.extend_from_slice(&(name.len() as u16).to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&0u16.to_le_bytes());
            directory.extend_from_slice(&0u32.to_le_bytes());
            directory.extend_from_slice(&offset.to_le_bytes());
            directory.extend_from_slice(name.as_bytes());
            count += 1;
        }
        let directory_offset = body.len() as u32;
        body.extend_from_slice(&directory);
        body.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        body.extend_from_slice(&count.to_le_bytes());
        body.extend_from_slice(&count.to_le_bytes());
        body.extend_from_slice(&(directory.len() as u32).to_le_bytes());
        body.extend_from_slice(&directory_offset.to_le_bytes());
        body.extend_from_slice(&0u16.to_le_bytes());
        std::fs::write(path, body).unwrap();
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in data {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    #[test]
    fn parses_utf8_and_utf16_manifests() {
        for utf8 in [true, false] {
            let manifest =
                parse_manifest(&build_axml(&launcher("com.example.demo", ".Main"), utf8)).unwrap();
            assert_eq!(manifest.package.as_deref(), Some("com.example.demo"));
            assert_eq!(manifest.version_name.as_deref(), Some("1.2.3"));
            assert_eq!(manifest.version_code, Some(42));
            assert_eq!(
                manifest.launch_activity.as_deref(),
                Some("com.example.demo.Main")
            );
        }
    }

    #[test]
    fn ignores_a_nested_manifest() {
        let events = vec![
            Event::Start(
                "manifest",
                vec![Attr("package", TValue::Str("com.real.app"))],
            ),
            Event::Start("application", vec![]),
            Event::Start(
                "manifest",
                vec![Attr("package", TValue::Str("com.fake.app"))],
            ),
            Event::End("manifest"),
            Event::End("application"),
            Event::End("manifest"),
        ];
        let manifest = parse_manifest(&build_axml(&events, true)).unwrap();
        assert_eq!(manifest.package.as_deref(), Some("com.real.app"));
    }

    #[test]
    fn skips_a_disabled_launcher_alias() {
        let events = vec![
            Event::Start(
                "manifest",
                vec![Attr("package", TValue::Str("com.example.demo"))],
            ),
            Event::Start("application", vec![]),
            Event::Start(
                "activity-alias",
                vec![
                    Attr("name", TValue::Str(".Alias")),
                    Attr("targetActivity", TValue::Str(".Real")),
                    Attr("enabled", TValue::Bool(false)),
                ],
            ),
            Event::Start("intent-filter", vec![]),
            Event::Start(
                "action",
                vec![Attr("name", TValue::Str("android.intent.action.MAIN"))],
            ),
            Event::End("action"),
            Event::Start(
                "category",
                vec![Attr(
                    "name",
                    TValue::Str("android.intent.category.LAUNCHER"),
                )],
            ),
            Event::End("category"),
            Event::End("intent-filter"),
            Event::End("activity-alias"),
            Event::Start("activity", vec![Attr("name", TValue::Str(".Main"))]),
            Event::Start("intent-filter", vec![]),
            Event::Start(
                "action",
                vec![Attr("name", TValue::Str("android.intent.action.MAIN"))],
            ),
            Event::End("action"),
            Event::Start(
                "category",
                vec![Attr(
                    "name",
                    TValue::Str("android.intent.category.LAUNCHER"),
                )],
            ),
            Event::End("category"),
            Event::End("intent-filter"),
            Event::End("activity"),
            Event::End("application"),
            Event::End("manifest"),
        ];
        let manifest = parse_manifest(&build_axml(&events, true)).unwrap();
        assert_eq!(
            manifest.launch_activity.as_deref(),
            Some("com.example.demo.Main")
        );
    }

    #[test]
    fn a_disabled_alias_falls_back_to_its_target() {
        let events = vec![
            Event::Start(
                "manifest",
                vec![Attr("package", TValue::Str("com.example.demo"))],
            ),
            Event::Start("application", vec![]),
            Event::Start(
                "activity-alias",
                vec![
                    Attr("name", TValue::Str(".Alias")),
                    Attr("targetActivity", TValue::Str(".Real")),
                    Attr("enabled", TValue::Bool(false)),
                ],
            ),
            Event::Start("intent-filter", vec![]),
            Event::Start(
                "action",
                vec![Attr("name", TValue::Str("android.intent.action.MAIN"))],
            ),
            Event::End("action"),
            Event::Start(
                "category",
                vec![Attr(
                    "name",
                    TValue::Str("android.intent.category.LAUNCHER"),
                )],
            ),
            Event::End("category"),
            Event::End("intent-filter"),
            Event::End("activity-alias"),
            Event::End("application"),
            Event::End("manifest"),
        ];
        let manifest = parse_manifest(&build_axml(&events, false)).unwrap();
        assert_eq!(
            manifest.launch_activity.as_deref(),
            Some("com.example.demo.Real")
        );
    }

    #[test]
    fn abi_verdicts_cover_native_arm_and_incompatible() {
        let abis = |list: &[&str]| {
            list.iter()
                .map(|entry| (*entry).to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            abi_compat(&[], "x86_64", ArmTranslator::None),
            AbiCompat::Universal
        );
        assert_eq!(
            abi_compat(&abis(&["x86_64"]), "x86_64", ArmTranslator::None),
            AbiCompat::Native
        );
        assert_eq!(
            abi_compat(&abis(&["arm64-v8a"]), "x86_64", ArmTranslator::None),
            AbiCompat::NeedsTranslation
        );
        assert_eq!(
            abi_compat(&abis(&["arm64-v8a"]), "x86_64", ArmTranslator::Libhoudini),
            AbiCompat::Translated
        );
        assert_eq!(
            abi_compat(&abis(&["mips"]), "x86_64", ArmTranslator::None),
            AbiCompat::Incompatible
        );
    }

    #[test]
    fn inspects_a_real_zip_and_reads_abis() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.apk");
        write_apk(
            &path,
            &build_axml(&launcher("com.example.demo", ".Main"), true),
            &["lib/arm64-v8a/libdemo.so", "lib/armeabi-v7a/libdemo.so"],
        );
        let apk = inspect_apk(&path, "x86_64", ArmTranslator::Libhoudini).unwrap();
        assert_eq!(apk.package, "com.example.demo");
        assert_eq!(apk.native_abis, vec!["arm64-v8a", "armeabi-v7a"]);
        assert_eq!(apk.abi, AbiCompat::Translated);
        assert_eq!(
            apk.launch_activity.as_deref(),
            Some("com.example.demo.Main")
        );
    }

    #[test]
    fn rejects_a_corrupt_manifest() {
        assert!(parse_manifest(b"not axml").is_err());
        let mut data = build_axml(&launcher("com.example.demo", ".Main"), true);
        data.truncate(40);
        assert!(parse_manifest(&data).is_err());
    }
}
