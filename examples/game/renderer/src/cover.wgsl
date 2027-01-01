// One shared uniform per frame, root phase and signed compliance per vertex.
struct VegetationMotion {
    gust: vec4<f32>,
    contact: vec4<f32>,
    motion: vec4<f32>,
    substitutions: array<vec4<u32>,64>,
}
@group(1) @binding(1) var<uniform> breeze: VegetationMotion;
@group(1) @binding(3) var<storage,read> uprooted:array<u32>;
@group(1) @binding(5) var organ_maps:texture_2d_array<f32>;
@group(1) @binding(6) var organ_sampler:sampler;
var<private> tissue:vec4<f32>;
var<private> vein_relief:f32;
// A leaf that is cut out of a strip has a normal of its own.
var<private> carved:bool;
var<private> leaf_normal:vec3<f32>;
var<private> leaf_rough:f32;
var<private> leaf_thin:f32;
// Each face of a rooted plant has the same upper ID. Zero is untracked.
fn plant_tag(s:VertexOut)->u32 {return u32(round(s.color.a))-1u;}
fn organ_id(s:VertexOut)->i32 {return i32(plant_tag(s)&7u);}

// The body of a clipped hedge, as a shape of leaves.
const BODY:i32=13;
// A cobble. Its number tells what rock it is, and its chart how the layers in it lean.
const STONE:i32=28;
// Driftwood. The sea has taken its bark, and the sun has bleached it.
const DRIFT:i32=29;
// At a place around it and along it, where a pixel is so `fine` a part of the way around:
// how light the grain is, how much a crack takes away, and how high the grain stands.
fn driftwood(at:vec2<f32>,key:f32,fine:f32)->vec3<f32>{
    var p=at*vec2(24.,5.)+key*vec2(31.,17.);
    p.x+=1.6*sin(at.y*3.+key*20.);
    var knot=0.;
    for(var k=0;k<2;k++){
        // The grain runs around each knot.
        let d=(at-vec2(.25+.5*fract(key*(7.+f32(k)*4.)),.15+.7*fract(key*(13.+f32(k)*5.))))*vec2(8.,5.);
        let near=exp(-dot(d,d)*2.);
        p.x+=5.*d.x*near;
        knot=max(knot,smoothstep(.70,.86,near));
    }
    // Fibres thinner than a pixel would crawl.
    let keep=1.-smoothstep(vec3(.25),vec3(.7),fine*vec3(24.,74.,192.));
    let fibre=(vec3(leaf_noise(p*vec2(1.,.35)),leaf_noise(p*vec2(3.1,.5)+7.),leaf_noise(p*vec2(8.,.9)+3.))-.5)*keep;
    let split=smoothstep(.62,.74,leaf_noise(p*vec2(1.3,.3)+19.))*(1.-smoothstep(.05,.16,abs(fract(p.x*.8)-.5)))*keep.y;
    return vec3(.5+dot(fibre,vec3(.75,.55,.40)*(1.-.5*knot)),max(split,.8*knot),.0022*fibre.x+.0007*fibre.y-.0030*split);
}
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
    var shove = direction * push * 0.87;
    var lower = push * 0.51;
    // Flatten only the low understory while a local bout occupies the
    // clearing. Tall trees, rocks and the wetland layer stay intact.
    if radius>3. && !wet {
        let h=world.y-center.y;
        let load=(1.-smoothstep(radius-.35,radius+.45,length(world.xz-center.xz)))*
            (1.-smoothstep(1.1,1.55,h));
        lower=max(lower,load*clamp(h+.012,0.,1.2));
    }
    let guide = climate.companions[0].guide;
    if guide.z<0. && flex>0. && !wet {
        // Part soft leaves around the moving shoulders. The foliage
        // springs back under a leap without disturbing stone or reeds.
        let pet=climate.companions[0].center;
        let heading=guide.xy*vec2(1.,-1.);
        let p=(world-pet.xyz)/pet.w;
        let lateral=p.xz-heading*clamp(dot(p.xz,heading),-.39,.52);
        let side=length(lateral);
        let envelope=(1.-smoothstep(.19,.76,side))*(1.-smoothstep(.25,.90,abs(p.y-.27)));
        let pressure=flex*envelope*climate.companions[0].floor.w*(1.-smoothstep(.03,.49,guide.w));
        shove+=lateral/max(.14,side)*pressure*.54*pet.w;
        lower+=pressure*.57;
        // A rosette may be stiff in the breeze and still yield under
        // a foot. Bend the leaf down to the local ground, leaving its
        // root free of any vertical offset.
        if side<.69 && abs(p.y)<.68 {
            let at=vec2(dot(p.xz,heading),dot(p.xz,guide.yx));
            let ground=climate.companions[0].floor;
            let bed=dot(ground.xy,at);
            let h=p.y-bed;
            var load=rest_load(at,ground);
            var sole=0.;
            for(var i=0u;i<4u;i++) {
                let pad=climate.companions[0].pads[i];
                let d=length((at-pad.xz)*vec2(.78,1.));
                sole=max(sole,pad.w*(1.-smoothstep(.064,.146,d)));
            }
            load=max(load,sole);
            let flatten=load*ground.w*(1.-smoothstep(.18,.37,h));
            let bend=clamp((h-.006*(1.-sole))*pet.w,0.,.18)*flatten;
            lower=max(lower,bend);
            shove+=lateral/max(.094,side)*bend*.56;
        }
    }
    return position + vec3(sway + shove.x, lift - 0.12 * sway - lower, 0.42 * sway + flutter + shove.y);
}

var<private> leaf_relief:f32;
// Its pigment without the snow on it, which no light comes through.
var<private> leaf_pigment:vec3<f32>;
// The colour of a leaf and how much of the pixel it covers. At `p` of its chart a
// pixel is so `fine`, and half the width of the leaf is so many metres.
fn leaf_skin(s:VertexOut,shape:i32,pigment:vec3<f32>,p:vec2<f32>,number:f32,fine:f32,size:f32)->vec4<f32>{
    let key=leaf_hash(vec2(number,round(s.uv.x*37.)));
    let near=1.-smoothstep(.10,.45,fine);
    let leaf=cut_leaf(shape,p,key*9.);
    let blotch=leaf_noise(p*1.4+key*61.);
    let speck=leaf_noise(p*5.3+key*23.);
    // Snails eat holes in some leaves.
    let whole=min(leaf.inside,(.80+.25*fract(key*7.)-blotch)*.7);
    let cover=mix(clamp(whole/fine+.5,0.,1.),.62,smoothstep(.7,1.6,fine));
    if cover<=0. {return vec4(0.);}
    leaf_relief=size*near*(.05*leaf.quilt-.03*leaf.vein+.05*blotch+.01*speck);
    var color=pigment*(.95+.50*blotch+.30*fract(key*5.))*mix(1.,.80+.30*leaf.quilt,near);
    // The fronds of ferns are thin and let more light through than they throw back.
    if shape==10 {color*=vec3(.94,.84,.86);}
    if shape==12 {color*=vec3(1.12,.88,.92);}
    color=mix(color,color*vec3(1.55,1.30,1.25)+.012,leaf.vein*(.25+.35*near));
    // Against the light the veins are dark, for they are the thickest of it (as in Ravine,
    // https://github.com/diffusionstudio/procedural-webgpu-vegitation, MIT).
    leaf_thin*=1.-.62*leaf.vein*(.4+.6*near);
    // Old leaves turn yellow from the rim, and then brown.
    // A leaf that is divided finely dries leaflet by leaflet, the tip first.
    let divided=shape>=8 && shape<=10;
    let dry=select(.6*(blotch-.5)+.35*(1.-smoothstep(0.,.35,leaf.inside)),.6*(p.y/LONG-.5)+.4*(speck-.5),divided);
    // Few do in summer, half of them in autumn. Frost leaves them brown. A
    // clipped hedge and ivy stay green.
    let year=breeze.motion.z;
    let cold=1.-smoothstep(.12,.25,abs(year-.75));
    let spent=.45*(1.-smoothstep(.12,.25,abs(year-.5)))+1.75*cold;
    let age=1.5*fract(key*3.)-select(select(1.42,1.62,divided)-spent,1.65,shape==12 || shape==IVY)+dry;
    // In the cold it is darker, and some of it is purple.
    if shape==IVY {color*=mix(vec3(1.),mix(vec3(.62,.60,.72),vec3(1.05,.50,.75),smoothstep(.6,.9,fract(key*13.))),cold);}
    color=mix(color,color*vec3(1.8,1.25,.7),smoothstep(.0,.45,age));
    color=mix(color,mix(vec3(.150,.105,.052),vec3(.205,.150,.098),smoothstep(.5,1.,spent))*(.5+speck),smoothstep(.45,.70,age));
    color=mix(color,vec3(.10,.055,.028),smoothstep(.80,.88,speck)*step(.55,key)*.8);
    if !fragment_front {
        color=mix(color,vec3(dot(color,vec3(.25,.65,.1)))*vec3(1.,1.12,.86),.45)*1.35;
    }
    return vec4(color,cover);
}
fn shade(s: VertexOut, base: vec4<f32>) -> vec4<f32> {
    let id=organ_id(s);
    let distance=length(s.view_position);
    let detail=1.-smoothstep(4.,18.,distance);
    let at=floor(s.uv1*.5+.25);
    let chart=clamp(s.uv1-2.*at,vec2(0.),vec2(1.));
    let shape=i32(at.y);
    carved=shape>0 && shape!=BODY;
    tissue=textureSample(organ_maps,organ_sampler,chart,id);
    let p=vec2(2.*chart.x-1.,chart.y*LONG);
    let dx=dpdx(p); let dy=dpdy(p);
    let vx=dpdx(s.view_position); let vy=dpdy(s.view_position);
    let area=dx.x*dy.y-dx.y*dy.x;
    let size=sqrt(length(cross(vx,vy))/max(abs(area),1.e-9));
    var skin=vec4(base.rgb,1.);
    leaf_relief=0.;
    // Those of box and privet shine.
    leaf_rough=select(.62,select(.40,.44,shape==IVY),shape==12 || shape==IVY); leaf_thin=select(1.,.55,shape==IVY);
    var lain=normalize(s.normal);
    if shape==STONE {
        let kind=u32(at.x)&3u;
        let rock=rolled_stone(s.local_position,vec2(f32(kind&1u),f32(kind>>1u)),s.local_normal,sqrt(length(cross(vx,vy)))/.0013,deposition(s.position).y,chart);
        skin=vec4(rock.color,1.);
        lain=normalize(lain+(u.view*vec4((rock.tilt-rock.grit)*vec3(1.,1.,-1.),0.)).xyz);
        leaf_relief=rock.relief; leaf_rough=rock.rough; leaf_thin=0.;
    } else if shape==DRIFT {
        let wood=driftwood(chart,leaf_hash(vec2(at.x,5.)),.5*max(length(dx),length(dy)));
        let wet=max(deposition(s.position).y,.0);
        skin=vec4(mix(vec3(.235,.195,.155),vec3(.575,.535,.470),smoothstep(.2,.8,wood.x))*(1.-.75*wood.y)*(1.-.4*wet),1.);
        leaf_relief=wood.z; leaf_rough=.85-.3*wet; leaf_thin=0.;
    } else if shape==SHELL {
        let shell=shell_skin(i32(at.x),s.uv.x,chart,max(length(dx),length(dy)));
        let wet=max(deposition(s.position).y,0.);
        skin=vec4(shell.color*(1.-.35*wet),shell.cover);
        leaf_relief=shell.relief; leaf_rough=shell.rough*(1.-.5*wet); leaf_thin=0.;
    } else if carved {
        let fine=max(length(dx),length(dy));
        if shape>BODY && shape!=IVY {
            let half=length(vx*dy.y-vy*dx.y)/max(abs(area),1.e-9);
            let facing=abs(dot(normalize(s.normal),normalize(s.view_position)));
            let key=leaf_hash(vec2(at.x,round(s.uv.x*37.)));
            var pond:PondSkin;
            if shape>=KELP {pond=sea_skin(shape,base.rgb,p,key,fine,half);} else {pond=pond_skin(shape,base.rgb,p,key,fine,half,facing,fragment_front);}
            skin=pond.color; leaf_relief=pond.relief; leaf_rough=pond.rough; leaf_thin=pond.thin;
        } else {
            skin=leaf_skin(s,shape,base.rgb,p,at.x,fine,size);
        }
        tissue=vec4(.5);
    }
    let high=leaf_noise(s.local_position.xz*13.);
    if shape==BODY {leaf_relief=.035*high+.010*leaf_noise(s.local_position.xz*47.);}
    leaf_normal=stone_face(lain,s.view_position,leaf_relief,1.);
    let settled=deposition(s.position);
    // On a clipped hedge it lies in lumps. Few of the leaves reach out of it.
    var lump=0.;
    if (shape==12 || shape==BODY) && settled.x>0. {
        lump=smoothstep(.3,.6,settled.x*(1.-smoothstep(.02,.12,s.uv.x+.12*high-.03)));
        if shape==BODY {
            carved=lump>.5;
        } else {
            let own=leaf_hash(at);
            if own<.62*lump {discard;}
            lump*=step(own,.85)*(1.-smoothstep(.6,.7,length(vec2(p.x,2.*p.y/LONG-1.))));
            skin.a=max(skin.a,step(.5,lump));
            leaf_normal=normalize(mix(leaf_normal,(u.view*vec4(0.,1.,0.,0.)).xyz*select(-1.,1.,fragment_front),.8*lump));
        }
    }
    if skin.a<=0. {discard;}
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
    let mineral=id==3 || id==4 || shape>=STONE;
    let blade=!carved && (id==7 || id==0);
    let midrib=max(0.,1.-abs(chart.x-.5)*22.);
    let rim=smoothstep(.71,1.,abs(chart.x*2.-1.));
    let vein=select(tissue.r*.48+tissue.b*.45+midrib*.40,tissue.g,pad);
    let cells=select(.1*(tissue.a-.5),tissue.g*.21-tissue.r*.33,mineral);
    let fold=select(.13*(tissue.g-.5),.28*(tissue.b-.5),blossom);
    let edge=select(rim,tissue.a,pad);
    let rib=select(.0,vein*.26+edge*.12-.1,blade||pad);
    vein_relief=(cells+fold+rib)*detail;
    let fade=smoothstep(climate.fog.z-5.,climate.fog.z-1.,distance);
    // Keep low orbits readable on a steep riverbank. Open only the narrow
    // cone between the eye and the avatar, leaving plants at its feet intact.
    let between=smoothstep(.50,1.42,climate.edge.z+s.view_position.z);
    let radius=clamp(distance/max(1.,climate.edge.z),.32,1.);
    let center=length(s.view_position.xy*vec2(1.2,.82))/radius;
    var cut=between*(1.-smoothstep(.56,1.03,center));
    // A perched bird or cat can be closer than the start of the
    // normal cutaway. Scale the near cone to the pet, taper it out
    // at the focus plane and leave stones and the ground untouched.
    let span=climate.fog.w;
    if span>0. && !mineral {
        let depth=-s.view_position.z;
        let front=smoothstep(.002,.132*span,climate.edge.z-depth);
        let width=max(.1*span,min(depth,.92*span));
        let q=s.view_position.xy/(vec2(.66,.464)*width)-vec2(0.,.092);
        cut=max(cut,front*(1.-smoothstep(.82,1.28,length(q))));
    }
    // A diver can swim into soft reef growth. Keep the immediate eye
    // clear in first-person view while the surrounding reef stays visible.
    let dive_eye=climate.edge.w>.015 && climate.edge.z<.25;
    let clearance=select(0.,1.-smoothstep(.28,.82,distance),dive_eye && (id==3 || s.uv.y<0.));
    if max(max(fade,cut),clearance)>fract(52.9829189*fract(dot(s.clip.xy,vec2(.06711056,.00583715)))) { discard; }
    let up=abs(s.local_normal.y);
    // Exposed tips collect frost while submerged leaves and roots keep
    // their original pigment. A little of the green shows through the snow.
    let exposure=smoothstep(.02,.29,flex)*terrestrial;
    var frost=settled.x*max(exposure*(.51+.49*up),.9*terrestrial*smoothstep(.55,.85,up+.3*(high-.5)));
    // On a leaf it lies in lumps, and slides off where the leaf is steep.
    if carved {frost=settled.x*smoothstep(.95,1.20,.72*up+.62*leaf_noise(s.local_position.xz*29.)+.18*leaf_noise(s.local_position.xz*110.))*select(.2,1.,fragment_front);}
    // Ivy on a roof carries it in pads that cover many leaves, and it slides off walls.
    if shape==IVY && settled.x>0. {
        let pads=.65*leaf_noise(s.local_position.xz*6.5)+.35*leaf_noise(s.local_position.xz*31.);
        lump=smoothstep(.0,.12,pads+.9*(up-.62)-.42)*smoothstep(0.,.5,settled.x);
        leaf_normal=normalize(mix(leaf_normal,(u.view*vec4(0.,1.,0.,0.)).xyz*select(-1.,1.,fragment_front),.7*lump));
    }
    frost=max(frost,lump);
    let autumn=(1.-smoothstep(.10,.25,abs(breeze.motion.z-.5)))*.28*terrestrial;
    let wet=settled.y*.12;
    // Preserve flower, fruit, aquatic and char cues over the landscape dye.
    var leaf=skin.rgb;
    if climate.region_stone.w>0. && terrestrial>.5 && (blade || (carved && !mineral && shape!=PETAL && shape!=VELVET && shape!=WOOL) || id==5) {
        let cue=select(climate.region_canopy.rgb,climate.region_timber.rgb,id==5);
        leaf=regional_color(leaf,cue,.60);
    }
    let color=mix(leaf*(1.-wet),leaf*vec3(1.15,.83,.68),autumn);
    let winter=mix(color,color*vec3(.80,.75,.70),settled.x*terrestrial);
    let tip=select(0.,smoothstep(.38,.98,chart.y),blade);
    let young=mix(vec3(.78,.89,.84),vec3(1.24,1.13,.92),tip);
    if carved {vein_relief=0.;}
    let tissue_color=winter*(1.+vein_relief)*mix(vec3(1.),young,select(0.,.64,blade));
    leaf_pigment=tissue_color*(1.-frost);
    // The same contact darkens the leaf that folds beneath a paw.
    var pigment=mix(tissue_color,SNOW,select(.73,.95,carved)*frost);
    if terrestrial>0. && !mineral {
        pigment*=paw_shade(s.position);
    }
    return vec4(pigment,skin.a);
}
