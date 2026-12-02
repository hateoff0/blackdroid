// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid bench`: frame timing for the foreground app of one instance.

use bdroid_client::Client;
use bdroid_core::bench::{FrameData, Snapshot, parse_latency, sample_interval_ms};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// A candidate that never presents is not the game; probe before committing.
const MIN_PROBE_FRAMES: usize = 5;
/// Below this the percentiles are not worth reporting.
pub(crate) const MIN_INTERVALS: usize = 30;
pub(crate) const ADB_TIMEOUT_SECS: u64 = 5;
const MAX_LAYER_LEN: usize = 512;

pub(crate) fn run(
    socket: &Path,
    name: &str,
    package: Option<&str>,
    seconds: u64,
    json: bool,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    let seconds = seconds.clamp(1, 3600);
    let mut client = Client::connect(socket)?;
    let package = resolve_package(&mut client, name, package)?;

    let list = shell(&mut client, name, &["dumpsys", "SurfaceFlinger", "--list"])?;
    let candidates = candidates(&list, &package);
    if candidates.is_empty() {
        return Err(crate::refused(format!(
            "no SurfaceFlinger layer for {package}; is the game in the foreground?"
        )));
    }
    let Some((layer, first)) = pick_layer(&mut client, name, &candidates, json) else {
        return Err(crate::refused(format!(
            "no layer returns frame data for {package}; a static screen produces no frames"
        )));
    };

    let interval = Duration::from_millis(sample_interval_ms(first.refresh_ns));
    if !json {
        println!("instance: {name}");
        println!("package:  {package}");
        println!("layer:    {layer}");
        println!(
            "refresh:  {:.2} ms ({:.1} Hz), sampling every {} ms",
            first.refresh_ns as f64 / 1e6,
            1e9 / first.refresh_ns as f64,
            interval.as_millis()
        );
        println!("length:   {seconds}s — play the game; a static screen ruins the measurement");
    }

    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut data = FrameData::new();
    data.add(&first);
    let mut snapshots = 1u32;
    while Instant::now() < deadline {
        let started = Instant::now();
        if let Some(snapshot) = latency(&mut client, name, &layer) {
            data.add(&snapshot);
            snapshots += 1;
        }
        let elapsed = started.elapsed();
        if elapsed < interval {
            std::thread::sleep(interval - elapsed);
        }
    }

    let enough = data.interval_count() >= MIN_INTERVALS;
    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "id": name,
                "package": package,
                "layer": layer,
                "seconds": seconds,
                "snapshots": snapshots,
                "refresh_ms": data.refresh_ms(),
                "sample_interval_ms": interval.as_millis() as u64,
                "intervals": data.interval_count(),
                "frames": data.frame_count(),
                "p50_ms": data.percentile(50.0),
                "p95_ms": data.percentile(95.0),
                "p99_ms": data.percentile(99.0),
                "p999_ms": data.percentile(99.9),
                "worst_ms": data.percentile(100.0),
                "mean_ms": data.mean_ms(),
                "target_fps": data.target_fps(),
                "target_period_ms": data.target_period_ms(),
                "below_refresh": data.is_below_refresh(),
                "jank_1_5": data.jank_count(1.5),
                "jank_1_5_pct": data.jank_pct(1.5),
                "jank_2": data.jank_count(2.0),
                "jank_2_pct": data.jank_pct(2.0),
                "stalls": data.stall_count(),
                "worst_stall_ms": data.worst_stall_ms(),
                "coverage_pct": data.coverage_pct(),
                "enough_data": enough,
            }))?
        );
    } else {
        print_report(&data, snapshots, enough);
    }
    Ok(if enough {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn print_report(data: &FrameData, snapshots: u32, enough: bool) {
    println!("{snapshots} snapshots taken");
    println!();
    if !enough {
        println!(
            "not enough data ({} intervals). Was the game in the foreground and moving?",
            data.interval_count()
        );
        return;
    }
    let p50 = data.percentile(50.0);
    let mean = data.mean_ms();
    println!(
        "frame timing ({} intervals, {} unique frames)",
        data.interval_count(),
        data.frame_count()
    );
    println!("  p50            : {p50:7.2} ms   -> {:6.1} FPS", fps(p50));
    println!("  p95            : {:7.2} ms", data.percentile(95.0));
    println!("  p99            : {:7.2} ms", data.percentile(99.0));
    println!("  p99.9          : {:7.2} ms", data.percentile(99.9));
    println!("  worst          : {:7.2} ms", data.percentile(100.0));
    println!(
        "  mean           : {mean:7.2} ms   -> {:6.1} FPS",
        fps(mean)
    );
    println!(
        "  refresh        : {:7.2} ms   -> {:6.1} Hz",
        data.refresh_ms(),
        fps(data.refresh_ms())
    );
    if data.is_below_refresh() {
        println!(
            "  note: the game is locked to {:.0} FPS on a {:.0} Hz display; jank is measured against the game period ({:.2} ms)",
            data.target_fps(),
            fps(data.refresh_ms()),
            data.target_period_ms()
        );
    }
    println!(
        "  jank >1.5x     : {:5}  ({:.2}%)",
        data.jank_count(1.5),
        data.jank_pct(1.5)
    );
    println!(
        "  jank >2x       : {:5}  ({:.2}%)",
        data.jank_count(2.0),
        data.jank_pct(2.0)
    );
    if data.stall_count() > 0 {
        println!(
            "  stalls >1s     : {:5}  (worst {:.2} s)",
            data.stall_count(),
            data.worst_stall_ms() / 1000.0
        );
    }
    let coverage = data.coverage_pct();
    println!("  capture coverage: {coverage:.0}%");
    if coverage < 60.0 {
        println!("  warning: low coverage — the numbers may not be representative");
    }
}

fn fps(period_ms: f64) -> f64 {
    1000.0 / period_ms.max(0.001)
}

/// The explicit package, or the shell's foreground package.
pub(crate) fn resolve_package(
    client: &mut Client,
    name: &str,
    package: Option<&str>,
) -> Result<String, Box<dyn std::error::Error>> {
    match package {
        Some(package) if !bdroid_core::valid_package(package) => {
            Err(crate::refused(format!("invalid package name: {package}")))
        }
        Some(package) => Ok(package.to_owned()),
        None => client.instance_status(name)?.foreground.ok_or_else(|| {
            crate::refused(format!(
                "{name} has no foreground package; start the shell or pass --package"
            ))
        }),
    }
}

/// Layers that mention the package but never present frames.
pub(crate) fn candidates(list: &str, package: &str) -> Vec<String> {
    let package = package.to_ascii_lowercase();
    let mut layers: Vec<&str> = list
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter(|line| line.to_ascii_lowercase().contains(&package))
        .filter(|line| {
            !["ActivityRecord", "Dim", "Blur", "Splash"]
                .iter()
                .any(|skip| line.contains(skip))
        })
        // The layer goes through the guest shell, so keep quoting simple.
        .filter(|line| {
            line.len() <= MAX_LAYER_LEN
                && !line.chars().any(|c| c.is_control())
                && !line.contains('\'')
        })
        .collect();
    // A game's presentation surface is usually BLAST or SurfaceView.
    layers.sort_by_key(|line| !(line.contains("BLAST") || line.contains("SurfaceView")));
    layers.into_iter().map(str::to_owned).collect()
}

pub(crate) fn pick_layer(
    client: &mut Client,
    name: &str,
    candidates: &[String],
    json: bool,
) -> Option<(String, Snapshot)> {
    for layer in candidates {
        let snapshot = latency(client, name, layer);
        let frames = snapshot
            .as_ref()
            .map(|snapshot| snapshot.presents.len())
            .unwrap_or(0);
        if !json {
            println!("  candidate: {layer} -> {frames} frames");
        }
        if let Some(snapshot) = snapshot
            && frames > MIN_PROBE_FRAMES
        {
            return Some((layer.clone(), snapshot));
        }
    }
    None
}

pub(crate) fn latency(client: &mut Client, name: &str, layer: &str) -> Option<Snapshot> {
    let output = client
        .adb_shell_with_timeout(
            name,
            vec![
                "dumpsys".to_owned(),
                "SurfaceFlinger".to_owned(),
                "--latency".to_owned(),
                format!("'{layer}'"),
            ],
            ADB_TIMEOUT_SECS,
        )
        .ok()?;
    if output.timed_out || output.exit_code != 0 {
        return None;
    }
    parse_latency(&output.output)
}

pub(crate) fn shell(
    client: &mut Client,
    name: &str,
    args: &[&str],
) -> Result<String, Box<dyn std::error::Error>> {
    let output = client.adb_shell_with_timeout(
        name,
        args.iter().map(|arg| (*arg).to_owned()).collect(),
        ADB_TIMEOUT_SECS,
    )?;
    if output.timed_out || output.exit_code != 0 {
        return Err(crate::refused(format!(
            "`{}` failed (exit {}); is the instance running with ADB connected?",
            args.join(" "),
            output.exit_code
        )));
    }
    Ok(output.output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_presentation_layer() {
        let list = "\
            ActivityRecord{1a2b com.example.game/.MainActivity}\n\
            Splash Screen com.example.game#0\n\
            SurfaceView[com.example.game/com.example.game.MainActivity]#0\n\
            com.example.game/com.example.game.MainActivity#1\n";
        let layers = candidates(list, "com.example.game");
        assert_eq!(
            layers,
            vec![
                "SurfaceView[com.example.game/com.example.game.MainActivity]#0",
                "com.example.game/com.example.game.MainActivity#1",
            ]
        );
    }

    #[test]
    fn ignores_layers_without_the_package() {
        assert!(
            candidates(
                "SurfaceView[com.other/com.other.Main]#0\n",
                "com.example.game"
            )
            .is_empty()
        );
    }
}
