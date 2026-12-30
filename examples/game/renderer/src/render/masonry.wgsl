// One draw covers the entire room. The four regional stones and seven
// surface types use independent mip chains, even where different inlays meet.
@group(1) @binding(2) var<storage,read> growth_cells:array<vec2<f32>>;
@group(1) @binding(3) var pigment_layers:texture_2d_array<f32>;
@group(1) @binding(4) var pigment_sampler:sampler;
@group(1) @binding(5) var relief_layers:texture_2d_array<f32>;
@group(1) @binding(6) var relief_sampler:sampler;
@group(1) @binding(7) var mineral_face:texture_2d<f32>;
@group(1) @binding(8) var mineral_sampler:sampler;
var<private> craft_detail:vec4<f32>;
var<private> craft_normal:vec3<f32>;
var<private> window_pixel:f32;
// How wet paving is, and how much water stands on it.
var<private> film:vec2<f32>;
var<private> film_tilt:vec2<f32>;

const PAVEMENT:i32=32;
const GROWTH:i32=64;
var<private> growth_light:vec3<f32>;

// Height and slope of the living pattern, `q` in metres. The tile spans 2.5 m,
// so it runs on across the walls between 40 m rooms.
fn growth(q:vec2<f32>)->vec3<f32>{
    let p=q*102.4;
    let i=vec2<i32>(floor(p));
    let f=fract(p)-.5;
    let wx=vec3(.5*(.5-f.x)*(.5-f.x),.75-f.x*f.x,.5*(.5+f.x)*(.5+f.x));
    let wy=vec3(.5*(.5-f.y)*(.5-f.y),.75-f.y*f.y,.5*(.5+f.y)*(.5+f.y));
    let dx=vec3(f.x-.5,-2.*f.x,f.x+.5);
    let dy=vec3(f.y-.5,-2.*f.y,f.y+.5);
    var sum=vec3(0.);
    for(var y=0;y<3;y++){
        for(var x=0;x<3;x++){
            let c=(i+vec2(x,y)-1)&vec2(255);
            let v=growth_cells[c.x+c.y*256].y;
            sum+=v*vec3(wx[x]*wy[y],dx[x]*wy[y],wx[x]*dy[y]);
        }
    }
    return vec3(sum.x,sum.yz*102.4);
}
fn finish_code(s:VertexOut)->i32{return i32(round(s.color.a))-1;}
fn pavement(s:VertexOut)->bool{return (finish_code(s)&PAVEMENT)!=0;}
fn raw_craft(s:VertexOut)->i32{
    let code=finish_code(s);
    if (code&CITY)!=0 && (code&PAVEMENT)==0 {
        return select(5,9,(code&31)>=24);
    }
    return code&~(PAVEMENT|GROWTH|CITY);
}
fn craft(s:VertexOut)->i32{
    let id=raw_craft(s);
    return select(id,id-13,id>=13);
}
fn use_finish(s:VertexOut,id:i32)->bool{
    return id<4 && u.custom[0].x>.5 && (u.custom[0].z<.5 || raw_craft(s)>=13);
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
// Round crusts of lichen on old paving, a few centimetres wide: how much of a place
// they cover, and which kind it is.
fn crusts(p:vec2<f32>,fray:f32)->vec2<f32>{
    let q=p*9.;
    let base=floor(q-.5);
    var most=vec2(0.);
    for(var k=0;k<4;k++){
        let i=base+vec2(f32(k&1),f32(k>>1u));
        let r=stone_cell(vec3(i.x,5.,i.y),360.);
        let own=stone_cell(vec3(i.y,11.,i.x),360.);
        let wide=(.10+.36*r.z*r.z)*step(own.x,.72);
        let inside=1.-smoothstep(.78,1.02,length(q-i-.3-.4*r.xy)/max(wide,.001)+.7*(fray-.5));
        if inside>most.x {most=vec2(inside,own.y);}
    }
    return most;
}
fn stone_surface(vertex:VertexOut)->VertexOut {
    var s=vertex;
    let data=shadow_payload(s);
    s.color=vec4(data.xyz,data.w*1024.);
    return s;
}
fn shade(vertex:VertexOut,unpainted:vec4<f32>)->vec4<f32>{
    let s=stone_surface(vertex);
    let base=unpainted*s.color;
    let id=craft(s);
    let paved=pavement(s);
    let flag=paved;
    let layer=select(id,4,id>=11 || (flag && id!=6)); // the cuts share basalt
    var uv=s.uv*select(vec2(1.),vec2(1.35,.75),id==5);
    var strata=.5;
    var crust=.5;
    let paver_p=s.local_position.xz+vec2(.16,-.25)*s.local_position.y;
    let salt=select(0.,floor(s.uv2.y)/64.,paved);
    if paved {
        // Tilt the bedding plane of each cut, independently of the road.
        // Project across its cap and rim in a single frame.
        let p=paver_p;
        let grain_shift=vec2(salt,salt*-.7);
        strata=magma_noise(p*.82);
        crust=magma_noise(vec2(p.y,-p.x)*1.73);
        uv=vec2(dot(p,vec2(.42,.28)),dot(p,vec2(-.26,.57))) + .09*vec2(strata,crust)+grain_shift;
        if id==6 { uv=vec2(dot(p,vec2(.37,.24)),dot(p,vec2(-.19,.44))) + .28*vec2(strata,crust); }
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
    if id==2 && !paved {
        let p=s.local_position;
        let pooling=(1.-smoothstep(.04,.94,p.y))*.32+.14*max(0.,s.local_normal.y);
        let growth=magma_noise(vec2(p.x+p.z*.57,p.y-.64*p.z)*1.64);
        let damp=clamp(.04+.07*climate.haze.w+.17*growth+pooling,.05,.48);
        albedo=mix(base_stone,albedo,damp);
        craft_detail=mix(substrate,craft_detail,damp);
    }
    let near_rock=1.-smoothstep(5.0,20.,length(s.view_position));
    var dust=vec4(.35,.35,.35,.5);
    var grit=vec4(.5,.5,.74,1.);
    // Face UVs run along the exposed side and across the split top.
    // Rotate the grain and vary its size for each piece of quarried rock.
    let rot=salt*6.2831853;
    let cs=cos(rot); let sn=sin(rot);
    let p=select(vec2(paver_p.x,-paver_p.y),s.uv*1.5,abs(s.local_normal.y)<.61);
    let grain_uv=vec2(cs*p.x-sn*p.y,cs*p.y+sn*p.x)*(.79+.57*fract(salt*13.7))+salt*vec2(5.2,8.83);
    let gx=dpdx(grain_uv); let gy=dpdy(grain_uv);
    if flag && near_rock>0. {
        let stone=textureSampleGrad(mineral_face,mineral_sampler,grain_uv,gx,gy);
        let small=textureSampleGrad(mineral_face,mineral_sampler,grain_uv.yx*3.22,gx.yx*3.22,gy.yx*3.22);
        let dark=mix(stone.w,small.w,.21);
        dust=vec4(vec3(.35+(stone.z-.5)*1.48+(small.z-.5)*.65),dark);
        grit=vec4(mix(stone.xy,small.yx,.19),.57+.46*dark,clamp(1.12-.58*dark,.52,1.));
    }
    let occlusion=textureSample(mr_map,mr_sampler,s.uv).r;
    let rock_away=stone_away(s.view_position);
    let dx=dpdx(s.view_position);
    let dy=dpdy(s.view_position);
    let stx=select(dpdx(uv),gx,flag);
    let sty=select(dpdy(uv),gy,flag);
    window_pixel=clamp(max(length(stx),length(sty)),.004,.10);
    let n=normalize(s.normal);
    let perp_y=cross(dy,n);
    let perp_x=cross(n,dx);
    let t=perp_y*stx.x+perp_x*sty.x;
    let b=perp_y*stx.y+perp_x*sty.y;
    let scale=inverseSqrt(max(max(dot(t,t),dot(b,b)),1.e-16));
    var tangent=craft_detail.xy*2.-1.;
    if flag {
        let grain=grit.xy*2.-1.;
        tangent=clamp(tangent*.21 + grain*near_rock*1.35,vec2(-.72),vec2(.72));
    }
    // Keep the geologic strata prominent. The much smaller roof ornaments
    // and gilding need a gentler perturbation at oblique angles.
    let living=(finish_code(s)&GROWTH)!=0;
    let bearing=abs(s.local_normal);
    let living_uv=select(select(s.local_position.xy,s.local_position.zy,bearing.x>bearing.z),
        s.local_position.xz,bearing.y>max(bearing.x,bearing.z));
    let living_dx=dpdx(living_uv);
    let living_dy=dpdy(living_uv);
    let strength=select(select(.64,1.2,id==4 || id>=11),select(.34,.83,flag),paved);
    craft_normal=normalize(n*sqrt(max(.08,1.-dot(tangent,tangent)))+
        (t*tangent.x+b*tangent.y)*(strength*scale));
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    var occlusion_mask=sight_fog(s);
    let apron=fwidth(s.local_position.xz);
    if !paved {
        if climate.house[1].w<0. {
            // Only remove what's between the camera and the player. Feet,
            // rugs and lower flights must remain opaque on every storey.
            let v=s.view_position;
            let depth=climate.edge.z+v.z;
            if climate.edge.z>.25 && s.position.y>climate.house[1].z+.13 {
                let cut=1.-smoothstep(1.27,1.57,length(v.xy*vec2(1.17,1.)));
                let near=1.-smoothstep(.27,.49,-v.z);
                occlusion_mask=max(occlusion_mask,max(near,cut*smoothstep(.12,.43,depth)));
            }
        } else {
            // The ordinary foreground fade is wider than a close orbit.
            // Preserve the ramp below the paws. Remove obstructions
            // only above the support and in front of the animal.
            let pet=climate.companions[0].center;
            if climate.companions[0].guide.z < -1.5 && pet.w>0. {
                let v=s.view_position;
                let axis=climate.companions[0].guide;
                let aim=pet.xyz+vec3(0.,(.51+axis.w)*pet.w,0.);
                let view=(u.view*vec4(aim,1.)).xyz;
                let depth=(v.z-view.z)/pet.w;
                let elevation=(s.position.y-pet.y)/pet.w;
                let above=smoothstep(.12,.187,elevation);
                let hide=above*smoothstep(.158,.276,depth);
                let near=1.-smoothstep(.142,.224,-v.z);
                occlusion_mask=max(occlusion_mask,max(near,hide));
            } else {
                occlusion_mask=sight_mask(s.uv2,s.uv1.y,s);
            }
        }
    }
    if dither<occlusion_mask {discard;}
    var deposits=deposition(s.position);
    let weight=select(select(.58,.31,id==5 || id==8),.39,id==7 || id==10);
    let patina=mix(vec3(.84),albedo.rgb*2.23,weight);
    let wear=mix(.82,1.16,albedo.a)*mix(.58,1.,craft_detail.a);
    var masonry=s.color.rgb*patina*wear;
    if flag {
        let value=dot(albedo.rgb,vec3(.2126,.7152,.0722));
        let grit_value=dot(dust.rgb,vec3(.2126,.7152,.0722));
        let weather=clamp((strata-.44)*1.22+.46*(crust-.5),-.4,.5);
        let face=clamp(.86+.29*value+.125*(albedo.a-.5)+.08*weather,.7,1.18);
        let grain=clamp(1.+(1.21*(grit_value-.35)-.09*(dust.a-.29))*near_rock,.47,1.53);
        let lip=clamp(s.uv2.x,0.,1.);
        let locally=1.-smoothstep(.12,.93,albedo.a*.59+grit_value*.56);
        let pockets=clamp(smoothstep(.44,1.,lip)*.73+lip*.22-.18+weather*.29+(locally-.5)*.43,0.,1.);
        let mineral=mix(vec3(.82,.83,.82),vec3(1.,.95,.85),smoothstep(.18,.69,.28*value+.54*strata+.18*crust));
        let aged=mix(vec3(1.,.99,.98),vec3(.64,.58,.46),smoothstep(.41,.93,pockets+.17*(dust.a-.35)));
        let cavity=mix(.83,1.,craft_detail.w)*mix(.61,1.,grit.w);
        let dry=s.color.rgb*min(1.44,face*grain)*(.70+.14*strata)*mineral*aged*cavity;
        let moss=smoothstep(.71,.96,pockets+.20*crust-.16*strata+(.42-grit_value)*.65+.31*(dust.a-.34));
        let plant=mix(vec3(.046,.058,.019),vec3(.204,.257,.085),clamp(.1+grain*.56+weather*.45,0.,1.));
        var old=.80*dry;
        if near_rock>0. {
            let crusted=crusts(paver_p,grit_value+.5*(dust.a-.35)+.15);
            let spots=crusted.x*near_rock*smoothstep(.36,.62,crust+.25*(strata-.5));
            old=mix(old,mix(vec3(.43,.44,.37),vec3(.42,.35,.15),step(.86,crusted.y))*(.62+.55*grain*cavity),.62*spots);
        }
        masonry=mix(old,plant*grain*cavity,.73*moss*select(.18,1.,id==2 || id==3));
        craft_detail.b=clamp(.72+.42*(grit.b-.6)+.19*(.47-albedo.a)+pockets*.15,.55,.96);
        if id==6 {
            masonry=mix(masonry,s.color.rgb*grain*(.64+.51*value),.58);
        }
    }
    // Natural rock is not dressed. It keeps a trace of the region's hue.
    var rock:Stone;
    let fresh=id==4 && !paved && s.uv1.x<0.;
    let natural=id==4 && !paved && !fresh;
    var pad=0.; // of snow on it
    var skin=0.; // of water that runs down it, in metres
    if fresh {
        let dusting=stone_noise(s.local_position,480.);
        masonry=s.color.rgb*(.73+.41*dusting);
        craft_detail.b=.86;
        craft_normal=n;
    } else if natural {
        // Falling water keeps it wet (architecture/spring.rs).
        let splash=(s.uv.x-step(.5,s.uv.x))/.45;
        let wet=max(deposits.y,smoothstep(.40,.60,splash+.7*(stone_noise(s.local_position,90.)-.5))*step(.01,splash));
        rock=bedrock(s.local_position,s.uv,s.local_normal,rock_away,wet);
        let hue=s.color.rgb/max(dot(s.color.rgb,vec3(.2126,.7152,.0722)),.03);
        masonry=rock.color*mix(vec3(1.),hue,.45);
        craft_detail.b=rock.rough;
        if wet>.2 && rock_away<30. {
            // It is dark where it is damp, and shines only where water runs down it: a skin that
            // keeps to its ways and hides the grit, thick enough for ripples. After the cliffs of
            // Ravine, https://github.com/diffusionstudio/procedural-webgpu-vegitation (MIT,
            // Copyright (c) 2026 Diffusion Studio Inc.).
            let p=s.local_position;
            let ways=.62*stone_noise(vec3(p.x,.16*p.y,p.z),170.)+.38*stone_noise(vec3(p.x,.22*p.y,p.z),560.);
            let ripple=stone_noise(vec3(p.x,.30*p.y+.34*climate.field.x,p.z),820.);
            film.x=wet*smoothstep(.40,.56,ways)*(1.-smoothstep(12.,30.,rock_away));
            skin=film.x*(.003+.010*ripple)*(1.-smoothstep(4.,9.,rock_away));
            craft_detail.b=mix(rock.rough,.16,film.x);
        }
        // Snow lies where a rock is flat enough, thick enough to hide its facets. It
        // stays in the hollows longest.
        let flat_=s.local_normal.y+.67*rock.tilt.y+.34*(stone_noise(s.local_position,60.)-.5);
        let least=mix(.95,.52,smoothstep(0.,.8,deposits.x));
        pad=smoothstep(0.,.15,deposits.x)*smoothstep(least-.06,least+.06,flat_);
        rock.tilt=(rock.tilt-rock.grit)*(1.-pad);
        film.x*=1.-pad;
        rock.relief=mix(rock.relief,.045+.03*stone_noise(s.local_position,90.),pad);
    }
    let squared=id<4 && !paved && (finish_code(s)&CITY)==0 && !use_finish(s,id);
    if squared {
        rock=hewn(s.local_position,s.local_normal.y,s.color.rgb,id,.7*max(length(dx),length(dy)));
        masonry=rock.color;
        craft_detail.b=rock.rough;
    }
    let iron=id==7 && is_iron(s.color.rgb);
    if iron {
        rock=forged(s.local_position,s.local_normal.y,s.color.rgb,.7*max(length(dx),length(dy)));
        masonry=rock.color;
        craft_detail.b=rock.rough;
    }
    let lain=mix(n,(u.view*vec4(0.,1.,0.,0.)).xyz,.6*pad);
    let broken=stone_face(normalize(lain+(u.view*vec4(rock.tilt*vec3(1.,1.,-1.),0.)).xyz),s.view_position,rock.relief,1.);
    craft_normal=select(craft_normal,broken,natural || squared || iron);
    let running=stone_face(n,s.view_position,skin,1.);
    if natural {craft_normal=normalize(mix(craft_normal,running,.8*film.x));}
    if climate.region_stone.w>0. && raw_craft(s)<11 && !squared && !iron {
        var dye=climate.region_stone.rgb;
        if id==5 { dye=climate.region_timber.rgb; }
        if id>=6 { dye=climate.region_accent.rgb; }
        if id==8 { dye=climate.region_canopy.rgb; }
        masonry=regional_color(masonry,dye,select(.77,.44,id==7 || id==10));
    }
    if use_finish(s,id) {
        let pigment=base.rgb/max(s.color.rgb,vec3(.015));
        let relief=base.a/s.color.a;
        let scale=select((.83+.38*s.color.rgb)*1.28,.86+.17*s.color.rgb,u.custom[0].z>.5);
        let finished=pigment*scale*mix(.87,1.11,relief)*mix(.42,1.,occlusion);
        let value=dot(finished,vec3(.2126,.7152,.0722));
        masonry=select(finished,masonry*clamp(vec3(.88)+mix(vec3(value),finished,.22)*.28,vec3(.88),vec3(1.15)),paved);
    }
    if living {
        let foot=exp(-.75*max(0.,s.local_position.y));
        let lush=.62*magma_noise(living_uv*.71)+.30*magma_noise(living_uv*2.3+4.7)+.36*foot-.10*s.local_normal.y;
        let cover=smoothstep(.44,.74,lush);
        let near=1.-smoothstep(9.,34.,length(s.view_position));
        let field=growth(living_uv);
        // Toward its edge only the strongest knots survive.
        let h=mix(.5*cover,smoothstep(mix(.42,.07,cover),mix(.46,.31,cover),field.x),near)*step(.001,cover);
        // Raise the pattern off the stone, 2 cm at its thickest.
        let slope=clamp(field.yz*h*near*.060,vec2(-1.4),vec2(1.4));
        let det=dot(dx,perp_y);
        let across=dot(slope,living_dx);
        let along=dot(slope,living_dy);
        craft_normal=normalize(mix(craft_normal,n,.7*h)-sign(det)*(across*perp_y+along*perp_x)/max(abs(det),1.e-9));
        let hue=clamp(magma_noise(living_uv*.31+7.3)*1.7-.35,0.,1.);
        let crown=mix(mix(vec3(.36,.075,.13),vec3(.62,.17,.10),smoothstep(0.,.5,hue)),vec3(.66,.40,.13),smoothstep(.5,1.,hue));
        // Tips are pale and worn; the stone between them stays damp.
        let tip=smoothstep(.27,.38,field.x)*near;
        let skin=mix(crown*.62,crown*1.12+vec3(.09,.07,.05),tip)*mix(.66,1.22,albedo.a);
        masonry*=mix(1.,.55,cover*(1.-h));
        masonry=mix(masonry,skin,.94*h);
        craft_detail.b=mix(craft_detail.b,.62,h);
        // It wakes as somebody comes near, in rings that run outward.
        let reach=length(s.position.xz-climate.wonder.zw);
        let ring=pow(.5+.5*sin(reach*2.1+1.3*lush-climate.field.x*2.6),5.);
        let awake=smoothstep(8.5,1.2,reach)*(.35+1.3*ring);
        let pore=cover*(1.-h)*smoothstep(.05,.26,field.x)*1.5;
        let dusk=mix(.25,1.,1.-climate.sun.w);
        growth_light=(vec3(.02,.66,.60)*pore*(.07+1.7*awake)+crown*tip*h*(.03+.75*awake))*dusk;
    }
    if (finish_code(s)&CITY)!=0 {
        if paved {
            let look=s.position-u.camera.xyz;
            let slant=look.xz*vec2(1.,sign(u.model[2].z))/max(-look.y,.05*length(look.xz)+.01);
            masonry=street(s.local_position.xz,apron,masonry,slant);
            if abs(s.position.y)<.18 {
                road_light=street_contacts(s.position.xz);
                if climate.contacts[0].z>.5 {
                    masonry*=1.-.63*street_rubber(s.position.xz,apron);
                }
            }
        } else {
            let code=finish_code(s)&31;
            if code>=24 {
                masonry=city_weave(s.uv,code,masonry,window_pixel);
            } else {
                masonry=city_stock(s.uv,s.color.rgb,window_pixel)*(1.-.25*f32(code>>3));
            }
            // Rugs and shelves are in rooms. Those are dark until one is there, and
            // it never snows in them.
            if code<=24 {
                deposits=vec2(0.);
                let left=1.-indoors(s.position);
                growth_light+=left*evening()*masonry*LAMP*.12;
                masonry*=1.-.7*left;
            }
        }
    }
    // A pane reflects the outside and transmits the light behind it.
    // Leave only a trace of tinted diffuse pigment on its surface.
    if id==10 && s.uv1.x<0. { masonry=s.color.rgb*.055; }
    let up=smoothstep(.21,.94,s.local_normal.y);
    // It fills the joints of a path.
    var frost=select(deposits.x*select(up,1.,paved)*select(1.,0.,id==12),pad,natural);
    if paved && deposits.x>0. {
        blown=spindrift(s.position.xz,max(length(dx),length(dy)))*up*smoothstep(0.,.2,deposits.x);
        frost=max(frost,.85*blown);
    }
    if id==8 && frost>.0 {
        // Powder rests on the ridges of overlapping sprays. The lower folds
        // shed it, exposing the dark needles even under a heavy snowfall.
        let p=s.local_position;
        let drift=magma_noise(2.7*(p.xz+vec2(.43,-.72)*p.y));
        let settle=s.local_normal.y+.42*(drift-.5)+.18*(albedo.a-.5);
        frost*=.14+.81*smoothstep(.69,1.04,settle);
    }
    if climate.house[1].w<0. && up>.67 {
        let floor=climate.house[1].z;
        let wall=min(s.position.xz-climate.house[0].xy,climate.house[0].zw-s.position.xz);
        let edge=min(wall.x,wall.y);
        let hero=s.position.xz-climate.wonder.zw;
        let contact=exp(-6.1*dot(hero,hero))*(1.-smoothstep(.06,.41,abs(s.position.y-floor)));
        let corner=exp(-2.45*abs(edge-.22))*step(0.,edge);
        masonry*=1.-.52*contact-.39*corner;
    }
    let rain=deposits.y*select(.09+.19*up,.20+.32*up,paved);
    if paved && deposits.y>0. {
        // Water covers the edge of a low stone, and stands in what is hollow about one. A
        // street is of one piece, and drained.
        let laid=s.uv2.y>0.;
        let high=select(.045,.125*(fract(s.uv2.y)-.1),laid)+.012*(crust-.5)+.006*(dust.a-.35);
        let deep=standing(s.position.xz,s.local_normal.y,deposits.y)-high;
        let dish=smoothstep(.58,.62,magma_noise(paver_p*select(1.1,2.6,laid))+.12*(crust-.5)+.16*(dust.a-.35)-.3*smoothstep(.45,.9,s.uv2.x));
        film=deposits.y*up*(1.-frost)*vec2(1.,max(smoothstep(0.,.004,deep),dish));
        masonry*=mix(vec3(1.),vec3(.62,.58,.50),up*(1.-exp(-45.*max(deep,0.))));
        film_tilt=dripped(s.position.xz,max(length(dx),length(dy)));
    }
    let burnt=burn(s.position,s.position);
    growth_light+=vec3(2.2,.29,.019)*burnt.y;
    masonry=scorched(mix(masonry*(1.-rain),snow_at(s,frost),frost),burnt.x);
    if paved || fresh {
        road_light.w=max(road_light.w,foot_contact(s.position)*up);
    }
    return vec4(masonry*(1.-road_light.w)*paw_shade(s.position),1.);
}
