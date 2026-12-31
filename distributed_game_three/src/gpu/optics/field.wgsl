@group(1) @binding(0) var field:texture_2d<f32>;
@group(1) @binding(1) var field_sampler:sampler;

// World-space probes are packed as adjacent XY slices. Interpolate inside
// each slice before moving between Z planes to avoid bleeding across rows.
const probe_size=vec3(13.,7.,13.);
fn probe_grid(world:vec3<f32>)->vec3<f32> {
    return (world-params[9].xyz)/vec3(3.,2.,3.);
}
fn probe_weight(grid:vec3<f32>)->f32 {
    let edge=min(grid,probe_size-1.-grid);
    return params[9].w*smoothstep(0.,1.,min(edge.x,min(edge.y,edge.z)));
}
fn sample_field(grid:vec3<f32>)->vec4<f32> {
    let size=probe_size;
    let at=(grid.xy+vec2(.5,.5+floor(grid.z)*size.y))/vec2(size.x,size.y*size.z);
    let a=textureSampleLevel(field,field_sampler,at,0.);
    let b=textureSampleLevel(field,field_sampler,at+vec2(0.,1./size.z),0.);
    return mix(a,b,fract(grid.z));
}
fn irradiance(world:vec3<f32>)->vec4<f32> {
    let grid=probe_grid(world);
    let w=probe_weight(grid);
    if w<=0. {return vec4(0.,0.,0.,1.);}
    let v=sample_field(grid);
    return vec4(v.rgb*w,mix(1.,v.a,w));
}
// Open sky is a useful fallback for atmospheric lighting. It does not
// imply a wet floor beyond the coverage of a surveyed building.
fn rain_exposure(world:vec3<f32>)->f32 {
    if params[9].w<=0. {return 1.;}
    let grid=probe_grid(world);
    let w=probe_weight(grid);
    if w<=0. {return 0.;}
    return w*smoothstep(.15,.7,sample_field(grid).w);
}
fn environment(ray:vec3<f32>)->vec3<f32> {
    return mix(params[11].rgb*.65,params[6].rgb,smoothstep(-.15,.7,ray.y));
}
