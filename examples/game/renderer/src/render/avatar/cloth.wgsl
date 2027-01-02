// The secondary UV is a canonical, undeformed pattern in metres. This
// keeps stitches on the cloth as the silhouette bends around a joint.
fn vesper_ridge(x:f32,width:f32)->f32 {
    let a=x/max(.00035,width);
    return exp(-a*a);
}

// Photographed legs unroll about the line from hip to knee to ankle and open at the
// inseam. Keep this in step with legs in vesper/capture.mjs.
fn vesper_leg(p:vec3<f32>)->vec2<f32> {
    let shin=clamp((p.y-.084)/.416,0.,1.);
    let thigh=clamp((p.y-.5)/.439,0.,1.);
    let axis=mix(mix(vec2(.185,-.054),vec2(.145,-.01),shin),vec2(.103,.024),thigh);
    let turn=atan2(p.z-axis.y,abs(p.x)-axis.x)/6.2831853+.5;
    return vec2(select(0.,.5,p.x<0.)+.5*turn,clamp((p.y-.06)/1.02,0.,1.));
}
fn vesper_print(p:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    // The atlas holds about 1.6 texels a millimetre.
    let span=max(length(dpdx(p)),length(dpdy(p)))*1600.*f32(textureDimensions(emissive_map).x)/2048.;
    return textureSampleLevel(emissive_map,emissive_sampler,uv,log2(max(span,1.))).rgb;
}

// A photographed fabric (vesper/attach.mjs) is found from the rest position:
// the trunk unrolls about the spine and opens at the front, each sleeve about
// the line from shoulder to elbow to wrist and opens under the arm. Keep this
// in step with fabric in vesper/capture.mjs. The angle jumps where a chart
// opens, so the mip level comes from the rest position, which does not.
fn vesper_fabric(s:VertexOut)->vec3<f32> {
    let p=vec3(s.uv1,s.uv2.x);
    // Jeans are twill, and nothing else of theirs has a style.
    if u.custom[7].x==9. && u.custom[8].w==0. {return vesper_print(p,vesper_leg(p));}
    let q=vec3(abs(p.x),p.y,p.z);
    let shoulder=vec3(.19,1.47,-.015);
    let elbow=vec3(.387,1.272,-.03);
    let wrist=vec3(.579,1.092,.035);
    let fore=dot(q-elbow,wrist-elbow)>0.;
    let origin=select(shoulder,elbow,fore);
    let axis=normalize(select(elbow,wrist,fore)-origin);
    var along=dot(q-origin,axis);
    let radius=q-origin-along*axis;
    along+=select(0.,distance(shoulder,elbow),fore);
    var uv=vec2(atan2(p.x,.02-p.z)/6.2831853+.5,.55*clamp((p.y-.95)/.75,0.,1.));
    // Inside the armhole only the top of the shoulder is the sleeve's. The
    // chest and the shoulder blades beside it lie at another depth on each
    // model, and one photograph has to fit both.
    let trunk=along<0. && abs(p.z-shoulder.z)>.03;
    if length(radius)<=.095 && along>=-.14 && !trunk {
        let outward=normalize(cross(vec3(0.,0.,1.),axis));
        let turn=atan2(dot(radius,cross(axis,outward)),dot(radius,outward))/6.2831853+.5;
        uv=vec2(select(0.,.5,p.x<0.)+.5*turn,.55+.45*clamp((along+.14)/.72,0.,1.));
    }
    return vesper_print(p,uv);
}

// Folds that an arm presses into its sleeve, as a height in metres, and the
// light that reaches them. Rows 10 and 11 hold, for the left arm and the right, where the forearm has gone from its
// rest, then how far the upper arm points down (Travel::sleeves). A fold stays
// where it is in the cloth and only deepens with the joint: none pops up, and
// none slides.
fn vesper_crease(t:f32,soft:f32)->f32 {
    // Cloth buckles in round tubes with sharp valleys between them. 0 on average.
    let c=cos(t);
    return sqrt(c*c+soft)-sqrt(.42+soft);
}
fn vesper_folds(s:VertexOut,pixel:f32)->vec2<f32> {
    // No valley is sharper than a few pixels.
    let soft=.02+vesper_sq(45.*pixel);
    let side=select(1.,-1.,s.uv1.x<0.);
    let q=vec3(side*s.uv1.x,s.uv1.y,s.uv2.x);
    let arm=u.custom[select(10,11,side<0.)];
    // From the shoulder to the wrist, through the elbow.
    let line=vec3(.714,-.694,.092);
    let at=q-vec3(.387,1.272,-.03);
    let along=dot(at,line);
    let out=at-along*line;
    let far=dot(out,out);
    let sleeve=1.-smoothstep(.0085,.0125,far);
    let around=out*inverseSqrt(max(far,1.e-8));
    // 1 inside the elbow and -1 over its point. A straight one is about to bend
    // to the front.
    let gone=vec3(side*arm.x,arm.yz);
    let front=gone-line*dot(gone,line)+vec3(0.,0.,.15);
    let toward=front*inverseSqrt(max(dot(front,front),1.e-6));
    let inner=dot(around,toward);
    let aside=dot(around,cross(line,toward));
    // Pressed together on the inside and pulled apart over the point, the same
    // folds fan out from the bend. No two are as deep.
    let bent=.22+.78*min(length(gone)/1.4,1.);
    let uneven=.35+1.3*vesper_noise(vec2(along*38.+7.*side,2.*aside+1.5*inner));
    let fan=along/(.0125-.0035*inner)+.9*aside+.8*sin(2.6*aside+27.*along);
    // Two sizes of them: the small ones are gone at a few metres.
    let elbow=bent*exp(-along*along/.012)*(.0062+.0034*inner)
        *(uneven*vesper_crease(fan,soft)+1.5*vesper_crease(.43*fan+1.1,soft));
    // A hanging sleeve falls from the point of the shoulder.
    let turn=atan2(around.z,dot(around,vec3(.697,.717,0.)));
    let down=along+.279;
    let hang=smoothstep(.45,.98,arm.w)*smoothstep(.01,.08,down)*(1.-smoothstep(.1,.25,down));
    let drape=hang*uneven*.0068*vesper_crease(2.5*turn+24.*down+1.6*sin(2.*turn+9.*down+side),soft);
    // A lifted one hangs from the armpit, and a lowered one shuts it.
    let pit=q-vec3(.224,1.33,-.01);
    let reach=dot(pit,pit);
    let shut=smoothstep(.05,.7,arm.w);
    let armpit=(1.-shut)*exp(-reach/.0075)*smoothstep(.0003,.003,dot(pit.xy,pit.xy))
        *.0055*vesper_crease(4.*atan2(pit.y,pit.x)+30.*q.z,soft);
    let height=sleeve*(elbow+drape)+armpit;
    // Light hardly gets into a valley.
    return vec2(height,(1.+clamp(75.*height,-.5,.12))*(1.-.65*shut*exp(-reach/.002)));
}

struct VesperWeave {
    albedo:vec3<f32>, height:f32, rough:f32, thread:vec4<f32>,
    // How much white cotton shows through a worn dye.
    cotton:f32,
    // The part of the height that is seen from any distance.
    fold:f32,
    // Screen-space slope of folds narrower than a derivative quad.
    rise:vec2<f32>,
}
var<private> vesper_weave:VesperWeave;

// Denim cut by vesper/trucker.mjs. uv2.y is the distance to a seam: 0 at the
// edge of the upper layer, .03 away from any, .06 where a layer goes under.
// Two rows of thread hold a lap down, one holds an edge. uv is laid along the
// grain at 37.5 tiles a metre, so a row runs along the axis the distance does
// not change on.
fn vesper_sewn(s:VertexOut,cloth_in:VesperWeave)->VesperWeave {
    var cloth=cloth_in;
    let d=s.uv2.y;
    let at=s.uv/37.5;
    let gap=vec2(dpdx(d),dpdy(d));
    let dx=dpdx(at);
    let dy=dpdy(at);
    let turned=abs(gap.x*dy.y-gap.y*dx.y)>abs(gap.y*dx.x-gap.x*dy.x);
    let along=select(at.x,at.y,turned);
    let pixel=max(length(dx),length(dy));
    let fine=1.-smoothstep(.0006,.0018,pixel);
    // Worn edges narrower than a pixel would sparkle. The photograph has them
    // too, broader and averaged.
    let clear=1.-smoothstep(.0012,.004,pixel);
    // A row narrower than a pixel keeps its share of the pixel.
    let width=max(.00052,.8*pixel);
    let rows=(vesper_ridge(d-.002,width)+vesper_ridge(d-.0085,width))*.00052/width;
    let dash=mix(.7,smoothstep(-.75,-.35,cos(along*2094.)),fine);
    let stitch=rows*dash;
    // Washing rubs the indigo off whatever stands proud: edges first, then
    // the ropes that a shrunken seam twists into.
    let patchy=vesper_noise(vec2(along*140.,d*300.));
    let rope=vesper_noise(vec2(along*230.+d*200.,d*170.));
    let lap=clear*(1.-smoothstep(.009,.0135,d));
    let edge=clear*(1.-smoothstep(.0008,.0045,d));
    let proud=lap*smoothstep(.45,.8,rope);
    let shadow=smoothstep(.052,.0595,d);
    let pucker=clear*vesper_ridge(d-.0145,.0055)*(vesper_noise(at*130.)-.5);
    let sunk=vesper_ridge(d-.002,.0012)+vesper_ridge(d-.0085,.0012);
    // Between seams the weave is the cloth's own (vesper/textiles.mjs). Its
    // warp was spun and dyed unevenly, which streaks it.
    let slub=.7*fine*(vesper_noise(s.uv*vec2(43.,9.))-.5)+clear*(vesper_noise(s.uv*vec2(17.,6.))-.5);
    cloth.cotton=clamp(.55*edge*(.3+.7*patchy)+.18*proud+.22*max(pucker,0.),0.,.65);
    cloth.albedo*=1.+.18*slub+.5*pucker-.2*lap*(1.-smoothstep(.15,.5,rope))
        -.42*shadow-.16*sunk;
    cloth.height+=fine*(.00028*stitch-.0002*sunk+.0007*lap*(rope-.5)+.0011*pucker+.00006*slub);
    cloth.rough+=.1*cloth.cotton;
    cloth.thread=vec4(.47,.2,.055,clamp(1.25*stitch,0.,1.)*.92);
    return cloth;
}

// A roll and the trough tucked underneath it. Differentiate the smooth
// distance field, then evaluate the slope at each pixel. Differencing the
// final height would give four pixels the same highlight at a time.
fn vesper_pleat(t:f32,width:f32)->vec3<f32> {
    let p=t/width;
    let q=1.25*p+1.45;
    let high=exp(-p*p);
    let low=.73*exp(-q*q);
    let slope=2.*(1.25*q*low-p*high)/width;
    return vec3(high-low,slope*vec2(dpdx(t),dpdy(t)));
}

// The T-shirt sewn and hung by vesper/tee.mjs. Its folds are in the mesh; here are the knit
// and the thread. uv is the pattern in metres, x across and y up from the hem or the cuff:
// the front around 0, the back around 1, the sleeves around 2 and 3, the band around 4.
// uv2.y is the distance to the band up to .06, and from .94 up one minus the distance to
// another seam. All of it fades out before it is finer than the pixels.
fn vesper_jersey(s:VertexOut,cloth_in:VesperWeave)->VesperWeave {
    var cloth=cloth_in;
    let at=s.uv;
    let right=dpdx(at);
    let down=dpdy(at);
    // How much cloth a pixel spans across the pattern and along it.
    let across=length(vec2(right.x,down.x));
    let along=length(vec2(right.y,down.y));
    let pixel=max(across,along);
    let band=smoothstep(3.4,3.5,at.x);
    // No distance grows faster than the cloth. Where this does it jumps from one range to
    // the other, and a sample beside that triangle would find a thread there.
    let edge=vec2(dpdx(s.uv2.y),dpdy(s.uv2.y));
    let jump=step(3.*pixel,length(edge));
    let seam=max(1.-s.uv2.y,jump);
    let collar=max(mix(s.uv2.y,1.,band),jump);
    let clear=1.-smoothstep(.0012,.004,pixel);
    // Where two pieces meet the cloth dips to the thread.
    let width=max(.0014,.7*pixel);
    var groove=.0014/width*(vesper_ridge(seam,width)+.8*vesper_ridge(collar,width));
    groove*=.4+1.2*vesper_noise(at*47.);
    let height=mix(at.y,1.,band);
    if !PORTRAIT {
        // Across the pit the two rows of thread in a hem are one line, and only
        // the lines show that the shirt is sewn.
        let rows=max(.003,.7*pixel);
        groove+=.003/rows*vesper_ridge(height-.0214,rows);
        cloth.albedo*=1.-.3*groove;
        if cinematic() {
            // Secondary folds in the slack of the coarser game mesh. The
            // sleeve pulls diagonally from the armhole and the waist gathers
            // over the belt. Work in sewn metres so the ridges follow a pose.
            let x=at.x-round(at.x);
            let side=abs(x);
            let stride_phase=u.custom[0].z*cos(u.custom[0].y);
            let back=step(.5,at.x);
            let y=at.y+x*(.145-.23*back+.057*stride_phase);
            let visible=(1.-band)*(1.-smoothstep(.007,.023,pixel))*min(1.,u.custom[7].y);
            let free=smoothstep(.016,.04,at.y)*smoothstep(.001,.012,min(seam,collar));
            let sway=vesper_noise(at*vec2(12.,21.))-.5;
            let flank=vesper_ridge(side-.163,.09);
            let pull=vesper_pleat(y-.243-.66*side+.023*sway,.022);
            let hang=vesper_pleat(side-.119+.032*sin(10.*y+6.*x)+.023*sway,.024);
            let hem=y-.102-1.2*x*x+.027*sin(x*19.+.7)+.023*sway;
            let gather=vesper_pleat(-hem,.019);
            let tug=vesper_pleat(y-.168+.42*x+.02*sway,.016);
            let trunk=.004*flank*pull+.0044*hang*vesper_ridge(y-.29,.21)
                +.0036*gather*(.16+.87*flank)+.003*tug*vesper_ridge(x+.115,.097);
            let pinch=y-.07-.4*side+.018*sway;
            let relief=select(trunk,.0029*vesper_pleat(pinch,.017),at.x>=1.5);
            let lap=vesper_ridge(height-.026,.005)+vesper_ridge(min(collar,seam)-.008,.006);
            cloth.rise=visible*free*relief.yz;
            cloth.fold+=visible*(.00055*lap-.00038*groove);
            cloth.albedo*=1.+visible*(free*(37.*relief.x+.073*sway)-.065*lap);
        }
        return cloth;
    }
    cloth.albedo*=1.-.09*groove;
    thrown_in=.3;

    // The ends of both pieces lie under the back, 7 mm wide, and lift it. A sleeve
    // starts under the edge of the body, which stands a millimetre above it.
    let sleeve=step(1.5,at.x);
    let lap=step(.5,at.x)*(1.-sleeve)*(1.-smoothstep(.0055,.0085,seam));
    let under=sleeve*(1.-smoothstep(0.,.007,seam));
    // The thread is shorter than the cloth, which puckers beside it and evens out.
    let drawn=vec2(exp(-vesper_sq(seam/.014)),exp(-vesper_sq(collar/.016)));
    let gathers=1.6*vesper_noise(at*vec2(70.,64.)+7.)+.6*vesper_noise(at*vec2(170.,182.))-1.1;
    // The hem is folded up inside and held by two rows of thread.
    let fold=1.-smoothstep(.0235,.0262,height);
    let roped=fold*(vesper_noise(vec2(at.x*88.+at.y*150.,at.y*60.))-.5);
    let turned=abs(edge.x*down.y-edge.y*right.y)>abs(edge.y*right.x-edge.x*down.x);
    let run=select(select(at.y,at.x,turned),at.x,height<.06);
    let line=max(.00034,.7*pixel);
    let row=(vesper_ridge(height-.0185,line)+vesper_ridge(height-.0243,line)
        +vesper_ridge(collar-.0052,line))*.00034/line;
    let dash=mix(.72,smoothstep(-.7,-.3,cos(run*2244.)),1.-smoothstep(.0005,.0012,pixel));
    let sunk=vesper_ridge(height-.0185,.0013)+vesper_ridge(height-.0243,.0013)+vesper_ridge(collar-.0052,.0013);
    cloth.height+=clear*(.0004*lap-.0011*under-.0004*groove+.0009*dot(drawn,vec2(1.,1.1))*gathers
        +.0004*fold+.0007*roped-.00028*sunk+.0003*row*dash);
    cloth.albedo*=1.+clear*(.1*row*dash-.07*sunk-.1*under*under);

    // Cotton yarn is thick and thin along a row, and no two rows are alike.
    let slub=vesper_noise(vec2(at.x*41.,at.y*1650.))-.5;
    let lint=vesper_noise(at*vec2(930.,1120.))-.5;
    let cloud=vesper_noise(at*vec2(210.,390.))-.5;
    let soft=vec3(1.-smoothstep(.0003,.0007,along),1.-smoothstep(.0004,.001,pixel),1.-smoothstep(.0012,.003,pixel));
    let yarn=dot(soft,vec3(slub,lint,cloud)*vec3(.08,.13,.08));
    // Columns of loops, .9 mm apart, each a chain of V's. The band is knitted in ribs.
    let sway=.12*(vesper_noise(vec2(at.x*300.,at.y*90.))-.5);
    let column=at.x*mix(1110.,620.,band)+sway;
    let middle=abs(fract(column)-.5);
    let loops=1.-smoothstep(.2,.4,max(across*1110.,along*1450.));
    let ribs=1.-smoothstep(.2,.36,across*mix(1110.,620.,band));
    let uneven=.6+.8*vesper_hash(vec2(floor(column),3.));
    // A yarn is darker for some centimetres, so the columns show where the loops do not.
    let streak=ribs*(vesper_noise(vec2(at.x*1110.,at.y*70.))-.5)
        +(1.-smoothstep(.0006,.0012,across))*(vesper_noise(vec2(at.x*520.,at.y*120.))-.5);
    // The loops of two columns never quite line up, or they would make a mesh.
    let slip=vesper_hash(vec2(floor(column),8.))+1.5*vesper_noise(vec2(floor(column)*.7,at.y*140.));
    let chain=.5+.5*cos(6.2831853*(at.y*1450.+1.1*middle+slip));
    let wale=uneven*(smoothstep(0.,.32,middle)-.62);
    cloth.height+=ribs*mix(.00005,.00016,band)*wale+loops*(1.-.6*band)*.00004*chain+.00025*yarn;
    cloth.albedo*=1.+yarn+ribs*mix(.07,.09,band)*wale+.06*streak+loops*.04*(chain-.5);
    cloth.rough+=.5*yarn;
    return cloth;
}

fn vesper_cloth(s:VertexOut,kind:f32)->VesperWeave {
    var cloth=VesperWeave(vec3(1.),0.,0.,vec4(0.),0.,0.,vec2(0.));
    let x=s.uv1.x;
    let y=s.uv1.y;
    let z=s.uv2.x;
    let lateral=abs(x);
    let pace=u.custom[0].z;
    let phase=u.custom[0].y;
    let step_w=pace*sin(phase+sign(x)*1.571);
    let flow=dot(u.custom[5].xyz,vec3(1.6,.48,1.3));
    let close=u.custom[7].y;
    let pattern=vec2(x+.48*z,y-.25*z);
    let slub=vesper_noise(pattern*vec2(443.,64.))-.5;
    let fleck=vesper_noise(pattern*86.)-.5;
    let broad=vesper_noise(pattern*14.)-.5;
    let grain=.065*slub+.051*fleck+.043*broad;
    cloth.rough=.05*slub+.077*fleck;
    cloth.albedo=vec3(1.+grain);

    if kind==8. && u.custom[8].w==33. {
        // The noises above are for a chart in space. This shirt has its own.
        cloth.albedo=vec3(1.);
        cloth.rough=0.;
        if close>0. {cloth=vesper_jersey(s,cloth);}
    } else if kind==8. {
        let side=smoothstep(.056,.189,lateral);
        let rib=vesper_ridge(y-1.31-.113*x,.098)*vesper_ridge(lateral-.173,.055);
        let waist=vesper_ridge(y-1.117,.122);
        let arm=smoothstep(.2,.32,lateral);
        let along=atan2(x,z-.016);
        let tension=y+.044*step_w*x+.019*sin(10.*x+18.*y+flow*11.+step_w*.39);
        let curl=sin(118.*tension+2.3*sin(x*19.+4.3*y)+flow*26.);
        let pinch=sin(167.*(y-.52*lateral)+2.26*sin(lateral*36.+y*11.+step_w*.43+13.*x));
        let soft=sin(92.*x+5.12*y+2.*sin(20.*y+along*1.3));
        let bunch=sin(152.*y+4.32*sin(along*2.+5.*y)+1.9*cos(y*9.+along*3.)+step_w*side);
        let fold=rib*(.63*pinch+.42*soft)+waist*(.51*curl+.45*soft+.49*bunch)
            +.29*arm*sin(192.*(y-lateral)+2.*cos(38.*z)+step_w)
            +.16*side*soft;
        let edge=s.uv2.y;
        let seam=lateral-(.183+.35*(y-1.37)+.13*z);
        let armhole=vesper_ridge(seam,.0026)*smoothstep(1.291,1.35,y);
        let binding=vesper_ridge(edge-.0163,.0016);
        let ribbing=1.-smoothstep(.006,.018,edge);
        let angle=x+z*.74-y*.56;
        let thread=.4+.6*smoothstep(-.77,-.22,cos(angle*1320.));
        let stitch=thread*(vesper_ridge(edge-.0105,.00094)+vesper_ridge(edge-.0064,.00089));
        let raised=vesper_ridge(seam+.0038,.001)*smoothstep(1.26,1.4,y);
        let seam_dark=.31*binding+.23*armhole;
        cloth.height=fold*.00124+close*(.00055*stitch+.00037*raised-.0015*seam_dark
            +.00018*ribbing*sin(1560.*angle));
        cloth.albedo*=1.+.068*fold+(.21*stitch+.16*raised-seam_dark)*close
            -.083*arm-.066*side*waist;
    } else if kind==9. && u.custom[8].w==32. {
        // Indigo fades in soft clouds. The photograph has its own.
        if !vesper_photographed() {
            let cloud=vesper_noise(pattern*vec2(31.,22.))-.5;
            cloth.albedo*=1.+.45*cloud+.4*broad;
        }
        if close>0. {cloth=vesper_sewn(s,cloth);}
        // Only the warp of a twill is dyed: the back of it is white weft.
        if !fragment_front {cloth.cotton=.6;}
        // The narrowest folds are 39 mm apart: under two pixels they would shimmer.
        let pixel=max(length(dpdx(s.uv1)),length(dpdy(s.uv1)));
        if pixel<.02 {
            let folds=mix(vesper_folds(s,pixel),vec2(0.,1.),smoothstep(.01,.02,pixel));
            cloth.fold=folds.x;
            cloth.albedo*=folds.y;
        }
    } else if kind==9. {
        let ankle=vesper_ridge(y-.167,.073);
        let knee=vesper_ridge(y-.52-.015*step_w,.104);
        let thigh=vesper_ridge(y-.886,.074);
        let stress=sin(163.*y+44.*lateral+3.*sin(9.*y+z*24.)+step_w*1.94);
        let whisker=sin(196.*y+72.*lateral+1.5*sin(31.*x+36.*y));
        // A photograph shows where they are worn.
        let faded=select(vesper_ridge(y-.704,.23)*smoothstep(.04,.127,z)+.46*knee,0.,vesper_photographed());
        let outer=smoothstep(.135,.224,lateral);
        let seam=z-.009+.012*sin(13.*y+sign(x));
        let welt=vesper_ridge(seam,.0038)*outer;
        let gold=(vesper_ridge(seam-.0054,.001)+vesper_ridge(seam-.0104,.0011))
            *outer*smoothstep(-.82,-.27,sin(1460.*y))*close;
        let fold=(.72*ankle+.86*knee+.33*thigh)*stress+.62*thigh*whisker;
        cloth.height=.00134*fold+.00084*gold-.00075*welt;
        cloth.albedo*=vec3(.94,.96,1.02)*(1.+.13*fold+.106*fleck+.18*faded-.25*welt)
            +vec3(2.15,1.33,.58)*gold;
        cloth.rough+=.067*faded;
    } else if kind==10. || kind==11. || kind==14. {
        let at=atan2(x,z+.01);
        let wool=select(.63,1.,kind!=11.);
        let ripple=sin(139.*y+3.*sin(19.*x+7.*y+3.*flow)+2.*cos(14.*z));
        let silk=sin(69.*x+6.1*y+1.42*cos(10.*y+at*2.+flow*14.));
        let drape=(ripple*.44+silk*.56)*wool;
        cloth.height=.0011*drape+.00005*slub;
        cloth.albedo*=1.+.11*drape+grain*.5;
    } else if kind==12. {
        // Leather has short ridges and a grain that breaks up reflected
        // light. Creases bunch around the elbows, lap and back of the knee.
        let pebbles=vesper_noise(pattern*366.+.67*fleck);
        let pore=smoothstep(.19,.48,pebbles)*(1.-smoothstep(.67,.91,pebbles))-.48;
        let knee=vesper_ridge(y-.498,.085);
        let bend=vesper_ridge(y-1.19,.12)*smoothstep(.24,.38,lateral);
        let hip=vesper_ridge(y-.843,.098);
        let ridge=sin(131.*y+18.*x+3.*sin(19.*x+27.*z)+.63*step_w);
        let fold=(.58*knee+.77*bend+.36*hip)*ridge;
        cloth.height=.00019*pore+.00008*fleck+.00084*fold;
        cloth.rough+=.12*fleck-.075+.087*pore-.022*fold;
        cloth.albedo*=.98+.74*grain+.055*broad+.079*fold+.042*pore;
    } else if kind==13. {
        let marks=vesper_noise(pattern*vec2(196.,937.));
        let scratch=smoothstep(.866,.975,marks)*close;
        cloth.height=-.00015*scratch;
        cloth.rough+=.055*marks+.31*scratch;
        cloth.albedo*=1.+.23*scratch;
    }
    return cloth;
}
