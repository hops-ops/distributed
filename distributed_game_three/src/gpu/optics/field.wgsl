@group(1) @binding(0) var field:texture_2d<f32>;
@group(1) @binding(1) var field_sampler:sampler;

// World-space probes are packed as adjacent XY slices. Interpolate inside
// each slice before moving between Z planes to avoid bleeding across rows.
fn irradiance(world:vec3<f32>)->vec4<f32> {
    let grid=(world-params[9].xyz)/vec3(3.,2.,3.);
    let size=vec3(13.,7.,13.);
    let edge=min(grid,size-1.-grid);
    let w=params[9].w*smoothstep(0.,1.,min(edge.x,min(edge.y,edge.z)));
    if w<=0. {return vec4(0.,0.,0.,1.);}
    let at=(grid.xy+vec2(.5,.5+floor(grid.z)*size.y))/vec2(size.x,size.y*size.z);
    let a=textureSampleLevel(field,field_sampler,at,0.);
    let b=textureSampleLevel(field,field_sampler,at+vec2(0.,1./size.z),0.);
    let v=mix(a,b,fract(grid.z));
    return vec4(v.rgb*v.rgb*(4.*w),mix(1.,v.a,w));
}
fn environment(ray:vec3<f32>)->vec3<f32> {
    return mix(params[11].rgb*.65,params[6].rgb,smoothstep(-.15,.7,ray.y));
}
