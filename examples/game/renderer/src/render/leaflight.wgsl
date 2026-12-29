// The light that comes through a leaf with this normal from the other side. Against
// the sun it is brightest. The sky shines through whichever way the leaf hangs.
fn through_leaf(at:vec3<f32>,n:vec3<f32>)->vec3<f32>{
    let sun=climate.sun.xyz;
    let toward=max(dot(normalize(at-u.camera.xyz),sun),0.);
    let through=max(0.,-dot(n,sun))*(.40+.55*toward*toward*toward);
    var beam=vec3(0.);
    if through>.02 {beam=climate.solar.rgb*climate.solar.w*below_clouds(at)*through*sunlit(at,sun);}
    // Rain and storm take as much of the sky's light as in `SkyCycle::air`.
    let sky=1.-.3*climate.field.z-.2*climate.air.z;
    return beam+sky*mix(vec3(.022,.048,.094),vec3(.56,.62,.48),skylight());
}
