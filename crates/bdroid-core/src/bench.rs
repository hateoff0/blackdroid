// SPDX-License-Identifier: GPL-3.0-or-later
//! Frame-timing analysis for `bdroid bench`.
//!
//! SurfaceFlinger keeps a rolling buffer of 128 frames, which drives two rules:
//! the sampling interval is derived from the refresh rate, and intervals are
//! computed only between consecutive frames inside one snapshot. The gap between
//! two snapshots is not a frame interval.

use std::collections::{BTreeMap, BTreeSet};

/// SurfaceFlinger writes 0 or `INT64_MAX` for frames it has not presented yet.
const INVALID_MAX: i64 = i64::MAX / 2;

/// One `dumpsys SurfaceFlinger --latency <layer>` snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    /// Display refresh period in nanoseconds, the first output line.
    pub refresh_ns: u64,
    /// Valid present timestamps in nanoseconds, ascending and deduplicated.
    pub presents: Vec<i64>,
}

/// Parse the three-column `--latency` rows (`desired`, `actual`, `ready`).
pub fn parse_latency(raw: &str) -> Option<Snapshot> {
    let mut lines = raw.lines().map(str::trim).filter(|line| !line.is_empty());
    let refresh_ns = lines.next()?.parse().ok()?;
    if !(1_000_000..=100_000_000).contains(&refresh_ns) {
        return None;
    }
    let mut presents = BTreeSet::new();
    for line in lines {
        let columns: Vec<&str> = line.split_whitespace().collect();
        if columns.len() != 3 {
            continue;
        }
        let Ok(actual) = columns[1].parse::<i64>() else {
            continue;
        };
        if actual > 0 && actual <= INVALID_MAX {
            presents.insert(actual);
        }
    }
    Some(Snapshot {
        refresh_ns,
        presents: presents.into_iter().collect(),
    })
}

/// Frame intervals, stalls and coverage collected from many snapshots.
#[derive(Debug, Default)]
pub struct FrameData {
    /// Intervals in ms keyed by the start frame, so overlapping snapshots
    /// count the same interval once.
    intervals: BTreeMap<i64, f64>,
    /// Unique frames seen; the coverage denominator.
    frames: BTreeSet<i64>,
    /// Gaps over 1 s, kept apart from the percentiles.
    stalls: BTreeMap<i64, f64>,
    refresh_ns: u64,
}

impl FrameData {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, snapshot: &Snapshot) {
        if snapshot.refresh_ns > 0 {
            self.refresh_ns = snapshot.refresh_ns;
        }
        self.frames.extend(snapshot.presents.iter().copied());
        // Only within-window pairs: the gap between snapshots is not a frame.
        for pair in snapshot.presents.windows(2) {
            let interval = (pair[1] - pair[0]) as f64 / 1e6;
            if (0.05..1000.0).contains(&interval) {
                self.intervals.insert(pair[0], interval);
            } else if (1000.0..600_000.0).contains(&interval) {
                // Over 10 minutes means the app went to the background.
                self.stalls.insert(pair[0], interval);
            }
        }
    }

    pub fn interval_count(&self) -> usize {
        self.intervals.len()
    }

    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Frame intervals in ms keyed by the start frame in nanoseconds.
    pub fn intervals(&self) -> impl Iterator<Item = (i64, f64)> + '_ {
        self.intervals.iter().map(|(start, ms)| (*start, *ms))
    }

    /// Stalls over 1 s keyed by the start frame in nanoseconds.
    pub fn stalls(&self) -> impl Iterator<Item = (i64, f64)> + '_ {
        self.stalls.iter().map(|(start, ms)| (*start, *ms))
    }

    pub fn refresh_ms(&self) -> f64 {
        self.refresh_ns as f64 / 1e6
    }

    pub fn percentile(&self, percent: f64) -> f64 {
        let mut values: Vec<f64> = self.intervals.values().copied().collect();
        if values.is_empty() {
            return 0.0;
        }
        values.sort_by(|a, b| a.total_cmp(b));
        let index = ((values.len() as f64 - 1.0) * percent / 100.0).round() as usize;
        values[index.min(values.len() - 1)]
    }

    pub fn mean_ms(&self) -> f64 {
        if self.intervals.is_empty() {
            return 0.0;
        }
        self.intervals.values().sum::<f64>() / self.intervals.len() as f64
    }

    /// The game's own frame period (median interval), not the display refresh.
    /// A game locked to 60 FPS on a 120 Hz display is regular, not 50% jank.
    pub fn target_period_ms(&self) -> f64 {
        let p50 = self.percentile(50.0);
        if p50 > 0.0 { p50 } else { self.refresh_ms() }
    }

    pub fn target_fps(&self) -> f64 {
        let period = self.target_period_ms();
        if period > 0.0 { 1000.0 / period } else { 0.0 }
    }

    /// True when the game draws slower than the display; report jank against
    /// its own period and say so.
    pub fn is_below_refresh(&self) -> bool {
        let refresh = self.refresh_ms();
        refresh > 0.0 && self.target_period_ms() > refresh * 1.5
    }

    pub fn jank_count(&self, multiplier: f64) -> usize {
        let limit = self.target_period_ms() * multiplier;
        if limit <= 0.0 {
            return 0;
        }
        self.intervals
            .values()
            .filter(|interval| **interval > limit)
            .count()
    }

    pub fn jank_pct(&self, multiplier: f64) -> f64 {
        if self.intervals.is_empty() {
            return 0.0;
        }
        100.0 * self.jank_count(multiplier) as f64 / self.intervals.len() as f64
    }

    pub fn stall_count(&self) -> usize {
        self.stalls.len()
    }

    pub fn worst_stall_ms(&self) -> f64 {
        self.stalls.values().copied().fold(0.0, f64::max)
    }

    /// Frames seen divided by frames expected at the game's own period.
    /// Low coverage means the percentiles are not representative.
    pub fn coverage_pct(&self) -> f64 {
        let (Some(first), Some(last)) = (self.frames.iter().next(), self.frames.iter().next_back())
        else {
            return 0.0;
        };
        let period_ns = self.target_period_ms() * 1e6;
        if period_ns <= 0.0 {
            return 0.0;
        }
        let expected = (last - first) as f64 / period_ns;
        if expected <= 0.0 {
            return 0.0;
        }
        (100.0 * self.frames.len() as f64 / expected).min(100.0)
    }
}

/// Sample faster than the 128-frame buffer fills, with a safety margin.
pub fn sample_interval_ms(refresh_ns: u64) -> u64 {
    const BUFFER_FRAMES: f64 = 128.0;
    const SAFETY: f64 = 0.45;
    let refresh_ms = refresh_ns as f64 / 1e6;
    (BUFFER_FRAMES * refresh_ms * SAFETY).clamp(80.0, 1000.0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(refresh_ns: u64, presents: &[i64]) -> Snapshot {
        Snapshot {
            refresh_ns,
            presents: presents.to_vec(),
        }
    }

    const REAL: &str = "5555555\n\
        100000000 100000000 100000000\n\
        105555555 105555555 105555555\n\
        111111110 111111110 111111110\n";

    #[test]
    fn parses_refresh_and_presents() {
        let snapshot = parse_latency(REAL).unwrap();
        assert_eq!(snapshot.refresh_ns, 5_555_555);
        assert_eq!(snapshot.presents.len(), 3);
    }

    #[test]
    fn rejects_invalid_timestamps() {
        let raw = format!("5555555\n0 0 0\n1 {} 1\n100 200 300\n", i64::MAX);
        let snapshot = parse_latency(&raw).unwrap();
        assert_eq!(snapshot.presents, vec![200]);
    }

    #[test]
    fn rejects_absurd_refresh() {
        assert!(parse_latency("42\n100 200 300\n").is_none());
        assert!(parse_latency("999999999999\n100 200 300\n").is_none());
    }

    #[test]
    fn deduplicates_repeated_frames() {
        let raw = "5555555\n1 1000000 1\n2 1000000 2\n3 2000000 3\n";
        assert_eq!(
            parse_latency(raw).unwrap().presents,
            vec![1_000_000, 2_000_000]
        );
    }

    #[test]
    fn a_gap_between_snapshots_is_never_an_interval() {
        let mut data = FrameData::new();
        data.add(&snapshot(5_555_555, &[0, 5_555_555, 11_111_110]));
        data.add(&snapshot(5_555_555, &[1_011_111_110, 1_016_666_665]));
        assert_eq!(data.interval_count(), 3);
        assert!(data.percentile(100.0) < 10.0);
    }

    #[test]
    fn overlapping_snapshots_do_not_inflate_the_sample() {
        let mut data = FrameData::new();
        let refresh = 5_555_555i64;
        let sample = |base: i64| Snapshot {
            refresh_ns: refresh as u64,
            presents: (0..10).map(|i| base + i * refresh).collect(),
        };
        data.add(&sample(0));
        data.add(&sample(5 * refresh));
        data.add(&sample(10 * refresh));
        assert_eq!(data.frame_count(), 20);
        assert_eq!(data.interval_count(), 19);
    }

    #[test]
    fn a_game_locked_below_refresh_is_not_jank() {
        let refresh = 5_555_555u64;
        let period = refresh as i64 * 3;
        let mut data = FrameData::new();
        data.add(&snapshot(
            refresh,
            &(0..200).map(|i| i * period).collect::<Vec<_>>(),
        ));
        assert!((data.target_period_ms() - 16.667).abs() < 0.01);
        assert!((data.target_fps() - 60.0).abs() < 0.1);
        assert!(data.is_below_refresh());
        assert_eq!(data.jank_pct(1.5), 0.0);
        assert!(data.coverage_pct() > 99.0);
    }

    #[test]
    fn a_dropped_frame_is_still_jank() {
        let refresh = 5_555_555u64;
        let period = refresh as i64 * 3;
        let mut presents: Vec<i64> = (0..100).map(|i| i * period).collect();
        presents.remove(50);
        let mut data = FrameData::new();
        data.add(&snapshot(refresh, &presents));
        assert_eq!(data.jank_count(1.5), 1);
    }

    #[test]
    fn stalls_stay_out_of_the_percentiles() {
        let mut data = FrameData::new();
        data.add(&snapshot(
            16_666_666,
            &[0, 16_000_000, 32_000_000, 5_032_000_000, 5_048_000_000],
        ));
        assert_eq!(data.interval_count(), 3);
        assert_eq!(data.stall_count(), 1);
        assert!((data.worst_stall_ms() - 5000.0).abs() < 1.0);
    }

    #[test]
    fn a_ten_minute_gap_is_not_a_stall() {
        let mut data = FrameData::new();
        data.add(&snapshot(16_666_666, &[0, 700_000_000_000]));
        assert_eq!(data.stall_count(), 0);
    }

    #[test]
    fn sample_interval_shrinks_at_high_refresh() {
        let at_60 = sample_interval_ms(16_666_667);
        let at_180 = sample_interval_ms(5_555_555);
        assert!(at_180 < at_60);
        assert!(at_180 >= 80);
        assert!(at_60 <= 1000);
    }

    #[test]
    fn empty_data_is_safe() {
        let data = FrameData::new();
        assert_eq!(data.percentile(50.0), 0.0);
        assert_eq!(data.mean_ms(), 0.0);
        assert_eq!(data.coverage_pct(), 0.0);
        assert_eq!(data.jank_count(1.5), 0);
        assert_eq!(data.stall_count(), 0);
    }

    #[test]
    fn coverage_reports_missing_frames() {
        let mut data = FrameData::new();
        data.add(&snapshot(
            5_000_000,
            &[0, 5_000_000, 10_000_000, 15_000_000, 40_000_000, 50_000_000],
        ));
        let coverage = data.coverage_pct();
        assert!(coverage > 50.0 && coverage < 70.0, "{coverage}");
    }
}
