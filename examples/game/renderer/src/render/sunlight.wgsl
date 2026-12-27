// Whether the sun reaches a place.
fn sunlit(at:vec3<f32>)->f32{
    var lit=1.;
    if RECEIVE_SHADOW {
        for(var i=0u;i<light_count();i++){
            if u.shadow_params[i].x>0. {lit*=shadow_visibility(i,at,vec3(0.));}
        }
    }
    return lit;
}
// The light that comes through a leaf with this normal from the other side. Against
// the sun it is brightest. The sky shines through whichever way the leaf hangs.
fn through_leaf(at:vec3<f32>,n:vec3<f32>)->vec3<f32>{
    let sun=climate.sun.xyz;
    let toward=max(dot(normalize(at-u.camera.xyz),sun),0.);
    let through=max(0.,-dot(n,sun))*(.40+.55*toward*toward*toward);
    var beam=vec3(0.);
    if through>.02 {beam=climate.solar.rgb*climate.solar.w*through*sunlit(at);}
    return beam+mix(vec3(.022,.048,.094),vec3(.56,.62,.48),climate.sun.w);
}
