// SPDX-License-Identifier: GPL-3.0-or-later
//! `bdroid trace`: why the foreground app stutters, not just how much.

use crate::bench::{
    ADB_TIMEOUT_SECS, MIN_INTERVALS, candidates, latency, pick_layer, resolve_package, shell,
};
use bdroid_client::Client;
use bdroid_core::bench::{FrameData, sample_interval_ms};
use bdroid_core::trace::{self, Hitch, LogEvent};
use std::collections::HashSet;
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant};

/// Lines per log pull. A larger tail can hit the daemon's output cap and lose
/// the newest lines, which are the ones that matter.
const LOG_LINES: &str = "400";
/// The cause is usually logged just before the stutter, the effect after.
const BEFORE_MS: f64 = 100.0;
const AFTER_MS: f64 = 100.0;
const TOP_HITCHES: usize = 5;
const TOP_JSON: usize = 20;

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
    // The probe snapshot can contain frames from long before the run (a static
    // layer keeps its old buffer); only intervals from now on belong to the trace.
    let start_ms = first.presents.last().copied().unwrap_or_default() as f64 / 1e6;
    let mut last_present = first.presents.last().copied().unwrap_or_default();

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
        println!("length:   {seconds}s — do the thing that stutters");
    }

    let mut data = FrameData::new();
    data.add(&first);
    let mut snapshots = 1u32;
    let mut sink = LogSink::default();
    sink.add(pull_log(&mut client, name));

    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut stalls = data.stall_count();
    while Instant::now() < deadline {
        let started = Instant::now();
        if let Some(snapshot) = latency(&mut client, name, &layer) {
            if let Some(last) = snapshot.presents.last() {
                last_present = last_present.max(*last);
            }
            data.add(&snapshot);
            snapshots += 1;
            if data.stall_count() > stalls {
                // Pull now, while the evidence is still in the log ring.
                sink.add(pull_log(&mut client, name));
                stalls = data.stall_count();
            }
        }
        let elapsed = started.elapsed();
        if elapsed < interval {
            std::thread::sleep(interval - elapsed);
        }
    }
    sink.add(pull_log(&mut client, name));

    let end_ms = last_present as f64 / 1e6;
    let events: Vec<LogEvent> = std::mem::take(&mut sink.events)
        .into_iter()
        .filter(|event| event.t_ms >= start_ms - BEFORE_MS && event.t_ms <= end_ms + AFTER_MS)
        .collect();

    let threshold = (data.target_period_ms() * 1.5).max(8.0);
    let intervals: Vec<(f64, f64)> = data
        .intervals()
        .map(|(start, len)| (start as f64 / 1e6, len))
        .collect();
    let stall_list: Vec<(f64, f64)> = data
        .stalls()
        .map(|(start, len)| (start as f64 / 1e6, len))
        .collect();
    let mut hitches = trace::hitches(&intervals, &stall_list, threshold);
    hitches.retain(|hitch| hitch.t_ms >= start_ms);
    trace::correlate(&mut hitches, &events, BEFORE_MS, AFTER_MS);
    let mut verdicts = trace::verdicts(&hitches, data.frame_count(), data.jank_pct(1.5));
    if !sink.available {
        verdicts.push(trace::Verdict {
            kind: None,
            headline: "Guest log unavailable".into(),
            detail: "`logcat -v monotonic` failed; the stutters are measured but not explained."
                .into(),
        });
    }

    let enough = data.interval_count() >= MIN_INTERVALS;
    if json {
        let mut worst: Vec<&Hitch> = hitches.iter().collect();
        worst.sort_by(|a, b| b.len_ms.total_cmp(&a.len_ms));
        worst.truncate(TOP_JSON);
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
                "threshold_ms": threshold,
                "intervals": data.interval_count(),
                "frames": data.frame_count(),
                "jank_pct": data.jank_pct(1.5),
                "stutters_total": hitches.len(),
                "stutters": worst,
                "log_events": events.len(),
                "log_available": sink.available,
                "log_truncated": sink.truncated,
                "verdicts": verdicts,
                "enough_data": enough,
            }))?
        );
    } else {
        print_report(Report {
            data: &data,
            hitches: &hitches,
            verdicts: &verdicts,
            log_events: events.len(),
            log_available: sink.available,
            log_truncated: sink.truncated,
            start_ms,
            threshold,
            enough,
        });
    }
    Ok(if enough {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

struct Report<'a> {
    data: &'a FrameData,
    hitches: &'a [Hitch],
    verdicts: &'a [trace::Verdict],
    log_events: usize,
    log_available: bool,
    log_truncated: bool,
    start_ms: f64,
    threshold: f64,
    enough: bool,
}

fn print_report(report: Report<'_>) {
    let Report {
        data,
        hitches,
        verdicts,
        log_events,
        log_available,
        log_truncated,
        start_ms,
        threshold,
        enough,
    } = report;
    println!();
    if !enough {
        println!(
            "not enough data ({} intervals). Was the app in the foreground and moving?",
            data.interval_count()
        );
        return;
    }
    println!(
        "stutters: {} of {} intervals ({:.1}%), threshold >{:.2} ms",
        hitches.len(),
        data.interval_count(),
        100.0 * hitches.len() as f64 / data.interval_count() as f64,
        threshold
    );
    if !log_available {
        println!("log:      unavailable — logcat failed");
    } else if log_truncated {
        println!("log:      {log_events} events in the window (tail truncated by the daemon)");
    } else {
        println!("log:      {log_events} events in the window");
    }

    if !hitches.is_empty() {
        println!("worst:");
        let mut worst: Vec<&Hitch> = hitches.iter().collect();
        worst.sort_by(|a, b| b.len_ms.total_cmp(&a.len_ms));
        for hitch in worst.iter().take(TOP_HITCHES) {
            let at = (hitch.t_ms - start_ms) / 1000.0;
            match hitch.evidence.first() {
                Some(event) => println!(
                    "  {:8.2} ms at +{:6.1}s — {} [{}]: {}",
                    hitch.len_ms,
                    at,
                    event.kind.label(),
                    event.tag,
                    event.msg
                ),
                None => println!(
                    "  {:8.2} ms at +{:6.1}s — no matching log event",
                    hitch.len_ms, at
                ),
            }
        }
        println!();
    }
    println!("verdicts:");
    for verdict in verdicts {
        println!("  - {}", verdict.headline);
        println!("    {}", verdict.detail);
    }
}

#[derive(Default)]
struct LogSink {
    seen: HashSet<(u64, u32, String)>,
    events: Vec<LogEvent>,
    available: bool,
    truncated: bool,
}

impl LogSink {
    fn add(&mut self, pull: LogPull) {
        self.available |= pull.ok;
        self.truncated |= pull.truncated;
        for event in pull.events {
            // Consecutive pulls overlap; counting the same line twice would
            // wreck the verdict.
            let key = (
                (event.t_ms * 1000.0) as u64,
                event.pid,
                format!("{}:{}", event.tag, event.msg),
            );
            if self.seen.insert(key) {
                self.events.push(event);
            }
        }
    }
}

struct LogPull {
    events: Vec<LogEvent>,
    ok: bool,
    truncated: bool,
}

fn pull_log(client: &mut Client, name: &str) -> LogPull {
    let args = vec![
        "logcat".to_owned(),
        "-d".to_owned(),
        "-v".to_owned(),
        "monotonic".to_owned(),
        "-t".to_owned(),
        LOG_LINES.to_owned(),
        // hwcomposer writes two lines per frame; without this the ring covers
        // a fraction of a second. The star filter keeps everything else at I+.
        "hwcomposer:S".to_owned(),
        "'*:I'".to_owned(),
    ];
    match client.adb_shell_with_timeout(name, args, ADB_TIMEOUT_SECS) {
        Ok(output) if !output.timed_out && output.exit_code == 0 => LogPull {
            events: trace::parse_log(&output.output),
            ok: true,
            truncated: output.truncated,
        },
        _ => LogPull {
            events: Vec::new(),
            ok: false,
            truncated: false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_pulls_are_deduplicated() {
        let event = LogEvent {
            t_ms: 1234.5,
            pid: 42,
            tag: "art".into(),
            kind: trace::Kind::Gc,
            msg: "GC freed 1".into(),
        };
        let mut sink = LogSink::default();
        sink.add(LogPull {
            events: vec![event.clone()],
            ok: true,
            truncated: false,
        });
        sink.add(LogPull {
            events: vec![event],
            ok: true,
            truncated: false,
        });
        assert_eq!(sink.events.len(), 1);
        assert!(sink.available);
    }
}
