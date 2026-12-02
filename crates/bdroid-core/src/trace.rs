// SPDX-License-Identifier: GPL-3.0-or-later
//! Correlates frame stutters with the guest log.
//!
//! `bench` says how bad the frame timing is; this module says what Android was
//! doing at the same moment. Frame timestamps from `SurfaceFlinger --latency`
//! and `logcat -v monotonic` share `CLOCK_MONOTONIC`, so the matching is exact.
//! No I/O here: raw log text goes in, findings come out, and the logic is
//! testable against recorded lines.

use serde::Serialize;
use std::collections::{HashMap, HashSet};

/// What a log line tells us about a stutter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// The app did not respond.
    Anr,
    /// Android lost or re-created the touch device.
    Input,
    /// A process crashed or a tombstone was taken.
    Crash,
    /// A network call timed out.
    Network,
    /// An ad mediation stack is running.
    AdStack,
    /// Another activity came to the front; the app stopped producing frames.
    Paused,
    /// ARM code is being translated or verified.
    ArmBridge,
    /// Two threads wait on the same lock.
    Lock,
    /// A system service call is slow.
    Binder,
    /// The app's main thread did too much work.
    MainThread,
    /// The system logged a slow operation.
    Slow,
    /// The compositor missed a frame.
    Composer,
    /// Garbage collection.
    Gc,
}

impl Kind {
    /// Name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            Kind::Anr => "ANR (not responding)",
            Kind::Input => "input path",
            Kind::Crash => "crash / tombstone",
            Kind::Network => "network timeout",
            Kind::AdStack => "ad mediation stack",
            Kind::Paused => "app paused (another activity)",
            Kind::ArmBridge => "ARM translation / compilation",
            Kind::Lock => "lock contention",
            Kind::Binder => "binder",
            Kind::MainThread => "app main thread",
            Kind::Slow => "slow operation",
            Kind::Composer => "compositor",
            Kind::Gc => "garbage collection",
        }
    }

    /// How strongly this explains a stutter; the highest one leads the verdict.
    ///
    /// A pause explains a gap but is not itself a fault, so real faults rank
    /// above it. GC is last: it happens constantly and is usually harmless.
    pub fn weight(self) -> u32 {
        match self {
            Kind::Anr => 100,
            Kind::Input => 95,
            Kind::Crash => 92,
            Kind::Network => 90,
            Kind::AdStack => 89,
            Kind::Paused => 88,
            Kind::ArmBridge => 70,
            Kind::Lock => 60,
            Kind::Binder => 50,
            Kind::MainThread => 40,
            Kind::Slow => 30,
            Kind::Composer => 20,
            Kind::Gc => 10,
        }
    }

    /// What the user should do about it.
    pub fn explain(self) -> &'static str {
        match self {
            Kind::Anr => {
                "Android's watchdog says the app stopped responding. The ANR block names the \
                 stuck thread; this is the app's problem, not the input layer."
            }
            Kind::Input => {
                "Android removed or re-created the touch device. Injection can stop silently; \
                 restart the shell or the guest input path."
            }
            Kind::Crash => {
                "A process crashed or a tombstone was taken. The dump itself can stall the \
                 system for seconds."
            }
            Kind::Network => {
                "A network call timed out. Ads and analytics often wait out a 30 s socket \
                 timeout before a menu opens; check DNS and connectivity."
            }
            Kind::AdStack => {
                "The ad mediation stack is running: it tries several networks in turn and \
                 decodes video in software, which can block the game for seconds."
            }
            Kind::Paused => {
                "Another activity (an ad, a dialog, a permission prompt) came to the front. A \
                 paused app produces no frames; this explains the gap but is not itself a fault."
            }
            Kind::ArmBridge => {
                "ARM code is being translated or verified. Normal on first launch or on first \
                 entry to a new screen; suspicious only if it repeats every time."
            }
            Kind::Lock => {
                "Two threads are waiting on the same lock; this is the app's own problem."
            }
            Kind::Binder => "A system service call is slow; system_server is under load.",
            Kind::MainThread => {
                "The app did more work on its main thread than the frame budget allows. Our \
                 input path does not produce this."
            }
            Kind::Slow => {
                "The system logged a slow operation. On its own it does not point to a cause; \
                 read it with the other evidence."
            }
            Kind::Composer => {
                "The compositor missed a frame. The host GPU or compositor may be saturated."
            }
            Kind::Gc => {
                "A garbage collection pause. It happens constantly and is usually harmless; \
                 suspicious only if it appears in every stutter."
            }
        }
    }
}

/// One classified log line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LogEvent {
    /// Monotonic time in ms, the same axis as the frame timestamps.
    pub t_ms: f64,
    pub pid: u32,
    pub tag: String,
    pub kind: Kind,
    /// Shortened message.
    pub msg: String,
}

/// Classifies one log line. Non-matching lines return `None` and are dropped:
/// presenting noise as evidence is worse than showing no evidence.
pub fn classify(tag: &str, msg: &str) -> Option<Kind> {
    if tag == "ActivityManager" && msg.contains("ANR in") {
        return Some(Kind::Anr);
    }
    if tag == "EventHub"
        && (msg.contains("wl_touch_events")
            || msg.contains("wl_pointer_events")
            || msg.contains("wayland_touch"))
    {
        return Some(Kind::Input);
    }
    if tag == "InputDispatcher" && msg.contains("because it is paused") {
        return Some(Kind::Paused);
    }
    if tag == "ActivityTaskManager"
        && msg.contains("START u")
        && (msg.contains("AdActivity") || msg.contains("ads."))
    {
        return Some(Kind::Paused);
    }
    if matches!(tag, "UnityAds" | "Ads" | "ironSourceSDK") || tag.ends_with("MediationAdapter") {
        return Some(Kind::AdStack);
    }
    if tag == "tombstoned" && msg.contains("crash request") {
        return Some(Kind::Crash);
    }
    if msg.contains("Fatal signal") || msg.contains("Collecting stacks for native pid") {
        return Some(Kind::Crash);
    }
    if msg.contains("Unable to resolve host")
        || msg.contains("UnknownHostException")
        || msg.contains("SocketTimeoutException")
        || msg.contains("ConnectException")
        || msg.contains("failed to connect to")
        || msg.contains("Connection timed out")
    {
        return Some(Kind::Network);
    }
    if msg.contains("Long monitor contention") {
        return Some(Kind::Lock);
    }
    if tag.starts_with("Choreographer") && msg.contains("Skipped") {
        return Some(Kind::MainThread);
    }
    if msg.starts_with("Davey!") {
        return Some(Kind::MainThread);
    }
    if tag == "houdini"
        || msg.contains("houdini")
        || tag == "dex2oat"
        || msg.contains("dex2oat")
        || msg.contains("Verification of")
        || msg.contains("Compilation of")
    {
        return Some(Kind::ArmBridge);
    }
    if msg.contains("Slow Binder")
        || msg.contains("binder thread pool")
        || msg.contains("Binder transaction failed")
    {
        return Some(Kind::Binder);
    }
    if msg.contains("Missed HW composer frame")
        || (msg.contains("GraphicBufferAllocator") && msg.contains("failed"))
    {
        return Some(Kind::Composer);
    }
    if msg.contains("Slow operation")
        || msg.contains("Slow Looper")
        || msg.contains("Slow dispatch")
    {
        return Some(Kind::Slow);
    }
    // Last: "GC freed" lines are frequent and mostly harmless.
    if tag == "art" && msg.contains("GC freed") {
        return Some(Kind::Gc);
    }
    None
}

/// Parses one `logcat -v monotonic` line.
fn parse_line(line: &str) -> Option<LogEvent> {
    let line = line.trim_start();
    if line.is_empty() || line.starts_with("---") {
        return None;
    }
    let mut parts = line.split_whitespace();
    let t_ms = parts.next()?.parse::<f64>().ok()? * 1000.0;
    if !t_ms.is_finite() || t_ms < 0.0 {
        return None;
    }
    let pid = parts.next()?.parse().ok()?;
    let _tid = parts.next()?;
    let _level = parts.next()?;
    // The rest is "Tag: message"; the tag itself cannot contain a colon.
    let rest = parts.collect::<Vec<_>>().join(" ");
    let (tag, msg) = rest.split_once(':')?;
    let (tag, msg) = (tag.trim(), msg.trim());
    let kind = classify(tag, msg)?;
    Some(LogEvent {
        t_ms,
        pid,
        tag: tag.to_owned(),
        kind,
        msg: truncate(msg, 160),
    })
}

/// Parses a `logcat -v monotonic` dump, keeping only classified lines.
pub fn parse_log(raw: &str) -> Vec<LogEvent> {
    raw.lines().filter_map(parse_line).collect()
}

/// A long frame interval and the evidence explaining it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Hitch {
    /// The moment the stutter started (ms, monotonic).
    pub t_ms: f64,
    /// Its duration (ms).
    pub len_ms: f64,
    pub evidence: Vec<LogEvent>,
}

/// Counts frame intervals above the threshold, plus every stall over 1 s.
///
/// The threshold comes from outside because the right value depends on the
/// game's own cadence: 33 ms is not jank at 60 FPS, it is at 240 Hz.
pub fn hitches(intervals: &[(f64, f64)], stalls: &[(f64, f64)], threshold_ms: f64) -> Vec<Hitch> {
    let mut out: Vec<Hitch> = intervals
        .iter()
        .filter(|(_, len)| *len >= threshold_ms)
        .map(|(t, len)| Hitch {
            t_ms: *t,
            len_ms: *len,
            evidence: Vec::new(),
        })
        .chain(stalls.iter().map(|(t, len)| Hitch {
            t_ms: *t,
            len_ms: *len,
            evidence: Vec::new(),
        }))
        .collect();
    out.sort_by(|a, b| a.t_ms.total_cmp(&b.t_ms));
    out
}

/// Attaches to each stutter the log events in its window.
///
/// The window also looks before the stutter: the cause is usually logged just
/// before it (a GC starting, a network request), the effect afterwards.
pub fn correlate(hs: &mut [Hitch], events: &[LogEvent], before_ms: f64, after_ms: f64) {
    for hitch in hs.iter_mut() {
        let lo = hitch.t_ms - before_ms;
        let hi = hitch.t_ms + hitch.len_ms + after_ms;
        hitch.evidence = events
            .iter()
            .filter(|event| event.t_ms >= lo && event.t_ms <= hi)
            .cloned()
            .collect();
        hitch
            .evidence
            .sort_by_key(|event| std::cmp::Reverse(event.kind.weight()));
        hitch.evidence.truncate(4);
    }
}

/// One diagnostic result.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Verdict {
    pub kind: Option<Kind>,
    pub headline: String,
    pub detail: String,
}

/// Derives verdicts from stutters and their evidence.
///
/// Rule: no evidence, no accusation. When nothing matches, say so plainly
/// instead of guessing at the GPU.
pub fn verdicts(hs: &[Hitch], total_frames: usize, jank_pct: f64) -> Vec<Verdict> {
    let mut out = Vec::new();
    if hs.is_empty() {
        out.push(Verdict {
            kind: None,
            headline: "No stutter captured".into(),
            detail: format!(
                "{total_frames} frames traced, no interval above the threshold. Run it while \
                 the problem is happening."
            ),
        });
        return out;
    }

    // Group by STUTTER COUNT, not line count: 50 GC lines in one stutter do not
    // make GC the prime suspect; GC in 50 separate stutters does.
    let mut tally: HashMap<Kind, usize> = HashMap::new();
    for hitch in hs {
        let kinds: HashSet<Kind> = hitch.evidence.iter().map(|event| event.kind).collect();
        for kind in kinds {
            *tally.entry(kind).or_default() += 1;
        }
    }
    let unexplained = hs.iter().filter(|hitch| hitch.evidence.is_empty()).count();
    let mut ranked: Vec<(Kind, usize)> = tally.into_iter().collect();
    ranked.sort_by_key(|(kind, count)| std::cmp::Reverse(*count * kind.weight() as usize));

    for (kind, count) in ranked.into_iter().take(3) {
        let pct = 100.0 * count as f64 / hs.len() as f64;
        out.push(Verdict {
            kind: Some(kind),
            headline: format!(
                "{} — in {count}/{} stutters ({pct:.0}%)",
                kind.label(),
                hs.len()
            ),
            detail: kind.explain().into(),
        });
    }
    if unexplained > 0 {
        out.push(Verdict {
            kind: None,
            headline: format!("{unexplained}/{} stutters unexplained", hs.len()),
            detail: "No concurrent Android log event was found. The log ring may have dropped \
                     the evidence, or the cause is on the host side."
                .into(),
        });
    }
    if jank_pct > 10.0 {
        out.push(Verdict {
            kind: None,
            headline: format!("Jank rate is high: {jank_pct:.1}%"),
            detail: "This is not the odd stutter but a constant problem. Lower the resolution \
                     or refresh rate and measure again; if it improves, the GPU is the limit."
                .into(),
        });
    }
    out
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    text.chars().take(max).collect::<String>() + "…"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(t_ms: f64, kind: Kind) -> LogEvent {
        LogEvent {
            t_ms,
            pid: 1,
            tag: "test".into(),
            kind,
            msg: "message".into(),
        }
    }

    #[test]
    fn monotonic_line_parses() {
        let event = parse_line(
            "  1234.567890  4321  4350 I Choreographer: Skipped 42 frames!  \
             The application may be doing too much work on its main thread.",
        )
        .unwrap();
        assert!((event.t_ms - 1_234_567.89).abs() < 0.1);
        assert_eq!(event.pid, 4321);
        assert_eq!(event.tag, "Choreographer");
        assert_eq!(event.kind, Kind::MainThread);
    }

    #[test]
    fn wall_clock_lines_are_dropped() {
        // The trace path always asks for `-v monotonic`; a wall-clock line is a
        // sign that the command changed, not something to guess an offset for.
        assert!(
            parse_line(
                "08-28 00:01:30.000    88    88 W art: Long monitor contention with owner x"
            )
            .is_none()
        );
    }

    #[test]
    fn noise_is_dropped() {
        for line in [
            "--------- beginning of main",
            "  10.5  1  1 I ActivityManager: Start proc 123",
            "  10.5  1  1 I hwcomposer: attach dmabuf: 2560x1440",
            "",
        ] {
            assert!(
                parse_line(line).is_none(),
                "should have been dropped: {line}"
            );
        }
    }

    #[test]
    fn ad_mediation_tags_are_recognised() {
        for (tag, msg) in [
            (
                "UnityAds",
                "Unity Ads was not able to get current network type",
            ),
            (
                "IronSourceMediationAdapter",
                "Loading IronSource interstitial ad",
            ),
            (
                "UnityMediationAdapter",
                "Unity Ads is initialized for game ID",
            ),
            ("PangleMediationAdapter", "{}"),
            ("ironSourceSDK", "API: interstitial does not exist"),
            ("Ads", "canOpenAppGmsgHandler disabled."),
        ] {
            assert_eq!(
                classify(tag, msg),
                Some(Kind::AdStack),
                "{tag} must be recognised"
            );
        }
    }

    #[test]
    fn ad_stack_ranks_between_pause_and_real_faults() {
        assert!(Kind::AdStack.weight() > Kind::Paused.weight());
        assert!(Kind::Anr.weight() > Kind::AdStack.weight());
    }

    #[test]
    fn real_faults_outrank_a_pause() {
        for worse in [Kind::Anr, Kind::Crash, Kind::Input, Kind::Network] {
            assert!(
                worse.weight() > Kind::Paused.weight(),
                "{worse:?} must come first"
            );
        }
    }

    #[test]
    fn pause_still_outranks_noise() {
        for lesser in [Kind::Composer, Kind::Gc, Kind::Slow, Kind::MainThread] {
            assert!(Kind::Paused.weight() > lesser.weight());
        }
    }

    #[test]
    fn ad_activity_is_a_pause_not_a_fault() {
        assert_eq!(
            classify(
                "ActivityTaskManager",
                "START u0 {cmp=com.example.game/com.google.android.gms.ads.AdActivity} \
                 from uid 10148"
            ),
            Some(Kind::Paused)
        );
        assert_eq!(
            classify(
                "InputDispatcher",
                "Not sending touch event to 1328819 com.example.game/.GameActivity because it \
                 is paused"
            ),
            Some(Kind::Paused)
        );
    }

    #[test]
    fn ordinary_activity_start_is_not_a_pause() {
        assert_ne!(
            classify(
                "ActivityTaskManager",
                "START u0 {cmp=com.example.game/.MainActivity} from uid 10148"
            ),
            Some(Kind::Paused)
        );
    }

    #[test]
    fn input_path_loss_is_recognised() {
        assert_eq!(
            classify(
                "EventHub",
                "Removing device '/dev/input/wl_touch_events' due to inotify event"
            ),
            Some(Kind::Input)
        );
        assert_eq!(classify("EventHub", "usingClockIoctl=false"), None);
    }

    #[test]
    fn crashes_are_recognised() {
        assert_eq!(
            classify("tombstoned", "received crash request for pid 138"),
            Some(Kind::Crash)
        );
        assert_eq!(
            classify("libc", "Fatal signal 11 (SIGSEGV)"),
            Some(Kind::Crash)
        );
    }

    #[test]
    fn network_signatures_are_recognised() {
        for msg in [
            "java.net.SocketTimeoutException: failed to connect",
            "Unable to resolve host \"ads.example.com\"",
            "java.net.UnknownHostException: x",
            "Connection timed out",
        ] {
            assert_eq!(classify("System.err", msg), Some(Kind::Network), "{msg}");
        }
    }

    #[test]
    fn hitches_use_the_threshold_and_keep_every_stall() {
        let hs = hitches(
            &[(0.0, 5.0), (100.0, 40.0), (200.0, 6.0)],
            &[(300.0, 5000.0)],
            30.0,
        );
        assert_eq!(hs.len(), 2);
        assert_eq!(hs[0].len_ms, 40.0);
        assert_eq!(hs[1].t_ms, 300.0);
        assert_eq!(hs[1].len_ms, 5000.0);
    }

    #[test]
    fn correlation_looks_before_and_after() {
        let mut hs = vec![Hitch {
            t_ms: 1000.0,
            len_ms: 100.0,
            evidence: Vec::new(),
        }];
        let events = vec![
            event(940.0, Kind::Gc),
            event(1150.0, Kind::Network),
            event(5000.0, Kind::Lock),
        ];
        correlate(&mut hs, &events, 100.0, 100.0);
        assert_eq!(hs[0].evidence.len(), 2);
        assert_eq!(hs[0].evidence[0].kind, Kind::Network);
    }

    #[test]
    fn tally_counts_hitches_not_lines() {
        let mut gc_hitch = Hitch {
            t_ms: 0.0,
            len_ms: 50.0,
            evidence: (0..4).map(|i| event(i as f64, Kind::Gc)).collect(),
        };
        gc_hitch.evidence.truncate(4);
        let hs = vec![
            gc_hitch,
            Hitch {
                t_ms: 100.0,
                len_ms: 50.0,
                evidence: vec![event(100.0, Kind::Network)],
            },
            Hitch {
                t_ms: 200.0,
                len_ms: 50.0,
                evidence: vec![event(200.0, Kind::Network)],
            },
        ];
        let verdicts = verdicts(&hs, 1000, 1.0);
        assert_eq!(verdicts[0].kind, Some(Kind::Network), "{verdicts:?}");
    }

    #[test]
    fn unexplained_hitches_are_reported_as_such() {
        let hs = vec![Hitch {
            t_ms: 0.0,
            len_ms: 300.0,
            evidence: Vec::new(),
        }];
        let verdicts = verdicts(&hs, 100, 1.0);
        assert!(verdicts.iter().any(|v| v.headline.contains("unexplained")));
        assert!(verdicts.iter().all(|v| v.kind != Some(Kind::Gc)));
    }

    #[test]
    fn no_hitches_says_so_plainly() {
        let verdicts = verdicts(&[], 5000, 0.1);
        assert_eq!(verdicts.len(), 1);
        assert!(verdicts[0].headline.contains("No stutter"));
    }

    #[test]
    fn long_messages_are_shortened() {
        let long = "x".repeat(500);
        let line = format!("  10.5  1  1 I art: GC freed {long}");
        let event = parse_line(&line).unwrap();
        assert_eq!(event.msg.chars().count(), 161);
        assert!(event.msg.ends_with('…'));
    }
}
