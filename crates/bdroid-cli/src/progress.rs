// SPDX-License-Identifier: GPL-3.0-or-later
//! One-line download progress for the CLI.
//!
//! A terminal gets a redrawn line with percent, bytes, speed and ETA. A pipe gets a
//! milestone line roughly every tenth of the artifact or fifteen seconds, so logs stay
//! readable. `--json` callers disable it entirely.

use std::io::{IsTerminal, Write};
use std::time::{Duration, Instant};

use crate::cache::human_size;

pub(crate) struct Progress {
    enabled: bool,
    tty: bool,
    phase: String,
    done: u64,
    total: u64,
    speed: f64,
    sample_done: u64,
    sample_at: Instant,
    last_draw: Instant,
    last_percent: i64,
    last_printed_percent: i64,
    last_printed_at: Instant,
}

impl Progress {
    pub(crate) fn new(enabled: bool) -> Self {
        let now = Instant::now();
        Self {
            enabled,
            tty: enabled && std::io::stderr().is_terminal(),
            phase: String::new(),
            done: 0,
            total: 0,
            speed: 0.0,
            sample_done: 0,
            sample_at: now,
            last_draw: now - Duration::from_secs(1),
            last_percent: -1,
            last_printed_percent: -1,
            last_printed_at: now - Duration::from_secs(60),
        }
    }

    pub(crate) fn update(&mut self, phase: &str, done: u64, total: u64) {
        if !self.enabled {
            return;
        }
        let phase_changed = phase != self.phase;
        if phase_changed {
            self.phase = phase.to_owned();
            self.speed = 0.0;
            self.sample_done = done;
            self.sample_at = Instant::now();
            self.last_percent = -1;
            self.last_printed_percent = -1;
        }
        self.done = done;
        self.total = total;
        let now = Instant::now();
        let elapsed = now.duration_since(self.sample_at).as_secs_f64();
        if elapsed >= 0.5 && done >= self.sample_done {
            self.speed = (done - self.sample_done) as f64 / elapsed;
            self.sample_done = done;
            self.sample_at = now;
        }
        let percent = percent(done, total);
        if self.tty {
            if phase_changed
                || percent != self.last_percent
                || now.duration_since(self.last_draw) >= Duration::from_millis(150)
            {
                self.draw();
                self.last_percent = percent;
                self.last_draw = now;
            }
        } else {
            let milestone = percent / 10;
            if phase_changed
                || milestone != self.last_printed_percent
                || now.duration_since(self.last_printed_at) >= Duration::from_secs(15)
            {
                eprintln!("{}", self.line());
                self.last_printed_percent = milestone;
                self.last_printed_at = now;
            }
        }
    }

    /// Clear the terminal line so the caller's own status starts clean.
    pub(crate) fn finish(&mut self) {
        if self.enabled && self.tty && !self.phase.is_empty() {
            let _ = write!(std::io::stderr(), "\r\x1b[K");
            let _ = std::io::stderr().flush();
        }
        self.phase.clear();
    }

    fn draw(&self) {
        let mut stderr = std::io::stderr();
        let _ = write!(stderr, "\r{}\x1b[K", self.line());
        let _ = stderr.flush();
    }

    fn line(&self) -> String {
        let percent = if self.total > 0 {
            format!("{:>3}%", percent(self.done, self.total))
        } else {
            "  ?%".to_owned()
        };
        let bytes = if self.total > 0 {
            format!("{}/{}", human_size(self.done), human_size(self.total))
        } else {
            human_size(self.done)
        };
        let mut line = format!("{}  {}  {}", self.phase, percent, bytes);
        if self.speed > 0.0 {
            line.push_str(&format!("  {}/s", human_size(self.speed as u64)));
            if self.total > self.done {
                line.push_str(&format!(
                    "  eta {}",
                    duration((self.total - self.done) as f64 / self.speed)
                ));
            }
        }
        line
    }
}

fn percent(done: u64, total: u64) -> i64 {
    if total == 0 {
        return 0;
    }
    (done.saturating_mul(100) / total).min(100) as i64
}

fn duration(seconds: f64) -> String {
    let seconds = seconds.max(0.0).ceil() as u64;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            (seconds / 60) % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::{duration, percent};

    #[test]
    fn percent_clamps_unknown_and_overshoot() {
        assert_eq!(percent(0, 0), 0);
        assert_eq!(percent(1, 2), 50);
        assert_eq!(percent(3, 2), 100);
    }

    #[test]
    fn eta_reads_as_minutes_and_hours() {
        assert_eq!(duration(5.0), "0:05");
        assert_eq!(duration(61.0), "1:01");
        assert_eq!(duration(3661.0), "1:01:01");
    }
}
