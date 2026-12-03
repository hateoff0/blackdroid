// SPDX-License-Identifier: GPL-3.0-or-later
//! What Android actually renders on, and whether its frames reach the desktop.
//!
//! `bdroid gpu` proves the host has the assets. This module reads the guest's own evidence:
//! the `GLES:` line SurfaceFlinger prints after loading its EGL implementation, and the
//! display-path errors that can make a hardware-rendered guest invisible.
//!
//! Pure parsing: the caller supplies `dumpsys SurfaceFlinger` and a logcat sample.

use serde::Serialize;

/// The renderer Android loaded, not the renderer the host intended to provide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccelStatus {
    /// SurfaceFlinger is on a real GPU.
    Hardware,
    /// SurfaceFlinger is on the CPU: SwiftShader, llvmpipe, softpipe or similar.
    Software,
    /// Android is not running, or the output has no `GLES:` line.
    Unknown,
}

/// Whether Android's frames reach the host compositor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayStatus {
    /// No display-path error in the sampled log.
    Ok,
    /// The compositor refused Android's buffers, or hwcomposer crashed/disconnected.
    Failed,
    /// No log sample was available.
    Unknown,
}

/// Display-path verdict with the log lines that support it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DisplayHealth {
    pub status: DisplayStatus,
    pub detail: String,
    pub evidence: Vec<String>,
}

impl DisplayHealth {
    fn unknown(detail: impl Into<String>) -> Self {
        Self {
            status: DisplayStatus::Unknown,
            detail: detail.into(),
            evidence: Vec::new(),
        }
    }
}

/// One guest's rendering and presentation verdict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GpuVerdict {
    pub status: AccelStatus,
    /// `nvidia`, `amd`, `intel`, `virtio`, or `None` for an unrecognised but real Mesa GPU.
    pub vendor: Option<String>,
    /// `angle-venus`, `nvidia-native`, `mesa`, `virgl`, `software`.
    pub path: Option<String>,
    /// The raw `GLES:` line, kept as evidence.
    pub gles_line: Option<String>,
    pub detail: String,
    pub display: DisplayHealth,
}

impl GpuVerdict {
    /// A usable guest needs a hardware renderer and no display-path failure.
    pub fn is_healthy(&self) -> bool {
        self.status == AccelStatus::Hardware && self.display.status == DisplayStatus::Ok
    }
}

const SOFTWARE_MARKERS: &[&str] = &[
    "swiftshader",
    "llvmpipe",
    "softpipe",
    "lavapipe",
    "software rasterizer",
];

/// Classify a `dumpsys SurfaceFlinger` sample and a logcat sample.
/// `logcat: None` means the sample could not be read; `Some("")` is a successful read with
/// no matching error lines, which is a clean display path.
pub fn classify_graphics(surfaceflinger: &str, logcat: Option<&str>) -> GpuVerdict {
    let mut verdict = classify_gles(surfaceflinger);
    verdict.display = logcat.map_or_else(
        || DisplayHealth::unknown("no logcat sample"),
        classify_display,
    );
    verdict
}

/// Classify the `GLES:` line in `dumpsys SurfaceFlinger` output.
pub fn classify_gles(dumpsys: &str) -> GpuVerdict {
    let Some(line) = dumpsys
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("GLES:"))
    else {
        return GpuVerdict {
            status: AccelStatus::Unknown,
            vendor: None,
            path: None,
            gles_line: None,
            detail: "no GLES line in SurfaceFlinger output".to_owned(),
            display: DisplayHealth::unknown("no display diagnostics"),
        };
    };
    let lower = line.to_ascii_lowercase();
    let hardware = |vendor: Option<&str>, path: &str, detail: &str| GpuVerdict {
        status: AccelStatus::Hardware,
        vendor: vendor.map(str::to_owned),
        path: Some(path.to_owned()),
        gles_line: Some(line.to_owned()),
        detail: detail.to_owned(),
        display: DisplayHealth::unknown("no display diagnostics"),
    };

    if SOFTWARE_MARKERS.iter().any(|marker| lower.contains(marker)) {
        // ANGLE on SwiftShader-Vulkan is still CPU rendering.
        return GpuVerdict {
            status: AccelStatus::Software,
            vendor: None,
            path: Some("software".to_owned()),
            gles_line: Some(line.to_owned()),
            detail: "software rendering: the guest is not using the GPU".to_owned(),
            display: DisplayHealth::unknown("no display diagnostics"),
        };
    }
    if lower.contains("venus") && lower.contains("nvidia") {
        return hardware(
            Some("nvidia"),
            "angle-venus",
            "NVIDIA GPU through Venus (waydroid-nvidia)",
        );
    }
    if lower.contains("venus") {
        return hardware(None, "angle-venus", "host GPU through Venus");
    }
    if lower.contains("nvidia") || lower.contains("nvk") {
        return hardware(
            Some("nvidia"),
            "nvidia-native",
            "NVIDIA GPU with a guest driver",
        );
    }
    if lower.contains("radeonsi")
        || lower.contains("amd")
        || lower.contains("radeon")
        || lower.contains("radv")
    {
        return hardware(Some("amd"), "mesa", "AMD GPU through Mesa");
    }
    if lower.contains("intel")
        || lower.contains("iris")
        || lower.contains("crocus")
        || lower.contains("anv")
    {
        return hardware(Some("intel"), "mesa", "Intel GPU through Mesa");
    }
    if lower.contains("virgl") || lower.contains("virtio") {
        return hardware(Some("virtio"), "virgl", "virtual GPU through virgl");
    }
    if lower.contains("mesa")
        || lower.contains("freedreno")
        || lower.contains("panfrost")
        || lower.contains("mali")
    {
        return hardware(None, "mesa", "GPU through Mesa");
    }
    GpuVerdict {
        status: AccelStatus::Unknown,
        vendor: None,
        path: None,
        gles_line: Some(line.to_owned()),
        detail: "renderer not recognised; check the GLES line manually".to_owned(),
        display: DisplayHealth::unknown("no display diagnostics"),
    }
}

/// Classify display-path failures in a logcat sample.
///
/// A clean sample only proves that the sampled window is clean; the detail says so. Callers
/// that could not read the log must pass `None` to [`classify_graphics`], not an empty string.
pub fn classify_display(logcat: &str) -> DisplayHealth {
    let import: Vec<&str> = logcat
        .lines()
        .filter(|line| line.contains("failed to import supplied dmabufs"))
        .collect();
    let disconnected: Vec<&str> = logcat
        .lines()
        .filter(|line| line.contains("Wayland client was disconnected"))
        .collect();
    let crashes: Vec<&str> = logcat
        .lines()
        .filter(|line| line.contains("Cmdline:") && line.contains("composer"))
        .collect();
    if import.is_empty() && disconnected.is_empty() && crashes.is_empty() {
        return DisplayHealth {
            status: DisplayStatus::Ok,
            detail: "no display-path error in the sampled log".to_owned(),
            evidence: Vec::new(),
        };
    }
    let mut detail = Vec::new();
    if !import.is_empty() {
        detail.push(format!(
            "the host compositor refused Android's buffers {} time(s)",
            import.len()
        ));
    }
    if !crashes.is_empty() {
        detail.push(format!(
            "Android's hwcomposer crashed {} time(s)",
            crashes.len()
        ));
    } else if !disconnected.is_empty() {
        detail.push("Android's hwcomposer was disconnected from the compositor".to_owned());
    }
    let evidence = import
        .iter()
        .chain(disconnected.iter())
        .chain(crashes.iter())
        .take(5)
        .map(|line| line.trim().chars().take(300).collect())
        .collect();
    DisplayHealth {
        status: DisplayStatus::Failed,
        detail: detail.join("; "),
        evidence,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swiftshader_is_software() {
        let verdict = classify_gles(
            "Display 0\nGLES: Google Inc., Google SwiftShader 4.1.0.7, OpenGL ES 3.0 SwiftShader 4.1.0.7\n",
        );
        assert_eq!(verdict.status, AccelStatus::Software);
        assert_eq!(verdict.path.as_deref(), Some("software"));
    }

    #[test]
    fn angle_on_swiftshader_vulkan_is_software() {
        let verdict = classify_gles(
            "GLES: Google Inc. (Google), ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero) (0x0000C0DE)), SwiftShader driver-5.0.0), OpenGL ES 3.2.0\n",
        );
        assert_eq!(verdict.status, AccelStatus::Software);
    }

    #[test]
    fn waydroid_nvidia_venus_is_hardware() {
        let verdict = classify_gles(
            "GLES: Google Inc. (NVIDIA), ANGLE (NVIDIA, Vulkan 1.3.296 (Virtio-GPU Venus (NVIDIA GeForce RTX 4070 Ti SUPER) (0x00002705)), venus driver-26.0.0), OpenGL ES 3.2.0\n",
        );
        assert_eq!(verdict.status, AccelStatus::Hardware);
        assert_eq!(verdict.vendor.as_deref(), Some("nvidia"));
        assert_eq!(verdict.path.as_deref(), Some("angle-venus"));
    }

    #[test]
    fn mesa_vendors_are_named() {
        let amd = classify_gles(
            "GLES: AMD, AMD Radeon Graphics (radeonsi, raphael_mendocino, LLVM 19.1.7, DRM 3.61, 7.0.0-38-generic), OpenGL ES 3.2 Mesa 25.0.7\n",
        );
        assert_eq!(amd.status, AccelStatus::Hardware);
        assert_eq!(amd.vendor.as_deref(), Some("amd"));

        let intel = classify_gles(
            "GLES: Intel, Mesa Intel(R) Graphics (RPL-S), OpenGL ES 3.2 Mesa 25.0.7\n",
        );
        assert_eq!(intel.vendor.as_deref(), Some("intel"));

        let virgl = classify_gles("GLES: Red Hat, virgl (Mesa 24.0), OpenGL ES 3.1 Mesa 24.0\n");
        assert_eq!(virgl.vendor.as_deref(), Some("virtio"));
        assert_eq!(virgl.path.as_deref(), Some("virgl"));
    }

    #[test]
    fn missing_gles_line_is_unknown() {
        let verdict = classify_gles("error: SurfaceFlinger not running\n");
        assert_eq!(verdict.status, AccelStatus::Unknown);
        assert!(verdict.gles_line.is_none());
    }

    #[test]
    fn unrecognised_renderer_is_unknown_with_evidence() {
        let verdict = classify_gles("GLES: Mystery Corp, Mystery Renderer, OpenGL ES 3.2\n");
        assert_eq!(verdict.status, AccelStatus::Unknown);
        assert!(
            verdict
                .gles_line
                .as_deref()
                .is_some_and(|line| line.contains("Mystery"))
        );
    }

    const HYBRID_FAILURE: &str = "10-19 08:48:23.504 E/wayland-hwc(   92): [destroyed object]: error 7: failed to import supplied dmabufs: Could not bind the given EGLImage to a CoglTexture2D\n10-19 08:48:23.504 E/hwcomposer(   92): *** void *hwc_wayland_thread(void *): Wayland client was disconnected: protocol error: interface ?, object id 0, code 7\n10-19 08:48:23.528 F/DEBUG   (   92): Cmdline: /vendor/bin/hw/android.hardware.graphics.composer@2.1-service --desktop_file_hint=Waydroid.desktop\n";

    #[test]
    fn hardware_rendering_can_still_fail_to_display() {
        let verdict = classify_graphics(
            "GLES: AMD, AMD Ryzen 7 7700X 8-Core Processor (radeonsi, raphael_mendocino, ACO, DRM 3.64, 7.0.0-38-generic), OpenGL ES 3.2 Mesa 26.0.8\n",
            Some(HYBRID_FAILURE),
        );
        assert_eq!(verdict.status, AccelStatus::Hardware);
        assert_eq!(verdict.display.status, DisplayStatus::Failed);
        assert!(verdict.display.detail.contains("refused"));
        assert!(verdict.display.detail.contains("crashed"));
        assert_eq!(verdict.display.evidence.len(), 3);
        assert!(!verdict.is_healthy());
    }

    #[test]
    fn clean_log_is_ok_and_a_missing_sample_is_unknown() {
        assert_eq!(
            classify_display("--------- beginning of main\nI/ActivityManager: start\n").status,
            DisplayStatus::Ok
        );
        assert_eq!(classify_display("").status, DisplayStatus::Ok);
        let verdict =
            classify_graphics("GLES: Intel, Mesa Intel(R) Graphics, OpenGL ES 3.2\n", None);
        assert_eq!(verdict.display.status, DisplayStatus::Unknown);
        assert!(verdict.display.detail.contains("no logcat sample"));
    }

    #[test]
    fn health_requires_both_halves() {
        let mut verdict = classify_gles("GLES: Intel, Mesa Intel(R) Graphics, OpenGL ES 3.2\n");
        assert!(!verdict.is_healthy(), "display unknown is not healthy");
        verdict.display = classify_display("I/ActivityManager: start\n");
        assert!(verdict.is_healthy());

        verdict.status = AccelStatus::Software;
        assert!(!verdict.is_healthy());
    }
}
