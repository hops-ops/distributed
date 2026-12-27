// One shared uniform per frame, root phase and signed compliance per vertex.
struct VegetationMotion {
    gust: vec4<f32>,
    contact: vec4<f32>,
    motion: vec4<f32>,
    substitutions: array<vec4<u32>,64>,
}
@group(1) @binding(1) var<uniform> breeze: VegetationMotion;
@group(1) @binding(3) var<storage,read> uprooted:array<u32>;
@group(1) @binding(4) var organ_maps:texture_2d_array<f32>;
@group(1) @binding(5) var organ_sampler:sampler;
var<private> tissue:vec4<f32>;
var<private> vein_relief:f32;
// Each face of a rooted plant has the same upper ID. Zero is untracked.
fn plant_tag(s:VertexOut)->u32 {return u32(round(s.color.a))-1u;}
fn organ_id(s:VertexOut)->i32 {return i32(plant_tag(s)&7u);}

fn floating_chart(position:vec3<f32>, phase:f32)->vec2<f32>{
    let slot=u32(floor(phase));
    return vec2(f32(slot%32u),f32(slot/32u))+(position.xz+20.)/40.;
}
fn plant_flex(uv:vec2<f32>)->f32{
    return abs(uv.y)-select(0.,8.,uv.y<=-8.);
}
fn deform(position: vec3<f32>, normal: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
    let t = breeze.gust.x;
    let wet = uv.y < 0.0;
    let floating=uv.y<=-8.;
    let flex=plant_flex(uv);
    let phase=select(uv.x,fract(uv.x)*6.2831853,floating);
    var lift=0.;
    if floating {
        lift=water_stage(floating_chart(position,uv.x)).x;
    }
    let gust = 0.62 + 0.38 * sin(t + phase);
    let ripple = 0.22 * sin(2.8 * t - 1.7 * phase);
    let current = 0.55 + 0.45 * sin(t * 0.68 + phase * 0.87);
    let force = select(breeze.gust.y, (0.09 + breeze.gust.y * 0.56) * current, wet);
    let sway = flex * force * (gust + ripple);
    let flutter = flex * force * 0.16 * sin(4.2 * t + phase + position.z * 4.0);
    let world = (u.model * vec4(position, 1.0)).xyz;
    let center = breeze.contact.xyz;
    let radius = breeze.contact.w;
    let velocity = breeze.motion.xy;
    let tail = center.xz - clamp(velocity * 0.13, vec2(-1.1), vec2(1.1));
    let path = center.xz - tail;
    let along = clamp(dot(world.xz - tail, path) / max(dot(path,path), 0.0001),0.0,1.0);
    let delta = world.xz - (tail + path * along);
    let distance = length(delta);
    let push = (1.0 - smoothstep(radius * 0.42, radius + 0.45, distance))
        * (1.0 - smoothstep(0.4, 1.6, abs(world.y - center.y - 0.45)))
        * min(1.0, radius * 10.0) * flex;
    let direction = delta / max(distance, 0.08);
    let shove = direction * push * 0.87;
    return position + vec3(sway + shove.x, lift - 0.12 * sway - push * 0.51, 0.42 * sway + flutter + shove.y);
}

fn shade(s: VertexOut, base: vec4<f32>) -> vec4<f32> {
    let id=organ_id(s);
    let distance=length(s.view_position);
    let detail=1.-smoothstep(4.,18.,distance);
    tissue=textureSample(organ_maps,organ_sampler,clamp(s.uv1,vec2(0.),vec2(1.)),id);
    let plant=plant_tag(s)>>3u;
    if plant!=0u {
        // One bit per rooted plant or strip of furrow. The low two bits
        // select the room column in the close-up substitution table.
        let bit=plant>>2u;
        if (uprooted[bit>>5u] & (1u<<(bit&31u)))!=0u ||
           breeze.substitutions[bit&63u][plant&3u]==plant {discard;}
    }
    let flex=plant_flex(s.uv);
    if s.uv.y<=-8. && shore_sample(floating_chart(s.local_position,s.uv.x)).w>.5 {
        discard;
    }
    let terrestrial=select(1.,0.,s.uv.y<0.);
    let blossom=id==1;
    let pad=id==2;
    let mineral=id==3 || id==4;
    let blade=id==7 || id==0;
    let midrib=max(0.,1.-abs(s.uv1.x-.5)*22.);
    let rim=smoothstep(.71,1.,abs(s.uv1.x*2.-1.));
    let vein=select(tissue.r*.48+tissue.b*.45+midrib*.40,tissue.g,pad);
    let cells=select(.1*(tissue.a-.5),tissue.g*.21-tissue.r*.33,mineral);
    let fold=select(.13*(tissue.g-.5),.28*(tissue.b-.5),blossom);
    let edge=select(rim,tissue.a,pad);
    let rib=select(.0,vein*.26+edge*.12-.1,blade||pad);
    vein_relief=(cells+fold+rib)*detail;
    let fade=smoothstep(u.fog_params.z-9.,u.fog_params.z-1.,distance);
    // Keep low orbits readable on a steep riverbank. Open only the narrow
    // cone between the eye and the avatar, leaving plants at its feet intact.
    let between=smoothstep(.50,1.42,climate.edge.z+s.view_position.z);
    let radius=clamp(distance/max(1.,climate.edge.z),.32,1.);
    let center=length(s.view_position.xy*vec2(1.2,.82))/radius;
    let cut=between*(1.-smoothstep(.56,1.03,center));
    // A diver can swim into soft reef growth. Keep the immediate eye
    // clear in first-person view while the surrounding reef stays visible.
    let dive_eye=climate.edge.w>.015 && climate.edge.z<.25;
    let clearance=select(0.,1.-smoothstep(.28,.82,distance),dive_eye && (id==3 || s.uv.y<0.));
    if max(max(fade,cut),clearance)>fract(52.9829189*fract(dot(s.clip.xy,vec2(.06711056,.00583715)))) { discard; }
    let up=abs(s.local_normal.y);
    // Exposed tips collect frost while submerged leaves and roots keep
    // their original pigment. A little of the green shows through the snow.
    let exposure=smoothstep(.02,.29,flex)*terrestrial;
    let settled=deposition(s.position);
    let frost=settled.x*exposure*(.51+.49*up);
    let autumn=(1.-smoothstep(.10,.25,abs(breeze.motion.z-.5)))*.28*terrestrial;
    let wet=settled.y*.12;
    // Preserve flower, fruit, aquatic and char cues over the landscape dye.
    var leaf=base.rgb;
    if climate.region_stone.w>0. && terrestrial>.5 && (blade || id==5) {
        let cue=select(climate.region_canopy.rgb,climate.region_timber.rgb,id==5);
        leaf=regional_color(leaf,cue,.60);
    }
    let color=mix(leaf*(1.-wet),leaf*vec3(1.15,.83,.68),autumn);
    let winter=mix(color,color*vec3(.61,.74,.80),settled.x*terrestrial);
    let tip=select(0.,smoothstep(.38,.98,s.uv1.y),blade);
    let young=mix(vec3(.78,.89,.84),vec3(1.24,1.13,.92),tip);
    let tissue_color=winter*(1.+vein_relief)*mix(vec3(1.),young,select(0.,.64,blade));
    return vec4(mix(tissue_color,vec3(.73,.84,.92),.73*frost),1.);
}
