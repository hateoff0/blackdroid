// SPDX-License-Identifier: GPL-3.0-or-later
//! Lucide icon outlines, stroked to match the launcher's icon set (`@lucide/vue`).
//! The path data is copied from the package's icon nodes and scaled from the 24x24
//! viewbox; only the SVG commands those icons actually use are supported.

use egui::{Color32, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

#[derive(Debug, Clone, Copy)]
pub enum Icon {
    Keymap,
    Back,
    Home,
    Recents,
    Overflow,
    X,
    Plus,
    Trash,
}

const ARROW_LEFT: [&str; 2] = ["m12 19-7-7 7-7", "M19 12H5"];
const HOUSE: [&str; 2] = [
    "M15 21v-8a1 1 0 0 0-1-1h-4a1 1 0 0 0-1 1v8",
    "M3 10a2 2 0 0 1 .709-1.528l7-6a2 2 0 0 1 2.582 0l7 6A2 2 0 0 1 21 10v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z",
];
const LAYERS: [&str; 3] = [
    "M12.83 2.18a2 2 0 0 0-1.66 0L2.6 6.08a1 1 0 0 0 0 1.83l8.58 3.91a2 2 0 0 0 1.66 0l8.58-3.9a1 1 0 0 0 0-1.83z",
    "M2 12a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 12",
    "M2 17a1 1 0 0 0 .58.91l8.6 3.91a2 2 0 0 0 1.65 0l8.58-3.9A1 1 0 0 0 22 17",
];
const KEYBOARD: [&str; 2] = [
    "M7 16h10",
    "M6 12h.01M8 12h.01M10 12h.01M12 12h.01M14 12h.01M16 12h.01M18 12h.01M6 8h.01M10 8h.01M14 8h.01M16 8h.01M18 8h.01",
];
const X: [&str; 2] = ["M18 6 6 18", "m6 6 12 12"];
const PLUS: [&str; 2] = ["M5 12h14", "M12 5v14"];
const TRASH: [&str; 5] = [
    "M3 6h18",
    "M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6",
    "M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2",
    "M10 11v6",
    "M14 11v6",
];

pub fn paint(painter: &egui::Painter, rect: Rect, icon: Icon) {
    paint_color(painter, rect, icon, Color32::from_rgb(250, 250, 250));
}

pub fn paint_color(painter: &egui::Painter, rect: Rect, icon: Icon, color: Color32) {
    const VIEWBOX: f32 = 24.0;
    let size = rect.width().min(rect.height()) * 0.5;
    let scale = size / VIEWBOX;
    let origin = rect.center() - Vec2::splat(size / 2.0);
    let map = |p: Pos2| origin + p.to_vec2() * scale;
    let stroke = Stroke::new(2.0 * scale, color);
    match icon {
        Icon::Keymap => {
            paint_paths(painter, &KEYBOARD, map, stroke);
            let rect = Rect::from_min_size(
                map(Pos2::new(2.0, 4.0)),
                Vec2::new(20.0 * scale, 16.0 * scale),
            );
            painter.rect_stroke(rect, 2.0 * scale, stroke, StrokeKind::Inside);
        }
        Icon::Back => paint_paths(painter, &ARROW_LEFT, map, stroke),
        Icon::Home => paint_paths(painter, &HOUSE, map, stroke),
        Icon::Recents => paint_paths(painter, &LAYERS, map, stroke),
        Icon::Overflow => {
            for x in [5.0, 12.0, 19.0] {
                painter.circle_filled(map(Pos2::new(x, 12.0)), 1.4 * scale, stroke.color);
            }
        }
        Icon::X => paint_paths(painter, &X, map, stroke),
        Icon::Plus => paint_paths(painter, &PLUS, map, stroke),
        Icon::Trash => paint_paths(painter, &TRASH, map, stroke),
    }
}

fn paint_paths(
    painter: &egui::Painter,
    paths: &[&str],
    map: impl Fn(Pos2) -> Pos2,
    stroke: Stroke,
) {
    for path in paths {
        for subpath in flatten(path) {
            if subpath.len() == 2 && (subpath[1] - subpath[0]).length() < 0.05 {
                // A lucide dot (`h.01`) is a round cap; draw it as a circle.
                painter.circle_filled(map(subpath[0]), stroke.width * 0.7, stroke.color);
                continue;
            }
            painter.add(Shape::line(
                subpath.iter().map(|p| map(*p)).collect(),
                stroke,
            ));
        }
    }
}

/// Convert one SVG path to subpaths of polylines, in viewbox coordinates.
fn flatten(path: &str) -> Vec<Vec<Pos2>> {
    let mut out: Vec<Vec<Pos2>> = Vec::new();
    let mut current: Vec<Pos2> = Vec::new();
    let mut start = Pos2::ZERO;
    let mut cursor = Reader {
        s: path.as_bytes(),
        pos: 0,
    };
    let mut cmd: u8 = 0;
    loop {
        cursor.skip_ws();
        match cursor.s.get(cursor.pos).copied() {
            Some(c) if c.is_ascii_alphabetic() => {
                cursor.pos += 1;
                cmd = c;
            }
            // Numbers between commands repeat the previous command (implicit
            // repetition); after `M` the repeat becomes a line, per the grammar.
            Some(c) if (c as char).is_ascii_digit() || matches!(c, b'-' | b'+' | b'.') => {
                cmd = match cmd {
                    b'M' => b'L',
                    b'm' => b'l',
                    c => c,
                };
            }
            _ => break,
        }
        match cmd {
            b'M' | b'm' => {
                if current.len() > 1 {
                    out.push(std::mem::take(&mut current));
                }
                current.clear();
                start = cursor.point(Some(start), cmd == b'm');
                current.push(start);
            }
            b'Z' | b'z' => {
                if current.len() > 1 {
                    current.push(start);
                    out.push(std::mem::take(&mut current));
                }
                current.clear();
            }
            b'L' | b'l' => {
                let last = current.last().copied().unwrap_or(start);
                current.push(cursor.point(Some(last), cmd == b'l'));
            }
            b'H' | b'h' | b'V' | b'v' => {
                let last = current.last().copied().unwrap_or(start);
                let v = cursor.number();
                current.push(match cmd {
                    b'H' => Pos2::new(v, last.y),
                    b'h' => Pos2::new(last.x + v, last.y),
                    b'V' => Pos2::new(last.x, v),
                    _ => Pos2::new(last.x, last.y + v),
                });
            }
            b'A' | b'a' => {
                let from = *current.last().unwrap_or(&start);
                let rx = cursor.number();
                let ry = cursor.number();
                let rot = cursor.number();
                cursor.skip_ws();
                let large = cursor.s.get(cursor.pos).copied() == Some(b'1');
                cursor.pos += 1;
                cursor.skip_ws();
                let sweep = cursor.s.get(cursor.pos).copied() == Some(b'1');
                cursor.pos += 1;
                let to = cursor.point(Some(from), cmd == b'a');
                arc(&mut current, from, to, (rx, ry, rot, large, sweep));
            }
            b'C' | b'c' => {
                let from = *current.last().unwrap_or(&start);
                let base = if cmd == b'c' { from } else { Pos2::ZERO };
                let c1 = base + Vec2::new(cursor.number(), cursor.number());
                let c2 = base + Vec2::new(cursor.number(), cursor.number());
                let to = base + Vec2::new(cursor.number(), cursor.number());
                for i in 1..=8 {
                    let t = i as f32 / 8.0;
                    let u = 1.0 - t;
                    let p = u * u * u * from.to_vec2()
                        + 3.0 * u * u * t * c1.to_vec2()
                        + 3.0 * u * t * t * c2.to_vec2()
                        + t * t * t * to.to_vec2();
                    current.push(Pos2::new(p.x, p.y));
                }
            }
            _ => {}
        }
    }
    if current.len() > 1 {
        out.push(current);
    }
    out
}

/// Endpoint-parameterised elliptical arc (SVG spec F.6) sampled to a polyline.
fn arc(points: &mut Vec<Pos2>, from: Pos2, to: Pos2, args: (f32, f32, f32, bool, bool)) {
    let (rx, ry, rot, large, sweep) = args;
    let (mut rx, mut ry) = (rx.abs().max(1e-6), ry.abs().max(1e-6));
    let phi = rot.to_radians();
    let (cos_p, sin_p) = (phi.cos(), phi.sin());
    let half = Vec2::new((from.x - to.x) / 2.0, (from.y - to.y) / 2.0);
    let x1 = cos_p * half.x + sin_p * half.y;
    let y1 = -sin_p * half.x + cos_p * half.y;
    let lam = x1 * x1 / (rx * rx) + y1 * y1 / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let num = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let den = (rx * rx * ry * ry - num).max(0.0);
    let mut coef = (den / num.max(1e-9)).sqrt();
    if large == sweep {
        coef = -coef;
    }
    let c1 = Vec2::new(coef * rx * y1 / ry, -coef * ry * x1 / rx);
    let center = Pos2::new(
        cos_p * c1.x - sin_p * c1.y + (from.x + to.x) / 2.0,
        sin_p * c1.x + cos_p * c1.y + (from.y + to.y) / 2.0,
    );
    let angle = |u: Vec2, v: Vec2| {
        let dot = u.x * v.x + u.y * v.y;
        let norm = ((u.x * u.x + u.y * u.y).sqrt() * (v.x * v.x + v.y * v.y).sqrt()).max(1e-9);
        (u.x * v.y - u.y * v.x).atan2(dot.clamp(-norm, norm))
    };
    let u = Vec2::new((x1 - c1.x) / rx, (y1 - c1.y) / ry);
    let v = Vec2::new((-x1 - c1.x) / rx, (-y1 - c1.y) / ry);
    let t0 = angle(Vec2::new(1.0, 0.0), u);
    let mut dt = angle(u, v);
    if !sweep && dt > 0.0 {
        dt -= std::f32::consts::TAU;
    }
    if sweep && dt < 0.0 {
        dt += std::f32::consts::TAU;
    }
    let steps = (dt.abs() / (std::f32::consts::FRAC_PI_6)).ceil() as usize;
    for i in 1..=steps {
        let t = t0 + dt * (i as f32 / steps as f32);
        let p = Vec2::new(rx * t.cos(), ry * t.sin());
        points.push(Pos2::new(
            cos_p * p.x - sin_p * p.y + center.x,
            sin_p * p.x + cos_p * p.y + center.y,
        ));
    }
}

struct Reader<'a> {
    s: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.s.len() {
            let c = self.s[self.pos];
            if (c as char).is_ascii_whitespace() || c == b',' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn number(&mut self) -> f32 {
        self.skip_ws();
        let start = self.pos;
        if matches!(self.s.get(self.pos), Some(&b'-') | Some(&b'+')) {
            self.pos += 1;
        }
        let mut dots = 0;
        while self.pos < self.s.len() {
            let c = self.s[self.pos];
            if c.is_ascii_digit() || (c == b'.' && dots == 0) {
                dots += (c == b'.') as usize;
                self.pos += 1;
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.s[start..self.pos])
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0)
    }

    fn point(&mut self, base: Option<Pos2>, rel: bool) -> Pos2 {
        let base = base.unwrap_or(Pos2::ZERO);
        let (x, y) = (self.number(), self.number());
        if rel {
            base + Vec2::new(x, y)
        } else {
            Pos2::new(x, y)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_flatten_into_strokes_with_the_right_endpoints() {
        let subpaths = flatten(ARROW_LEFT[0]);
        assert_eq!(subpaths.len(), 1);
        assert_eq!(subpaths[0][0], Pos2::new(12.0, 19.0));
        assert_eq!(subpaths[0][1], Pos2::new(5.0, 12.0)); // `m12 19-7-7` continues with an implicit line
        assert_eq!(subpaths[0].len(), 3);
        assert_eq!(subpaths[0][2], Pos2::new(12.0, 5.0));

        let lines = flatten(ARROW_LEFT[1]);
        assert_eq!(lines[0], vec![Pos2::new(19.0, 12.0), Pos2::new(5.0, 12.0)]);

        // `h.01` dots stay single-point-ish (drawn as circles by paint_paths).
        let dots = flatten(KEYBOARD[1]);
        assert_eq!(dots.len(), 12);
        assert!(dots.iter().all(|d| (d[1] - d[0]).length() < 0.05));

        // The house outline is one closed path; the arcs expand it well past
        // the ~12 endpoints the straight commands alone would give.
        let house = flatten(HOUSE[1]);
        assert_eq!(house.len(), 1);
        assert!(
            house[0].len() >= 16,
            "arc sampling too short: {}",
            house[0].len()
        );
        assert_eq!(house[0][0], house[0][house[0].len() - 1]);
    }
}
