// Paving, shop stock and woven cloth are generated from coordinates in metres or
// the charts in architecture/city.rs.
const CITY:i32=128;

fn city_line(d:f32,width:f32,aa:f32)->f32 {
    return 1.-smoothstep(width-aa,width+aa,abs(d));
}

fn city_box(p:vec2<f32>,wh:vec2<f32>,aa:f32)->f32 {
    let d=abs(p)-wh;
    return 1.-smoothstep(-aa,aa,max(d.x,d.y));
}

// How far out in the road a place is, from the edge of its kerb.
// The main street runs down the centre of a block. Two adjoining
// half-lanes make a 5.3 m service road behind the shops.
fn kerbside(p:vec2<f32>)->f32 {
    let corner=max(vec2(4.06)-abs(p),abs(p)-vec2(16.35));
    return length(max(corner,vec2(0.)))-1.;
}

struct StreetFinish {
    color:vec3<f32>,
    roughness:f32,
    metalness:f32,
    film:vec2<f32>,
}
var<private> street_finish:StreetFinish;

// The slab's subtle aggregate tint also carries the block coordinates modulo
// 32 (architecture/city/street.rs). Grain and damp patches cross room seams
// in this chart, irrespective of the changing origin of the scene.
fn street_chart(p:vec2<f32>,pigment:vec3<f32>)->vec2<f32> {
    return p+40.*round((pigment.rg-vec2(.4921875,.45703125))*2048.);
}

// A six-metre carriageway in the heritage quarter. The radius at each
// corner matches street::KERB. Distance is measured in metres so markings,
// aggregate and cast joints keep their scale even from a sixth-floor window.
// The ground is flat, but one looks down on a road that lies lower than what people
// walk on: `slant` is how far the eye's ray goes aside for each metre down.
fn street(at:vec2<f32>,apron:vec2<f32>,c:vec3<f32>,slant:vec2<f32>,pigment:vec3<f32>,wet:f32)->StreetFinish{
    let aa=max(.001,.52*max(apron.x,apron.y));
    const STEP=.065;
    let out=kerbside(at);
    let low=kerbside(at+slant*STEP);
    let p=select(at,at+slant*STEP,out>0.);
    let chart=street_chart(p,pigment);
    let across=abs(p.x)>abs(p.y);
    let q=select(p,p.yx,across);
    let way=select(chart,chart.yx,across);
    let lane=abs(q.x);
    let along=abs(q.y);
    let r=select(out,max(low,0.),out>0.);
    let road=smoothstep(-aa,aa,out);
    // The finest grain contributes nothing beyond its existing footprint
    // fade. Do not generate it at those distances.
    var fines=0.;
    var stone=0.;
    if aa<.014 {
        let grit=magma_hash(floor(chart*114.));
        fines=(grit.x-.5)*(1.-smoothstep(.002,.014,aa));
    }
    if aa<.058 {
        // Set the grain off-axis from the paving grid. Its variation is
        // finer than the mottling left by the binder and wheel paths.
        let aggregate=mat2x2(35.,19.,-19.,35.)*chart;
        stone=(magma_noise(aggregate)-.5)*(1.-smoothstep(.006,.043,aa));
    }
    let porous=magma_noise(chart*7.71);
    let cloud=magma_noise(chart*.62);
    let weather=magma_noise(chart*1.91);
    let dirt=.44*weather+.41*cloud+.15*porous;
    // Portland cement flags. Warm variations at the pour, fine broom
    // strokes, tool marks along the lips and weed-stained expansion joints.
    let cell=chart*vec2(.8,1.);
    let casting=magma_hash(floor(cell));
    let kerb=city_line(r+.073,.106,aa);
    let saw=city_line(fract(along*1.25)-.5,.012,aa*1.25);
    // Granite, rubbed dark by tyres along its edge.
    let granite=vec3(.500,.485,.460)*(.80+.30*casting.y+.19*weather-.46*saw+.40*stone+.30*fines);
    let edge_stain=exp(-max(-r-.10,0.)/(.08+.19*cloud))*smoothstep(.40,.72,.57*weather+.43*porous);
    let sidewalk_damp=wet*(.22+.24*weather+.38*edge_stain);
    let cement_rough=mix(.83+.08*(weather-.5),.67,kerb);
    // Well away from the kerb there is no contribution from the other
    // material. Keep both calculations within the antialiased transition.
    var cement=vec3(0.);
    if road<1. {
        let edge=.5-abs(fract(cell)-.5);
        let cut=min(edge.x*1.25,edge.y)+.005*stone;
        let joint=city_line(cut,.006,aa)*(1.-smoothstep(.032,.24,aa));
        let groove=city_line(cut-.024,.014,aa);
        let lip=city_line(cut-.043,.006,aa);
        var broom=0.;
        if aa<.007 {
            broom=(magma_hash(vec2(floor(cell.x),floor(chart.y*211.))).x-.5)*(1.-smoothstep(.001,.007,aa));
        }
        let fracture=city_line(fract(cell.x)-.35-.21*fract(cell.y)-.14*(weather-.5)-.055*(porous-.5),.003,aa);
        let chip=fracture*step(.86,casting.y)*(1.-smoothstep(.016,.067,aa));
        cement=mix(vec3(.423,.403,.354),vec3(.554,.543,.505),casting.x);
        cement*=.87+.23*cloud+.109*stone+.071*fines+.045*broom+.073*(porous-.5);
        cement*=1.-.51*joint-.065*groove+.074*lip-.38*chip-.28*smoothstep(.54,.87,dirt);
        // Faint dark fans under roof edges and a wider gutter at the lip.
        cement*=1.-.29*smoothstep(4.35,5.72,lane);
        // Moss in the joints that nobody walks on, chewing gum, and what was spilt.
        cement=mix(cement,vec3(.095,.110,.063),.42*joint*smoothstep(.55,.72,weather)*smoothstep(4.5,5.8,lane));
        // Grime accumulates on the edge and in the adjacent cut joints.
        // Scattered warm stains break the straight line of the kerb.
        cement=mix(cement,vec3(.243,.216,.171)*(.82+.2*porous),(.32+.13*joint)*edge_stain);
        var gum=0.;
        if aa<.016 {
            let spat=magma_hash(floor(chart*3.1)+7.);
            gum=city_line(length(fract(chart*3.1)-.2-.6*spat)/3.1,.007+.010*spat.y,aa)*step(.62,magma_hash(floor(chart*3.1)+31.).x)*(1.-smoothstep(.004,.016,aa));
        }
        cement*=1.-.42*gum-.20*smoothstep(.60,.74,magma_noise(chart*.93+19.))*smoothstep(.35,.6,porous);
        let rubbed_lip=city_line(r+.025,.035,aa)*smoothstep(.58,.88,porous);
        cement=mix(cement,granite*(1.-.30*exp(-abs(r)/.03))*(1.+.14*rubbed_lip-.21*edge_stain),kerb);
    }
    if road<=0. {return StreetFinish(cement,cement_rough,0.,vec2(sidewalk_damp,0.));}
    // Rolled asphalt. The tar between the two tyre tracks retains its
    // colour. Polished wheel paths and old utility patches catch the rain.
    let wheel_zone=city_line(abs(lane-1.49)-.766,.19,.17);
    let tracks=wheel_zone*smoothstep(3.5,6.3,along);
    let seam=city_line(q.x-1.78-.073*(weather-.5)-.06*stone,.013,aa);
    // A few trenches and resurfaced patches, offset along each half-lane.
    // Their widths and placement vary with the block; no tile grid shows.
    let segment=way.y/4.8;
    let half_lane=2.*round((way.x-q.x)/40.)+step(0.,q.x);
    let patch_seed=magma_hash(vec2(half_lane,floor(segment))+vec2(13.,31.)+f32(across)*19.);
    let patch_center=.85+1.36*patch_seed.x;
    let patch_extent=vec2(.19+.42*patch_seed.y,.48+1.19*patch_seed.x);
    let patch_point=vec2(lane-patch_center,(fract(segment)-.5)*4.8+.55*(patch_seed.y-.5))+.052*(porous-.5);
    let repaired=step(.72,patch_seed.y)*smoothstep(6.4,7.5,along)*(1.-smoothstep(18.,19.8,along));
    let repair=city_box(patch_point,patch_extent,aa)*repaired;
    let repair_seam=max(0.,city_box(patch_point,patch_extent+vec2(.018),aa)-city_box(patch_point,patch_extent-vec2(.014),aa))*repaired;
    // Mineral aggregate shows through the binder where the traffic abrades
    // it. Fine, bright flecks disappear smoothly before they become pixels.
    let polished=tracks*(.32+.68*weather);
    let exposed=smoothstep(.48,.78,.62*weather+.38*porous)*(.32+.68*polished);
    let gravel=smoothstep(.025,.23,stone)*(.27+.73*exposed);
    let tar=.86+.09*cloud+.10*weather+.072*porous+.13*stone+.17*fines;
    var wearing=mix(vec3(.184,.192,.201),vec3(.233,.221,.207),dirt)*tar;
    wearing+=vec3(.048,.044,.038)*gravel+vec3(.024,.021,.017)*polished*exposed;
    wearing*=1.-.08*tracks-.13*repair-.23*repair_seam-.24*seam*smoothstep(7.,10.,along)*smoothstep(.36,.63,cloud);
    wearing=mix(wearing,c*.49,.13);
    var rough=clamp(.84-.11*polished-.075*repair+.055*exposed,.68,.94);
    var metal=0.;
    // Reclaimed stone setts at the loading bays. Stagger the courses,
    // bevel the edges and wear two tyre paths through the surface.
    let service=smoothstep(3.22,4.41,lane)*smoothstep(16.4,17.5,along);
    if service>0. {
        let row=vec2(lane,along)*vec2(5.,8.);
        let grid=vec2(row.x+.5*floor(row.y)+.044*(porous-.5),row.y);
        let block=magma_hash(floor(grid)+floor(chart/40.)*vec2(13.,9.));
        let border=(.5-abs(fract(grid)-.5))*vec2(.2,.125);
        let lip_d=min(border.x,border.y);
        let wear=city_line(abs(along-18.55)-.78,.14,.23);
        let join=city_line(lip_d,.005,aa)-.17*city_line(lip_d-.011,.006,aa);
        let brick=mix(vec3(.215,.216,.217),vec3(.355,.281,.22),block.x);
        let laid=brick*(1.-.43*join-.18*wear+.12*(block.y-.5));
        let surface=mix(laid,vec3(.239,.224,.208),smoothstep(.02,.08,aa));
        wearing=mix(wearing,surface*tar,service);
        rough=mix(rough,.72,service);
    }
    // Brushed bands at the crossings and intermittent chalk-white lane
    // dividers. Paint abrades fastest on the wheel paths.
    let close=1.-smoothstep(.025,.11,aa);
    let flaking=smoothstep(.60,.83,.72*porous+.28*weather+.13*wheel_zone);
    let eroded=close*(.012+.034*wheel_zone)*flaking;
    let band=city_line(along-4.72,.792-eroded,aa)*city_line(lane,2.684,aa);
    let bars=city_line(fract((q.x+.34)/.68)-.5,.277-eroded/.68,aa/.68);
    let stripes=band*mix(bars,.554,smoothstep(.067,.26,aa));
    let middle=city_line(lane,.047-.36*eroded,aa)*city_line(fract(along*.25)-.46,.209,aa*.25)*smoothstep(6.,6.6,along);
    let stopline=city_box(vec2(p.x*sign(p.y)+1.49,abs(p.y)-6.04),vec2(1.32,.091)-vec2(.4,1.)*eroded,aa);
    let paint=max(stopline,max(middle,stripes));
    let wear=clamp(.84+.14*weather-.19*wheel_zone-.33*flaking*close+.08*stone,.38,.96);
    // Abraded paint reveals the same asphalt aggregate below the coating.
    let coat=paint*wear;
    wearing=mix(wearing,vec3(.754,.726,.632)*tar*(.92+.11*porous),coat);
    rough=mix(rough,mix(.81,.65,wear),coat);
    // Recessed iron inspection cover with rings, diamond tread and keyholes.
    let lid=p-vec2(1.08,-1.47);
    let d=length(lid);
    let hatch=city_line(d,.386,aa);
    if hatch>0. {
        let cross=fract(vec2(lid.x+lid.y,lid.x-lid.y)*14.);
        let tread=city_line(min(cross.x,cross.y)-.41,.09,aa*14.)*(1.-smoothstep(.012,.04,aa));
        let rings=max(city_line(d-.354,.019,aa),city_line(d-.254,.012,aa));
        let slot=city_box(abs(lid)-vec2(.181,0.),vec2(.028,.053),aa);
        wearing=mix(wearing,vec3(.148,.137,.128)*(.76+.31*tread+.21*stone+.66*rings-.57*slot),hatch);
        rough=mix(rough,.61,hatch);
        metal=mix(metal,.38,hatch);
    }
    // Cast gutter with rain gullies, dirt in the low corners and narrow
    // highlights on the upstream edge of each bar.
    let gutter=city_line(r-.142,.139,aa);
    let grate_at=along-6.87;
    let iron=city_box(vec2(grate_at,r-.154),vec2(.382,.148),aa);
    let grill=city_line(fract(grate_at*11.)-.5,.207,11.*aa)*city_line(r-.154,.106,aa);
    wearing*=1.-.19*gutter-.40*city_line(r,.028,aa)-.135*city_line(r-.282,.017,aa);
    // Rain leaves its silt along the kerb, most in the corners.
    let silt=exp(-max(r,0.)/(.065+.24*cloud))*smoothstep(.31,.72,.58*weather+.42*porous);
    wearing=mix(wearing,vec3(.151,.122,.089)*(.82+.42*stone+.35*fines),.83*silt);
    // Dirt washed into a gutter is darkest upstream of the grate. The
    // baked slots remain legible, even under a narrow water film.
    let sediment=exp(-abs(grate_at)/(.20+.25*weather))*gutter*smoothstep(.30,.72,cloud);
    wearing=mix(wearing,vec3(.114,.095,.068),.34*sediment*(1.-iron));
    wearing=mix(wearing,vec3(.153,.141,.127)*(1.-.88*grill),iron);
    rough=mix(rough,.57,iron);
    metal=mix(metal,.40,iron*(1.-grill));
    // The side of the kerb, darker toward the road.
    let side=1.-smoothstep(-aa,aa,low);
    let deep=clamp(out/max(out-low,.001),0.,1.);
    wearing=mix(wearing,mix(granite*.62,vec3(.095,.080,.060),.25+.65*deep*deep),side);
    rough=mix(rough,.75,side);
    // Street drainage: rain wets the whole carriageway weakly but gathers
    // in intermittent depressions just off the kerb and around repaired
    // trenches. The grate throat drains, and elevated kerbs stay exposed.
    var film=vec2(0.);
    if wet>0. {
        let low_spot=(r-.31)/(.25+.45*cloud);
        let basin=low_spot*low_spot+.80*(1.-cloud)+.27*(1.-weather)+.05*(porous-.5);
        let filling=smoothstep(.24,.87,wet);
        let level=.075+.65*filling;
        let feather=.034+.40*aa;
        let puddle=(1.-smoothstep(level-feather,level+feather,basin))*smoothstep(.27,.71,wet);
        let repaired_pool=repair*smoothstep(.62,.80,.72*weather+.28*porous)*smoothstep(.64,.98,wet)*.68;
        let drained=smoothstep(.22,.60,abs(grate_at))*(1.-iron)*(1.-side);
        let pool=max(puddle,repaired_pool)*drained*(1.-.65*hatch);
        let damp=max(pool,wet*(.22+.23*weather+.15*cloud+.25*max(gutter,repair)+.14*silt));
        film=vec2(mix(sidewalk_damp,damp,road),pool*road);
    }
    return StreetFinish(mix(cement,wearing,road),mix(cement_rough,rough,road),metal*road,film);
}

fn city_stock(p:vec2<f32>,pigment:vec3<f32>,aa:f32)->vec3<f32>{
    let books=pigment.r>.6;
    let cloth=pigment.g>.6;
    let count=select(select(7.,3.,cloth),17.,books);
    let q=p*vec2(count,4.225);
    let seed=magma_hash(floor(q));
    let uv=fract(q);
    let u=abs(uv.x-.5);
    let palette=mix(vec3(.055,.192,.145),vec3(.474,.078,.023),seed.x);
    var dye=mix(palette,vec3(.074,.052,.167),step(.721,seed.y));
    let h=.62+seed.y*.286;
    var silhouette=1.-smoothstep(h-.027,h+.027,uv.y);
    if books {
        silhouette*=1.-smoothstep(.37,.51,u);
        let leaf=city_line(uv.y-.232,.017,aa*4.)+city_line(uv.y-h+.083,.012,aa*4.);
        dye=mix(dye,vec3(.789,.489,.187),.72*leaf);
        dye*=.67+.57*uv.x;
    } else if cloth {
        let fold=fract(uv.y*4.);
        silhouette*=1.-smoothstep(.43,.49,u+abs(fold-.5)*.12);
        dye*=.7+.62*sin(fold*2.8);
        dye=mix(dye,vec3(.75,.562,.37),city_line(uv.x-.7,.045,aa));
    } else {
        let bottle=.128+.225*(1.-smoothstep(h*.52,h*.73,uv.y));
        silhouette*=1.-smoothstep(bottle-.03,bottle+.03,u);
        dye=mix(vec3(.038,.103,.058),vec3(.572,.402,.217),city_line(uv.y-.29,.107,aa));
        dye+=vec3(.112,.141,.097)*city_line(uv.x-.329,.03,aa);
    }
    return mix(vec3(.041,.018,.012),dye,silhouette)*(.65+.53*uv.y);
}

fn city_weave(uv:vec2<f32>,code:i32,c:vec3<f32>,aa:f32)->vec3<f32> {
    let p=vec2(uv.x%2.,uv.y)-.5;
    let edge=max(abs(p.x),abs(p.y));
    let border=city_line(edge-.428,.009,aa)+city_line(edge-.464,.007,aa);
    var motif=0.;
    if code==24 {
        let tile=vec2(p.x,fract(p.y*5.+.5)-.5);
        let d=abs(tile.x)+abs(tile.y);
        motif=city_line(d-.287,.021,aa)+city_line(d-.113,.031,aa)+city_line(d-.56,.014,aa);
        motif*=1.-smoothstep(.35,.413,edge);
    } else if code==25 {
        // Open book.
        let a=abs(p.x);
        motif=city_box(vec2(a-.161,p.y-a*.26),vec2(.143,.183),aa);
    } else if code==26 {
        // Crossed needles.
        let a=abs(p.x);
        motif=city_line(a-abs(p.y)*.72,.028,aa)*city_line(p.y,.272,aa);
        motif=max(motif,city_line(length(vec2(a-.18,p.y-.24))-.058,.019,aa));
    } else {
        // Tankard.
        motif=city_box(p+vec2(.05,.019),vec2(.164,.211),aa);
        motif=max(motif,city_line(length(p-vec2(.116,.008))-.139,.033,aa));
        motif=max(motif,city_box(p-vec2(-.05,.239),vec2(.215,.029),aa));
    }
    return mix(c,vec3(.86,.578,.197),clamp(border+select(.91,.48,code==24)*motif,0.,1.));
}

// Ambient occlusion below the chassis and feet survives in the shade of
// a building, where there is no direct sun to cast a second shadow.
// RGB is light reaching the road. Alpha is the fraction of sky occluded.
var<private> road_light: vec4<f32>;
fn tyre_strip(p:vec2<f32>,line:vec4<f32>,aa:f32,width:f32)->f32 {
    let axis=line.zw-line.xy;
    let v=p-line.xy;
    let t=clamp(dot(v,axis)/max(.0001,dot(axis,axis)),0.,1.);
    let d=length(v-t*axis);
    let edge=1.-smoothstep(width*.75-aa,width+aa,d);
    let groove=city_line(d-.053,.009,aa);
    return edge*(1.-.36*groove);
}

fn street_rubber(p:vec2<f32>,apron:vec2<f32>)->f32 {
    let aa=max(apron.x,apron.y);
    let count=u32(climate.contacts[0].z);
    var scuff=0.;
    for(var i=0u;i<count;i++) {
        let j=49u+3u*i;
        let m=climate.contacts[j];
        let d=p-m.xy;
        if m.w<=0. || dot(d,d)>5.76 {continue;}
        let left=tyre_strip(p,climate.contacts[j+1u],aa,m.w);
        let right=tyre_strip(p,climate.contacts[j+2u],aa,m.w);
        scuff=max(scuff,m.z*max(left,right));
    }
    return scuff*(1.-smoothstep(.071,.21,aa));
}

fn street_contacts(p:vec2<f32>)->vec4<f32> {
    let count=u32(climate.contacts[0].x);
    var dark=0.;
    var beam=vec3(0.);
    let night=1.-smoothstep(.07,.67,climate.sun.w);
    for(var i=0u;i<count;i++) {
        let v=climate.contacts[1u+2u*i];
        let dims=climate.contacts[2u+2u*i];
        let d=p-v.xy;
        let dist2=dot(d,d);
        if dist2>16. && (dims.w==0. || dist2>64.) {continue;}
        let x=dot(d,v.zw);
        let z=abs(dot(d,vec2(-v.w,v.z)));
        let wide=step(.71,dims.y);
        let track=wide*(dims.y-.124);
        if dist2<16. {
            let axle=abs(x)-dims.z;
            let tyre=vec2(axle,z-track)*vec2(5.18,mix(9.2,6.65,wide));
            let body=vec2(max(0.,axle),max(0.,z-.61*dims.y))/(vec2(.11)+.58*dims.xy*vec2(.56,1.));
            let under=exp(-1.65*dot(body,body))*mix(.41,.79,wide);
            let tread=exp(-1.09*dot(tyre,tyre))*.83;
            dark=max(dark,max(under,tread));
        }
        if dims.w!=0. {
            let tail=vec2((x+dims.x+.56)*1.25,(z-.91*track)*2.14);
            let brake=mix(.034,.47,step(dims.w,0.));
            beam+=vec3(1.,.021,.005)*exp(-dot(tail,tail))*brake*abs(dims.w)*(.15+.85*night);
        }
    }
    return vec4(beam,dark);
}
