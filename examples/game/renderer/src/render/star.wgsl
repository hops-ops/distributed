// A black hole seen through the room it hangs in. Each ray is bent step by step
// through curved space. If it escapes, it looks up the rendered scene where it
// now points, so the arch, the hills and the stars are what gets distorted.
// Lengths are in horizon radii once a ray is inside the proxy.
@group(1) @binding(1) var<storage,read> cloud_pages:array<u32>;
const INNER=2.6;
const OUTER=7.6;
const REACH=11.;

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}

fn gas(r:f32,angle:f32,age:f32)->f32{
    // Inner orbits are faster, which shears the gas into arcs.
    let a=angle-age*6.5*pow(r,-1.5);
    let ring=vec2(cos(a),sin(a));
    let broad=veil_noise(ring*2.1+r*1.5+17.);
    let arcs=veil_noise(ring*3.7+vec2(r*5.2,-r*2.)+31.);
    let threads=veil_noise(ring*5.3+vec2(-r*3.,r*11.)+53.);
    return broad*.42+arcs*.35+threads*.23;
}
fn heat_color(heat:f32)->vec3<f32>{
    return mix(mix(vec3(.55,.045,.008),vec3(1.,.34,.07),smoothstep(.05,.42,heat)),vec3(1.,.90,.78),smoothstep(.35,1.15,heat));
}
// The disk lies in the xz plane of the hole's own frame.
fn disk(p:vec3<f32>,d:vec3<f32>)->vec4<f32>{
    let r=length(p.xz);
    if r<INNER || r>OUTER {return vec4(0.);}
    let angle=atan2(p.z,p.x);
    // Restart the shear before it winds too tight, crossfading two copies.
    let t=climate.field.x/11.;
    let blend=abs(fract(t)*2.-1.);
    let n=mix(gas(r,angle,fract(t)*11.),gas(r,angle,fract(t+.5)*11.+40.),blend);
    let edge=smoothstep(INNER,INNER+.35,r)*pow(smoothstep(OUTER,OUTER-5.,r),1.4);
    let along=vec3(-p.z,0.,p.x)/r*.60*sqrt(INNER/r);
    let boost=pow(1./(1.+dot(along,d)),1.8); // the approaching side is brighter
    let heat=pow(INNER/r,1.6)*boost;
    let density=edge*(.12+.88*pow(smoothstep(.24,.70,n),1.4));
    return vec4(heat_color(heat)*heat*2.6/(1.+heat*.42),clamp(density*1.35,0.,.97));
}
// The rendered scene along a world ray, or the sky where the screen ends.
fn beyond(from_:vec3<f32>,d:vec3<f32>)->vec3<f32>{
    let p=(u.view*vec4(from_,1.)).xyz;
    let ray=(u.view*vec4(d,0.)).xyz;
    let ground=climate.haze.rgb*.45;
    let sky=mix(ground,sea_sky(d,climate.sun.xyz,climate.moon.xyz,climate.sun.w,climate.moon.w),smoothstep(-.04,.03,d.y));
    var near=0.;
    var far=.4;
    if ray.z>-.02 {return sky;}
    // A ray that meets nothing shows the point it heads for at infinity.
    var at=water_screen(p+ray*1.e4);
    for(var i=0;i<18;i++){
        let q=p+ray*far;
        if q.z>-.1 {near=far;far=far*1.32+.1;continue;}
        let uv=water_screen(q);
        if any(uv<vec2(0.)) || any(uv>vec2(1.)) {break;}
        // Passing far behind something thin in the foreground is not a hit.
        let gap=-q.z-viewport_read_depth(uv);
        if gap>0. && gap<.5+1.5*(far-near) {
            // Close in on the surface, or the steps show as rings.
            for(var k=0;k<6;k++){
                let mid=(near+far)*.5;
                at=water_screen(p+ray*mid);
                if -(p+ray*mid).z>viewport_read_depth(at) {far=mid;} else {near=mid;}
            }
            break;
        }
        near=far;
        far=far*1.32+.1;
    }
    if any(at<vec2(0.)) || any(at>vec2(1.)) {return sky;}
    return mix(sky,viewport_read_color(at),water_edge(at));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let size=u.custom[0].x;
    let center=u.model[3].xyz;
    let eye=u.camera.xyz;
    let ray=normalize(s.position-eye);
    // The near and far faces of the box both cover a pixel. Keep the far one,
    // which still exists when the camera is inside.
    let at=s.position-center;
    let face=step(vec3(max(abs(at.x),max(abs(at.y),abs(at.z)))*.9999),abs(at));
    let screen=water_screen(s.view_position);
    let along=dot(center-eye,ray);
    let miss=length(cross(center-eye,ray))/size;
    if miss>REACH || dot(face*at,ray)<0. {discard;}
    let half_=sqrt(REACH*REACH-miss*miss);
    let start=max(0.,along/size-half_);
    if along/size+half_<0. {discard;}
    // What stands in front of the hole hides it.
    let forward=-(u.view*vec4(ray,0.)).z;
    let wall=viewport_read_depth(screen)/max(.05,forward)/size;
    let tilt=u.custom[1];
    let basis=mat3x3(vec3(tilt.y,-tilt.x,0.),vec3(tilt.x*tilt.w,tilt.y*tilt.w,tilt.z),vec3(-tilt.x*tilt.z,-tilt.y*tilt.z,tilt.w));
    let origin=(eye-center)/size;
    var p=transpose(basis)*(origin+ray*start);
    var d=transpose(basis)*ray;
    let first=d;
    let c=cross(p,d);
    let spin=dot(c,c);
    let from_=dot(p,first)-start;
    var light=vec3(0.);
    var clear=1.;
    var escaped=1.;
    for(var i=0;i<110;i++){
        let r=length(p);
        if r<1. {escaped=0.;break;}
        // Leave exactly at the boundary, or each ray bends for a different
        // length and the last step shows as rings.
        let out=dot(p,d);
        let left=sqrt(max(0.,out*out+REACH*REACH-r*r))-out;
        if left<.002 {break;}
        let dt=min(clamp((r-.75)*.13,.02,1.1),left);
        // Half a kick, a drift, half a kick: keeps grazing orbits stable.
        let kick=d-1.5*spin*p/pow(r,5.)*dt*.5;
        let next=p+kick*dt;
        d=kick-1.5*spin*next/pow(length(next),5.)*dt*.5;
        if p.y*next.y<0. {
            let hit=mix(p,next,p.y/(p.y-next.y));
            let gas_=disk(hit,normalize(d));
            let shown=gas_.a*smoothstep(-.4,.1,wall-(dot(hit,first)-from_));
            light+=clear*shown*gas_.rgb;
            clear*=1.-shown;
        }
        p=next;
    }
    // Rays with exactly this miss distance circle forever: the photon ring.
    let grazing=sqrt(spin)-2.62;
    let behind=smoothstep(-.6,.3,wall-along/size);
    light+=clear*behind*vec3(1.,.74,.48)*(exp(-grazing*grazing*420.)*.9+exp(-abs(grazing)*7.)*.10);
    // Bending fades out toward the edge of the proxy, where the frame itself
    // shows through. That keeps the water and sparks drawn before this pass.
    let bent=behind*(1.-smoothstep(REACH*.45,REACH*.96,miss));
    var past=vec3(0.);
    if escaped>0. && bent*clear>.004 {
        past=beyond(center+basis*p*size,basis*normalize(d));
    }
    // The fog tints what is drawn; also thin it, or a distant star is a gray disk.
    let fog=1.-smoothstep(u.fog_params.y,u.fog_params.z,-(u.view*vec4(center,1.)).z);
    let cover=1.-clear*(1.-bent);
    return vec4((light+clear*bent*past)/max(cover,.001),cover*fog);
}
