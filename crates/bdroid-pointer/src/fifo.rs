// SPDX-License-Identifier: GPL-3.0-or-later
//! Relative pointer reports on Waydroid's `/dev/input/wl_pointer_events` FIFO.
//!
//! The guest's hwcomposer feeds this FIFO into the `wayland_pointer` evdev
//! device. Writing `ABS_X/Y` parks the system pointer in the middle, while the
//! `REL_X/Y` pair is what apps see as relative motion.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use nix::time::{ClockId, clock_gettime};

const EV_SYN: u16 = 0;
const EV_KEY: u16 = 1;
const EV_REL: u16 = 2;
const EV_ABS: u16 = 3;
const SYN_REPORT: u16 = 0;
const REL_X: u16 = 0;
const REL_Y: u16 = 1;
const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;
const BTN_LEFT: u16 = 0x110;
const BTN_RIGHT: u16 = 0x111;
const BTN_MIDDLE: u16 = 0x112;

pub struct Pointer {
    file: File,
    center: (i32, i32),
    buttons: u8,
}

impl Pointer {
    pub fn open(path: &Path, width: u32, height: u32) -> Result<Self> {
        let file = File::options()
            .write(true)
            .open(path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        let mut pointer = Self {
            file,
            center: ((width / 2) as i32, (height / 2) as i32),
            buttons: 0,
        };
        pointer.position()?;
        Ok(pointer)
    }

    pub fn report(&mut self, dx: i16, dy: i16, buttons: u8) -> Result<()> {
        let mut events = Vec::with_capacity(8 * 24);
        let (sec, usec) = timestamp()?;
        events.extend_from_slice(&event(sec, usec, EV_ABS, ABS_X, self.center.0));
        events.extend_from_slice(&event(sec, usec, EV_ABS, ABS_Y, self.center.1));
        events.extend_from_slice(&event(sec, usec, EV_REL, REL_X, i32::from(dx)));
        events.extend_from_slice(&event(sec, usec, EV_REL, REL_Y, i32::from(dy)));
        events.extend_from_slice(&event(sec, usec, EV_SYN, SYN_REPORT, 0));

        let (changes, next) = button_changes(buttons, self.buttons);
        self.buttons = next;
        for (code, pressed) in &changes {
            events.extend_from_slice(&event(sec, usec, EV_KEY, *code, i32::from(*pressed)));
        }
        if !changes.is_empty() {
            events.extend_from_slice(&event(sec, usec, EV_SYN, SYN_REPORT, 0));
        }
        self.file
            .write_all(&events)
            .context("cannot write the guest pointer FIFO")
    }

    fn position(&mut self) -> Result<()> {
        let (sec, usec) = timestamp()?;
        let mut events = Vec::with_capacity(3 * 24);
        events.extend_from_slice(&event(sec, usec, EV_ABS, ABS_X, self.center.0));
        events.extend_from_slice(&event(sec, usec, EV_ABS, ABS_Y, self.center.1));
        events.extend_from_slice(&event(sec, usec, EV_SYN, SYN_REPORT, 0));
        self.file
            .write_all(&events)
            .context("cannot position the guest pointer")
    }
}

fn timestamp() -> Result<(i64, i64)> {
    let now = clock_gettime(ClockId::CLOCK_MONOTONIC).context("cannot read the monotonic clock")?;
    Ok((now.tv_sec(), now.tv_nsec() / 1_000))
}

fn event(sec: i64, usec: i64, kind: u16, code: u16, value: i32) -> [u8; 24] {
    let mut bytes = [0u8; 24];
    bytes[0..8].copy_from_slice(&sec.to_le_bytes());
    bytes[8..16].copy_from_slice(&usec.to_le_bytes());
    bytes[16..18].copy_from_slice(&kind.to_le_bytes());
    bytes[18..20].copy_from_slice(&code.to_le_bytes());
    bytes[20..24].copy_from_slice(&value.to_le_bytes());
    bytes
}

fn button_changes(mask: u8, previous: u8) -> (Vec<(u16, bool)>, u8) {
    let mut changes = Vec::new();
    let mut next = previous;
    for (bit, code) in [(1u8, BTN_LEFT), (2, BTN_RIGHT), (4, BTN_MIDDLE)] {
        let wanted = mask & bit != 0;
        let was = previous & bit != 0;
        if wanted != was {
            next ^= bit;
            changes.push((code, wanted));
        }
    }
    (changes, next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_input_event_has_the_kernel_layout() {
        let bytes = event(7, 11, EV_REL, REL_X, -5);
        assert_eq!(i64::from_le_bytes(bytes[0..8].try_into().unwrap()), 7);
        assert_eq!(i64::from_le_bytes(bytes[8..16].try_into().unwrap()), 11);
        assert_eq!(
            u16::from_le_bytes(bytes[16..18].try_into().unwrap()),
            EV_REL
        );
        assert_eq!(u16::from_le_bytes(bytes[18..20].try_into().unwrap()), REL_X);
        assert_eq!(i32::from_le_bytes(bytes[20..24].try_into().unwrap()), -5);
    }

    #[test]
    fn buttons_map_to_evdev_codes() {
        let (changes, state) = button_changes(0b101, 0);
        assert_eq!(changes, [(BTN_LEFT, true), (BTN_MIDDLE, true)]);
        assert_eq!(state, 0b101);

        let (changes, state) = button_changes(0b001, state);
        assert_eq!(changes, [(BTN_MIDDLE, false)]);
        assert_eq!(state, 0b001);
    }
}
