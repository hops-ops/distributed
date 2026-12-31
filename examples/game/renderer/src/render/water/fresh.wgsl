// Ponds and brooks, calm enough to be a mirror. Most are brown and olive from what rots
// and floats in them, and clear only as far as an arm reaches.
// Light is linear in here.

// How much of each colour a metre of it takes away, and what it gives back.
const PEAT=vec3<f32>(1.75,1.60,3.2);
const SILT=vec3<f32>(.021,.022,.007);
// Some come out of bare rock: green, and clear for metres. The numbers are from Ravine,
// https://github.com/diffusionstudio/procedural-webgpu-vegitation (MIT, Copyright (c) 2026
// Diffusion Studio Inc.).
const MELT=vec3<f32>(.424,.194,.229);
const GLOW=vec3<f32>(.012,.074,.066);

// Value noise and its slope. `n` cells fill the 1280 m after which the phase repeats.
fn pond_noise(p:vec2<f32>,n:i32)->vec3<f32> {
    let q=p*f32(n)/1280.;
    let i=vec2<i32>(floor(q)); let f=q-floor(q);
    let t=f*f*(3.-2.*f); let dt=6.*f*(1.-f);
    let j=((i%n)+n)%n; let k=(j+1)%n;
    let a=sea_hash(j); let b=sea_hash(vec2(k.x,j.y)); let c=sea_hash(vec2(j.x,k.y)); let d=sea_hash(k);
    let e=a-b-c+d;
    return vec3(a+(b-a)*t.x+(c-a)*t.y+e*t.x*t.y,vec2(b-a+e*t.y,c-a+e*t.x)*dt);
}
// How much of the water of a region is green.
fn from_rock(p:vec2<f32>)->f32 {return smoothstep(.46,.58,pond_noise(p,8).x);}
// How the surface leans. Gusts roughen patches of a pond and leave the rest smooth.
// Over the stones of a brook ripples stand in one place, and only their crests tremble.
fn pond_slope(p:vec2<f32>,short:vec2<f32>,shortest:vec2<f32>,current:vec2<f32>,wade:f32,pixel:f32,t:f32)->vec2<f32> {
    let wind=clamp(climate.field.y,0.,1.);
    let blow=climate.wind.xy*vec2(1.,-1.)*t*.12;
    let gust=smoothstep(.54,.80,.65*pond_noise(p-blow,192).x+.35*pond_noise(p-blow*1.3,704).x+.22*wind);
    let ruffled=(short*.22*(1.-smoothstep(.10,.50,pixel))+shortest*.45*(1.-smoothstep(.02,.12,pixel)))*(.04+(.25+.6*wind)*gust);
    let speed=length(current);
    let runs=smoothstep(.06,.55,speed);
    if runs<=0. {return ruffled;}
    let shallow=1.-smoothstep(.12,.60,wade);
    let sway=.05*vec2(sin(t*2.3+p.x*3.),cos(t*1.9+p.y*3.));
    let wide=pond_noise(p+sway,2560).yz*(1.-smoothstep(.15,.5,pixel));
    let close=pond_noise(p-sway,7936).yz*(1.-smoothstep(.05,.16,pixel));
    return ruffled+runs*(.045*wide+(.03+.09*shallow)*close);
}
// Ripples that cross a brook: how many of each fill 1280 m along both axes.
const RIPPLES=array(vec2(4754.,1274.),vec2(1616.,6032.),vec2(-5290.,5674.),vec2(7472.,5838.),vec2(-1486.,12100.),vec2(-14150.,5150.));
// Each ripple is a lens, and where the light of several falls together there are bright
// folds on the bed of a shallow brook. By how much an area shrinks on its way down comes
// from how the ripples bend the water, as in Overclock.js,
// https://github.com/Cookiebubba/Overclock.js (MIT, Copyright (c) 2026 The engine
// contributors).
fn brook_net(p:vec2<f32>,wade:f32,speed:f32,pixel:f32,t:f32)->f32 {
    let seen=(1.-smoothstep(.015,.05,pixel))*smoothstep(.01,.05,wade)*(1.-smoothstep(.18,.62,wade))*(.45+.55*smoothstep(.05,.45,speed));
    if seen<=0. {return 0.;}
    // They come in groups, and none is quite straight.
    let swell=pond_noise(p-vec2(.06,.04)*t,2560);
    var bend=vec3(0.);
    for(var i=0;i<6;i++) {
        let along=RIPPLES[i]/1280.;
        let way=normalize(along);
        let phase=6.2831853*dot(p,along)+(4.+.7*f32(i))*(swell.x-.5)-(3.1+.6*f32(i))*t;
        bend+=sin(phase)*vec3(way*way,way.x*way.y);
    }
    bend*=(.30+.75*swell.x)*smoothstep(0.,.20,wade);
    let area=(1.-bend.x)*(1.-bend.y)-bend.z*bend.z;
    // The sun is not a point, and neither is a pixel.
    let blur=.16+6.*pixel;
    return seen*.58*(min(1./sqrt(area*area+blur*blur),5.)-1.2);
}
// Rings of raindrops of two sizes. The dark mirror shows even the flat ones.
fn pond_rain(p:vec2<f32>,rain:f32,pixel:f32,t:f32)->vec2<f32> {
    var slope=vec2(0.);
    if pixel<.16 {slope+=.30*sea_rain(p*3.2,t,rain).xy*(1.-smoothstep(.05,.16,pixel));}
    if pixel<.07 {slope+=.26*sea_rain(p*6.4+vec2(17.),t*1.37,rain).xy*(1.-smoothstep(.02,.07,pixel));}
    return slope;
}
// What a calm surface mirrors: the trees and banks behind it, looked up in the picture
// in even steps on the screen, or the sky where they do not reach.
fn pond_mirror(v:vec3<f32>,ray:vec3<f32>,sky:vec3<f32>)->vec3<f32> {
    let dir=(u.view*vec4(ray,0.)).xyz;
    // Stop short of the plane of the eye.
    let reach=min(90.,select(90.,(-.12-v.z)/dir.z,dir.z>0.));
    if reach<.05 {return sky;}
    let foot=water_screen(v); let end=v+dir*reach;
    let way=water_screen(end)-foot;
    // Where it leaves the picture.
    let off=max((vec2(0.)-foot)/way,(vec2(1.)-foot)/way);
    let last=min(1.,min(off.x,off.y));
    let near=1./-v.z; let far=1./-end.z;
    var before=0.;
    for(var i=1;i<=22;i++) {
        let now=last*f32(i)/22.;
        let deep=1./mix(near,far,now);
        let behind=deep-viewport_read_depth(foot+way*now);
        if behind>0. && behind<.25+1.05*(deep-1./mix(near,far,before)) {
            var a=before; var b=now;
            for(var j=0;j<4;j++) {
                let m=.5*(a+b);
                if 1./mix(near,far,m)>viewport_read_depth(foot+way*m) {b=m;} else {a=m;}
            }
            let at=foot+way*b;
            let edge=min(at,1.-at);
            let observed=viewport_read_color(at);
            return mix(sky,select(linear(observed),observed,cinematic()),smoothstep(0.,.07,min(edge.x,edge.y)));
        }
        before=now;
    }
    return sky;
}
