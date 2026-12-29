// Pigment is evaluated before lighting. A closed eyelid needs a dry
// feather surface even though the cornea beneath it stays curved.
fn transform_vertex_normal(n:vec3<f32>)->vec3<f32>{
    return feather_normal;
}

var<private> bird_ink:vec3<f32>;
var<private> eye_wet:f32;
var<private> glint:f32;
var<private> down_relief:f32;
var<private> pad_metal:f32;

fn raptor_eye(s:VertexOut,skin:vec3<f32>,p:vec2<f32>,aa:f32)->vec3<f32> {
    let owl = u.custom[3].y>.5;
    let blink = max(0.,u.custom[4].x);
    let arch = sqrt(max(0.,1.-1.24*p.x*p.x));
    let tilt = p.x*select(.14,.18,owl);
    // The lid follows the curve of the orbital rim.
    let orbit=length(vec2(p.x,(p.y-tilt)*1.24));
    let seam = tilt-.235*arch*arch+.034*p.x;
    let lid = mix(tilt+arch*select(.57,.54,owl),seam-.015,blink);
    let base = mix(tilt-arch*select(.595,.63,owl),seam+.015,blink);
    let gap = min(min(lid-p.y,p.y-base),.878-orbit);
    eye_wet = smoothstep(-aa,aa,gap)*(1.-smoothstep(.89,.986,blink));
    let closed=smoothstep(.06,.86,blink);
    let rim = smoothstep(mix(-.161,-.083,closed),mix(-.046,-.024,closed),gap);
    let fold = 1.-.24*exp(-49.*abs(p.y-lid-.174));
    // Downy edges turn into the dry crease without a hard border
    // where the eye patch returns under the surrounding feathers.
    let outer=smoothstep(.56,1.02,orbit);
    let frame=vec2(p.x+tilt*p.y,p.y-tilt);
    let flow=vec2(13.*frame.x+2.47*abs(frame.y),4.*frame.y);
    let fibre=comb(flow)+.59*comb(flow*vec2(2.38,1.65));
    let lint=fibre*(1.-smoothstep(.022,.089,aa));
    let margin=1.-smoothstep(.011,.13,abs(gap+.114));
    let husk=select(vec3(.107,.049,.029),vec3(.682,.649,.61),owl);
    let cover=mix(skin,husk,closed*(.75-.77*outer)+.055*outer);
    let shadow_line=1.-smoothstep(.035,.291,abs(gap+.04));
    let feather=cover*fold*(.998+.44*lint+.093*margin-.39*shadow_line);
    let trace=1.-closed*smoothstep(.618,.908,orbit+.14*lint);
    let fringe=smoothstep(.53,.972,orbit+.28*lint)*closed;
    let socket=mix(feather,skin*.962,fringe);
    let edge=mix(socket,vec3(.017,.011,.012),rim*trace);
    down_relief=(.00023*lint*(1.-rim)-.00048*shadow_line+.00024*margin)*(1.-fringe)*(1.-eye_wet);
    // The iris stays round in the socket. The advancing lid masks the
    // upper reflection and shades the pupil from above.
    let point = (p-vec2(-.068,.024))*select(vec2(1.36,1.235),vec2(1.27,1.2),owl);
    let r = length(point);
    let angle=atan2(point.y,point.x+.0001);
    let rays=sin(56.*angle+14.*r)*.23+cos(109.*angle-7.*r)*.13+.14*sin(angle*29.);
    let fibers=rays*(1.-smoothstep(.018,.103,aa));
    let fleck=comb(16.*point/(r+.001)+.27*sin(r*39.));
    let shade=select(vec3(.214,.048,.014),vec3(.622,.201,.003),owl);
    let light=select(vec3(.58,.247,.06),vec3(.983,.694,.053),owl);
    let shadow=.26+.74*smoothstep(.04,.81,lid-p.y);
    let daylight=1.-max(.78*indoors(s.position),evening());
    let pupil=select(.701,.772,owl)-select(.148,.249,owl)*daylight;
    let band=1.-smoothstep(.003,.055+aa,abs(r-pupil-.093-.047*fibers));
    let iris=mix(shade,light,smoothstep(.393,.866,r+.067*fibers));
    let amber=iris*shadow*(1.01+.82*fibers+.51*fleck+.28*band);
    let pigment=mix(vec3(.012,.009,.007),amber,1.-smoothstep(.788,.975,r-.049*fibers));
    let ball=mix(vec3(.0016,.0027,.004),pigment,smoothstep(pupil-aa,pupil+aa,r));
    // Recover the side of the face in the bird's frame, even when
    // the owl looks back and one eye crosses the breast midline.
    let axis=turn_feather(s.local_position.xy-vec2(.214,.114),u.custom[3].x*.78+.09);
    let cheek=turn_feather(vec2(axis.x,s.local_position.z),-u.custom[1].w).y;
    let shine = point+vec2(.235*sign(cheek),-.259);
    let shine2 = shine + vec2(.169*sign(cheek),.053);
    glint = eye_wet*(1.04*(1.-smoothstep(.023,.119+aa,length(shine)))+
        .55*(1.-smoothstep(.014,.064+aa,length(shine2)))+
        .044*(1.-smoothstep(.0,.039+aa,abs(gap-.051))))*(.48+.52*daylight);
    // Negative values move the nictitating membrane from the inner
    // corner toward the temple. Local +x points out on both eyes.
    let lead=-1.17-2.34*min(u.custom[4].x,0.)-.23*p.y*p.y;
    let membrane=1.-smoothstep(lead-.057-aa,lead+.057+aa,p.x);
    let line=1.-smoothstep(.012,.046+aa,abs(lead-p.x));
    let wash=vec3(.145,.177,.217)*(.66+.34*shadow);
    let glaze=mix(ball,wash,.31*membrane+.19*line);
    glint*=1.-.48*membrane;
    return mix(edge,glaze,eye_wet);
}

fn leather(coord:vec2<f32>,dt:f32,dye_base:vec3<f32>){
    // UV.x goes all the way around the rolled strap. Use its
    // transverse offset to place a stitched channel at each edge.
    let x=-sin(3.141593*coord.x);
    let z=abs(x);
    let keeper=coord.y>1.5;
    let y=select(coord.y,.167+.038*(coord.y-2.),keeper);
    let grain=comb(vec2(x*5.8,y*125.));
    let outl=comb(vec2(x*12.,y*229.));
    let dash=fract(29.*y)-.5;
    let groove=1.-smoothstep(.046,.21,abs(z-.641));
    let line=length(vec2(.85*max(0.,abs(dash)-.217),z-.641-.079*dash));
    let close=1.-smoothstep(.004,.019,dt);
    let seam=(1.-smoothstep(.022,.088,line))*close;
    let scuff=smoothstep(.75,.988,z);
    let leather=dye_base*(.96+.32*grain+.16*close*outl-.48*groove+.58*scuff);
    let linen=select(vec3(.782,.451,.171),vec3(.57,.59,.484),u.custom[3].y>.5);
    let dye=mix(leather,linen,.89*seam);
    let bar=abs(y-.186);
    let buckle=select(1.-smoothstep(.013,.019,bar),1.,keeper);
    let shine=1.-smoothstep(.001,.006,abs(bar-.009));
    let metal=select(vec3(.486,.273,.092),vec3(.88,.568,.178),charm_code(u.custom[3].w)>=4);
    bird_ink=mix(dye,metal*(.97+.24*shine-.27*z),buckle);
    down_relief=mix(.00033*grain-.00057*groove+.00086*seam,.0016+.0005*shine,buckle);
    charm_metal=.71*buckle;
    charm_light=.23*buckle*metal;
}

fn bib(p:vec3<f32>,footprint:f32) {
    let owl=u.custom[3].y>.5;
    if charm_shown(29,u.custom[3].w) {
        bird_ink*=1.-.54*harness_pressure(p,owl);
    }
    let throat=smoothstep(.13,.245,p.x)*smoothstep(-.09,.018,p.y);
    let flank=smoothstep(.021,.113,abs(p.z));
    bird_ink*=1.-.31*throat-.07*flank;
    if footprint>=.016 {return;}
    // Pigment follows the bend of the keel, under the overlapping barbs.
    let belt=1.-smoothstep(.018,.149,abs(p.x-.046+.23*abs(p.z)));
    let lengthwise=p.x+p.y*.89;
    let crosswise=p.z*(1.+.56*p.x)+.0018*sin(74.*lengthwise+26.*p.z);
    let tips=comb(vec2(78.*crosswise,13.*lengthwise));
    let strands=1.-smoothstep(.001,.007,footprint);
    let banding=1.-smoothstep(.004,.016,footprint);
    let barb=comb(vec2(crosswise*376.,lengthwise*42.))*strands;
    let down=comb(vec2(crosswise*619.,lengthwise*34.))*strands;
    let band=(.34+.66*belt)*banding;
    let stain=smoothstep(.19,.36,tips+.061*down+.042*barb)*band;
    let pigment=select(vec3(.21,.115,.104),vec3(.51,.44,.43),owl);
    let dash=select(stain,stain*.66*flank,owl)*(1.-throat);
    bird_ink*=mix(vec3(1.),pigment,dash)*(1.+.22*barb+.37*down);
    down_relief+=.00032*barb+.00028*down;
}

// One closed 0..1 interval per blade (also used by the rank trim).
fn feather_number(length_id:f32)->f32 {
    return floor(length_id*.5+.25);
}
fn shade(s:VertexOut, paint:vec4<f32>)->vec4<f32>{
    let base=fibre_base(s,paint);
    let joint=round(s.uv.x);
    let number=select(0.,feather_number(s.uv.y),joint==1. || joint==2. || joint==14. || joint==6. || joint==7. || joint==12.);
    let coord=vec2((s.uv.x-joint)*2.5,s.uv.y-2.*number);
    let side=abs(coord.x);
    let dx=dpdx(coord);
    let dy=dpdy(coord);
    let barb=coord.y*16.-side*4.;
    let width=fwidth(barb);
    // Turn the shortest vanes into soft, swept groups of barbs.
    let across=coord.x*select(1.09,1.58,joint==8.)+.109*sin(2.9*coord.y+.61*coord.x);
    let texel=fwidth(across);
    let narrow=1.-smoothstep(.093,.25,texel);
    let aa=clamp(.66*length(fwidth(coord)),.009,.112);
    let footprint=length(fwidth(s.local_position));
    let coverage=smoothstep(.29,.83,length(s.view_position));
    let dither=fract(52.9829189*fract(dot(floor(s.clip.xy),vec2(.06711056,.00583715))));
    if u.custom[4].y<.5 && coverage<=dither {discard;}
    bird_ink=base.rgb;
    if joint==29. {
        leather(coord,abs(dx.y)+abs(dy.y),base.rgb);
    } else if joint>=26. {
        bird_ink=trinket(s.uv,u.custom[3].w,base.r,aa);
        down_relief=charm_relief;
    } else if joint==4. {
        bird_ink=raptor_eye(s,base.rgb,vec2(coord.x,2.*coord.y-1.),aa);
        scatter_fibres(.27*(1.-eye_wet),length(s.view_position));
    } else if joint==7. || joint==8. {
        let tip=smoothstep(.22,.94,coord.y);
        let bib=joint==8.;
        // Each tuft tapers through a shoulder halfway to its tip.
        // Break up both edges into narrow, swept groups of barbs.
        let span=max(.064,min(1.-.468*coord.y,1.468-1.404*coord.y));
        let close=1.-smoothstep(.26,.51,texel);
        let seed=dot(base.rgb,vec3(2.41,1.77,1.64));
        let line=coord.x+.132*coord.y+.119*side;
        let group=comb(vec2(2.37*line+seed,.69*coord.y+seed));
        let tuft=comb(vec2(4.88*line+seed,.98*coord.y+.47*seed));
        let soft=comb(vec2(12.5*line+.16*tip,1.54*coord.y+seed));
        let plume=.49*group*close+.71*tuft*narrow+.51*soft*(1.-smoothstep(.054,.115,texel));
        let edge=side-span+.124+.127*tip+.44*plume;
        if number==0. && edge*close>.063 {discard;}
        let hollow=smoothstep(.44,.96,side/span)*close;
        down_relief=plume*.00042-.00011*hollow;
        bird_ink*=1.+.77*plume+select(.074,.026,bib)*tip-.102*hollow;
    } else if joint==12. && number!=0. {
        let grain=comb(vec2(coord.x*71.,coord.y*103.))*(1.-smoothstep(.0009,.0034,footprint));
        let bead=abs(coord.x+.26);
        let wire=select(0.,1.-smoothstep(.068,.125+aa,bead),number==2.);
        var hide=base.rgb*(1.+.83*grain);
        down_relief=.00052*grain+.00064*wire;
        if number==3. {
            // Roll the facing over the lining. Measure the strap in model
            // metres so a longer support doesn't stretch its rivets.
            let span=.142+u.custom[0].x*(.142/.089);
            let z=(coord.y-.237)*span;
            let y=-sin(3.14159*coord.x);
            let trim=abs(y-.22);
            let layer=smoothstep(.096,.157,trim);
            let belt=1.-smoothstep(.0105,.013+footprint,abs(z));
            let seam=abs(abs(z)-.008);
            let thread=(1.-smoothstep(.00042,.00081+footprint,seam))*
                smoothstep(-.32,.26,cos(208.*coord.x))*(1.-smoothstep(.0013,.0034,footprint));
            let r=length(vec2(z,(.024+.044*u.custom[0].y)*(y-.22)));
            let cap=1.-smoothstep(.0054,.0061+min(.0014,footprint),r);
            let bevel=1.-smoothstep(.00018,.00094+footprint,abs(r-.0046));
            let dome=1.-smoothstep(.0,.0058,r);
            let button=vec3(.54,.243,.064)*(.47+.51*smoothstep(.185,.295,y)+.38*dome-.41*bevel);
            hide*=.49+.4*layer+.25*smoothstep(.21,.53,y);
            hide=mix(hide,vec3(.043,.017,.009)*(1.+.68*grain),belt);
            hide=mix(hide,vec3(.27,.16,.085),thread);
            hide=mix(hide,button,cap);
            down_relief+=.0014*layer+.0018*belt+.00047*thread+cap*(.0013+.0019*dome-.00036*bevel);
            pad_metal=cap;
        }
        pad_metal=max(pad_metal,wire);
        bird_ink=mix(hide,vec3(.36,.172,.048),wire);
    } else if joint==12. {
        let edge=max(side,abs(2.*coord.y-1.));
        let band=1.-smoothstep(.005,.014,abs(edge-.809));
        let stitch=smoothstep(-.6,.2,sin(102.*(coord.x+coord.y*2.)));
        let seam=band*stitch;
        // A pressed flight feather on the exposed leather when the
        // bird lifts off. The incision and the shaft catch opposite edges.
        let axis=coord.x+.27*coord.y-.14;
        let quill=1.-smoothstep(.017,.04,abs(axis));
        let outline=abs(axis)*3.36+pow(abs(2.*coord.y-1.)*1.59,2.);
        let emboss=(1.-smoothstep(.85,1.01,outline));
        let cut=cos(58.*coord.y-12.*abs(axis));
        let stamp=emboss*(.5+.23*cut+.38*quill);
        let crease=.073*sin(43.*coord.x)*cos(121.*coord.y);
        let shadow=1.-.59*smoothstep(.76,.992,u.custom[3].z)*
            (1.-smoothstep(.15,.49,abs(side-.43)))*(1.-smoothstep(.18,.71,abs(2.*coord.y-1.)));
        bird_ink=mix(base.rgb*(1.+crease-.63*stamp),vec3(.37,.19,.078),seam)*shadow;
        down_relief=.00074*seam+.00033*crease-.0012*stamp;
    } else if joint==10. {
        let scale=cos(55.*coord.y+cos(3.*coord.x));
        bird_ink*=1.+.117*scale;
        down_relief=.000109*scale;
    } else if joint==6. && number>=2. {
        // The fold and tongue stay damp inside the hard ridges.
        let grain=comb(coord*vec2(14.,27.))*(1.-smoothstep(.011,.054,aa));
        bird_ink*=1.+.22*grain;
        down_relief=.000044*grain;
    } else if joint==6. {
        let curve=coord.x+.075*coord.y;
        let grain=comb(vec2(45.*curve,4.*coord.y));
        let stria=comb(vec2(109.*curve,24.*coord.y))*(1.-smoothstep(.008,.035,aa));
        let finish=1.-smoothstep(.009,.041,aa);
        let wear=smoothstep(.73,1.,coord.y)*.42;
        let gloss=vec3(.46,.538,.592)*(.026+wear*.084);
        let edge=1.-smoothstep(.006,.06,abs(sin(3.14159*coord.x)));
        bird_ink=bird_ink*(1.+.37*grain*finish+.42*stria)+gloss*(.29+.84*edge);
        down_relief=.000068*grain+.000031*stria;
    } else if joint==9. {
        // Fine, oblique barbs and a soft scalloped tip on the mantle.
        let blade=coord.y+.098*side*side;
        let resolved=1.-smoothstep(.15,.74,width);
        let fine=(.086*sin(6.283*barb)+.063*sin(10.17*barb))*resolved;
        let stria=comb(vec2(across*13.-4.*coord.y,coord.y*3.));
        let plume=fine+.55*stria*(1.-smoothstep(.023,.096,texel));
        if blade>.992+.29*plume {discard;}
        let edge=smoothstep(.68,.98,side);
        let shaft=smoothstep(.025,.126,side);
        let taper=1.-smoothstep(.72,1.,coord.y);
        bird_ink*=1.+plume-.15*edge+.127*(1.-shaft)*taper;
        down_relief=.00039*plume+.00035*(1.-shaft)*taper;
    } else if joint==1. || joint==2. || joint==14. || joint>=16. {
        feather(s,coord,number,dx,dy);
    }
    if joint==0. || joint==8. || joint==9. {bib(s.local_position,footprint);}
    // The ruff and breast scatter more light than the underlying skin.
    // Leave the shadows between overlapping flight feathers intact.
    let down=joint==7. || joint==8.;
    if down || joint==0. || joint==3. || joint==9. {
        scatter_fibres(select(.27,.46,down),length(s.view_position));
    }
    return vec4(bird_ink,base.a);
}
