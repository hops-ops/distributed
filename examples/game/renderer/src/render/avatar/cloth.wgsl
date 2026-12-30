// The secondary UV is a canonical, undeformed pattern in metres. This
// keeps stitches on the cloth as the silhouette bends around a joint.
fn vesper_ridge(x:f32,width:f32)->f32 {
    let a=x/max(.00035,width);
    return exp(-a*a);
}

// Photographed legs unroll about the line from hip to knee to ankle and open at the
// inseam, and photographed hair is found by its direction from the middle of the head.
// Keep both in step with vesper/footage/layers.py.
fn vesper_leg(p:vec3<f32>)->vec2<f32> {
    let shin=clamp((p.y-.084)/.416,0.,1.);
    let thigh=clamp((p.y-.5)/.439,0.,1.);
    let axis=mix(mix(vec2(.185,-.054),vec2(.145,-.01),shin),vec2(.103,.024),thigh);
    let turn=atan2(p.z-axis.y,abs(p.x)-axis.x)/6.2831853+.5;
    return vec2(select(0.,.5,p.x<0.)+.5*turn,clamp((p.y-.06)/1.02,0.,1.));
}
// The lightness of a strand, that of the hair around it, and whether a camera saw it.
fn vesper_crown(s:VertexOut)->vec3<f32> {
    let p=vec3(s.uv1,s.uv2.x)-vec3(0.,1.72,.03);
    let uv=vec2(atan2(p.x,p.z)/6.2831853+.5,acos(clamp(p.y/max(length(p),1.e-4),-1.,1.))/2.3561945);
    // About .34 mm to a texel at the width of a head.
    let level=log2(max(max(length(dpdx(p)),length(dpdy(p)))*2900.*f32(textureDimensions(emissive_map).x)/2048.,1.));
    let hair=textureSampleLevel(emissive_map,emissive_sampler,uv,level);
    return vec3(hair.r,textureSampleLevel(emissive_map,emissive_sampler,uv,max(level,5.)).r,hair.b);
}

// A photographed fabric (vesper/attach.mjs) is found from the rest position:
// the trunk unrolls about the spine and opens at the front, each sleeve about
// the line from shoulder to elbow to wrist and opens under the arm. Keep this
// in step with fabric in vesper/capture.mjs. The angle jumps where a chart
// opens, so the mip level comes from the rest position, which does not.
var<private> vesper_chart:vec2<f32>;
fn vesper_fabric(s:VertexOut)->vec3<f32> {
    let p=vec3(s.uv1,s.uv2.x);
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
    if length(radius)<=.095 && along>=-.14 {
        let outward=normalize(cross(vec3(0.,0.,1.),axis));
        let turn=atan2(dot(radius,cross(axis,outward)),dot(radius,outward))/6.2831853+.5;
        uv=vec2(select(0.,.5,p.x<0.)+.5*turn,.55+.45*clamp((along+.14)/.72,0.,1.));
    }
    // Jeans are twill and nothing else of theirs has a style.
    if u.custom[7].x==9. && u.custom[8].w==0. {uv=vesper_leg(p);}
    vesper_chart=uv;
    // The atlas holds about 1.6 texels a millimetre.
    let span=max(length(dpdx(p)),length(dpdy(p)))*1600.*f32(textureDimensions(emissive_map).x)/2048.;
    return textureSampleLevel(emissive_map,emissive_sampler,uv,log2(max(span,1.))).rgb;
}

struct VesperWeave {
    albedo:vec3<f32>, height:f32, rough:f32,
}
// How steep the photographed folds are along the chart (vesper/footage/layers.py).
var<private> vesper_folds:vec2<f32>;
var<private> vesper_weave:VesperWeave;
fn vesper_cloth(s:VertexOut,kind:f32)->VesperWeave {
    var cloth=VesperWeave(vec3(1.),0.,0.);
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

    if kind==8. {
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
        // A photograph has folds, seams and shade of its own. Across the pit nobody sees them.
        if EMISSIVE_MAP && close>0. {return cloth;}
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
    } else if kind==9. {
        let ankle=vesper_ridge(y-.167,.073);
        let knee=vesper_ridge(y-.52-.015*step_w,.104);
        let thigh=vesper_ridge(y-.886,.074);
        let stress=sin(163.*y+44.*lateral+3.*sin(9.*y+z*24.)+step_w*1.94);
        let whisker=sin(196.*y+72.*lateral+1.5*sin(31.*x+36.*y));
        let faded=vesper_ridge(y-.704,.23)*smoothstep(.04,.127,z)+.46*knee;
        let outer=smoothstep(.135,.224,lateral);
        let seam=z-.009+.012*sin(13.*y+sign(x));
        let welt=vesper_ridge(seam,.0038)*outer;
        let gold=(vesper_ridge(seam-.0054,.001)+vesper_ridge(seam-.0104,.0011))
            *outer*smoothstep(-.82,-.27,sin(1460.*y))*close;
        let fold=(.72*ankle+.86*knee+.33*thigh)*stress+.62*thigh*whisker;
        if EMISSIVE_MAP {return cloth;}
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
