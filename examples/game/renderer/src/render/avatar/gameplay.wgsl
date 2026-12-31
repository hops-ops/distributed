// The compact colour and temporal motion passes use the gameplay silhouette.
// Only a studio portrait needs the camera-dependent hair ribbons.
fn deform(p:vec3f, n:vec3f, uv:vec2f) -> vec3f {
    return vesper_deform(p,n,uv);
}
