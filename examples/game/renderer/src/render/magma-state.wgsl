// The advected channel, basalt phase and scene-linear incandescence generated
// by distributed_game_world::combustion::LavaFlow and its ThermalBody.
struct Molten {
    state:vec4<f32>, // accumulated flow, liquid, crust, vapor
    hot:vec4<f32>,   // incandescent basalt RGB, radiance
    cool:vec4<f32>,  // crust color, bulk heat
    motion:vec4<f32>, // sample time, flow rate, reserved
}
@group(1) @binding(1) var<uniform> molten:Molten;

// Extrapolate for at most one field refresh plus the frame boundary.
// Zero thermal velocity freezes the entire effect for reduced motion.
fn lava_flow()->f32{
    let dt=clamp(climate.field.x-molten.motion.x,0.,.105);
    return molten.state.x+dt*molten.motion.y;
}

// Surface and rising vapor share one thermal mass per cut. Masonry uses
// the reference channel clock for its distant, low-frequency spill.
fn cut_flow()->f32{
    let dt=clamp(climate.field.x-u.custom[2].x,0.,.105);
    return u.custom[1].x+dt*u.custom[2].y;
}

fn magma_hash(p:vec2<f32>)->vec2<f32>{
    let q=fract(vec3(p.x,p.y,p.x)*vec3(.1031,.1030,.0973));
    let v=q+dot(q,q.yzx+33.33);
    return fract((v.xx+v.yz)*v.zy);
}
fn magma_noise(p:vec2<f32>)->f32{
    let i=floor(p);
    let f=fract(p);
    let t=f*f*(3.-2.*f);
    return mix(mix(magma_hash(i).x,magma_hash(i+vec2(1.,0.)).x,t.x),
        mix(magma_hash(i+vec2(0.,1.)).x,magma_hash(i+vec2(1.,1.)).x,t.x),t.y);
}
