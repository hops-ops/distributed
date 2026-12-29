// The lamps of a town in wet air. Each drop throws a little of their light toward the
// eye: around a lamp the air glows, and a window that is lit stands before a bright cloud.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return pane(uv);}
// The light falls off with the square of its way, so what a whole ray gathers of it is
// known without a step on it: the angle it fills as seen from the lamp, over its distance.
const NEAR=8.;
// The same for the beam of a headlamp, which is as wide as `WIDE` radians: the ray sees the
// part of the beam that lies in the plane through itself and the lamp. `off` is how close
// the ray comes to the lamp, `past` from there to that place, and `first`..`last` its angles.
const WIDE=.15;
fn crossed(side:vec4<f32>,ray:vec3<f32>,past:vec3<f32>,off:f32,first:f32,last:f32)->f32 {
    let along=normalize(vec3(side.x,-.05,side.y));
    let a=dot(along,past)/off; let b=dot(along,ray);
    let middle=atan2(b,a);
    let tilt=2.*(1.-min(sqrt(a*a+b*b),1.));
    let near=off/max(cos(min(max(abs(middle)-WIDE,0.),1.57)),1.e-3);
    let ends=tanh(1.2*(vec2(first,last)-middle)/WIDE);
    return .886*WIDE*(ends.y-ends.x)*exp(-tilt/(WIDE*WIDE))*(1.-smoothstep(-.8*side.w,-side.w,near));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let at=vec2(s.uv.x*.5+.5,1.-s.uv.y);
    let place=pane(s.uv)-u.camera.xyz;
    let ray=normalize(place);
    let far=viewport_read_depth(at)*length(place);
    var sum=vec3(0.);
    for(var i=0;i<i32(climate.lamps[0].x);i++) {
        let lamp=climate.lamps[1+2*i];
        let to=lamp.xyz-u.camera.xyz;
        let middle=dot(to,ray);
        let miss=dot(to,to)-middle*middle;
        let side=climate.lamps[2+2*i];
        if side.w<0. {
            let past=ray*middle-to; let off=sqrt(max(miss,0.)+.02);
            let much=crossed(side,ray,past,off,atan(-middle/off),atan((far-middle)/off));
            sum+=lamp_light(lamp,side)*much/off;
            continue;
        }
        if miss>NEAR*NEAR {continue;}
        // No drop hangs inside of the lamp itself.
        let off=sqrt(max(miss,0.)+.02+side.z*side.w);
        let seen=atan((far-middle)/off)+atan(middle/off);
        // As in `streetlight`: what the side of the lamp that the ray passes sends out.
        let past=ray*clamp(middle,0.,far)-to;
        let way=past/max(length(past),.05);
        let out=dot(way.xz,side.xy);
        var much=select(max(out,0.),smoothstep(-.12,.05,out),4.*side.z*side.w<.2);
        // The mist that a hood leaves dark is lit by the mist below.
        if side.w<.1 {much=.2+.8*smoothstep(-.35,.55,-way.y);}
        let edge=1.-miss/(NEAR*NEAR);
        // It drifts in thin clouds.
        let drift=.7+.6*veil_noise((u.camera.xyz+past+to).xz*.35+vec2(climate.field.x*.12,.5*lamp.y));
        sum+=lamp_light(lamp,side)*much*edge*edge*seen/off*drift;
    }
    let drops=.0012+.010*climate.field.z+.020*climate.air.y;
    let light=evening()*drops*sum;
    // It adds, on what is already encoded.
    return vec4(light/(1.+light),0.);
}
