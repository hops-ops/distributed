// The same solved ballistic sample drives every vertex. Soft droplets
// stretch along motion and catch a bright sky glint at their curved edge.
struct SprayDrop {
    anchor: vec4<f32>,
    motion: vec4<f32>,
    shape: vec4<f32>,
}
@group(1) @binding(1) var<storage,read> droplets:array<SprayDrop>;

fn splash_right()->vec3<f32>{return vec3(u.view[0].x,u.view[1].x,u.view[2].x);}
fn splash_up()->vec3<f32>{return vec3(u.view[0].y,u.view[1].y,u.view[2].y);}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let drop=droplets[vertex_instance_index];
    let anchor=drop.anchor.xyz;
    let q=vec2(uv.x,uv.y*2.-1.);
    if drop.motion.w>0.5 {
        return anchor+vec3(q.x,0.,q.y)*drop.shape.x;
    }
    let velocity=drop.motion.xyz;
    let view=normalize(u.camera.xyz-anchor+vec3(.00001));
    let tangent=velocity-view*dot(velocity,view);
    var axis=splash_up();
    if length(tangent)>0.001 {axis=normalize(tangent);}
    let right=normalize(cross(axis,view)+vec3(.00001));
    let taper=mix(.54,1.,smoothstep(-1.,.36,q.y));
    return anchor+right*q.x*drop.shape.x*taper+axis*q.y*drop.shape.y;
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let drop=droplets[s.instance_index];
    let q=vec2(s.uv.x,s.uv.y*2.-1.);
    let r=length(q);
    let daylight=clamp(climate.sun.w+climate.optics.w*.40,.09,1.);
    let distance=length(s.view_position);
    let visibility=smoothstep(.12,.5,distance)*(1.-smoothstep(16.,25.,distance));
    let sky=mix(vec3(.28,.43,.67),vec3(.67,.86,.94),daylight);
    if drop.motion.w>0.5 {
        let ring=1.-smoothstep(.018,.12,abs(r-.70));
        let inner=1.-smoothstep(.035,.14,abs(r-.52));
        let alpha=(ring*.55+inner*.15)*drop.anchor.w*visibility;
        return palette_output(vec4(sky,alpha));
    }
    let profile=1.-smoothstep(.72,1.,r);
    let core=1.-smoothstep(.20,.94,r);
    let glint=exp(-dot(q-vec2(-.27,.32),q-vec2(-.27,.32))*18.);
    let transparent_tint=vec3(.19,.48,.55)*(0.32+.68*daylight);
    let color=mix(transparent_tint,sky,.55+.28*core)+vec3(.75,.84,.91)*glint*daylight;
    let alpha=drop.anchor.w*profile*(.52+.31*core+.17*glint)*visibility;
    return palette_output(vec4(color,alpha));
}
