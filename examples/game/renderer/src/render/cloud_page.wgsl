// A page of clouds (cumulus.wgsl) around the eye, closer together toward the horizon.
fn cloud_texel(i:vec2<i32>,base:u32)->vec4<f32> {
    let address=clamp(i.y,0,CLOUD_SIZE.y-1)*CLOUD_SIZE.x+(i.x+CLOUD_SIZE.x)%CLOUD_SIZE.x;
    let texel=unpack4x8unorm(sky_pages[base+u32(address)]);
    return vec4(texel.rgb*texel.a,texel.a);
}
// Where a way lies on it.
fn cloud_place(ray:vec3<f32>)->vec2<f32> {
    return vec2((atan2(ray.x,-ray.z)*.159154943+.5),sqrt(asin(clamp(ray.y,0.,1.))*.636619772))*vec2<f32>(CLOUD_SIZE)-.5;
}
fn cloud_page(p:vec2<f32>,base:u32)->vec4<f32> {
    let i=vec2<i32>(floor(p));
    let f=fract(p);
    return mix(mix(cloud_texel(i,base),cloud_texel(i+vec2(1,0),base),f.x),
        mix(cloud_texel(i+vec2(0,1),base),cloud_texel(i+vec2(1,1),base),f.x),f.y);
}
// Trace a point on the shared reference layer from the eye of a cached page.
// Both the visible panorama and ground shadow map use this projection.
fn projected_cloud(way:vec3<f32>,offset:vec3<f32>,base:u32)->vec4<f32> {
    let old=way+offset;
    let ray=old*inverseSqrt(max(.0001,dot(old,old)));
    return cloud_page(cloud_place(ray),base);
}
