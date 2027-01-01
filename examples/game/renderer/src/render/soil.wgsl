@group(1) @binding(5) var gravel_map:texture_2d<f32>;
@group(1) @binding(6) var gravel_sampler:sampler;
@group(1) @binding(7) var land_colors:texture_2d_array<f32>;
@group(1) @binding(8) var land_color_sampler:sampler;
@group(1) @binding(9) var land_shapes:texture_2d_array<f32>;
@group(1) @binding(10) var land_shape_sampler:sampler;
var<private> road_surface:vec2<f32>;
var<private> regional_soil:vec4<f32>;
var<private> cinders:vec2<f32>;
var<private> soil_weather:vec2<f32>;
// Shade and surface lighting run in the same fragment. Carry the gravel
// samples and water-relative height result into the lighting stage.
var<private> soil_stones:vec4<f32>;
var<private> soil_shore:f32;
// Slope of ripples and footprints in loose ground, and how loose it is.
var<private> loose_slope:vec3<f32>;
var<private> tyre_slope:vec3<f32>;
// How much of it is under water that rain left, and how the ripples there lean.
var<private> pool:vec3<f32>;

// Relief of bare rock, how much of the ground it is, and its roughness.
var<private> outcrop:vec3<f32>;
var<private> outcrop_tilt:vec3<f32>;
var<private> cobble:vec4<f32>;

fn river_mix(s:VertexOut)->vec4<f32>{
    let p=s.uv1*40.;
    let gravel=textureSample(gravel_map,gravel_sampler,p*.625);
    let chips=textureSample(gravel_map,gravel_sampler,p.yx*1.375+vec2(.52,.14));
    let layer=select(gravel,chips.yxzw,chips.z>gravel.z*1.54+.12);
    return layer;
}
fn riparian_at(s:VertexOut,h:f32)->f32{
    // Dry mineral deposits extend higher on vertical cut banks.
    let steep=1.-smoothstep(.64,.98,s.local_normal.y);
    return 1.-smoothstep(.024,.213+.152*steep,h);
}
// The existing subpixel fade reaches its mean before distant grains are
// visible. Do not generate the noise at all when its contribution is zero.
fn soil_grain(q:vec3<f32>,size:f32,share:f32)->f32{
    if share<=0. {return .5;}
    return mix(.5,stone_noise(q,size),share);
}
// Wind ripples: a long climb and a short drop. Wave numbers divide the 1280 m
// phase lattice, so the pattern is continuous across it.
// Returns the height and the slope along the wind.
fn ripples(p:vec2<f32>)->vec2<f32>{
    let k=vec2(23.561945,9.424778);
    let sway=sin(dot(p,vec2(1.374447,.589049)));
    let bend=2.3*sin(dot(p,vec2(.417243,-.981748))+1.3*sway)+1.2*sin(dot(p,vec2(-2.208932,2.748894))+1.7*sway);
    let phase=fract((dot(p,k)+bend)*.159154943);
    let height=smoothstep(0.,.70,phase)*smoothstep(1.,.70,phase);
    return vec2(height,smoothstep(0.,.35,phase)*smoothstep(.74,.60,phase)-2.1*smoothstep(.70,.82,phase)*smoothstep(1.,.90,phase));
}
// Dry sand: pale grains of quartz among brown ones and a few black. The wind carries the
// light ones up the ripples, and the heavy dark ones stay in the troughs.
fn sand_grains(p:vec2<f32>,pixel:f32,mottling:f32,crest:f32,near:f32)->vec3<f32>{
    let q=vec3(p.x,17.,p.y);
    let drift=stone_noise(q,56.);
    let clump=soil_grain(q.zyx,1000.,1.-smoothstep(.010,.035,pixel));
    let grain=soil_grain(q,8000.,1.-smoothstep(.0015,.005,pixel));
    let light=.38+.22*crest+.18*(drift-.5)+.06*mottling+.34*(clump-.5)+.60*(grain-.5);
    let tone=mix(vec3(.232,.155,.097),vec3(.548,.420,.288),clamp(light+.12,0.,1.));
    var black=0.;
    if pixel<.004 {
        black=smoothstep(.80,.90,stone_noise(vec3(p.y,31.,p.x),6000.)+.08*(1.-crest))*(1.-smoothstep(.0015,.004,pixel));
    }
    return tone*(1.-(.6-.47*near)*black);
}
// Round stones packed in a stream bed, `n` to 40 m: slope, height above the
// gravel and a random number of the stone. Up a `bank` they get `rare`: its height above
// the water, how much that changes in a metre, and how many more there are in the water.
// The height at the middle of a stone counts, or it would be cut in two.
fn cobbles(p:vec2<f32>,n:f32,rare:f32,bank:vec4<f32>)->vec4<f32>{
    let q=p*n*.025;
    let base=floor(q);
    var best=vec4(0.);
    for(var k=0;k<9;k++){
        let i=base+vec2(f32(k%3),f32(k/3))-1.;
        let r=stone_cell(vec3(i.x,11.,i.y),n);
        let d=q-i-.5-.6*(r.xy-.5);
        let wet=1.-smoothstep(-.02,.30,bank.x-dot(bank.yz,d)*40./n);
        let there=smoothstep(0.,.10,r.z-rare+bank.w*wet);
        if there<=0. {continue;}
        let turn=6.2832*fract(r.x*7.3+r.y);
        let way=vec2(cos(turn),sin(turn));
        let size=(.34+.30*fract(r.z*13.7))*there;
        let e=vec2(dot(d,way),dot(d,vec2(-way.y,way.x))*1.45)/size;
        let inside=1.-dot(e,e);
        if inside<=0. {continue;}
        let h=sqrt(inside)*size;
        if h>best.z {
            let g=vec2(e.x,e.y*1.45)/max(sqrt(inside),.35);
            best=vec4(g.x*way+g.y*vec2(-way.y,way.x),h,fract(r.x*3.1+r.z*5.7));
        }
    }
    return best;
}
// How much of a place is hidden by what has come down from the rock above.
var<private> strewn:f32;
// Pieces of rock of three sizes, the larger ones on top and fewer of them, where there is
// so much `rubble`. `q` is in the room, in metres.
fn splinters(q:vec3<f32>,code:vec2<f32>,rubble:f32,pixel:f32,away:f32)->Stone{
    var stone:Stone;
    stone.rough=.9;
    strewn=smoothstep(.12,.55,rubble);
    var whence=.5;
    var tone=.8;
    for(var k=0;k<3;k++){
        let n=array(620.,290.,150.)[k];
        let wide=40./n;
        let seen=1.-smoothstep(.2*wide,.6*wide,pixel);
        if seen<=0. {continue;}
        var at=q.zxy;
        if k==1 {at=q+vec3(3.,5.,1.);}
        if k==2 {at=q.yzx+vec3(7.,2.,9.);}
        let piece=stone_blocks(at,n);
        // Whole ones lie at the edge too.
        if k==0 {strewn=mix(strewn,step(.35,rubble+.45*(piece.y-.5)),seen);}
        else if piece.y<1.-array(1.,.40,.15)[k]*rubble {continue;}
        else {strewn=max(strewn,seen);}
        whence=mix(whence,piece.z,seen);
        // Little light reaches down beside a piece.
        let rim=smoothstep(.02,.20,piece.x);
        tone=mix(tone,(.70+.60*piece.w)*(.28+.72*rim),seen);
        stone.relief=mix(stone.relief,wide*(.25*f32(k)+.30*rim),seen);
        stone.tilt=mix(stone.tilt,(piece.yzw-.5)*1.3,seen);
    }
    let grit=stone_grit(q,away);
    // Each broke from a bed of its own, and dust has settled on all.
    var rock=stone_bed(vec3(q.x,30.*whence,q.z),code,0.).rgb;
    if rock_kind(code)==GRANITE {granite_crystals(q+3.*whence,away,&rock);}
    let dust=(.045+dot(rock,vec3(.30,.59,.11)))*vec3(1.05,.92,.76);
    stone.color=mix(rock,dust,.45)*tone*(.86+.5*grit.x);
    stone.grit=.012*grit.yzw;
    return stone;
}
// What an old wood has shed, piece upon piece: the colour on top, how that leans, and
// how high it lies in thicknesses of a leaf. That every piece comes to rest on those
// before it, and is the more rotten the longer it has lain, is from MapSynth
// (https://github.com/xirtus/Mapsynth).
struct Litter{
    color:vec3<f32>,
    tilt:vec2<f32>,
    lies:f32,
}
// One leaf in most cells of layer `k`, `few` of them empty, and as `fresh` as that.
// The last before they end are small, so that none is cut through.
fn drop_leaf(on:Litter,p:vec2<f32>,k:i32,few:f32,fresh:f32)->Litter{
    // Turns that keep whole metres of the phase lattice.
    let turned=array<vec2<f32>,5>(vec2(1.,0.),vec2(.6,.8),vec2(-.8,.6),vec2(.28,-.96),vec2(-.96,-.28))[k];
    let q=vec2(dot(p,turned),dot(p,vec2(-turned.y,turned.x)))*(6.+.5*f32(k))+f32(k)*3.7;
    let r=stone_cell(vec3(floor(q.x),23.+f32(k),floor(q.y)),4096.);
    let there=smoothstep(0.,.10,r.z-few);
    if there<=0. {return on;}
    var litter=on;
    let old=fract(r.y*17.3+r.x*3.1);
    let a=r.x*6.2832;
    let way=vec2(cos(a),sin(a));
    let o=fract(q)-.5-.30*(r.xy-.5);
    let l=vec2(dot(o,way),dot(o,vec2(-way.y,way.x)))/((.27+.10*old)*there);
    // An oak's: lobes, wider towards the tip, and a stalk.
    let run=clamp(l.x,-1.,1.);
    let wide=.56*sqrt(1.-run*run)*(1.+.25*run)*(1.-.30*pow(abs(sin(run*7.5+.6)),1.5));
    let edge=max(wide,.035*step(l.x,-.8)*step(-1.35,l.x))-abs(l.y);
    // It keeps the light from what lies next to it.
    litter.color*=mix(1.,.50+.50*smoothstep(0.,.30,-edge),step(abs(l.x),1.15)*step(edge,0.));
    if edge<=0. {return litter;}
    let rib=max(smoothstep(.055,.02,abs(l.y)),.6*smoothstep(.10,.03,abs(fract(run*3.6-abs(l.y)*2.4)-.5)));
    var c=mix(vec3(.260,.125,.058),vec3(.390,.245,.115),r.y);
    let turning=mix(mix(vec3(.600,.330,.050),vec3(.560,.190,.040),step(.45,r.y)),vec3(.370,.070,.030),step(.82,r.y));
    c=mix(c,turning,smoothstep(.25,.75,fresh+.5*(old-.5)));
    // What dried first curled up, and what lies long is nearly earth.
    c*=(.60+.50*old)*mix(1.,.72,smoothstep(.16,.0,edge)*(1.-fresh))*(1.+.35*rib);
    litter.color=c;
    let curl=.5+1.1*old;
    litter.tilt=way*(.35*(r.y-.5)+.25*run*curl)*turned.x+(vec2(-way.y,way.x)*(1.5*curl*l.y-.45*sign(l.y)*rib));
    litter.tilt=litter.tilt.x*turned+litter.tilt.y*vec2(-turned.y,turned.x);
    litter.lies+=1.;
    return litter;
}
// Twigs as thick as a pencil, most of them no longer than a foot.
fn drop_twig(on:Litter,p:vec2<f32>,few:f32)->Litter{
    var litter=on;
    let q=p*2.5;
    for(var k=0;k<4;k++){
        let i=floor(q-.5)+vec2(f32(k&1),f32(k>>1));
        let r=stone_cell(vec3(i.x,31.,i.y),4096.);
        let there=smoothstep(0.,.10,r.z-few);
        if there<=0. {continue;}
        let a=r.x*6.2832;
        let way=vec2(cos(a),sin(a));
        let o=q-i-.5-.5*(r.yz-.5);
        let along=dot(o,way);
        let long=(.22+.30*r.y)*there;
        // They grew in short straight pieces.
        let bent=dot(o,vec2(-way.y,way.x))+.13*abs(fract(along*2.3+r.y*5.)-.5)-.05*abs(fract(along*6.1+r.x*7.)-.5)-.04;
        let thick=(.005+.008*r.y)*2.5*(1.-.45*along/long);
        // A side shoot, which is thinner.
        let fork=bent-.55*max(along-.05,0.);
        let onto=along<long*.7 && abs(fork)+.4*thick<abs(bent);
        let far=select(abs(bent),abs(fork)+.4*thick,onto);
        if abs(along)>long || far>thick+.06 {continue;}
        if far>thick {litter.color*=mix(.6,1.,(far-thick)/.06); continue;}
        let round=select(bent,fork/.6,onto)/thick;
        litter.color=mix(vec3(.120,.085,.060),vec3(.330,.285,.225),fract(r.y*7.7))*(1.-.45*round*round);
        litter.tilt=vec2(-way.y,way.x)*1.3*round;
        litter.lies+=1.;
    }
    return litter;
}
// Dry stalks as thick as a match. Seen from further off than that, one still tints the
// pixel that it is in.
fn drop_straw(on:Litter,p:vec2<f32>,k:i32,few:f32,pixel:f32)->Litter{
    let turned=array<vec2<f32>,5>(vec2(1.,0.),vec2(.6,.8),vec2(-.8,.6),vec2(.28,-.96),vec2(-.96,-.28))[k];
    let scale=6.+.5*f32(k);
    let q=vec2(dot(p,turned),dot(p,vec2(-turned.y,turned.x)))*scale+f32(k)*3.7;
    let r=stone_cell(vec3(floor(q.x),71.+f32(k),floor(q.y)),4096.);
    let there=smoothstep(0.,.10,r.z-few);
    if there<=0. {return on;}
    var litter=on;
    let a=r.x*6.2832;
    let way=vec2(cos(a),sin(a));
    let o=fract(q)-.5-.24*(r.xy-.5);
    let along=dot(o,way);
    let across=dot(o,vec2(-way.y,way.x))+(r.y-.5)*along*along;
    let long=(.22+.26*fract(r.y*5.3))*there;
    if abs(along)>long {return on;}
    let wide=pixel*scale;
    let thick=(.010+.012*r.y)*(1.2-.6*along/long);
    let far=abs(across)-thick;
    let cover=clamp(.5-far/wide,0.,1.)*min(1.,2.*thick/wide);
    litter.color*=1.-.42*(1.-smoothstep(0.,.030,far))*(1.-cover);
    if cover<=0. {return litter;}
    let round=clamp(across/thick,-1.,1.);
    let dry=mix(vec3(.330,.268,.180),vec3(.640,.555,.400),fract(r.y*7.7))*(1.-.30*round*round);
    litter.color=mix(litter.color,dry,cover);
    let lean=vec2(-way.y,way.x)*1.2*round;
    litter.tilt=mix(litter.tilt,lean.x*turned+lean.y*vec2(-turned.y,turned.x),cover);
    litter.lies=max(litter.lies,cover);
    return litter;
}
// What lies on `earth`, of which the wood has covered so much as `shed`.
// Of moss come how much there is, its pigment, and which way its clumps lean.
fn fallen(earth:vec3<f32>,shed:f32,p:vec2<f32>,moss:f32,pigment:vec3<f32>,clumps:vec2<f32>,near:f32,pixel:f32)->Litter{
    // Autumn lays new ones over the moss. In summer few do.
    let autumn=min(climate.grass.y*7.,1.);
    let season=max(autumn,min(climate.grass.z*2.,1.));
    let brown=mix(vec3(.150,.085,.044),vec3(.300,.140,.045),.6*season);
    let mean=mix(earth,mix(brown,pigment,moss*(1.-.55*season)),shed);
    var litter=Litter(mean,vec2(0.),0.);
    if near<=0. {return litter;}
    let humus=vec3(.090,.058,.036)*(.6+.8*stone_noise(vec3(p.x,0.,p.y),900.));
    litter.color=mix(earth,humus,shed);
    for(var k=0;k<3;k++){litter=drop_leaf(litter,p,k,mix(1.,.16,shed),0.);}
    let grown=moss*shed;
    var shoots=vec3(0.,0.,.5);
    let singly=1.-smoothstep(.002,.006,pixel);
    if grown*singly>0. {shoots=mix(shoots,moss_shoots(p),singly);}
    litter.color=mix(litter.color,pigment*(.10+1.8*shoots.z),grown);
    litter.tilt=mix(litter.tilt,shoots.xy+clumps,grown);
    litter.lies=mix(litter.lies,.7,grown);
    if pixel<.02 {litter=drop_twig(litter,p,mix(1.,.45,shed));}
    for(var k=3;k<5;k++){litter=drop_leaf(litter,p,k,mix(1.,mix(.86,.30,season),shed),autumn);}
    litter.color=mix(mean,litter.color,near);
    litter.tilt*=near;
    litter.lies=min(litter.lies,1.)*near;
    return litter;
}
// Short blades of grass lying across one another, 4 mm wide: how far up the topmost
// one is seen, 0 between them to 1 at a tip.
fn sward(p:vec2<f32>)->f32{
    var top=0.;
    for(var k=0;k<4;k++){
        let turned=array<vec2<f32>,4>(vec2(1.,0.),vec2(.6,.8),vec2(-.8,.6),vec2(.28,-.96))[k];
        let q=vec2(dot(p,turned),dot(p,vec2(-turned.y,turned.x)))*(10.+1.5*f32(k))+f32(k)*3.7;
        let tuft=stone_cell(vec3(floor(q.x),41.+f32(k),floor(q.y)),4096.);
        let a=tuft.x*6.2832;
        let o=fract(q)-.5;
        let l=vec2(o.x*cos(a)+o.y*sin(a),o.y*cos(a)-o.x*sin(a));
        let row=(l.y+.12*(tuft.y-.5)*sin(l.x*5.+tuft.z*6.))*25.;
        let r=fract(sin(floor(row)*12.9898+tuft.y*78.233)*43758.5453);
        let t=(l.x+.6)/(.35+.75*r);
        let across=abs(2.*fract(row)-1.);
        if t>1. || across>1.-t*t*t {continue;}
        let whole=1.-smoothstep(.34,.5,max(abs(o.x),abs(o.y)));
        top=max(top,(.25+.45*t+.3*r)*(1.-.35*across)*whole);
    }
    return top;
}
var<private> cut_relief:vec4<f32>;
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let p=s.uv1*40.;
    let pixel=max(length(dpdx(p)),length(dpdy(p)));
    let rock_away=stone_away(s.position);
    let detail=1.-smoothstep(9.,32.,length(s.view_position));
    let soil=textureSample(color_map,color_sampler,p.yx*.675+vec2(.35,.07)).r;
    let fine=textureSample(color_map,color_sampler,p*1.75).r;
    let grain=clamp(soil*.53+fine*.47,.6,1.);
    let warp=textureSample(color_map,color_sampler,p*.075).r;
    let streak=sin(dot(p,vec2(.785398,1.570796)))+sin(dot(p,vec2(.942478,-.471239)));
    let mottling=clamp((warp-.86)*5.+.25*streak,-1.,1.);
    let bank=shore_sample(s.uv1);
    let height=s.position.y-climate.ground.w-water_stage(s.uv1).x;
    let shore=riparian_at(s,height);
    soil_shore=shore;
    let settled=deposition(s.position);
    let rain_soaked=max(shore_atmospheric_wetness(s.uv1),settled.y*.84);
    let wet=max(rain_soaked,max(bank.x*.94,shore*.52));
    // Exposed shelves lose their thin coat first, leaving wind-carved
    // drifts in the lee. The wet line follows the current pool elevation.
    let lee=smoothstep(.51,.97,s.local_normal.y+.13*dot(s.local_normal.xz,vec2(.87,-.49)));
    let drift=.14*mottling+(grain-.846)*.8+.05*streak;
    let line=smoothstep(.006,.165,height+drift*.08);
    var frost=smoothstep(.19,.89,settled.x+drift)*line*(.41+.59*lee);
    let stones=river_mix(s);
    soil_stones=stones;
    let flecks=smoothstep(.012,.39,stones.z)*(.26+.65*shore)*smoothstep(-1.,.03,mottling+shore)*detail;
    let quartz=mix(vec3(.067,.049,.036),vec3(.55,.48,.34),stones.w);
    let detritus=vec3(.36,.254,.153)*(.55+soil*.48+.29*mottling);
    let pigment=mix(base.rgb,detritus,shore*.53);
    let occlusion=clamp(2.*stones.w,.48,1.);
    let relief=clamp(1.+detail*(grain-.857)*2.75,.56,1.29);
    // A thin organic layer breaks into warm, exposed aggregate on the
    // same scale as the ground relief. Keep the biome's vertex tint.
    let mineral=smoothstep(-.40,.70,mottling+(soil-.86)*2.2);
    let loam=vec3(.126,.084,.050)*(1.+.22*mottling);
    let exposed_earth=mix(loam,vec3(.30,.201,.116),mineral);
    let mixed_earth=mix(pigment,exposed_earth,.16*(1.-shore)*(.52+.48*lee));
    let earth=mix(mixed_earth*mix(1.,occlusion,.55*detail),quartz,flecks);
    // The marine contribution to the vertex pigment follows the static
    // saltwater survey. Draw the wet fringe at the routed water height.
    // Small random variations break up the glossy meniscus on rough ground.
    let saline=clamp(s.color.a-1.,0.,1.);
    // By a pond or a brook the soil is soaked for a hand's breadth.
    let fresh=1.-smoothstep(.02,.22,saline);
    let soaked=fresh*(1.-smoothstep(.02,.115,height+.030*mottling+.30*(grain-.86)));
    let ridge=.047*mottling+.09*(soil-.8)+.04*(warp-.75);
    let shore_height=s.position.y-climate.ground.w;
    let pale=smoothstep(.03,.66,saline)*smoothstep(-1.32,-.24,shore_height)
        *(1.-smoothstep(.27,.62,shore_height+ridge))*smoothstep(.61,.88,s.local_normal.y);
    let swash=height+.033*mottling+.12*(grain-.86);
    let film=max(bank.x,1.-smoothstep(.01,.072,swash))*pale;
    let face=normalize(s.normal);
    let eye=normalize(-s.view_position);
    let gleam=pow(clamp(1.-abs(dot(face,eye)),0.,1.),3.);
    let wet_sky=climate.haze.rgb*film*(.08+.54*gleam)*smoothstep(-.04,.015,swash);
    let damp_pockets=smoothstep(-.46,.78,mottling+(warp-.85)*2.8);
    let damp_variation=wet*(.84+.28*damp_pockets);
    var inland=earth*(1.09+.13*mottling-.33*damp_variation)*relief;
    if climate.region_stone.w>0. {
        // The UV domain includes whole room offsets. Use 19 wraps per
        // room so the authored soil also meets exactly on shared edges.
        let at=s.uv1*19.+vec2(.43,-.19)*mottling*.13;
        let dust=textureSample(land_colors,land_color_sampler,at,22);
        regional_soil=textureSample(land_shapes,land_shape_sampler,at,22);
        let tint=regional_color(inland,climate.region_earth.rgb,.77);
        let fleck=clamp(dust.rgb*2.4+vec3(.14),vec3(.42),vec3(1.53));
        let contact=.78+.22*regional_soil.w;
        let grain_gain=mix(.91,1.14,dust.a);
        inland=tint*mix(vec3(1.),fleck*contact*grain_gain,climate.region_stone.w*.65);
    }
    // Across the blade fade the ground carries the same tufts. Average
    // out the individual shoots, retaining the larger patches and litter.
    // Only the green fraction of the surveyed soil can turn to thatch.
    let turf=smoothstep(.012,.114,s.color.g-.81*s.color.r)*smoothstep(mix(.10,.04,fresh),mix(.34,.15,fresh),height);
    if turf>0. {
        // Further off only the tufts are seen, and then their mean.
        var blades=.5;
        if pixel<.05 {
            let tufts=.05+.55*stone_noise(vec3(p.x,2.,p.y),450.)+.35*stone_noise(vec3(p.x,6.,p.y),1400.);
            blades=mix(tufts,.5,smoothstep(.02,.05,pixel));
        }
        if pixel<.006 {blades=mix(sward(p),blades,smoothstep(.002,.006,pixel));}
        let phase=s.uv1/32.;
        let canopy=grass_canopy(phase,clamp(s.uv2,vec2(0.),vec2(1.)),height,settled.y,climate.grass,.5);
        let straw=mix(canopy.cured,1.,grass_straw_tint(grass_bleaching(canopy,.5)));
        let dry=mix(straw,1.,canopy.litter);
        let beyond=smoothstep(6.,26.,length(s.view_position));
        var straw_cover=1.;
        if cinematic() {
            // Continue the live blade distribution into the soil, using the
            // same absolute world phase. Fade fine clump detail at distance
            // before its edges can flicker at subpixel scale.
            var bunch=.5;
            var tuft=.5;
            if pixel<.14 {bunch=mix(grass_noise(phase,2048u),.5,smoothstep(.055,.14,pixel));}
            if pixel<.055 {tuft=mix(grass_noise(phase,5304u),.5,smoothstep(.020,.055,pixel));}
            let pattern=grass_pattern(phase,bunch,tuft,height);
            let gaps=1.-smoothstep(.07,.45,pattern.cover);
            let exposed=regional_color(mix(exposed_earth,earth,.22),climate.region_earth.rgb,.60);
            inland=mix(inland,exposed*relief*(1.-.34*damp_variation),.90*turf*gaps);
            let green=regional_color(dot(s.color.rgb,vec3(.213,.715,.072))*vec3(.61,1.01,.39),climate.region_canopy.rgb,.72);
            let roots=mix(.84,.36,pattern.cover);
            let shadow=mix(roots,1.,beyond);
            let growth=mix(.13,.86,smoothstep(.08,.85,pattern.cover));
            inland=mix(inland,green*shadow*(.35+1.3*blades)*relief*(1.+.1*mottling)*(1.-.33*damp_variation),growth*turf);
            // Up close the gaps show soil. As the blades fade, the turf
            // carries the colour of the whole stand, including dry stems.
            straw_cover=mix(growth,1.,beyond);
        } else {
            let green=regional_color(dot(s.color.rgb,vec3(.213,.715,.072))*vec3(.75,1.14,.30),climate.region_canopy.rgb,.72);
            // Near the eye the ground lies in the shade of its blades, also where they leave a gap.
            let shadow=mix(.42,1.,beyond);
            inland=mix(inland,green*shadow*(.35+1.3*blades)*relief*(1.+.1*mottling)*(1.-.33*damp_variation),.8*turf);
        }
        let light=dot(inland,vec3(.24,.68,.08));
        let thatch=light*mix(vec3(1.32,.85,.35),vec3(1.66,1.15,.54),canopy.clump);
        inland=mix(inland,thatch,turf*dry*straw_cover*(1.-.22*detail));
    }
    // Dunes: ripples combed by the prevailing wind, and grains that flash as
    // the eye passes.
    let dune=clamp(1.-s.color.a,0.,1.)*(1.-.8*wet);
    let mud=.7*(1.-turf)*smoothstep(.40,.75,max(wet,.92*soaked))*smoothstep(-.01,.02,height);
    let give=max(max(dune,settled.x),mud);
    loose_slope=vec3(0.,0.,give);
    var pressed=Tread(vec2(0.),0.,0.,0.);
    if give>.05 && length(s.view_position)<30. {
        let sinks=max(max(.055*settled.x,.030*dune),.026*mud);
        let crumbs=.6*stone_noise(vec3(p.x,4.,p.y),700.)+.4*stone_noise(vec3(p.x,8.,p.y),2100.);
        pressed=tread(s.position,s.position-u.camera.xyz,s.local_normal,sinks,crumbs,1.-smoothstep(.004,.014,pixel));
        loose_slope=vec3(pressed.slope,give);
    }
    var crust=0.;
    if dune>.01 {
        let close=1.-smoothstep(7.,24.,length(s.view_position));
        // On the level the wind took what was loose, and rain left a crust of crumbs.
        crust=smoothstep(.40,.56,stone_noise(vec3(p.x,53.,p.y),14.)+.8*(warp-.86))
            *smoothstep(.985,.997,s.local_normal.y);
        let wave=ripples(p);
        let calm=(1.-pressed.turned)*close*dune*(1.-crust);
        loose_slope=vec3(loose_slope.xy+vec2(.928,.371)*wave.y*.17*calm,loose_slope.z);
        let near=1.-smoothstep(.00072,.0024,pixel);
        var tone=sand_grains(p,pixel,mottling,wave.x*calm,near);
        if crust>0. && pixel<.09 {
            let lump=stone_waves(vec3(p.x,59.,p.y),260.);
            let crumb=stone_waves(vec3(p.x,61.,p.y),1100.);
            let large=crust*(1.-smoothstep(.03,.09,pixel));
            let small=crust*(1.-smoothstep(.007,.022,pixel));
            loose_slope=vec3(loose_slope.xy+(.016*large*lump.yw+.0075*small*crumb.yw)*(1.-pressed.turned),loose_slope.z);
            tone*=(1.+.36*large*(lump.x-.5))*(1.+.62*small*(crumb.x-.5));
        }
        let spark=fract(sin(dot(floor(p*46.),vec2(12.9898,78.233)))*43758.5453);
        let angle=dot(normalize(s.view_position),vec3(3.,5.,2.))*.7;
        var flash=step(.998,fract(spark+angle));
        var grains=tone;
        if pixel<.0024 {
            // At paw height a whole glint cell can cross a print.
            // Resolve the reflection on a single grain of quartz.
            let cell=p*720.;
            let chip=stone_cell(vec3(floor(cell.x),47.,floor(cell.y)),28800.);
            let offset=fract(cell)-.5-.54*(chip.xy-.5);
            let spread=1.-smoothstep(.002,.075,dot(offset,offset));
            let facet=1.-smoothstep(.002,.037,abs(fract(chip.z+angle)-.5));
            let fleck=1.-smoothstep(.06,.215,chip.y);
            flash=mix(flash,spread*facet,near);
            grains*=1.+near*(.16*(chip.z-.5)+spread*(.93*(chip.x-.5)-.604*fleck));
        }
        let desert=grains+vec3(1.,.86,.62)*flash*close*climate.solar.w*.4*min(1.,.0015/pixel);
        inland=mix(inland,desert*(1.-.42*damp_variation),dune);
    }
    // Compacted earth follows actual pavers, with a ragged loose-gravel
    // margin that blends back into the local ground under the tufts.
    // Terrain is also the joint under every paver. Let the water and soil
    // gradients win as the road descends to a landing.
    let behind_shore=(1.-smoothstep(.045,.67,pale))*smoothstep(.032,.275,height+ridge*.61);
    var verge=0.;
    var burnable=burn_data[0]!=0u && height>0.;
    if behind_shore>.002 || burnable {
        let point=verge_point(s.position.xz*vec2(1.,-1.));
        let page=verge_page(point.room);
        if behind_shore>.002 {
            verge=verge_profile(point,page,verge_side(point.local));
        }
        // The noisy edge of a hot verge may reach the compacted shoulder.
        // Its interpolation must never light a joint under a paving stone.
        if burnable {burnable=verge_core(page,point.local)!=255u;}
    }
    road_surface=vec2(0.);
    if verge>0. {
        let broken_edge=(.20*mottling+.71*(fine-.85)+.23*(soil-.84))*(1.-smoothstep(.62,.99,verge));
        let shoulder=smoothstep(.21,.89,verge+broken_edge)*smoothstep(.0,.34,verge)*behind_shore;
        let packed=smoothstep(.52,.95,verge);
        let crumbs=smoothstep(.045,.36,stones.z)*
            smoothstep(-.59,.55,mottling+.20*(stones.w-.48))*detail;
        let loose=mix(vec3(.167,.135,.082),vec3(.32,.26,.16),mineral);
        let compact=mix(vec3(.14,.111,.068),vec3(.205,.17,.106),mineral);
        let grit=mix(loose,compact,packed);
        let chips=mix(vec3(.169,.140,.106),vec3(.61,.49,.31),stones.w);
        let pebbles=clamp((.3+.78*crumbs)*smoothstep(.025,.24,stones.z)*detail*(1.-.18*packed),0.,1.);
        let earth_contact=mix(1.,occlusion,.43*detail);
        var shoulder_color=mix(grit*relief*earth_contact,chips,pebbles);
        let clumps=smoothstep(.34,.81,mottling+2.1*(fine-.85)+.44*warp)*
            (1.-smoothstep(.58,.95,verge))*smoothstep(.06,.28,verge);
        let moss=mix(vec3(.089,.094,.035),vec3(.173,.174,.065),mineral);
        shoulder_color=mix(shoulder_color,moss*earth_contact,clumps*(.73+.23*damp_variation));
        shoulder_color=regional_color(shoulder_color,climate.region_earth.rgb,.27);
        // Where all is sand, that was trodden down.
        shoulder_color=mix(shoulder_color,inland*mix(.92,.74,packed),.8*dune);
        let settled_dust=mix(shoulder_color,inland,.15+.21*shore);
        inland=mix(inland,settled_dust*(1.-.33*damp_variation)*(1.-.30*packed),shoulder);
        road_surface=vec2(shoulder,pebbles+(.18+.17*detail)*(1.-packed));
    }
    // Mineral traces from the current and earlier shoreline breaks leave
    // intermittent ochre and grey bands rather than one uniform meniscus.
    // Their elevation follows the measured bank while the debris beds
    // and exposed stone vary horizontally in the physical world.
    let tide=exp(-abs(height-.085+ridge*.57)*27.);
    let high_tide=exp(-abs(shore_height-.28+ridge*1.25)*23.);
    let stains=(.29*tide+.23*high_tide)*smoothstep(-.68,.62,mottling);
    let dunes=.94+.075*mottling+.15*(grain-.75);
    let mica=smoothstep(.10,.52,stones.z)*detail*(.26+.52*(1.-wet));
    var calcite=vec3(0.);
    if pale>0. {calcite=mix(1.12*sand_grains(p,pixel,mottling,.5,0.),vec3(.33,.25,.19),.40*mica+stains);}
    // The surveyed ground pigment distinguishes scoured mineral patches,
    // weathered rock and sheltered turf on each foundation. Retain it in
    // the shell sand instead of painting every island the same colour.
    let substrate=clamp(s.color.rgb*1.17,vec3(.12),vec3(1.));
    let deposited=mix(calcite,substrate,.35+.20*smoothstep(-.45,.55,mottling));
    let incline=1.-smoothstep(.865,.985,s.local_normal.y);
    let weathered=incline*smoothstep(-.48,.065,shore_height)*(.35+.65*smoothstep(-.48,.48,mottling));
    let layering=sin(shore_height*38.+mottling*1.85+soil*3.1);
    let laminations=.82+.18*smoothstep(-.75,.65,layering);
    let stone=mix(substrate,vec3(.39,.34,.28),.42)*laminations;
    let shore_material=mix(deposited,stone,weathered*.82);
    let damp=clamp(1.-.38*film-.16*wet,.49,1.);
    let contact=mix(.56,1.,smoothstep(.10,.57,s.color.r));
    let beach=regional_color(shore_material,climate.region_earth.rgb,.30);
    let sand=mix(inland,beach*dunes*damp*contact+wet_sky,pale);
    // The retreating bore pins foam on an exposed bank while the liquid
    // sheet takes its remaining bubbles downstream. Let the stored film
    // and foam fade independently, breaking the metre-scale samples into
    // irregular fine patches instead of a solid white band.
    let exposed=smoothstep(-.015,.026,height);
    let bubbles=smoothstep(.86,.96,fine+.04*bank.y+.035*mottling);
    let stranded=bank.y*exposed*(.12+.88*bubbles)*.44*(1.-fresh);
    let frozen=clamp(.67*bank.y+.39*bank.z,0.,1.);
    let foam=mix(stranded,frozen,bank.w);
    var ground=mix(sand*mix(1.,mix(.72,.46,smoothstep(-.06,0.,height)),soaked),vec3(.82,.94,.92),foam);
    // Fresh water rolls its stones round. They lie thickest under it and
    // thin out up the bank.
    cobble=vec4(0.);
    let bed=(1.-smoothstep(-.02,.30,height+.10*mottling))*(1.-smoothstep(.02,.22,saline))*(1.-smoothstep(26.,44.,length(s.view_position)));
    if bed>.01 {
        let steep=vec2(-s.local_normal.x,s.local_normal.z)/max(s.local_normal.y,.3);
        let slope=vec4(height+.10*mottling,steep,.86*smoothstep(-.75,.35,mottling));
        let big=cobbles(p+.12*mottling,72.,1.27,slope);
        var small=cobbles(p.yx+vec2(3.1,7.7),200.,1.12,slope.xzyw);
        var rise=.07*small.z;
        // Gravel lies between them.
        if small.z<=0. && pixel<.02 {
            small=cobbles(p+vec2(5.3,1.9),560.,.92,slope);
            rise=.03*small.z;
        }
        if big.z>.02 {rise=.20*big.z;}
        let one=select(small*vec4(1.,1.,.36,1.),big,big.z>.02);
        if one.z>0. {
            let cool=mix(vec3(.17,.185,.20),vec3(.44,.45,.44),fract(one.w*7.1));
            let warm=mix(vec3(.30,.20,.14),vec3(.60,.50,.38),fract(one.w*11.3));
            var pebble=mix(cool,warm,step(.55,one.w));
            pebble=mix(pebble,vec3(.46,.445,.41),step(.95,one.w));
            pebble*=(.80+.28*grain+.20*(stones.w-.5))
                // What stands out of the water is dry on top.
                *mix(.50,1.,smoothstep(.030,.065,height+rise+.02*mottling));
            let edge=smoothstep(0.,.13,one.z);
            ground=mix(ground*mix(.45,1.,edge),pebble,edge);
            cobble=vec4(one.xy,edge,one.w);
        } else {
            ground*=mix(1.,.62,bed);
        }
    }
    // An old wood sheds its leaves on the earth between moss and paths.
    var shed=wooded(s.position)*smoothstep(.03,.20,height+.08*mottling)*(1.-.8*road_surface.x);
    var litter=Litter(vec3(0.),vec2(0.),0.);
    if shed>0. {
        let near=1.-smoothstep(12.,26.,length(s.view_position));
        let damp_=stone_noise(vec3(p.x,3.,p.y),20.)*.7+.3*stone_noise(vec3(p.x,9.,p.y),90.);
        let moss=smoothstep(.50,.60,damp_+.10*(grain-.86)*5.);
        let tuft=stone_waves(vec3(p.x,1.,p.y),1100.);
        let green=mix(vec3(.050,.088,.016),vec3(.210,.330,.055),mix(.5,tuft.x,near)*(.6+.4*stone_noise(vec3(p.x,5.,p.y),260.)));
        shed*=smoothstep(.0,.25,shed+.2*mottling);
        litter=fallen(ground,shed,p,moss,green*(1.-.35*wet),-.022*tuft.yw,near,pixel);
        ground=litter.color*(1.-.35*wet*litter.lies);
    }
    let parched=dune*(1.-road_surface.x)*(1.-min(shed*4.,1.));
    if parched>.01 {
        // Straw and twigs lie where the wind left them.
        let swept=stone_noise(vec3(p.x,67.,p.y),26.)+.30*(stone_noise(vec3(p.x,73.,p.y),160.)-.5);
        let heap=parched*smoothstep(.44,.70,swept);
        litter.color=ground;
        let seen=1.-smoothstep(.008,.020,pixel);
        if seen>0. {
            for(var k=0;k<5;k++){litter=drop_straw(litter,p,k,mix(1.,.10,min(heap+.06*parched,1.)),pixel);}
            litter=drop_twig(litter,p,mix(1.04,.62,heap));
        }
        ground=mix(mix(ground,vec3(.400,.335,.230),.34*heap),litter.color,seen);
        litter.tilt*=seen;
        litter.lies=min(litter.lies,1.)*seen;
    }
    if burnable {
        // Fresh soot is black, the cooler leeward pockets retain pale ash.
        // Keep the mineral and relief detail underneath. Wet banks extinguish
        // the glowing fragments independently of the old charcoal stain.
        let grit=clamp((fine-.84)*5.,-1.,1.);
        let streaks=clamp(mottling*.63+(soil-.84)*2.4,-1.,1.);
        let burn=fire_ground(p,grit,streaks)*smoothstep(0.,.11,height);
        if any(burn.xyz>vec3(0.)) {
            frost*=1.-smoothstep(.03,.35,burn.y);
            let charred=smoothstep(.035,.89,burn.x*(1.+.25*grit+.13*mottling));
            let ash=smoothstep(-.26,.84,streaks-.54*grit+.31*stones.z)*(1.-.68*burn.y);
            let carbon=mix(vec3(.035,.022,.020),vec3(.27,.25,.23),ash*.87);
            // Integer cycles across the 1280 m wrapped texture domain.
            let flakes=.50+.50*sin(14.20098054*p.x+12.30129873*p.y+9.3*mottling+3.5*grit);
            let rubble=mix(1.,.82+.36*flakes,burn.w);
            let black=carbon*relief*(.84+.14*grit+.18*stones.w)*(1.-.46*wet)*rubble;
            let crust=mix(ground*vec3(.56,.37,.21),black,smoothstep(.03,.48,burn.x));
            ground=mix(ground,crust,charred*.96);
            let pulse=.71+.29*sin(climate.field.x*4.8+21.*soil+streaks*4.);
            let cracks=1.-smoothstep(.008,.09,abs(soil-fine-.076));
            let warmth=smoothstep(.36,.88,burn.y);
            let firelight=burn.z*burn.z;
            let coal_legacy=firelight*(.073+cracks*cracks*smoothstep(.07,.71,grit)*1.96);
            // Oxidation lingers in narrow pockets as the gas front recedes.
            // Let the points shrink into the dark ash without brightening
            // the entire spent field or turning residual heat into flame.
            let pocket=flakes*.55+grit*.32+.24*stones.w;
            let bed=.026+.077*smoothstep(.39,.85,pocket);
            let incandescence=smoothstep(.004,.22,burn.z);
            let ember=cracks*cracks*smoothstep(.71-.32*incandescence,1.-.24*incandescence,pocket);
            let coal_wild=warmth*bed+sqrt(burn.z)*(.035+incandescence*3.6*ember);
            let coal=mix(coal_legacy,coal_wild,burn.w);
            cinders=vec2(charred,coal*pulse*(1.-wet)*(.48+.52*detail));
        }
    }
    // Too steep for soil: the rock beneath shows.
    outcrop=vec3(0.);
    // Nor does any soil settle underground.
    let bare=max(smoothstep(.80,.67,s.local_normal.y+.45*(grain-.86)+.03*mottling)*smoothstep(.15,.6,height),
        smoothstep(.05,.3,underground(s.position)+.25*(grain-.86)));
    if bare>0. {
        let q=vec3(p.x-20.,s.position.y,p.y-20.);
        // Moss needs light.
        let open=vec3(1.,1.-underground(s.position),1.);
        let rock=bedrock(q,s.uv,s.local_normal*open,rock_away,wet);
        ground=mix(ground,rock.color,bare);
        frost*=mix(1.,smoothstep(.45,.75,s.local_normal.y),bare);
        outcrop=vec3(rock.relief,bare,rock.rough);
        outcrop_tilt=rock.tilt-rock.grit;
    }
    let rubble=clamp(s.uv2.y-1.,0.,1.)*(1.-bare)*(1.-road_surface.x);
    strewn=0.;
    if rubble>0. {
        let rock=splinters(vec3(p.x-20.,s.position.y,p.y-20.),s.uv,rubble,pixel,rock_away);
        ground=mix(ground,rock.color*(1.-.42*wet),strewn);
        outcrop=vec3(mix(rock.relief,outcrop.x,bare),max(bare,strewn),mix(rock.rough,outcrop.z,bare));
        outcrop_tilt=mix(rock.tilt-rock.grit,outcrop_tilt,bare);
    }
    // Bare soil crumbles into clods and grit, and small stones stick out of it.
    let naked=(1.-strewn)*(1.-turf)*(1.-dune*(1.-crust))*(1.-pale)*(1.-bare)*(1.-shed)*(1.-road_surface.x);
    if naked>.01 {
        let shown=naked*(1.-min(cobble.z,1.)*step(.5,bed));
        let q=vec3(p.x,13.,p.y);
        let clod=stone_noise(q,640.);
        let crumb=soil_grain(q.zyx,2200.,1.-smoothstep(.006,.018,pixel));
        let grit=soil_grain(q,7000.,1.-smoothstep(.002,.006,pixel));
        let light=dot(ground,vec3(.2126,.7152,.0722));
        var crumbly=mix(ground,light*mix(vec3(1.27,.97,.68),vec3(1.17,.98,.76),dune),.70)*(.52+.42*clod+.34*crumb+.28*grit);
        if pixel<.02 {
            // They lie in patches, where rain washed the soil away.
            let bits=cobbles(p+vec2(1.7,4.1),720.,mix(.97,.62,smoothstep(.40,.75,stone_noise(q,50.))),vec4(0.));
            let chip=mix(vec3(.20,.17,.14),vec3(.46,.41,.34),bits.w)*(.75+.5*grit);
            let sticks=smoothstep(.08,.22,bits.z)*(1.-smoothstep(.010,.02,pixel));
            crumbly=mix(crumbly*select(1.,.75,bits.z>0.),chip,sticks);
            cobble=mix(cobble,vec4(bits.xy*.8,sticks,bits.w),naked*step(cobble.z,.01));
        }
        ground=mix(ground,crumbly,shown);
    }
    frost=max(frost,summit_snow(p,s.position.y,s.local_normal.y)*step(underground(s.position),.02));
    if settled.x>0. && height>0. {
        blown=spindrift(p,pixel)*smoothstep(0.,.2,settled.x);
        frost=max(frost,.85*blown);
    }
    // Nothing glistens under water.
    soil_weather=vec2(frost,max(wet,.92*soaked)*mix(1.,smoothstep(-.05,.0,height),fresh));
    var shaded=mix(ground,snow_at(s,frost),frost);
    let lain=litter.lies*(1.-bare);
    if lain>0. {cobble=mix(cobble,vec4(litter.tilt*.55,.8,.5),lain);}
    // The second UV stores negative cut depth in place of living straw.
    // Draw fractured turf, a humus seam, iron-rich subsoil and coarse till
    // in section. Keep the bands on the old surface, even on hillsides.
    let cut=max(0.,-s.uv2.x);
    // Use the actual triangle plane. Smoothed normals at a cliff rim
    // otherwise stretch a horizontal cobble across the whole bank.
    let plane=cross(dpdx(s.position),dpdy(s.position));
    let axis=abs(plane)*inverseSqrt(max(dot(plane,plane),1.e-16));
    let metre=max(length(dpdx(s.position)),length(dpdy(s.position)));
    if cut>0. {
        let wall=max(axis.x,axis.z)>axis.y;
        let along_z=axis.x>axis.z;
        // Fold before projecting so both ends have identical precision.
        // The wall shear moves by whole tiles in 32 rooms. Each texture
        // repeats a whole number of times per tile.
        let turns=fract(s.uv1/32.);
        let rooms=turns*32.;
        let down=select(rooms.x,rooms.y,along_z);
        let across=select(rooms.y,rooms.x,along_z);
        let bank_uv=vec2(down,s.position.y/40.)+vec2(3.,12.)*(across/32.);
        let tile=fract(select(rooms,bank_uv,wall));
        let mip=max(0.,log2(metre*220.));
        let grains=textureSampleLevel(color_map,color_sampler,tile*28.,mip).r;
        let grit=textureSampleLevel(color_map,color_sampler,tile.yx*76.,mip+1.2).r;
        let vein=textureSampleLevel(color_map,color_sampler,tile*vec2(8.,21.),max(0.,mip-1.)).r;
        let clouds=clamp(4.6*(vein-.84)+.19*sin(CUT_TURN*dot(tile,vec2(24.,8.))),-1.,1.);
        let chips=clamp((grit-.81)*5.+.36*clouds,0.,1.);
        let section=cut+.075*clouds+.12*(grains-.84)+.055*sin(CUT_TURN*dot(tile,vec2(4.,6.)));
        let margin=smoothstep(.0,.082,cut+.036*(chips-.48));
        let dark=vec3(.080,.054,.034)*(.72+.43*grains);
        let clay=mix(vec3(.150,.098,.055),vec3(.315,.228,.143),.48+.42*clouds);
        let flint=mix(vec3(.073,.056,.043),vec3(.46,.41,.32),smoothstep(.77,.92,grit));
        let gravel=mix(vec3(.197,.159,.123),flint,.12+.15*chips);
        // Vertical steps inside the roof expose the same rock as the
        // underside. A step on the road or at the portal still gets sky.
        let cover=clamp(-s.uv2.y-1.,0.,1.);
        let overhang=cover*(1.-smoothstep(.02,.22,s.local_normal.y));
        var face=mix(dark,clay,smoothstep(.095,.235,section));
        face=mix(face,gravel,smoothstep(.64,1.21,section));
        // Beds run through the whole cut. A three-dimensional fracture
        // crosses its corners, even where the grain projection changes.
        let bed=cut+cut_fold(turns)+.011*clouds+.008*grains;
        let phase=fract(bed*4.7+.18*sin(13.*bed));
        let seam=1.-smoothstep(.005,.054+metre*2.,min(phase,1.-phase));
        let mass=max(overhang,smoothstep(.53,1.34,section)*mix(1.,.58,axis.y));
        let local=fract(rooms)*40.;
        let q=vec3(local.x,-bed*2.72,local.y)+.051*vec3(clouds,grains,clouds);
        let split=q+.031*sin((q.zxy*115.+q.yzx*45.)*(CUT_TURN/40.));
        let block=stone_blocks(split,79.);
        let joint=1.-smoothstep(.003,.032+metre,block.x);
        let intact=mass*(1.-smoothstep(.024,.096,metre));
        let slate=mix(vec3(.134,.108,.091),vec3(.331,.291,.232),block.y);
        let iron=mix(vec3(.87,.97,1.1),vec3(1.14,.99,.86),block.z);
        face=mix(face,slate*iron,.66*mass);
        face*=.99+.097*sin(24.*bed+clouds)+.12*clouds;
        let fracture=joint*(.21+.26*chips);
        face*=1.-max(.36*seam,fracture)*intact;
        face*=1.+.09*intact*smoothstep(.023,.055,block.x)*(1.-smoothstep(.055,.17,block.x));
        let fragments=cobbles(tile*40.+vec2(.033,-.06)*clouds,221.,.77,vec4(0.));
        let rock=smoothstep(.075,.305,fragments.z+.12*clouds)*(1.-.77*mass);
        face=mix(face,flint,.16*chips*detail);
        // Earth that was thrown up lies there in clods of all sizes, and crumbs between.
        var clods=vec4(0.);
        if detail>0. {
            let heap=detail*(1.-.6*mass)*mix(1.,.35,f32(wall));
            let at=vec3(tile.x*40.,7.,tile.y*40.);
            // None is round.
            let ragged=.075*(vec2(stone_noise(at,1300.),stone_noise(at.zyx,1300.))-.5);
            clods=cobbles(tile*40.+ragged,300.,mix(1.,.45,heap),vec4(0.));
            if clods.z<=0. {clods=cobbles(tile.yx*40.+.6*ragged+vec2(3.3,1.7),760.,mix(1.,.30,heap),vec4(0.))*vec4(1.,1.,.6,1.);}
            let clod=smoothstep(.0,.16,clods.z);
            let crumb=stone_noise(at,2200.)*.5+.5*mix(.5,stone_noise(at.zyx,7000.),1.-smoothstep(.002,.006,metre));
            face*=mix(1.,mix(.62,.86+.26*clods.w,clod)*(.52+.96*crumb),heap);
            clods*=clod*heap;
        }
        face=mix(face,mix(vec3(.084,.055,.039),vec3(.41,.34,.22),fragments.w),rock*.88);
        cobble=mix(cobble,vec4(0.,0.,rock,fragments.w),margin);
        let relief_map=textureSampleLevel(normal_map,normal_sampler,tile*28.,mip).xy*2.-1.;
        let chips_n=relief_map*.27+clods.xy*.42*(1.-rock)+fragments.xy*rock*.39+(block.zw-.5)*.34*intact;
        let side_n=select(vec3(chips_n,0.),vec3(0.,chips_n.y, -chips_n.x),along_z);
        cut_relief=vec4(select(vec3(chips_n.x,0.,-chips_n.y),side_n,wall),margin);
        face=mix(face,face*vec3(.65,.83,.97),overhang);
        let cavity=mix(1.,.81,smoothstep(.16,1.62,cut))*mix(1.,.57,cover);
        // A sealed crater can be damp from rain without being a riverbed.
        let damp=mix(wet,rain_soaked,smoothstep(.0,.36,-s.uv2.y));
        let grain_light=clamp(1.+detail*(mix(grains,grit,.37)-.85)*1.7,.68,1.24);
        shaded=mix(shaded,face*grain_light*cavity*(1.-.33*damp),margin);
        soil_weather=mix(soil_weather,vec2(0.,damp),margin);
        road_surface*=1.-margin;
        cinders*=1.-margin;
        powder.much*=1.-margin;
        outcrop.y*=1.-margin;
    }
    let footprint=max(length(dpdx(s.position.xz)),length(dpdy(s.position.xz)));
    if climate.contacts[0].w>0. && footprint<.22 && length(s.view_position)<42. {
        let ruts=ground_ruts(s.position.xz,footprint);
        let soil=mix(vec3(.135,.074,.037),vec3(.31,.322,.325),frost);
        let turned=mix(shaded*.52,soil*(.79+.32*grain),.52);
        shaded=mix(shaded,turned,ruts.z)+.17*ruts.w*soil;
        tyre_slope=ruts.xyz;
    }
    if give<=.05 && length(s.view_position)<24. && cut<.10 {
        shaded*=1.-.55*tread_mask(s.position,footprint,true)*smoothstep(.3,.8,s.local_normal.y);
    }
    if pressed.turned>0. {
        // Less of the sky reaches the bottom, and in snow only its blue. Water seeps into mud.
        let sky=mix(vec3(1.),mix(vec3(.62),vec3(.50,.565,.63),frost),pressed.deep);
        let dark=mix(vec3(.38),vec3(.50,.58,.68),frost);
        shaded*=sky*mix(vec3(1.),dark,pressed.shade*clamp(climate.solar.w,0.,1.));
        soil_weather.y=max(soil_weather.y,mud*pressed.deep);
    }
    // Rain stands between the slabs of a path, only where it is lowest on bare earth, and
    // runs together in prints.
    pool=vec3(0.);
    if settled.y>.05 && height>0. {
        let low=mix(.034+.06*turf+.10*max(dune,pale),0.,smoothstep(.55,.95,verge));
        let clod=.012*(stone_noise(vec3(p.x,4.,p.y),700.)-.5)+.02*cobble.z;
        let deep=standing(s.position.xz,s.local_normal.y,settled.y)-low-clod+.045*mud*pressed.deep;
        // It is milky with what it washed up.
        var murky=vec3(.115,.088,.060);
        if climate.region_stone.w>0. {murky=regional_color(murky,climate.region_earth.rgb,.5);}
        shaded=mix(shaded*mix(1.,.72,smoothstep(0.,.003,deep)),murky,.9*(1.-exp(-60.*max(deep,0.)))*(1.-frost));
        pool=vec3(smoothstep(0.,.004,deep)*(1.-frost),dripped(s.position.xz,pixel));
    }
    if length(s.view_position)<34. && s.local_normal.y>.26 {
        shaded*=1.-ground_contact(s.position)*smoothstep(.26,.76,s.local_normal.y);
    }
    let burnt=burn(s.position,s.position);
    cinders=max(cinders,burnt);
    return vec4(scorched(shaded,burnt.x)*paw_shade(s.position),1.);
}
