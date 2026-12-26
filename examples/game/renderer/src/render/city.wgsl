// The brick courses, paving, glazing and shop stock are generated from
// coordinates in metres or the charts in architecture/city.rs.
const CITY:i32=128;

fn city_box(p:vec2<f32>,wh:vec2<f32>,aa:f32)->f32 {
    let d=abs(p)-wh;
    return 1.-smoothstep(-aa,aa,max(d.x,d.y));
}

fn city_joint(at:vec2<f32>,size:f32,pixel:f32)->f32 {
    let edge=.5-abs(fract(at)-.5);
    return (1.-smoothstep(size-pixel,size+pixel,min(edge.x,edge.y)))*(1.-smoothstep(.13,.57,pixel));
}

// A six-metre carriageway in the heritage quarter. The radius at each
// corner matches street::KERB. Distance is measured in metres so markings,
// aggregate and cast joints keep their scale even from a sixth-floor window.
fn street(p:vec2<f32>,apron:vec2<f32>,c:vec3<f32>)->vec3<f32>{
    let aa=max(.001,.52*max(apron.x,apron.y));
    let q=select(p,p.yx,abs(p.x)>abs(p.y));
    let lane=abs(q.x);
    let along=abs(q.y);
    let r=length(max(vec2(4.06)-abs(p),vec2(0.)))-1.;
    let road=smoothstep(-aa,aa,r);
    let grit=magma_hash(floor(p*114.));
    let fines=(grit.x-.5)*(1.-smoothstep(.002,.014,aa));
    let stone=(magma_noise(p*32.7)-.5)*(1.-smoothstep(.008,.058,aa));
    let porous=magma_noise(p*7.71);
    let cloud=magma_noise(p*.62);
    let weather=magma_noise(p*1.91);
    let dirt=.44*weather+.41*cloud+.15*porous;
    // Portland cement flags. Warm variations at the pour, fine broom
    // strokes, tool marks along the lips and weed-stained expansion joints.
    let cell=p*vec2(.8,1.);
    let casting=magma_hash(floor(cell));
    let edge=.5-abs(fract(cell)-.5);
    let cut=min(edge.x*1.25,edge.y)+.005*stone;
    let joint=city_line(cut,.006,aa)*(1.-smoothstep(.032,.24,aa));
    let groove=city_line(cut-.024,.014,aa);
    let lip=city_line(cut-.043,.006,aa);
    let broom=(magma_hash(vec2(floor(cell.x),floor(p.y*211.))).x-.5)*(1.-smoothstep(.001,.007,aa));
    let fracture=city_line(fract(cell.x)-.35-.21*fract(cell.y)-.14*(weather-.5)-.055*(porous-.5),.003,aa);
    let chip=fracture*step(.86,casting.y)*(1.-smoothstep(.016,.067,aa));
    var cement=mix(vec3(.423,.403,.354),vec3(.554,.543,.505),casting.x);
    cement*=.87+.23*cloud+.109*stone+.071*fines+.045*broom+.073*(porous-.5);
    cement*=1.-.51*joint-.065*groove+.074*lip-.38*chip-.28*smoothstep(.54,.87,dirt);
    // Faint dark fans under roof edges and a wider gutter at the lip.
    cement*=1.-.29*smoothstep(4.35,5.72,lane);
    let kerb=city_line(r+.073,.106,aa);
    let saw=city_line(fract(along*1.25)-.5,.012,aa*1.25);
    cement=mix(cement,vec3(.645,.609,.543)*(.91+.19*weather-.46*saw+.15*stone),kerb);
    // Rolled asphalt. The tar between the two tyre tracks retains its
    // colour. Polished wheel paths and old utility patches catch the rain.
    let tracks=city_line(abs(lane-1.49)-.766,.153,.18)*smoothstep(3.5,6.3,along);
    let seam=city_line(q.x-1.78-.073*(weather-.5)-.06*stone,.013,aa);
    let repair=city_box(p-vec2(-1.87,10.42)+.055*(porous-.5),vec2(.53,1.683),aa);
    let tar=.8+.16*cloud+.13*weather+.097*porous+.251*stone+.211*fines;
    var wearing=mix(vec3(.184,.195,.207),vec3(.227,.214,.196),dirt)*tar;
    wearing*=1.-.14*tracks-.17*repair-.29*seam*smoothstep(7.,10.,along);
    wearing=mix(wearing,c*.49,.17);
    // Brushed bands at the crossings and intermittent chalk-white lane
    // dividers. Paint abrades fastest on the wheel paths.
    let band=city_line(along-4.72,.792,aa)*city_line(lane,2.684,aa);
    let bars=city_line(fract((q.x+.34)/.68)-.5,.277,aa/.68);
    let stripes=band*mix(bars,.554,smoothstep(.067,.26,aa));
    let middle=city_line(lane,.047,aa)*city_line(fract(along*.25)-.46,.209,aa*.25)*smoothstep(6.,6.6,along);
    let stopline=city_box(vec2(p.x*sign(p.y)+1.49,abs(p.y)-6.04),vec2(1.32,.091),aa);
    let paint=max(stopline,max(middle,stripes));
    let scuff=clamp(.57+.37*weather+.184*stone-.31*tracks-.19*step(.78,porous),0.,1.);
    wearing=mix(wearing,vec3(.754,.726,.632)*tar,paint*scuff);
    // Recessed iron inspection cover with rings, diamond tread and keyholes.
    let lid=p-vec2(1.08,-1.47);
    let d=length(lid);
    let hatch=city_line(d,.386,aa);
    let cross=fract(vec2(lid.x+lid.y,lid.x-lid.y)*14.);
    let tread=city_line(min(cross.x,cross.y)-.41,.09,aa*14.)*(1.-smoothstep(.012,.04,aa));
    let rings=max(city_line(d-.354,.019,aa),city_line(d-.254,.012,aa));
    let slot=city_box(abs(lid)-vec2(.181,0.),vec2(.028,.053),aa);
    wearing=mix(wearing,vec3(.148,.137,.128)*(.76+.31*tread+.21*stone+.66*rings-.57*slot),hatch);
    // Cast gutter with rain gullies, dirt in the low corners and narrow
    // highlights on the upstream edge of each bar.
    let gutter=city_line(r-.142,.139,aa);
    let grate_at=along-6.87;
    let iron=city_box(vec2(grate_at,r-.154),vec2(.382,.148),aa);
    let grill=city_line(fract(grate_at*11.)-.5,.207,11.*aa)*city_line(r-.154,.106,aa);
    wearing*=1.-.19*gutter-.40*city_line(r,.028,aa)-.135*city_line(r-.282,.017,aa);
    wearing=mix(wearing,vec3(.153,.141,.127)*(1.-.88*grill),iron);
    return mix(cement,wearing,road);
}

// A torn diagonal follows a branching, staggered mortar joint. All damage
// states retain the same origin when a second blow extends the fracture.
fn city_fracture(p:vec2<f32>,seed:f32,aa:f32)->f32 {
    let h=p.y+.04*magma_noise(vec2(p.x*29.,seed));
    let shift=magma_noise(vec2(floor(h*17.),seed))-.5;
    let u=p.x+.109*shift+.19*sin(3.5*h+seed);
    let fork=abs(abs(u)-max(.0,.39*(h-.5)));
    return city_line(fork,.008,aa);
}

fn city_wall(face:vec2<f32>,code:i32,aa:f32,stone:vec3<f32>,pigment:vec3<f32>,at:vec3<f32>,normal:vec3<f32>,view:vec3<f32>)->vec4<f32>{
    let role=code&7;
    let chart=city_chart(face,role);
    let grade=code>>3;
    let uv=vec2((chart.x%2.)-.5,chart.y);
    let key=magma_hash(vec2(floor(chart.x*.5),31.));
    let shop=role==1;
    let hall=role==2;
    let solid=role==3;
    let plaster=role==4;
    let weather=magma_noise((at.xz+at.y)*1.94);
    let u=select(at.x,at.z,abs(normal.x)>.5);
    var tile=vec2(u,at.y)*select(vec2(2.57,5.75),vec2(1.28,2.76),hall);
    tile.x+=.5*floor(tile.y);
    let block=magma_hash(floor(tile));
    let mortar=city_joint(tile,.039,aa*6.);
    let lime=select(.0,.68,plaster);
    let stonework=mix(stone,pigment,.61)*(.83+.27*weather)*mix(.79+.31*block.x,1.,lime);
    var wall=mix(stonework,vec3(.34,.284,.223),mortar*(1.-lime)*.79);
    let sash=city_sash(chart,role,aa);
    let cut=sash.cut;
    let p=sash.p;
    let r=sash.r;
    let frame=sash.frame;
    let pane=select(1.-smoothstep(-aa,aa,cut),0.,solid);
    if face.x<0. && pane>.5 {discard;}
    let trim=select(city_line(cut-.027,.029,aa),0.,solid);
    // Deep jambs, damp lower courses and soot under the eaves.
    let shade=1.-.29*exp(-13.*abs(uv.y-1.))-.31*exp(-11.*abs(uv.y));
    wall*=shade*(.96+.04*weather);
    let rim=select(vec3(.64,.519,.39),vec3(.109,.061,.036),shop);
    wall=mix(wall,rim*(.88+.11*block.y),trim);
    let occupancy=smoothstep(.26,.51,key.x+.13*select(0.,1.,shop));
    let light=occupancy*(1.-.89*climate.sun.w);
    // Day glass catches the sky above the roofline across the street.
    let ridge=floor(7.*p.x+key.x*4.);
    let skyline=.44+.18*magma_hash(vec2(ridge,key.y)).x+.13*p.x;
    let sky=smoothstep(skyline-.046,skyline+.038,p.y);
    let cool=mix(vec3(.05,.074,.082),vec3(.305,.379,.416),.72*sky+.28*clamp(p.y,0.,1.));
    let candle=mix(vec3(.67,.233,.056),vec3(1.22,.657,.237),key.y);
    let folds=.81+.14*sin(53.*p.x+2.*key.y)+.05*sin(125.*p.x);
    let curtain=smoothstep(.52+key.x*.37,.96,r+.17*p.y)*select(1.,0.,shop);
    var glass=mix(cool,candle,light)*mix(1.,folds*.63,curtain)*(.59+.42*p.y);
    if grade==2 { glass*=.13; }
    // Close glass transmits the actual room behind it. Keep a highlight
    // along the lead and retain the curtain on either side of a sash.
    let d=length(view);
    let clear_range=select(9.2,17.5,grade==2 || climate.house[1].w<0.);
    if pane>.95 && frame<.12 && curtain<.46 && d<clear_range {
        discard;
    }
    glass=mix(glass,vec3(.042,.029,.021),frame);
    let opening=1.-.48*exp(-max(0.,-cut)*16.);
    var color=mix(wall,glass*opening,pane);
    var emission=pane*(.25+.72*light)*(1.-frame);
    if grade>0 {
        let split=city_fracture(uv,key.x*8.,aa);
        let second=city_fracture(vec2(uv.x-.27,1.-uv.y),key.x*8.+2.,aa);
        let crack=max(split,select(0.,second,grade>1));
        color*=1.-.91*crack;
        emission*=1.-crack;
    }
    return vec4(color,emission);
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

fn city_timber(uv:vec2<f32>,c:vec3<f32>,pixel:f32,grade:i32)->vec3<f32>{
    let v=uv.y*7.46;
    let u=uv.x*.614+.41*floor(v);
    let plank=vec2(u,v);
    let seed=magma_hash(floor(plank));
    let knots=magma_noise(plank*vec2(3.,1.3));
    let grain=.94+.057*sin(34.*(v+.043*knots)+seed.x*17.);
    let joint=max(city_line(fract(v+.5)-.5,.026,pixel*6.),city_line(fract(u+.5)-.5,.003,pixel*.8))
        *(1.-smoothstep(.038,.093,pixel));
    let oak=mix(vec3(.372,.155,.065),vec3(.492,.259,.124),seed.y);
    var board=mix(oak,c,.39)*grain*(.83+.28*seed.x)*(.92+.18*knots)*(1.-.67*joint);
    if grade>0 {
        let crack=city_line(fract(v)-.38-.169*knots,.028,pixel*4.)*step(.60-.17*f32(grade),seed.x);
        board*=1.-.93*crack;
    }
    return board;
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
    let count=vec2<u32>(climate.contacts[0].xy);
    var dark=0.;
    var beam=vec3(0.);
    let night=1.-smoothstep(.07,.67,climate.sun.w);
    for(var i=0u;i<count.x;i++) {
        let v=climate.contacts[1u+2u*i];
        let dims=climate.contacts[2u+2u*i];
        let d=p-v.xy;
        let dist2=dot(d,d);
        if dist2>16. && (dims.w==0. || dist2>361.) {continue;}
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
            let beyond=x-dims.x;
            let span=.25+max(0.,beyond)*.245;
            let side=abs(z-.88*track)/span;
            let project=smoothstep(.1,2.4,beyond)*(1.-smoothstep(4.8,15.5,beyond));
            let pool=project*(1.-smoothstep(.0,1.45,side))/(1.+.051*max(0.,beyond));
            beam+=vec3(1.,.892,.67)*pool*abs(dims.w)*(.043+.58*night);
            let tail=vec2((x+dims.x+.56)*1.25,(z-.91*track)*2.14);
            let brake=mix(.034,.47,step(dims.w,0.));
            beam+=vec3(1.,.021,.005)*exp(-dot(tail,tail))*brake*abs(dims.w)*(.15+.85*night);
        }
    }
    for(var i=0u;i<count.y;i++) {
        let person=climate.contacts[33u+i];
        let d=p-person.xy;
        let rr=dot(d,d);
        if rr<1.8 { dark=max(dark,person.w*.69*exp(-.87*rr/(person.z*person.z))); }
    }
    return vec4(beam,dark);
}
