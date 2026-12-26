// Fathom. All material detail and air are evaluated in room metres.
// The first eight floats describe the sun map in training/light.rs.
@group(1) @binding(0) var<storage,read> shafts:array<f32>;
fn deform(p:vec3f,n:vec3f,uv:vec2f)->vec3f {return p;}

fn port_hash(v:vec2f)->f32{
    let q=fract(v.xyx*vec3f(.1031,.1030,.0973));
    let r=q+dot(q,q.yzx+33.33);
    return fract((r.x+r.y)*r.z);
}
fn port_noise(v:vec2f)->f32{
    let k=floor(v);
    let d=smoothstep(vec2f(0.),vec2f(1.),fract(v));
    let a=mix(port_hash(k),port_hash(k+vec2f(1.,0.)),d.x);
    let b=mix(port_hash(k+vec2f(0.,1.)),port_hash(k+1.),d.x);
    return mix(a,b,d.y);
}
fn port_sky(ray:vec3f,sun:vec3f)->vec3f{
    let horizon=vec3f(.95,.863,.702);
    var sky=mix(horizon,vec3f(.18,.474,.685),smoothstep(-.07,.63,ray.y));
    let p=5.8*ray.xz/(max(.01,ray.y)+.25);
    let clouds=port_noise(p*.61)*.49+port_noise(p*1.4+.721)*.27+port_noise(p*3.37)*.16+port_noise(p*8.4)*.08;
    let w=smoothstep(.46,.71,clouds)*smoothstep(.01,.29,ray.y);
    let glow=max(0.,dot(ray,sun));
    sky=mix(sky,vec3f(1.,.978,.91),w*.72);
    return sky+vec3f(1.,.82,.56)*(.22*pow(glow,8.)+.31*pow(glow,65.)+smoothstep(.9994,.9997,glow));
}

fn sun_sample(ij:vec2i,z:f32,width:i32)->f32 {
    let h=shafts[8+ij.y*width+ij.x];
    return smoothstep(z+.021,z+.085,h);
}
fn direct_sun(p:vec3f,n:vec3f)->f32{
    let origin=vec2f(shafts[0],shafts[1]);
    let slope=vec2f(shafts[4],shafts[5]);
    let size=vec2f(shafts[6],shafts[7]);
    let surface_p=p+n*.046;
    let h=surface_p.y-shafts[3];
    let cell=(surface_p.xz+h*slope-origin)*shafts[2]-.5;
    if any(cell<vec2f(0.))||any(cell>=size-1.){return 1.;}
    let w=i32(size.x);
    let k=vec2i(floor(cell));
    let f=fract(cell);
    let a=mix(sun_sample(k,h,w),sun_sample(k+vec2i(1,0),h,w),f.x);
    let b=mix(sun_sample(k+vec2i(0,1),h,w),sun_sample(k+vec2i(1,1),h,w),f.x);
    return 1.-.9*mix(a,b,f.y);
}

fn shade(s:VertexOut,base:vec4f)->vec4f{
    let local=vec3f(1.,1.,-1.);
    let p=s.position*local;
    let eye=(u.camera.xyz-s.position)*local;
    let to_eye=normalize(eye);
    let sun=normalize(vec3f(-shafts[4],1.,-shafts[5]));
    let pixel=length(fwidth(p));
    if length(p)>160. {return vec4f(port_sky(-to_eye,sun),1.);}
    let n=normalize(s.local_normal);
    let projected=p.xz*abs(n.y)+p.xy*abs(n.z)+p.zy*abs(n.x);
    let grain=port_noise(projected*70.)-.5;
    let mottle=port_noise(projected*2.2+grain*.067);
    let salt=port_noise(projected*14.1);
    let dust=port_noise(projected*.62+vec2f(mottle,.0));
    let factor=1.+(dust-.5)*.125+(mottle-.5)*.15+(salt-.5)*.13+grain*.19*(1.-smoothstep(.01,.11,pixel));
    let sunlit=direct_sun(p,n);
    let sky=vec3f(.50,.62,.77)*(.65+.35*n.y)+vec3f(.19,.145,.09)*(1.-n.y);
    let contact=mix(.72,1.,smoothstep(shafts[3],shafts[3]+.44,p.y)+max(0.,n.y)*.84);
    let light=sky*min(contact,1.)+vec3f(1.04,.87,.62)*sunlit*max(0.,dot(sun,n));
    let bare=base.rgb;
    let edge=pow(1.-clamp(dot(n,to_eye),0.,1.),3.);
    let white=vec3f(1.,.81,.63)*sunlit*pow(max(0.,dot(reflect(-sun,n),to_eye)),40.);
    var c=bare*light*factor+.074*white+(.008+.054*edge)*sky;
    // Orange and cyan safety markings retain contrast in the shade.
    let safety=select(0.,1.,bare.r>.71 || bare.b>.68);
    c+=safety*bare*.32;
    let d=length(eye);
    let air=select(.009,.0029,shafts[7]>1000.);
    let veil=1.-exp(-air*max(0.,d-9.));
    let pastel=mix(vec3f(.70,.80,.84),vec3f(.99,.86,.71),pow(max(0.,dot(-to_eye,sun)),4.));
    let display=sqrt(c/(c+vec3f(.81)));
    return vec4f(mix(display,pastel,veil),1.);
}
