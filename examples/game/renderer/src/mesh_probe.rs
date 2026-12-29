/// Intersect a line along the local Z axis with a triangle of skin.
pub(crate) fn depth([a, b, c]: &[glam::Vec3; 3], q: glam::Vec3) -> Option<f32> {
    let u = *b - *a;
    let v = *c - *a;
    let p = (q - *a).truncate();
    let area = u.truncate().perp_dot(v.truncate());
    if area.abs() < 1.0e-7 {
        return None;
    }
    let s = p.perp_dot(v.truncate()) / area;
    let t = u.truncate().perp_dot(p) / area;
    (s >= -1.0e-4 && t >= -1.0e-4 && s + t <= 1.0001).then_some(a.z + s * u.z + t * v.z)
}
