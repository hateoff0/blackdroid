// SPDX-License-Identifier: GPL-3.0-or-later
//! Shell side of the per-instance relative-pointer socket.

use std::io;
use std::os::unix::net::UnixDatagram;
use std::path::Path;

const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

pub struct PointerClient {
    socket: UnixDatagram,
    buttons: u8,
    failed: bool,
}

impl PointerClient {
    pub fn connect(path: &Path) -> io::Result<Self> {
        let socket = UnixDatagram::unbound()?;
        socket.connect(path)?;
        Ok(Self {
            socket,
            buttons: 0,
            failed: false,
        })
    }

    pub fn set_button(&mut self, button: u32, pressed: bool) {
        let bit = match button {
            BTN_LEFT => 1,
            BTN_RIGHT => 2,
            BTN_MIDDLE => 4,
            _ => return,
        };
        if pressed {
            self.buttons |= bit;
        } else {
            self.buttons &= !bit;
        }
        self.send(0, 0);
    }

    pub fn report(&mut self, dx: i16, dy: i16) {
        self.send(dx, dy);
    }

    pub fn release_buttons(&mut self) {
        if self.buttons != 0 {
            self.buttons = 0;
            self.send(0, 0);
        }
    }

    fn send(&mut self, dx: i16, dy: i16) {
        if self.failed {
            return;
        }
        let mut report = [0u8; 5];
        report[0..2].copy_from_slice(&dx.to_le_bytes());
        report[2..4].copy_from_slice(&dy.to_le_bytes());
        report[4] = self.buttons;
        if let Err(error) = self.socket.send(&report) {
            self.failed = true;
            tracing::warn!(%error, "pointer input socket failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixDatagram;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    fn socket_path() -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "bdroid-pointer-{}-{stamp}.sock",
            std::process::id()
        ))
    }

    #[test]
    fn reports_carry_relative_deltas_and_button_bits() {
        let path = socket_path();
        let server = UnixDatagram::bind(&path).unwrap();
        server
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut client = PointerClient::connect(&path).unwrap();
        let mut report = [0u8; 8];

        client.report(7, -3);
        let size = server.recv(&mut report).unwrap();
        assert_eq!(size, 5);
        assert_eq!(i16::from_le_bytes([report[0], report[1]]), 7);
        assert_eq!(i16::from_le_bytes([report[2], report[3]]), -3);
        assert_eq!(report[4], 0);

        client.set_button(BTN_LEFT, true);
        let size = server.recv(&mut report).unwrap();
        assert_eq!(size, 5);
        assert_eq!(report[4], 1);

        client.set_button(BTN_RIGHT, true);
        let size = server.recv(&mut report).unwrap();
        assert_eq!(size, 5);
        assert_eq!(report[4], 3);

        client.release_buttons();
        let size = server.recv(&mut report).unwrap();
        assert_eq!(size, 5);
        assert_eq!(report[4], 0);

        let _ = std::fs::remove_file(path);
    }
}
