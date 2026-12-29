// Snow that lies: wind has drawn it out in drifts, it is of clods and grains, crystals in it
// mirror the sun into the eye, and light goes some way through it. After the snow of
// wobble-fx, https://github.com/dxu/wobble-fx (MIT, Copyright (c) 2026 dxu).
struct Powder {
    much:f32,       // of the surface is under it
    tilt:vec3<f32>, // of the view-space normal
    spark:vec3<f32>, // how many times the light of the sun its crystals throw into the eye
}
var<private> powder:Powder;
// How much of it the wind drives past here (`spindrift`).
var<private> blown:f32=0.;

// Long ramps against the wind and short steep sides behind them, in metres.
fn drifted(p:vec3<f32>)->f32{
    let along=vec3(2.*p.x+p.z,p.y,3.*(2.*p.z-p.x));
    let high=stone_noise(along,5.);
    return .17*stone_noise(along-vec3(3.*high,0.,0.),5.)+.035*stone_noise(along.zyx,8.);
}
// A crystal for each few pixels, near and far. It keeps its place, and has five faces that
// look anywhere above the snow: one that mirrors the sun into the eye flashes.
fn crystals(p:vec3<f32>,up:vec3<f32>,dx:vec3<f32>,dy:vec3<f32>)->vec3<f32>{
    let sun=climate.sun.xyz;
    let det=dx.x*dy.z-dx.z*dy.x;
    if climate.solar.w<=.01 || sun.y<=0. || abs(det)<1.e-12 {return vec3(0.);}
    let level=ceil(log2(3.2*sqrt(abs(det))/.0012));
    let size=.0012*exp2(level);
    let cell=floor(p.xz/size);
    let own=stone_cell(vec3(cell.x,level,cell.y),40./size);
    let off=p.xz-(cell+.3+.4*own.xy)*size;
    let pixels=vec2(off.x*dy.z-off.y*dy.x,off.y*dx.x-off.x*dx.z)/det;
    let near=dot(pixels,pixels);
    if near>4. {return vec3(0.);}
    let aim=normalize(sun+normalize(u.camera.xyz-p));
    var lined=0.;
    for(var k=0;k<5;k++){
        let r=stone_cell(vec3(cell.x,level+7.*f32(k)+3.,cell.y),40./size);
        let high=2.*r.y-1.;
        let side=sqrt(1.-high*high)*vec2(cos(6.28319*r.x),sin(6.28319*r.x));
        lined=max(lined,dot(normalize(1.35*up+vec3(side.x,high,side.y)),aim));
    }
    let flash=smoothstep(.985,1.,lined);
    // A few blaze, and most barely show. Some split the light into its colours.
    let rare=pow(own.z,9.);
    let blaze=.05+.14*own.z+1.3*rare+5.*rare*rare;
    let hue=clamp(1.5-abs(4.*fract(own.x*7.+40.*(1.-lined))-vec3(1.,2.,3.)),vec3(0.),vec3(1.));
    return 9.*flash*blaze*exp(-near*mix(3.2,.8,rare))*mix(vec3(1.),2.1*hue,.62*step(own.y,.28));
}
// How much loose snow a stiff wind drives past a place on the ground, 0 to 1: long ribbons
// that wander from side to side, in gusts. After the snow of wobble-fx too.
fn spindrift(p:vec2<f32>,pixel:f32)->f32{
    let speed=length(climate.wind.xy);
    let much=smoothstep(1.2,3.2,speed);
    if much<=0. || pixel>.6 {return 0.;}
    let way=climate.wind.xy/speed;
    // The drift of the air is counted against the wind, and is slower down here.
    let from_=p+.45*climate.wind.zw;
    let q=vec2(dot(from_,way),from_.y*way.x-from_.x*way.y);
    let gust=smoothstep(.35,.7,stone_noise(vec3(q.x,q.y,3.),5.));
    if gust<=0. {return 0.;}
    let bend=1.1*stone_noise(vec3(q.x*.7,q.y*.5,7.),12.)+.5*stone_noise(vec3(q.x*.8,q.y*.6,11.),34.);
    let lanes=mix(.5,stone_noise(vec3(q.x*.10,q.y+bend,19.),52.),1.-smoothstep(.15,.6,pixel))
        +.5*mix(.5,stone_noise(vec3(q.x*.13,q.y+bend,23.),150.),1.-smoothstep(.05,.2,pixel))-.25;
    // Each is of many strands.
    let strands=mix(.5,stone_noise(vec3(q.x*.05,q.y+bend,29.),640.),1.-smoothstep(.01,.05,pixel));
    return much*gust*smoothstep(.40,.95,lanes+.35*(strands-.5));
}
// Its colour at a place. `much` of it lies there.
fn snow_at(s:VertexOut,much:f32)->vec3<f32>{
    let p=s.position;
    let dx=dpdx(p); let dy=dpdy(p);
    let pixel=max(length(dx),length(dy));
    var relief=0.; var clod=.5; var grain=.5;
    if much>0. {
        let rough=.35+.65*smoothstep(.35,.7,stone_noise(p,34.));
        clod=mix(.5,stone_noise(p,520.),1.-smoothstep(.02,.07,pixel));
        grain=mix(.5,stone_noise(p+vec3(0.,7.,0.),4200.),1.-smoothstep(.003,.009,pixel));
        let fine=stone_noise(p,13000.)*(1.-smoothstep(.0008,.0026,pixel));
        // What flies hides what lies.
        relief=drifted(p)+rough*(1.-.8*blown)*(.012*clod+.0016*grain+.0006*fine);
    }
    let n=normalize(s.normal);
    let face=stone_face(n,s.view_position,relief,1.);
    powder=Powder(much,face-n,vec3(0.));
    if much>.3 {powder.spark=crystals(p,normalize((transpose(u.view)*vec4(n,0.)).xyz),dx,dy);}
    // Less of the sky gets down between the clods.
    return SNOW*mix(.90+.12*(clod-.5)+.16*(grain-.5),1.08,blown);
}
fn snowed(s:VertexOut,input:LitSurface)->LitSurface{
    var result=input;
    if powder.much<=0. {return result;}
    let sun=(u.view*vec4(climate.sun.xyz,0.)).xyz;
    // What goes in on the bright side of a clod comes out on the other.
    result.normal=normalize(result.normal+powder.much*(powder.tilt+.22*sun));
    result.roughness=mix(result.roughness,.9,powder.much);
    // It throws light onward rather than back.
    let toward=max(dot(normalize(s.view_position),sun),0.);
    dazzle*=mix(vec3(1.),.92+(.9+1.2*blown)*pow(toward,4.)+powder.spark*(1.-blown),powder.much);
    return result;
}
