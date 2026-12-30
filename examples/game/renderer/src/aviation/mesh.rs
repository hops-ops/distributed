//! A small indexed surface builder. All measurements are in metres, +X is
//! forward, +Y is up and +Z is starboard. A part takes one draw regardless
//! of how many seams, ribs, fasteners and skin panels were swept into it.
use super::{v, V};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy)]
pub struct Paint(pub u32, pub f32);

pub const PAINT: Paint = Paint(0xf4f2e7, 1.);
pub const STRIPE: Paint = Paint(0xe4541b, 2.);
pub const INK: Paint = Paint(0x142936, 3.);
pub const RUBBER: Paint = Paint(0x191d21, 4.);
pub const ALLOY: Paint = Paint(0xb5bdc1, 5.);
pub const DARK: Paint = Paint(0x414b50, 6.);
pub const SEAL: Paint = Paint(0x0b1115, 7.);
pub const GLASS: Paint = Paint(0x80b4c8, 8.);
pub const GRILLE: Paint = Paint(0x232c33, 9.);
pub const LEATHER: Paint = Paint(0x393e42, 10.);
pub const CAUTION: Paint = Paint(0xffc033, 11.);
pub const RED: Paint = Paint(0xff3522, 12.);
pub const GREEN: Paint = Paint(0x2bffa1, 13.);
pub const WHITE: Paint = Paint(0xffffd1, 14.);
pub const BEACON: Paint = Paint(0xff2009, 15.);
pub const DISK: Paint = Paint(0xb3c5ca, 16.);
pub const KEEL: Paint = Paint(0x184658, 17.);
pub const BODY: Paint = Paint(0xdf561d, 18.);
pub const LCD: Paint = Paint(0x1b2b32, 19.);
pub const DIAL: f32 = 20.;
pub const ENAMEL: Paint = Paint(0xf3f2ec, 26.);
pub const TITANIUM: Paint = Paint(0x939699, 27.);
pub const COMPASS: Paint = Paint(0x1b2b32, 28.);
pub const LINING: Paint = Paint(0x535f66, 35.);
pub const TRIM: Paint = Paint(0x424b50, 36.);
pub const CREST: Paint = Paint(0xe5ba65, 37.);
pub const STATUS: Paint = Paint(0x20252c, 38.);
pub const TREAD: Paint = Paint(0x2e2c2c, 39.);

#[derive(Default)]
pub struct Surface {
    pub points: Vec<f32>,
    pub normals: Vec<f32>,
    pub colors: Vec<f32>,
    pub uv: Vec<f32>,
    pub coords: Vec<f32>,
    pub indices: Vec<u32>,
}

fn basis(axis: V) -> (V, V) {
    let a = axis.normalize();
    let b = a
        .cross(if a.y.abs() > 0.94 { V::X } else { V::Y })
        .normalize();
    (b, a.cross(b))
}

impl Surface {
    pub fn point(&mut self, p: V, n: V, paint: Paint, st: [f32; 2]) -> u32 {
        let id = (self.points.len() / 3) as u32;
        self.points.extend(p.to_array().map(|x| x as f32));
        self.normals
            .extend(n.normalize_or(V::Y).to_array().map(|x| x as f32));
        self.colors
            .extend([16, 8, 0].map(|shift| ((paint.0 >> shift) & 255) as f32 / 255.));
        self.uv.extend([paint.1, 0.]);
        self.coords.extend(st);
        id
    }

    pub fn join(&mut self, [a, b, c, d]: [u32; 4], reverse: bool) {
        self.indices.extend(if reverse {
            [a, c, b, a, d, c]
        } else {
            [a, b, c, a, c, d]
        });
    }

    pub fn panel(&mut self, pts: [V; 4], paint: Paint) {
        let n = (pts[1] - pts[0]).cross(pts[3] - pts[0]);
        let st = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]];
        let idx = std::array::from_fn(|i| self.point(pts[i], n, paint, st[i]));
        self.join(idx, false);
    }

    /// An orthogonal billet with an arbitrary local frame. The dimensions
    /// are the complete spans, not half extents.
    pub fn oriented(&mut self, center: V, axes: [V; 3], paint: Paint) {
        for i in 0..3 {
            let a = axes[(i + 1) % 3] * 0.5;
            let b = axes[(i + 2) % 3] * 0.5;
            for sign in [-1., 1.] {
                let c = center + axes[i] * (sign * 0.5);
                let u = a * sign;
                self.panel([c - u - b, c + u - b, c + u + b, c - u + b], paint);
            }
        }
    }
    pub fn block(&mut self, center: V, span: V, paint: Paint) {
        self.oriented(center, [V::X * span.x, V::Y * span.y, V::Z * span.z], paint);
    }

    /// Lathe along any axle. Each station has distance from the start
    /// and radius. Duplicate stations across hard edges, never across a
    /// smooth shoulder.
    pub fn lathe(&mut self, center: V, axis: V, stations: &[[f64; 2]], steps: usize, paint: Paint) {
        let axis = axis.normalize();
        let (u, w) = basis(axis);
        let start = self.points.len() as u32 / 3;
        for (row, &[x, r]) in stations.iter().enumerate() {
            let [x0, r0] = stations[row.saturating_sub(1)];
            let [x1, r1] = stations[(row + 1).min(stations.len() - 1)];
            for i in 0..steps {
                let (s, c) = (i as f64 * TAU / steps as f64).sin_cos();
                let radial = u * c + w * s;
                self.point(
                    center + axis * x + radial * r,
                    radial * (x1 - x0) - axis * (r1 - r0),
                    paint,
                    [x as f32, i as f32 / steps as f32],
                );
                if row > 0 {
                    let k = start + ((row - 1) * steps) as u32;
                    let (a, b) = (k + i as u32, k + ((i + 1) % steps) as u32);
                    self.join([a, b, b + steps as u32, a + steps as u32], false);
                }
            }
        }
    }

    pub fn disc(&mut self, center: V, normal: V, r: f64, steps: usize, paint: Paint) {
        let (u, w) = basis(normal);
        let start = self.point(center, normal, paint, [0., 0.]);
        for i in 0..steps {
            let (s, c) = (i as f64 * TAU / steps as f64).sin_cos();
            let a = self.point(
                center + (u * c + w * s) * r,
                normal,
                paint,
                [c as f32, s as f32],
            );
            self.indices
                .extend([start, a, start + 1 + ((i + 1) % steps) as u32]);
        }
    }

    pub fn pipe(&mut self, a: V, b: V, r: f64, paint: Paint) {
        let d = b - a;
        if d.length_squared() < 1e-12 {
            return;
        }
        let steps = if r >= 0.07 { 16 } else { 8 };
        self.lathe(a, d, &[[0., r], [d.length(), r]], steps, paint);
    }
    pub fn cylinder(&mut self, a: V, b: V, r: f64, steps: usize, paint: Paint) {
        let d = b - a;
        self.lathe(a, d, &[[0., r], [d.length(), r]], steps, paint);
        self.disc(a, -d.normalize(), r, steps, paint);
        self.disc(b, d.normalize(), r, steps, paint);
    }
    pub fn line(&mut self, pts: &[V], r: f64, paint: Paint) {
        for pair in pts.windows(2) {
            self.pipe(pair[0], pair[1], r, paint);
        }
    }

    pub fn oval(&mut self, center: V, radii: V, steps: usize, paint: Paint) {
        let start = self.points.len() as u32 / 3;
        let rings = steps / 2;
        for j in 0..=rings {
            let (t, h) = (PI * j as f64 / rings as f64).sin_cos();
            for i in 0..steps {
                let (s, c) = (i as f64 * TAU / steps as f64).sin_cos();
                let n = v(t * c, h, t * s);
                self.point(center + n * radii, n / radii, paint, [s as f32, h as f32]);
                if j > 0 {
                    let k = start + ((j - 1) * steps) as u32;
                    let (a, b) = (k + i as u32, k + ((i + 1) % steps) as u32);
                    // One triangle at each pole avoids zero-area faces.
                    if j > 1 {
                        self.indices.extend([a, b, b + steps as u32]);
                    }
                    if j < rings {
                        self.indices.extend([a, b + steps as u32, a + steps as u32]);
                    }
                }
            }
        }
    }

    /// Narrow signwriter's capitals measured in tenths of the cap height.
    /// Each pair of digits is a stroke endpoint. An empty run lifts the pen.
    pub fn stencil(&mut self, label: &str, center: V, right: V, up: V, size: f64, paint: Paint) {
        let strokes = |c| match c {
            '0' => "105061685919080110",
            '1' => "023039 1959",
            '2' => "0110506163450969",
            '3' => "005061635434 5465685909",
            '4' => "500666 5059",
            '5' => "6000035364685909",
            '6' => "60100108195968655404",
            '7' => "00606229",
            '8' => "105061635414010110 145465685919080514",
            '9' => "6505061909 6414030110506168",
            'A' => "09306069 1555",
            'B' => "09005061635404 5465685909",
            'C' => "601001081969",
            'E' => "60000969 0454",
            'F' => "600009 0454",
            'H' => "0009 6069 0464",
            'I' => "0060 3039 0969",
            'K' => "0009 0560 2469",
            'L' => "000969",
            'M' => "0900346069",
            'N' => "09006960",
            'O' => "105061685919080110",
            'P' => "09005061635404",
            'R' => "09005061635404 3469",
            'S' => "60100103145465685909",
            'T' => "0060 3039",
            'U' => "000819596860",
            'V' => "003960",
            'X' => "0069 0960",
            'Y' => "003460 3439",
            '-' => "1454",
            _ => "",
        };
        let unit = size / 10.38;
        let middle = (label.len() as f64 - 1.) * 0.5;
        for (i, c) in label.chars().enumerate() {
            let pos = center + right * ((i as f64 - middle) * unit * 9.);
            let at = |p: &[u8]| [f64::from(p[0] - b'0') - 3., 4.5 - f64::from(p[1] - b'0')];
            for path in strokes(c).split_ascii_whitespace() {
                for pair in path.as_bytes().windows(4).step_by(2) {
                    let [x0, y0] = at(pair);
                    let [x1, y1] = at(&pair[2..]);
                    let dx = x1 - x0;
                    let dy = y1 - y0;
                    if dx == 0. && dy == 0. {
                        continue;
                    }
                    let r = unit * 0.691 / dx.hypot(dy);
                    let h = (right * dx + up * dy) * r;
                    let n = (up * dx - right * dy) * r;
                    let a = pos + (right * x0 + up * y0) * unit - h * 0.86;
                    let b = pos + (right * x1 + up * y1) * unit + h * 0.86;
                    self.panel([a - n, b - n, b + n, a + n], paint);
                }
            }
        }
    }
}
