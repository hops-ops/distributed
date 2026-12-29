// Pigment is evaluated before lighting. A closed eyelid needs a dry
// feather surface even though the cornea beneath it stays curved.
fn transform_vertex_normal(n:vec3<f32>)->vec3<f32>{
    return feather_normal;
}

var<private> bird_ink:vec3<f32>;
var<private> eye_wet:f32;
var<private> glint:f32;
var<private> down_relief:f32;

fn raptor_eye(s:VertexOut,skin:vec3<f32>,p:vec2<f32>,aa:f32)->vec3<f32> {
    let owl = u.custom[3].y>.5;
    let blink = u.custom[4].x;
    let arch = sqrt(max(0.,1.-1.24*p.x*p.x));
    let tilt = p.x*select(.14,.18,owl);
    let seam = tilt-.075*arch;
    let lid = mix(tilt+arch*select(.57,.54,owl),seam-.015,blink);
    let base = mix(tilt-arch*select(.595,.63,owl),seam+.015,blink);
    let gap = min(min(lid-p.y,p.y-base),.872-abs(p.x));
    eye_wet = smoothstep(-aa,aa,gap)*(1.-smoothstep(.89,.986,blink));
    let rim = smoothstep(-.161,-.046,gap);
    let fold = 1.-.24*exp(-49.*abs(p.y-lid-.174));
    let edge = mix(skin*fold,vec3(.021,.012,.011),rim);
    // The iris stays round in the socket. The advancing lid masks the
    // upper reflection and shades the pupil from above.
    let point = (p-vec2(-.068,.024))*select(vec2(1.36,1.235),vec2(1.27,1.2),owl);
    let r = length(point);
    let angle=atan2(point.y,point.x+.0001);
    let rays=sin(81.*angle+16.*r)*.16+cos(147.*angle-5.*r)*.12+.085*sin(angle*46.);
    let fibers = rays*(1.-smoothstep(.019,.075,aa));
    let iris = select(vec3(.41,.138,.029),vec3(.80,.442,.021),owl);
    let iris_tone = mix(.44,1.18,smoothstep(.15,.83,r))*(1.05+.78*fibers);
    let shadow = .42+.58*smoothstep(-.043,.74,lid-p.y);
    let daylight = 1.-max(.78*indoors(s.position),evening());
    let pupil = select(.703,.762,owl) - select(.13,.304,owl)*daylight;
    let amber = iris*shadow*iris_tone;
    let pigment = mix(vec3(.014,.009,.007),amber,1.-smoothstep(.80,.99,r-.054*fibers));
    let ball = mix(vec3(.002,.0027,.004),pigment,smoothstep(pupil-aa,pupil+aa,r));
    // Recover the side of the face in the bird's frame, even when
    // the owl looks back and one eye crosses the breast midline.
    let axis=turn_feather(s.local_position.xy-vec2(.214,.114),u.custom[3].x*.78+.09);
    let cheek=turn_feather(vec2(axis.x,s.local_position.z),-u.custom[1].w).y;
    let shine = point+vec2(.235*sign(cheek),-.259);
    let shine2 = shine + vec2(.169*sign(cheek),.053);
    glint = eye_wet*(1.48*(1.-smoothstep(.023,.119+aa,length(shine)))+
        .55*(1.-smoothstep(.014,.064+aa,length(shine2)))+
        .073*(1.-smoothstep(.0,.039+aa,abs(gap-.048))))*(.48+.52*daylight);
    return mix(edge,ball,eye_wet);
}

fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let joint=round(s.uv.x);
    let coord=vec2((s.uv.x-joint)*2.5,s.uv.y);
    let side=abs(coord.x);
    let vane=joint==1. || joint==2. || joint>=16.;
    let cover=joint==14.;
    let bias=select(4.,8.,vane);
    let barb=s.uv.y*select(16.,55.,vane)-side*bias;
    let dx=dpdx(coord);
    let dy=dpdy(coord);
    let under=dy.x*dx.y<dy.y*dx.x;
    let width=fwidth(barb);
    let ridge=1.-smoothstep(.0,.047+fwidth(side),side);
    let resolved=1.-smoothstep(.15,.74,width);
    let fine=(.086*sin(6.283*barb)+.063*sin(10.17*barb))*resolved;
    // Turn the shortest vanes into soft, swept groups of barbs.
    let across=coord.x*select(1.09,1.58,joint==8.)+.109*sin(2.9*coord.y+.61*coord.x);
    let texel=fwidth(across);
    let narrow=1.-smoothstep(.093,.25,texel);
    let aa=clamp(.66*length(fwidth(coord)),.009,.112);
    let coverage=smoothstep(.29,.83,length(s.view_position));
    let dither=fract(52.9829189*fract(dot(floor(s.clip.xy),vec2(.06711056,.00583715))));
    if u.custom[4].y<.5 && coverage<=dither {discard;}
    bird_ink=base.rgb;
    if joint==29. {
        let x=cos(3.141593*coord.x);
        let y=coord.y;
        let holes=smoothstep(-.68,-.16,sin(164.*y));
        let seam=(1.-smoothstep(.032,.125,abs(x-.61)))*holes*narrow;
        let buckle=1.-smoothstep(.016,.023,abs(y-.172));
        let lip=1.-smoothstep(.08,.36,abs(x));
        let dye=base.rgb*(.97+.09*sin(y*223.+x*14.)+.8*lip);
        let metal=select(vec3(.486,.273,.092),vec3(.88,.568,.178),charm_code(u.custom[3].w)>=4);
        bird_ink=mix(mix(dye,vec3(.47,.31,.164),seam),metal,buckle);
        down_relief=.00051*seam+.00092*buckle;
        charm_metal=.69*buckle;
        charm_light=.21*buckle*metal;
    } else if joint>=26. {
        bird_ink=trinket(s.uv,u.custom[3].w,base.r,aa);
        down_relief=charm_relief;
    } else if joint==4. {
        bird_ink=raptor_eye(s,base.rgb,vec2(coord.x,2.*coord.y-1.),aa);
    } else if joint==7. || joint==8. {
        let tip=smoothstep(.22,.94,coord.y);
        let fuzz=across+dot(base.rgb,vec3(.33,.28,.18));
        let tuft=.237*sin(12.1*fuzz-.412*coord.y)+.19*sin(20.8*fuzz+coord.y);
        let plume=tuft*narrow+.158*sin(40.5*fuzz)*(1.-smoothstep(.033,.092,texel));
        let fringe=coord.y+.097*side-.68*plume;
        if fringe>1.01 {discard;}
        down_relief=plume*.00039;
        bird_ink*=1.+plume+.075*tip;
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
    } else if joint==6. {
        let stria=sin(210.*coord.x+15.*coord.y)*cos(69.*coord.x-7.*coord.y);
        bird_ink*=1.+.18*stria*(1.-smoothstep(.006,.022,aa));
    } else if joint==9. || vane || cover {
        let tip=smoothstep(.65,1.,coord.y);
        let root=smoothstep(.07,.86,coord.y);
        let ledge=.12*ridge*root;
        down_relief=(fine*.00089+ledge*.00066)*root;
        let owl=u.custom[3].y>.5;
        // The underside of a hawk's flight feathers is much paler.
        // Preserve the dark fingers and the narrow terminal band.
        if vane {
            let t=coord.y;
            let bar=abs(fract(6.1*t-.16*side*side+.23)-.5);
            let stripes=(1.-smoothstep(.041,.151,bar))*smoothstep(.1,.32,t);
            let border=smoothstep(.892,.93,t)*(1.-smoothstep(.935,.983,t));
            let pale=vec3(.694,.611,.509);
            if joint!=2. && under && !owl {
                let tip_color=1.-smoothstep(.021,.084,base.r);
                let shade=mix(max(tip_color,.21),1.,smoothstep(.23,.72,u.custom[3].z));
                bird_ink=mix(pale*(.63+.42*t-.11*side),base.rgb,shade);
            }
            let strength=select(select(.29,.051,joint==2.),.45,owl);
            bird_ink*=(1.-strength*stripes)*(1.-select(.62,.23,owl)*border);
        }
        bird_ink*=1.+fine+ledge+tip*.074;
    }
    return vec4(bird_ink,base.a);
}
