// The brick courses, paving, glazing and shop stock are generated from
// coordinates in metres or the charts in architecture/city.rs.
const CITY:i32=128;

fn city_line(d:f32,width:f32,aa:f32)->f32 {
    return 1.-smoothstep(width-aa,width+aa,abs(d));
}

fn city_box(p:vec2<f32>,wh:vec2<f32>,aa:f32)->f32 {
    let d=abs(p)-wh;
    return 1.-smoothstep(-aa,aa,max(d.x,d.y));
}

fn city_joint(at:vec2<f32>,size:f32,pixel:f32)->f32 {
    let edge=.5-abs(fract(at)-.5);
    return (1.-smoothstep(size-pixel,size+pixel,min(edge.x,edge.y)))*(1.-smoothstep(.13,.57,pixel));
}

fn street(p:vec2<f32>,apron:vec2<f32>,c:vec3<f32>)->vec3<f32>{
    // The gutter turns the corner before the paving. Give the crossing
    // its own bond rather than cutting the cobbles across a diagonal.
    let axis=min(abs(p.x),abs(p.y));
    let dist=length(max(vec2(3.84)-abs(p),vec2(0.)));
    let road=smoothstep(1.0,1.05,dist);
    let pixel=max(apron.x,apron.y);
    let q=select(p,p.yx,abs(p.x)>abs(p.y) && abs(p.x)>3.);
    let clay=magma_noise(p*.53);
    var at=mix(p*vec2(1.62,1.91),q*vec2(3.13,4.46),road);
    at+=.044*vec2(magma_noise(3.7*p),magma_noise(p.yx*5.7));
    at.x+=floor(at.y)*.5;
    let key=magma_hash(floor(at));
    let block=mix(vec3(.96,.92,.84),vec3(.49,.525,.553),road);
    let edge=abs(fract(at)-.5);
    let seam=city_joint(at,.027,pixel*2.4);
    let bevel=1.-smoothstep(.02,.09+pixel,.5-max(edge.x,edge.y));
    let warm=mix(vec3(.71,.81,.91),vec3(1.14,1.05,.92),key.y);
    var stone=(.31*c+.69*vec3(.52))*block*warm*(.74+.46*key.x)*(.82+.29*clay);
    stone*=1.-.51*seam-.16*bevel+.19*bevel*step(.5,fract(at.y));
    // Dressed kerbstones, drainage channels, iron grates, two wheel ruts.
    let along=max(abs(p.x),abs(p.y));
    let kerb=city_line(dist-.957,.112,pixel);
    let drain=city_line(dist-1.22,.151,pixel);
    let wear=city_line(axis-1.09,.086,.11)*road;
    let dirt=magma_noise(p*vec2(.71,.89));
    stone*=1.-.35*drain-.125*wear-.18*smoothstep(.44,.84,dirt)*road;
    stone=mix(stone,vec3(.436,.397,.332)*(.86+.24*clay)*(1.-.6*city_line(fract(along*1.43)-.5,.014,pixel)),kerb);
    let drain_at=along-6.78;
    let iron=city_line(drain_at,.405,pixel)*drain;
    let grate=city_line(fract(drain_at*11.)-.5,.21,12.*pixel);
    return mix(stone,vec3(.105,.102,.095)*(1.-.85*grate),iron);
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
    let chart=abs(face);
    let role=code&7;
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
    let w=select(select(.265,.305,hall),.405,shop);
    let sill=select(select(.245,.16,hall),.23,shop);
    let top=select(select(.818,.89,hall),.85,shop);
    let p=vec2(uv.x,(uv.y-sill)/(top-sill));
    let r=abs(p.x)/w;
    let arch=hall || (!shop && chart.x>=256.);
    let radius=select(0.,w,arch);
    let arc=length(vec2(p.x,max(0.,p.y-(1.-radius))))-w;
    let straight=max(abs(p.x)-w,(p.y-1.)*.7);
    let cut=max(-p.y*.7,select(straight,arc,arch));
    let pane=select(1.-smoothstep(-aa,aa,cut),0.,solid);
    if face.x<0. && pane>.5 {discard;}
    let trim=select(city_line(cut-.027,.029,aa),0.,solid);
    // Deep jambs, damp lower courses and soot under the eaves.
    let shade=1.-.29*exp(-13.*abs(uv.y-1.))-.31*exp(-11.*abs(uv.y));
    wall*=shade*(.96+.04*weather);
    let rim=select(vec3(.64,.519,.39),vec3(.109,.061,.036),shop);
    wall=mix(wall,rim*(.88+.11*block.y),trim);
    let xbars=select(select(2.,4.,hall),5.,shop);
    let bars=city_line(fract((p.x/w+.999)*.5*xbars+.5)-.5,.041,aa*xbars);
    let horiz=city_line(fract(p.y*select(3.,5.,hall)+.5)-.5,.038,aa*5.);
    let frame=max(max(bars,horiz),city_line(cut,.021,aa));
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
    let clear_range=select(9.2,17.5,grade==2 || climate.house[1].w>.5);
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
