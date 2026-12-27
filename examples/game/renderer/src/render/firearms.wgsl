// The foreground has independent depth and optics on the world's device.
// GPU inputs use the lab's grip origin and millimetres (right, up, forward).
struct Frame {
    parts: array<mat4x4f, 10>,
    view: vec4f,     // aspect, focal length, seconds, sights
    light: vec4f,    // dominant direction in camera space, sky strength
    signal: vec4f,   // flash, heat, magnified view opacity, focus blur
    glass: vec4f,    // lens centre y, aperture, bore, slot
    coating: vec4f,  // finish, seed
    trim: vec4f,     // enamel, grenade type
    bench: vec4f,    // workbench projection shift and studio switch
}
@group(0) @binding(0) var<uniform> gun: Frame;
@group(0) @binding(1) var filtered: sampler;
@group(0) @binding(2) var image: texture_2d<f32>;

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
    clip.x += gun.bench.x * p.z;
    clip.y += gun.bench.z * p.z;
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

@fragment fn surface(s: Varying) -> @location(0) vec4f {
    var n = normalize(s.n);
    let v = normalize(-s.pos);
    let id = s.kind;
    let p = s.local;
    let pixel = max(.001,length(fwidth(p)));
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

@fragment fn foreground(@builtin(position) coord:vec4f) -> @location(0) vec4f {
    let size=vec2f(textureDimensions(image));
    let uv=coord.xy/size;
    var base=textureSampleLevel(image,filtered,uv,0.);
    if gun.signal.w>.001 && base.a>.01 {
        let defocus=gun.signal.w*smoothstep(.08,.46,length(uv-.5));
        let d=vec2f(defocus*2.5)/size;
        base=(base*2.+textureSampleLevel(image,filtered,uv+d,0.)+
            textureSampleLevel(image,filtered,uv-d,0.)+
            textureSampleLevel(image,filtered,uv+vec2f(d.x,-d.y),0.)+
            textureSampleLevel(image,filtered,uv+vec2f(-d.x,d.y),0.))/6.;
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
        return vec4f(base.rgb+surface*(1.-base.a),1.);
    }
    return base;
}
