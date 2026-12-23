// The native AllWeatherJS tornado volume model (MIT). Its condensation
// radius matches weather::vortex::column. March only the projected bound.
@group(0) @binding(0) var<uniform> vortex:VortexFrame;
@group(0) @binding(1) var<storage,read_write> volume_pixels:array<vec2<u32>>;
@group(1) @binding(0) var grain_map:texture_2d<f32>;
@group(1) @binding(1) var grain_sampler:sampler;

fn layer(p:vec2<f32>,i:f32)->vec2<f32>{
    let k=i-floor(i/48.)*48.;
    let tile=vec2(k-8.*floor(k/8.),floor(k/8.));
    return textureSampleLevel(grain_map,grain_sampler,(tile*50.+p+1.)/vec2(400.,300.),0.).rg;
}
fn grain(pos:vec3<f32>)->vec2<f32>{
    let p=fract(pos)*48.;
    let z=p.z-.5;
    return mix(layer(p.xy,floor(z)),layer(p.xy,floor(z)+1.),fract(z));
}
fn column(h:f32)->vec4<f32>{
    let span=max(1.,vortex.bounds.x-vortex.foot.y);
    let s=clamp(h/span,0.,1.4);
    let bow=s*(.35+.65*s);
    let swing=vortex.bend.z*s*(1.35-.5*s);
    let center=vortex.foot.xz+vortex.bend.xy*bow+swing*vec2(
        sin(3.1*s+vortex.motion.x),
        sin(2.6*s+vortex.motion.y));
    let radius=vortex.form.y*(1.+1.1*s);
    let wind=vortex.form.x*(1.-.22*s);
    let angle=9.81*max(0.,span-h)/vortex.form.z/max(.000001,wind*wind);
    var q=0.;
    if angle<1.5707 {q=inverseSqrt(max(.00001,tan(angle)));}
    return vec4(center,radius,radius*q*inverseSqrt(1.+q*q/(2.3*2.3)));
}
fn turn(rel:vec2<f32>,h:f32,rate:f32,age:f32,seed:f32,scale:f32)->vec2<f32>{
    let a=rate*age+h*.75/vortex.form.y;
    let p=vec3(rel.x*cos(a)-rel.y*sin(a),h*.31-age*3.,rel.x*sin(a)+rel.y*cos(a))*scale+seed*vec3(.37,.71,.13);
    return grain(p)*.68+grain(p*3.1+.37)*.32;
}
fn swirl(rel:vec2<f32>,h:f32,rate:f32,scale:f32)->vec2<f32>{
    let f=vortex.foot.w;
    let g=fract(f+.5);
    let w=1.-abs(2.*f-1.);
    let a=turn(rel,h,rate,(f-.5)*4.6,vortex.motion.z,scale);
    let b=turn(rel,h,rate,(g-.5)*4.6,vortex.motion.w,scale);
    return (mix(b,a,w)-.5)*inverseSqrt(w*w+(1.-w)*(1.-w))+.5;
}
fn contact_texel(p:vec2<u32>)->vec2<f32>{
    let i=p.y*5u+p.x;
    let packed=vortex.ground[i/2u];
    return select(packed.xy,packed.zw,i%2u==1u);
}
fn ground_at(p:vec2<f32>)->vec2<f32>{
    let uv=clamp((p-vortex.foot.xz)/max(1.,vortex.contact.x)+2.,vec2(0.),vec2(4.));
    let i=min(vec2<u32>(floor(uv)),vec2(3u));
    let f=uv-vec2<f32>(i);
    return mix(mix(contact_texel(i),contact_texel(i+vec2(1u,0u)),f.x),
               mix(contact_texel(i+vec2(0u,1u)),contact_texel(i+vec2(1u,1u)),f.x),f.y);
}
fn chord(rel:vec2<f32>,toward:vec2<f32>,radius:f32)->f32{
    let b=dot(rel,toward);
    let d=radius*radius-dot(rel,rel)+b*b;
    if d<=0. {return 0.;}
    let edge=sqrt(d);
    return min(2.*edge,max(0.,edge-b));
}
struct VolumeHit { color:vec4<f32>, depth:f32 };
fn march(ray:vec3<f32>,offset:f32)->VolumeHit{
    let eye=vortex.eye.xyz;
    let R=vortex.form.y;
    let span=vortex.bounds.x-vortex.foot.y;
    var start=.12;
    var stop=1200.;
    if abs(ray.y)>.00001 {
        let a=(vortex.foot.y+vortex.contact.y-eye.y)/ray.y;
        let b=(vortex.foot.y+span*1.18-eye.y)/ray.y;
        start=max(start,min(a,b)); stop=min(stop,max(a,b));
    } else if eye.y<vortex.foot.y+vortex.contact.y || eye.y>vortex.foot.y+span*1.18 {return VolumeHit(vec4(0.),0.);}
    let side=eye.xz-vortex.foot.xz;
    let aa=dot(ray.xz,ray.xz);
    let bb=dot(side,ray.xz);
    let cc=dot(side,side)-vortex.bounds.y*vortex.bounds.y;
    let disc=bb*bb-aa*cc;
    if aa>.000001 {
        if disc<=0. {return VolumeHit(vec4(0.),0.);}
        start=max(start,(-bb-sqrt(disc))/aa);stop=min(stop,(-bb+sqrt(disc))/aa);
    } else if cc>0. {return VolumeHit(vec4(0.),0.);}
    if stop<=start {return VolumeHit(vec4(0.),0.);}
    let fine=max(R*.14,(stop-start)/82.);
    var t=start+fine*offset;
    var clear=1.; var light=vec3(0.); var reach=0.;
    let sun=normalize(vec3(vortex.sun.x,max(.13,vortex.sun.y),vortex.sun.z));
    let sun_flat=normalize(sun.xz+vec2(.00001,0.));
    let sun_slant=1./max(.25,length(sun.xz));
    let ambient=mix(vec3(.42,.49,.57),vec3(.13,.18,.25),vortex.light.y)*(.52+.48*vortex.light.x);
    let warm=mix(vec3(.92,.94,.95),vec3(1.,.72,.47),vortex.light.z);
    let dust_colour=mix(vec3(.54,.38,.23),vec3(.32,.28,.24),vortex.light.w);
    let home=column(max(0.,eye.y-vortex.foot.y));
    let within=1.-smoothstep(.55,.95,length(eye.xz-home.xy)/max(1.,home.w));
    for(var i=0;i<84;i++) {
        if t>=stop || clear<.018 {break;}
        let point=eye+ray*t;
        let h=max(0.,point.y-vortex.foot.y);
        let axis=column(h);
        let rel=point.xz-axis.xy;
        let r=length(rel);
        let s=h/span;
        let soft=R*(.16+.5*smoothstep(.45,1.,s));
        let dust_top=R*(1.5+1.1*vortex.form.w);
        var contact=vec2(0.,vortex.contact.w);
        if h<dust_top*1.7+vortex.contact.z {contact=ground_at(point.xz);}
        let above=point.y-vortex.foot.y-contact.x;
        let dust_h=max(0.,above);
        let ground_mask=smoothstep(-.12,.07,above);
        let dust_ring=R*(1.05+.62*dust_h/R);
        let skirt=R*(1.6+3.4*exp(-dust_h/(R*.3)));
        let outer_dust=select(0.,max(dust_ring*1.75,skirt),dust_h<dust_top*1.7 && vortex.form.w>.001);
        let lid=R*6.5*smoothstep(.62,.9,s);
        let gap=r-max(max(axis.w+soft,lid),outer_dust);
        var stride=max(fine,gap*.55);
        if gap<0. {
            let q=max(.2,r/axis.z);
            let rate=vortex.form.x/axis.z*1.4142*(1.-.22*min(1.,s))*inverseSqrt(1.+q*q*q*q);
            let n=swirl(rel,h,rate,.0105*pow(38./R,.8));
            let ragged=n.x*.62+n.y*.38;
            let body=smoothstep(0.,soft,axis.w-r+soft*(1.9*ragged-.75))*step(.01,axis.w);
            let wide=grain(vec3(rel.x,h*1.4,rel.y)*(.0036*pow(38./R,.8))+vec3(vortex.bend.w,0.,.4));
            let outer=r/(R*6.5);
            let hang=smoothstep(.68+.24*outer,.98,s+.5*(wide.y-.5)+.2*(ragged-.5));
            let wall=hang*(1.-smoothstep(.2,.95,outer+.7*(wide.x-.5)))*smoothstep(.3,.62,wide.x*.6+ragged*.4+.1);
            let cloud=max(body*(1.-smoothstep(.94,1.12,s+.3*(wide.y-.5))),wall*.5)*(1.-smoothstep(1.,1.18,s));
            var dust=0.;
            if outer_dust>0. {
                let g=r/dust_ring;
                let ring=exp(-5.2*(g-.95)*(g-.95))+.4*(1.-smoothstep(.4,1.1,g));
                let lift=exp(-1.5*(dust_h/dust_top)*(dust_h/dust_top));
                let low=exp(-dust_h/(R*.16))*(1.-smoothstep(.35,1.,r/skirt));
                dust=(ring*lift+.8*low)*smoothstep(.39,.68,ragged+.12*lift)*vortex.form.w;
            }
            let hollow=mix(1.,smoothstep(.5,.95,r/max(1.,axis.w)+.5*(ragged-.5)),within);
            let kc=cloud*.075*38./R*hollow*ground_mask;
            let kd=dust*.085*38./R*hollow*ground_mask;
            let k=kc+kd;
            if k>.00002 {
                let through=chord(rel,sun_flat,max(1.,axis.w))*sun_slant;
                let veil=chord(rel,sun_flat,dust_ring*1.2)*sun_slant*vortex.form.w*exp(-h/dust_top);
                let direct=(exp(-through*.095-veil*.028)+.1*exp(-through*.018))*(1.-.8*smoothstep(.6,.95,s));
                let forward=max(0.,dot(ray,sun));
                let phase=.62+1.5*pow(forward,7.);
                let inside=clamp((axis.w-r)/R,0.,1.);
                let open=(.3+.7*exp(-3.*inside))*(.30+2.1*ragged*ragged);
                let sky=ambient*open*(1.-.45*smoothstep(.1,1.,s));
                let flash_distance=distance(vortex.flash.xyz,point);
                let spark=vec3(.53,.70,1.)*vortex.flash.w*(.3+1.3*ragged)/(1.+pow(flash_distance/62.,2.));
                let bright=warm*direct*phase*(.18+.72*vortex.sun.w)+spark;
                let white=sky+bright*.8;
                let surface_tint=mix(dust_colour,vec3(.62,.75,.80),contact.y);
                let earth=surface_tint*(sky*2.5+bright);
                let col=(white*kc+earth*kd)/k;
                let take=1.-exp(-k*fine);
                light+=col*(clear*take);reach+=clear*take*t;clear*=1.-take;
            }
            stride=fine;
        }
        t+=stride;
    }
    let alpha=1.-clear;
    if alpha<.002 {return VolumeHit(vec4(0.),0.);}
    let haze=1.-exp(-pow(reach/alpha*.0019,2.));
    let col=mix(light/alpha,vortex.air.rgb,haze);
    return VolumeHit(vec4(col*alpha,alpha)*vortex.bounds.z,reach/alpha);
}
@compute @workgroup_size(8,8,1)
fn main(@builtin(global_invocation_id) id:vec3<u32>){
    let corner=(vec2<f32>(id.xy)+.5)/vec2<f32>(VORTEX_SIZE)*2.-1.;
    let aim=vortex.plane.xyz+vortex.right.xyz*corner.x+vortex.up.xyz*corner.y;
    let ray=normalize(aim-vortex.eye.xyz);
    // Independent integer sample jitter avoids a diagonal screen pattern
    // when the close funnel fills much more than the volume's pixel grid.
    var h=id.x*1664525u+id.y*1013904223u+0x9e3779b9u;
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    h=h^(h>>16u);
    let offset=f32(h>>8u)/16777216.;
    let hit=march(ray,.12+.76*offset);
    volume_pixels[id.y*VORTEX_SIZE.x+id.x]=vec2(pack4x8unorm(hit.color),bitcast<u32>(hit.depth));
}
