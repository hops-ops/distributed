// The lamps of a town in wet air. Each drop throws a little of their light toward the
// eye: around a lamp the air glows, and a window that is lit stands before a bright cloud.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return pane(uv);}
// The light falls off with the square of its way, so what a whole ray gathers of it is
// known without a step on it: the angle it fills as seen from the lamp, over its distance.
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
    // Use the local layer of the same atmosphere that veils the street.
    // Over a lamp's range its density changes little with height.
    var extinction=0.;
    if cinematic() {
        extinction=dot(optical_depth(1.,climate.land.w,climate.land.w),vec3(.25,.60,.15));
    }
    // One two-dimensional tile covers every depth along the ray. Test
    // against the finite segment to opaque depth even on overflow.
    let clip=dg_lights.view_projection*vec4(pane(s.uv),1.);
    let limit=dg_air_limit(u.camera.xyz+ray*far);
    let list=dg_air_list(clip.xy*(.5/clip.w)+.5,limit);
    for(var i=0u;i<list.count;i++) {
        let entry=dg_entry(list,i);
        if entry>limit {continue;}
        let lamp=dg_lights.sources[dg_source(entry)];
        if lamp.air_range<=0. {continue;}
        let to=lamp.at-u.camera.xyz;
        let middle=dot(to,ray);
        let miss=dot(to,to)-middle*middle;
        let radius2=lamp.air_range*lamp.air_range;
        let along=clamp(middle,0.,far);
        let past=ray*along-to;
        let nearest=dot(past,past);
        if nearest>=radius2 {continue;}
        // Estimate transmission on both legs at the point of closest
        // approach, where the inverse-square integral is concentrated.
        let power=lamp.power*exp(-extinction*(along+sqrt(nearest)));
        let side=vec4(lamp.direction.xz,lamp.custom);
        if side.w<0. {
            let past=ray*middle-to; let off=sqrt(max(miss,0.)+.02);
            let much=crossed(side,ray,past,off,atan(-middle/off),atan((far-middle)/off));
            sum+=power*much/off*(1.-smoothstep(.7*radius2,radius2,nearest));
            continue;
        }
        // As in `streetlight`: what the side of the lamp that the ray passes sends out.
        let way=past*inverseSqrt(max(nearest,.0025));
        let out=dot(way.xz,side.xy);
        var much=select(max(out,0.),smoothstep(-.12,.05,out),4.*side.z*side.w<.2);
        // The mist that a hood leaves dark is lit by the mist below.
        if side.w<.1 {much=.2+.8*smoothstep(-.35,.55,-way.y);}
        if much<=0. {continue;}
        // Angle between the rays to the two endpoints of the segment.
        // atan2(cross, dot) keeps the obtuse case when the lamp is near.
        let off2=max(miss,0.)+.02+side.z*side.w;
        let off=sqrt(off2);
        let seen=atan2(far*off,off2-middle*(far-middle));
        let edge=1.-nearest/radius2;
        // It drifts in thin clouds.
        let drift=.7+.6*veil_noise((u.camera.xyz+past+to).xz*.35+vec2(climate.field.x*.12,.5*lamp.at.y));
        sum+=power*much*edge*edge*seen/off*drift;
    }
    if cinematic() {
        // Single, isotropic scattering sends 1/(4π) of the scattered
        // power per steradian toward the eye. Keep this in linear HDR.
        return vec4(evening()*extinction/(4.*3.14159265)*sum,0.);
    }
    // The ungraded pass adds on top of already encoded surfaces.
    let drops=.0012+.010*climate.field.z+.020*climate.air.y;
    let light=evening()*drops*sum;
    return vec4(light/(1.+light),0.);
}
