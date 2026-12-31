//! Column-major 4×4 matrix helpers matching WGSL `mat4x4f` and three.js.

/// Column-major 4×4 matrix, 16 floats.
pub type Mat4 = [f32; 16];

/// `a * b` (column-major).
#[must_use]
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut o = [0.0f32; 16];
    for c in 0..4 {
        for r in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[k * 4 + r] * b[c * 4 + k];
            }
            o[c * 4 + r] = s;
        }
    }
    o
}

/// General 4×4 inverse. A singular matrix returns zeros.
#[must_use]
pub fn invert(m: &Mat4) -> Mat4 {
    let a: Vec<f64> = m.iter().map(|v| f64::from(*v)).collect();
    let (a00, a01, a02, a03) = (a[0], a[1], a[2], a[3]);
    let (a10, a11, a12, a13) = (a[4], a[5], a[6], a[7]);
    let (a20, a21, a22, a23) = (a[8], a[9], a[10], a[11]);
    let (a30, a31, a32, a33) = (a[12], a[13], a[14], a[15]);
    let b00 = a00 * a11 - a01 * a10;
    let b01 = a00 * a12 - a02 * a10;
    let b02 = a00 * a13 - a03 * a10;
    let b03 = a01 * a12 - a02 * a11;
    let b04 = a01 * a13 - a03 * a11;
    let b05 = a02 * a13 - a03 * a12;
    let b06 = a20 * a31 - a21 * a30;
    let b07 = a20 * a32 - a22 * a30;
    let b08 = a20 * a33 - a23 * a30;
    let b09 = a21 * a32 - a22 * a31;
    let b10 = a21 * a33 - a23 * a31;
    let b11 = a22 * a33 - a23 * a32;
    let mut det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
    if det == 0.0 {
        return [0.0; 16];
    }
    det = 1.0 / det;
    [
        ((a11 * b11 - a12 * b10 + a13 * b09) * det) as f32,
        ((a02 * b10 - a01 * b11 - a03 * b09) * det) as f32,
        ((a31 * b05 - a32 * b04 + a33 * b03) * det) as f32,
        ((a22 * b04 - a21 * b05 - a23 * b03) * det) as f32,
        ((a12 * b08 - a10 * b11 - a13 * b07) * det) as f32,
        ((a00 * b11 - a02 * b08 + a03 * b07) * det) as f32,
        ((a32 * b02 - a30 * b05 - a33 * b01) * det) as f32,
        ((a20 * b05 - a22 * b02 + a23 * b01) * det) as f32,
        ((a10 * b10 - a11 * b08 + a13 * b06) * det) as f32,
        ((a01 * b08 - a00 * b10 - a03 * b06) * det) as f32,
        ((a30 * b04 - a31 * b02 + a33 * b00) * det) as f32,
        ((a21 * b02 - a20 * b04 - a23 * b00) * det) as f32,
        ((a11 * b07 - a10 * b09 - a12 * b06) * det) as f32,
        ((a00 * b09 - a01 * b07 + a02 * b06) * det) as f32,
        ((a31 * b01 - a30 * b03 - a32 * b00) * det) as f32,
        ((a20 * b03 - a21 * b01 + a22 * b00) * det) as f32,
    ]
}

/// Camera position from a view matrix (translation of its inverse).
#[must_use]
pub fn eye_from_view(view: &Mat4) -> [f32; 3] {
    let inv = invert(view);
    [inv[12], inv[13], inv[14]]
}

/// Right-handed look-at view matrix, −Z forward, matching WebGPU / three.js.
#[must_use]
pub fn look_at(eye: [f32; 3], target: [f32; 3], up: [f32; 3]) -> Mat4 {
    let z = normalize(sub(eye, target));
    let x = normalize(cross(up, z));
    let y = cross(z, x);
    [
        x[0],
        y[0],
        z[0],
        0.0,
        x[1],
        y[1],
        z[1],
        0.0,
        x[2],
        y[2],
        z[2],
        0.0,
        -dot(x, eye),
        -dot(y, eye),
        -dot(z, eye),
        1.0,
    ]
}

/// Perspective projection with WebGPU clip depth `[0, 1]`.
#[must_use]
pub fn perspective(fovy: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fovy * 0.5).tan();
    [
        f / aspect,
        0.0,
        0.0,
        0.0,
        0.0,
        f,
        0.0,
        0.0,
        0.0,
        0.0,
        far / (near - far),
        -1.0,
        0.0,
        0.0,
        (near * far) / (near - far),
        0.0,
    ]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalize(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt();
    [a[0] / l, a[1] / l, a[2] / l]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invert_times_matrix_is_identity() {
        let m = look_at([3.0, 2.0, 4.0], [0.0, 0.8, 0.0], [0.0, 1.0, 0.0]);
        let i = invert(&m);
        let p = mul(&m, &i);
        for c in 0..4 {
            for r in 0..4 {
                let expect = if c == r { 1.0 } else { 0.0 };
                assert!(
                    (p[c * 4 + r] - expect).abs() < 1e-5,
                    "({r},{c}) = {}",
                    p[c * 4 + r]
                );
            }
        }
    }

    #[test]
    fn eye_from_view_recovers_look_at_eye() {
        let eye = [3.0, 2.0, 4.0];
        let view = look_at(eye, [0.0, 0.8, 0.0], [0.0, 1.0, 0.0]);
        let got = eye_from_view(&view);
        for i in 0..3 {
            assert!((got[i] - eye[i]).abs() < 1e-5, "{got:?}");
        }
    }
}
