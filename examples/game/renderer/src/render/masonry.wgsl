// One draw covers the entire room. The four regional stones and seven
// surface types use independent mip chains, even where different inlays meet.
@group(1) @binding(2) var pigment_layers:texture_2d_array<f32>;
@group(1) @binding(3) var pigment_sampler:sampler;
@group(1) @binding(4) var relief_layers:texture_2d_array<f32>;
@group(1) @binding(5) var relief_sampler:sampler;
var<private> craft_detail:vec4<f32>;
var<private> craft_normal:vec3<f32>;
var<private> window_pixel:f32;

const PAVEMENT:i32=32;
fn finish_code(s:VertexOut)->i32{return i32(round(s.color.a))-1;}
fn pavement(s:VertexOut)->bool{return (finish_code(s)&PAVEMENT)!=0;}
fn raw_craft(s:VertexOut)->i32{return finish_code(s)&~PAVEMENT;}
fn craft(s:VertexOut)->i32{
    let id=raw_craft(s);
    return select(id,id-13,id>=13);
}
fn use_finish(s:VertexOut,id:i32)->bool{
    return id<4 && u.custom[0].x>.5 && (u.custom[0].z<.5 || raw_craft(s)>=13);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let id=craft(s);
    let paved=pavement(s);
    let layer=select(id,4,id>=11); // the cuts share basalt
    let projected=vec2(s.uv.x,select(s.uv.y,s.uv1.x,tree_batch()));
    let lamina=s.local_position.xz+vec2(.46,-.78)*s.local_position.y;
    var uv=select(projected,lamina*1.87,tree_batch() && id==8)*select(vec2(1.),vec2(1.35,.75),id==5);
    var strata=.5;
    if paved {
        // Run mineral grain obliquely across the courses and keep the
        // projection continuous between the crown and bevel.
        let p=s.local_position.xz+vec2(.19,-.33)*s.local_position.y;
        strata=magma_noise(p*.72);
        let drift=magma_noise(vec2(p.y,-p.x)*.54);
        uv=vec2(dot(p,vec2(.37,.24)),dot(p,vec2(-.19,.44)))+.28*vec2(strata,drift);
    }
    var albedo=textureSample(pigment_layers,pigment_sampler,uv,layer);
    craft_detail=textureSample(relief_layers,relief_sampler,uv,layer);
    // Damp corners and the foot of a forest wall hold moss. Warm dry
    // faces still show the chisel work underneath it.
    var base_stone=textureSample(pigment_layers,pigment_sampler,uv,3);
    var substrate=textureSample(relief_layers,relief_sampler,uv,3);
    if climate.region_stone.w>0. {
        // Terrain cuts and lava crust retain their hazard markings.
        let amount=select(climate.region_stone.w,0.,raw_craft(s)>=11);
        albedo=mix(albedo,textureSample(pigment_layers,pigment_sampler,uv,11+layer),amount);
        craft_detail=mix(craft_detail,textureSample(relief_layers,relief_sampler,uv,11+layer),amount);
        base_stone=mix(base_stone,textureSample(pigment_layers,pigment_sampler,uv,14),amount);
        substrate=mix(substrate,textureSample(relief_layers,relief_sampler,uv,14),amount);
    }
    if id==2 {
        let p=s.local_position;
        let pooling=(1.-smoothstep(.04,.94,p.y))*.32+.14*max(0.,s.local_normal.y);
        let growth=magma_noise(vec2(p.x+p.z*.57,p.y-.64*p.z)*1.64);
        let damp=clamp(.04+.07*climate.haze.w+.17*growth+pooling,.05,.48);
        albedo=mix(base_stone,albedo,damp);
        craft_detail=mix(substrate,craft_detail,damp);
    }
    let occlusion=textureSample(mr_map,mr_sampler,s.uv).r;
    let dx=dpdx(s.view_position);
    let dy=dpdy(s.view_position);
    let stx=dpdx(uv);
    let sty=dpdy(uv);
    window_pixel=clamp(max(length(stx),length(sty)),.004,.10);
    let n=normalize(s.normal);
    let perp_y=cross(dy,n);
    let perp_x=cross(n,dx);
    let t=perp_y*stx.x+perp_x*sty.x;
    let b=perp_y*stx.y+perp_x*sty.y;
    let scale=inverseSqrt(max(max(dot(t,t),dot(b,b)),1.e-16));
    let tangent=craft_detail.xy*2.-1.;
    // Keep the geologic strata prominent. The much smaller roof ornaments
    // and gilding need a gentler perturbation at oblique angles.
    let strength=select(select(.64,1.2,id==4 || id>=11),.25,paved);
    craft_normal=normalize(n*sqrt(max(.08,1.-dot(tangent,tangent)))+
        (t*tangent.x+b*tangent.y)*(strength*scale));
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    var occlusion_mask:f32;
    if paved {
        occlusion_mask=sight_fog(s.view_position);
    } else {
        occlusion_mask=sight_mask(s.uv2,s.uv1.y,s.view_position);
    }
    if dither<occlusion_mask {discard;}
    let deposits=deposition(s.position);
    let weight=select(select(.58,.31,id==5 || id==8),.39,id==7 || id==10);
    let patina=mix(vec3(.84),albedo.rgb*2.23,weight);
    let wear=mix(.82,1.16,albedo.a)*mix(.58,1.,craft_detail.a);
    var masonry=s.color.rgb*patina*wear;
    if paved {
        let value=dot(albedo.rgb,vec3(.2126,.7152,.0722));
        let grain=.86+.22*value+.12*(albedo.a-.5);
        masonry=s.color.rgb*grain*(.89+.23*strata);
    }
    if climate.region_stone.w>0. && raw_craft(s)<11 {
        var dye=climate.region_stone.rgb;
        if id==5 { dye=climate.region_timber.rgb; }
        if id>=6 { dye=climate.region_accent.rgb; }
        if id==8 { dye=climate.region_canopy.rgb; }
        masonry=regional_color(masonry,dye,select(.77,.44,id==7 || id==10));
    }
    if tree_batch() && id==8 {
        // Dapple the small folded sprays in local space. This pattern
        // stays attached to their model when a room changes render origin.
        let texture_light=magma_noise(lamina*6.7);
        masonry*=.86+.29*texture_light;
    }
    if use_finish(s,id) {
        let pigment=base.rgb/max(s.color.rgb,vec3(.015));
        let relief=base.a/s.color.a;
        let scale=select((.83+.38*s.color.rgb)*1.28,.86+.17*s.color.rgb,u.custom[0].z>.5);
        let finished=pigment*scale*mix(.87,1.11,relief)*mix(.42,1.,occlusion);
        let value=dot(finished,vec3(.2126,.7152,.0722));
        masonry=select(finished,masonry*clamp(vec3(.88)+mix(vec3(value),finished,.22)*.28,vec3(.88),vec3(1.15)),paved);
    }
    // A pane reflects the outside and transmits the light behind it.
    // Leave only a trace of tinted diffuse pigment on its surface.
    if id==10 && s.uv1.x<0. { masonry=s.color.rgb*.055; }
    let up=smoothstep(.21,.94,s.local_normal.y);
    var frost=deposits.x*up*select(1.,0.,id==12);
    if id==8 && frost>.0 {
        // Powder rests on the ridges of overlapping sprays. The lower folds
        // shed it, exposing the dark needles even under a heavy snowfall.
        let p=s.local_position;
        let drift=magma_noise(2.7*(p.xz+vec2(.43,-.72)*p.y));
        let settle=s.local_normal.y+.42*(drift-.5)+.18*(albedo.a-.5);
        frost*=.14+.81*smoothstep(.69,1.04,settle);
    }
    let rain=deposits.y*(.09+.19*up);
    return vec4(mix(masonry*(1.-rain),vec3(.79,.89,.99)*(.8+.4*albedo.a),frost),1.);
}
