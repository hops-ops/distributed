// The foreground has independent depth and optics on the world's device.
// GPU inputs use the lab's grip origin and millimetres (right, up, forward).
struct Frame {
    parts: array<mat4x4f, 22>,
    view: vec4f,     // aspect, focal length, seconds, sights
    light: vec4f,    // dominant direction in camera space, sky strength
    signal: vec4f,   // flash, heat, magnified view opacity, focus blur
    glass: vec4f,    // lens centre y, aperture, bore, slot
    coating: vec4f,  // finish, seed
    trim: vec4f,     // enamel, grenade type
    bench: vec4f,    // workbench projection shift and studio switch
    inspection: vec4f, // pan (clip coordinates) and magnification
    focus: vec4f, // actual sight depth (mm), soft and sharp fractions, world radius
}
@group(0) @binding(0) var<uniform> gun: Frame;
@group(0) @binding(1) var filtered: sampler;
@group(0) @binding(2) var image: texture_2d<f32>;
@group(0) @binding(3) var depth: texture_depth_multisampled_2d;
@group(0) @binding(4) var world: texture_2d<f32>;

struct Varying {
    @builtin(position) clip: vec4f,
    @location(0) local: vec3f,
    @location(1) pos: vec3f,
    @location(2) n: vec3f,
    @location(3) detail: vec2f,
    @location(4) @interpolate(flat) kind: u32,
    @location(5) @interpolate(flat) part: u32,
}

@vertex fn kit(@location(0) position: vec4f, @location(1) normal: vec4f,
               @location(2) detail: vec2f) -> Varying {
    let part = u32(position.w);
    let transform = gun.parts[part];
    let p = transform * vec4f(position.xyz,1.);
    let n = transform * vec4f(normal.xyz,0.);
    // z = 8 mm at the near plane. No foreground vertex writes world depth.
    var clip = vec4f(p.xy * gun.view.y / vec2f(gun.view.x,1.), p.z-8., p.z);
    clip.x = clip.x*gun.inspection.z + (gun.bench.x+gun.inspection.x)*p.z;
    clip.y = clip.y*gun.inspection.z + (gun.bench.z+gun.inspection.y)*p.z;
    return Varying(clip,position.xyz,p.xyz,n.xyz,detail,u32(normal.w),part);
}

fn random(v: vec3f) -> f32 {
    let q = fract(v*vec3f(.1031,.1030,.0973));
    let r = q + dot(q,q.yzx + 33.33);
    return fract((r.x+r.y)*r.z);
}

fn grain(p: vec3f) -> f32 {
    let k = floor(p);
    let d = smoothstep(vec3f(0.),vec3f(1.),fract(p));
    let a = mix(random(k),random(k+vec3f(1,0,0)),d.x);
    let b = mix(random(k+vec3f(0,1,0)),random(k+vec3f(1,1,0)),d.x);
    let c = mix(random(k+vec3f(0,0,1)),random(k+vec3f(1,0,1)),d.x);
    let e = mix(random(k+vec3f(0,1,1)),random(k+vec3f(1)),d.x);
    return mix(mix(a,b,d.y),mix(c,e,d.y),d.z);
}

// Cook–Torrance with a finite key and broad fill. The second, long
// reflection running along the barrel reads as sky on brushed surfaces.
fn glint(n: vec3f, v: vec3f, l: vec3f, f0: vec3f, rough: f32) -> vec3f {
    let h = normalize(l+v);
    let nl = max(dot(n,l),0.);
    let nv = max(dot(n,v),0.001);
    let nh = max(dot(n,h),0.);
    let a = rough*rough;
    let a2 = a*a;
    let t = nh*nh*(a2-1.)+1.;
    let d = a2 / max(3.14159*t*t,0.0001);
    let k = (rough+1.)*(rough+1.)*.125;
    let g = nl/max(mix(nl,1.,k)*mix(nv,1.,k),.001);
    let f = mix(f0,vec3f(1.),pow(max(0.,1.-dot(h,v)),5.));
    return d*g*f*.25;
}

fn optic(s: Varying, n: vec3f, v: vec3f) -> vec3f {
    let uv = (s.local.xy-vec2f(0.,gun.glass.x))/gun.glass.y;
    let r = length(uv);
    let glass = vec3f(.004,.018,.028) + vec3f(.14,.24,.32) *
        (pow(max(0.,1.-abs(dot(n,v))),1.55)+.34*smoothstep(.46,.59,uv.x+uv.y*.63));
    let scope = textureSampleLevel(image,filtered,vec2f(.5)+vec2f(.5,-.5)*uv,0.).rgb;
    let rim = 1.-smoothstep(.84,1.,r);
    let cross = min(abs(uv.x),abs(uv.y));
    let width = mix(.003,.013,smoothstep(.37,.42,r));
    let ink = (1.-smoothstep(width,width+.004,cross))*smoothstep(.032,.05,r);
    let ticks = (1.-smoothstep(.002,.009,abs(fract(uv.y*10.+.5)-.5)*.1)) *
        (1.-smoothstep(.024,.036,abs(uv.x)))*step(.05,r)*step(r,.78);
    let etched = mix(scope,vec3f(.003),max(ink,ticks));
    let dotLight = vec3f(1.,.042,.002)*(1.-smoothstep(.009,.016,r));
    return mix(glass,(etched+dotLight)*rim,gun.signal.z);
}

// A cut stencil of seven strokes. The two banks of five digits reproduce
// the entire build seed, even for values that a single float would round.
fn stamp(uv: vec2f, filterSize: f32) -> vec4f {
    let digits = array<u32,10>(63,6,91,79,102,109,125,7,127,111);
    let i = min(9u,u32(uv.x*.5));
    let p = (uv-vec2f(f32(i)*2.+.5,.5))*vec2f(3.,5.);
    let bits = digits[i];
    let middle = abs(p.y)<1.;
    let h = select(select(3u,0u,p.y>0.),6u,middle);
    let v = select(select(4u,5u,p.y>0.),select(2u,1u,p.y>0.),p.x>0.);
    let a = length(vec2f(max(0.,abs(p.x)-.77),abs(p.y)-select(2.,0.,middle)));
    let b = length(vec2f(abs(p.x)-1.,max(0.,abs(abs(p.y)-1.)-.73)));
    let d = min(select(9.,a,(bits & (1u<<h))!=0u),select(9.,b,(bits & (1u<<v))!=0u));
    let aa = clamp(filterSize*.45,.05,.74);
    let ink = (1.-smoothstep(.21-aa,.21+aa,d))*(1.-smoothstep(1.7,4.,filterSize));
    return vec4f(.97,.89,.71,ink*.9);
}

@fragment fn surface(s: Varying) -> @location(0) vec4f {
    var n = normalize(s.n);
    let v = normalize(-s.pos);
    let id = s.kind;
    let p = s.local;
    let pixel = max(.001,length(fwidth(p)));
    let inkPixel = length(fwidth(s.detail)*vec2f(3.,5.));
    if id==20u { return stamp(s.detail, inkPixel); }
    if id==14u { return vec4f(optic(s,n,v),1.); }
    if id==11u {
        // Anti-reflection film. A tiny reflection across the corner of the
        // glass leaves the target and the collimated dot unobstructed.
        let streak = smoothstep(.8,1.,sin((p.x+p.y)*.17));
        return vec4f(.08,.49,.56,.065+.09*streak);
    }
    if id==17u {
        let flicker = random(floor(p*.16+gun.view.z*123.));
        let c = select(vec3f(1.,.47+.49*flicker,.08+.45*flicker),vec3f(.15,.91,1.),gun.glass.w==8.);
        return vec4f(c,gun.signal.x*(.49+.51*flicker));
    }
    let seed = gun.coating.a;
    let mottling = grain(p*.071+seed);
    let brush = grain(p*vec3f(.93,1.3,.048)+seed);
    let grit = random(floor(p*3.6));
    let fine = mix(brush,grit,.42)-.5;
    var albedo = vec3f(.22,.238,.255);
    var rough=.39;
    var metal=.78;
    var glow=vec3f(0.);
    var opacity=1.;
    switch id {
        case 1u: {albedo=vec3f(.285,.302,.315); rough=.285; metal=.91;}
        case 2u: {albedo=vec3f(.092,.099,.096); rough=.76; metal=.0;}
        case 3u: {
            // Spray through a cut stencil. Sample in grip coordinates
            // so the pattern wraps curved panels without any UV seams.
            let panel = vec3f(p.x, p.y, p.z+.52*p.y);
            let cell = floor(panel*.23)/.23;
            let snapped = mix(panel,cell,step(.5,fract(seed/12.)));
            let bands = grain((snapped+seed)*vec3f(.047,.038,.016));
            let spray = bands*.82+.18*mottling;
            let blur = min(.12,.006+pixel*.009);
            let dark = 1.-smoothstep(.41-blur,.41+blur,spray);
            let pale = smoothstep(.61-blur,.61+blur,spray);
            albedo=gun.coating.rgb*(.98-.36*dark+.19*pale+.05*brush);
            albedo+=pale*vec3f(.045,.049,.041);
            rough=.48; metal=.28;
            if s.part==9u {
                albedo=select(vec3f(.24,.31,.19),vec3f(.78,.21,.09),gun.trim.w==1.);
                if gun.trim.w==2. {albedo=vec3f(.48,.56,.6);}
            }
        }
        case 4u,16u: {albedo=vec3f(.79,.56,.26); metal=.86; rough=.29;}
        case 5u: {albedo=vec3f(.046,.058,.063); metal=.22; rough=.65;}
        case 6u: {albedo=vec3f(.65,.69,.7); metal=.92; rough=.23;}
        case 7u: {albedo=gun.trim.rgb; metal=.34; rough=.33;}
        case 8u: {
            // Long growth rings with a finer, distance-filtered grain.
            let field=grain(p*vec3f(.031,.05,.011)+seed);
            let rings=length(p.xy*vec2f(1.,.69)+vec2f(31.,54.)+sin(p.z*.023)*1.77);
            let vein=sin(rings*.93+field*6.+brush*.84);
            let grainLine=sin(rings*4.2+4.*mottling)*(1.-smoothstep(.5,1.74,pixel));
            let shade=.38+.13*vein+.12*grainLine+.22*field+.18*fine;
            albedo=mix(vec3f(.245,.091,.039),vec3f(.58,.324,.166),shade);
            albedo*=vec3f(.9,.87,.84)+.38*gun.coating.rgb;
            rough=.34+.14*field; metal=.02;
        }
        case 9u,10u: {
            let textile = id==9u;
            let weave = sin((p.x+p.z)*5.)*sin(p.y*5.-p.x*2.);
            let creases=grain(p*vec3f(.64,.24,.48)+seed);
            let fiber = weave*(1.-smoothstep(.42,1.6,pixel));
            albedo=select(vec3f(.187,.146,.118),gun.coating.rgb*.63,textile)
                * (.72+.2*fiber+.19*fine+.22*mottling+.35*creases);
            rough=select(.56,.88,textile);
            metal=0.;
        }
        case 12u: {glow=vec3f(.16,1.,.69);}
        case 13u: {glow=vec3f(1.,.04,.01);}
        case 15u: {
            glow=mix(vec3f(.02,.76,1.),vec3f(1.,.12,.016),gun.signal.y)*(.86+.14*sin(13.*gun.view.z+p.z*.1));
            if p.z < -80. && p.y>14.+38.*gun.signal.y {glow*=.115;}
        }
        case 18u: {albedo=vec3f(.69,.08,.06); metal=.08; rough=.58;}
        case 19u: {
            let d=abs(fract(vec2f(p.y+p.z,p.y-p.z)*.31)-.5);
            let teeth=(max(d.x,d.y)-.33)*(1.-smoothstep(.58,2.,pixel));
            albedo=vec3f(.152,.156,.15)*(.95+teeth*2.+.23*fine);
            rough=.8-.46*teeth; metal=.05;
        }
        default: {}
    }
    let wear = smoothstep(.57,.83,s.detail.x*.61+brush*.18+mottling*.28)
        *select(0.,1.,metal>.15);
    albedo = mix(albedo,vec3f(.66,.67,.635),.56*wear);
    rough = clamp(rough+.115*fine-.085*wear,.19,.96);
    albedo *= .91+.13*s.detail.y+.084*fine+.086*mottling;
    let color = albedo*albedo;
    let l = normalize(gun.light.xyz);
    let sky = clamp(gun.light.w,.2,1.6);
    let rim = pow(max(0.,1.-abs(dot(n,v))),3.);
    let r = reflect(-v,n);
    let f0 = mix(vec3f(.038),color,metal);
    let hemi=mix(vec3f(.23,.17,.136),vec3f(.67,.81,1.),n.y*.5+.5);
    let key=max(dot(n,l),0.)*vec3f(1.,.894,.71);
    let band = (r.x+.45)*3.8;
    let strip = exp(-band*band)*smoothstep(-.4,.9,r.y);
    let reflection = vec3f(.71,.84,1.)*(.08+.45*smoothstep(.12,.78,r.y)+strip*1.12);
    let fill = glint(n,v,normalize(vec3f(-.68,.52,-.41)),f0,max(.36,rough));
    let highlights=glint(n,v,l,f0,rough)*vec3f(1.,.89,.72)+fill*vec3f(.44,.65,1.);
    let flash=gun.signal.x*select(vec3f(1.,.39,.07),vec3f(.05,.64,1.),gun.glass.w==8.);
    let direct = color*(hemi+1.4*key)*(1.-.6*metal);
    let bounced = reflection*(f0+rim*.18)*(1.-rough*.68);
    let lit = (direct+bounced+highlights)*sky + flash*(.09+color*1.6);
    return vec4f(sqrt(max(lit/(.88+lit),vec3f(0.)))+glow,opacity);
}

@vertex fn cover(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32((i<<1u)&2u),f32(i&2u))*2.-1.,0.,1.);
}

// Reconstruct camera-space millimetres from the weapon's own depth.
fn mm(q: vec2i) -> f32 {
    let limit = vec2i(textureDimensions(depth))-vec2i(1);
    let sample = clamp(q,vec2i(0),limit);
    return 8./max(1.e-5,1.-textureLoad(depth,sample,0));
}

// Opposite horizon samples cancel on a plane. Only a closer surface
// within a few millimetres of the contact can shade a joint. This keeps
// a distant glove or the sky outside an optic from darkening the rim.
fn horizon(q: vec2i, z: f32, radius: f32) -> f32 {
    let d = z-mm(q);
    let fall = 1.-smoothstep(2.*radius,5.*radius,abs(d));
    return fall*d*inverseSqrt(d*d+radius*radius);
}

fn contact(q: vec2i, screenHeight: f32) -> f32 {
    let z = mm(q);
    let pixel = (2.*z)/(gun.view.y*screenHeight*gun.inspection.z);
    let span = clamp(9./pixel,2.,15.);
    let offsets = array<vec2f,4>(vec2f(.45,0.),vec2f(0.,.45),vec2f(.7,.7),vec2f(-.7,.7));
    var shade = 0.;
    for (var i = 0; i < 4; i++) {
        let off = vec2i(round(span*offsets[i]));
        let r = max(.1,pixel*length(vec2f(off)));
        let arc = horizon(q+off,z,r)+horizon(q-off,z,r);
        shade += max(0.,arc-.06);
    }
    return 1.-min(.42,.095*shade);
}

// One centre sample and two rotated, four-point rings. The foreground
// is premultiplied so taps over empty space do not add a dark fringe.
fn soften(tex: texture_2d<f32>, uv: vec2f, centre: vec4f, d: vec2f) -> vec4f {
    let x = vec2f(d.x,0.);
    let y = vec2f(0.,d.y);
    let q = vec2f(d.x,-d.y)*.46;
    let z = d*.46;
    return (centre*2. + textureSampleLevel(tex,filtered,uv+x,0.) +
        textureSampleLevel(tex,filtered,uv-x,0.) + textureSampleLevel(tex,filtered,uv+y,0.) +
        textureSampleLevel(tex,filtered,uv-y,0.) + textureSampleLevel(tex,filtered,uv+q,0.) +
        textureSampleLevel(tex,filtered,uv-q,0.) + textureSampleLevel(tex,filtered,uv+z,0.) +
        textureSampleLevel(tex,filtered,uv-z,0.))*.1;
}

@fragment fn foreground(@builtin(position) coord:vec4f) -> @location(0) vec4f {
    let size=vec2f(textureDimensions(image));
    let uv=coord.xy/size;
    var base=textureSampleLevel(image,filtered,uv,0.);
    if gun.signal.w>0. && base.a>.01 {
        let ratio = mm(vec2i(coord.xy))/gun.focus.x;
        let near = 1.-smoothstep(gun.focus.y,gun.focus.z,ratio);
        let radius = gun.signal.w*size.y*near;
        if radius >= .5 {
            base = soften(image,uv,base,vec2f(radius)/size);
        }
    }
    if base.a > .98 {
        base = vec4f(base.rgb*contact(vec2i(coord.xy),size.y),base.a);
    }
    if gun.bench.y > .5 {
        // A lit work surface with faint engraved squares at constant scale.
        let p=(uv-vec2f(.5+.5*gun.bench.x,.5-.5*gun.bench.z))*size/size.y;
        let spot=exp(-2.85*dot(p,p));
        let tick=abs(fract((coord.xy-.5*size)/36.+.5)-.5);
        let line=1.-smoothstep(.002,.026,min(tick.x,tick.y));
        let paper=vec3f(.042,.081,.107) + vec3f(.187,.238,.22)*spot;
        let pad = (p/max(.01,gun.bench.w)-vec2f(.03,.165))*vec2f(5.7,41.);
        let surface=paper*(1.-.43*exp(-dot(pad,pad)))+line*.022+(random(vec3f(floor(coord.xy),0.))-.5)*.015;
        // Keep a zoomed model inside the inspection area, even past the
        // margins of the floating panel. In portrait the panel is below it.
        if uv.x < gun.bench.x || uv.y > 1.-gun.bench.z {
            return vec4f(surface,1.);
        }
        return vec4f(base.rgb+surface*(1.-base.a),1.);
    }
    let radius = gun.focus.w*size.y;
    if radius >= .5 && base.a < 1. {
        let far = soften(world,uv,textureSampleLevel(world,filtered,uv,0.),vec2f(radius)/size);
        return vec4f(base.rgb+far.rgb*(1.-base.a),1.);
    }
    return base;
}
