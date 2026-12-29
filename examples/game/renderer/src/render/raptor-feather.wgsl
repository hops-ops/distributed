// Keep the pattern in the blade's own coordinates. The outside edge
// sweeps towards the tip. Broken bars remain in register across a flap.
fn flight_marks(ink:vec3<f32>,joint:f32,q:vec2<f32>,seed:f32,under:f32,px:f32,streak:f32)->vec3<f32> {
    let t=q.y;
    let side=abs(q.x);
    let tail=joint==2.;
    let owl=u.custom[3].y>.5;
    let fold=smoothstep(.23,.72,u.custom[3].z);
    let slip=.018*(seed-.5)+.004*streak;
    let reach=t-.036*side*side+.019*side+slip;
    let phase=reach*select(5.73,4.19,owl)+.12*seed;
    let k=abs(fract(phase+.33)-.5);
    let blur=min(.24,3.6*px);
    let band=(1.-smoothstep(.041-blur,.139+blur,k))*smoothstep(.14,.29,t);
    let bar=1.-smoothstep(.018-.25*blur,.039+.25*blur,abs(reach-.931));
    let tip=smoothstep(.969,.996,t+slip);
    if owl {
        // The snowy owl has shorter, irregular bars up top and sparse
        // dark spots below. Tail markings can cross both vanes.
        let mottling=comb(vec2(seed*74.+q.x*.68,7.1*t));
        let spot=smoothstep(-.25,.14,mottling+.34*side+.18*seed-.17);
        let pigment=1.-.69*mix(1.,.46,under)*max(band,bar)*spot;
        return ink*(pigment+.086*tip);
    }
    if tail {
        let russet=ink*vec3(1.18,.87,.72);
        let tip_color=vec3(.71,.49,.3);
        return mix(russet*(1.-.068*band-.84*bar),tip_color,.46*tip);
    }
    // Pale lining on the red-tail leaves the dark fingertips exposed.
    let open=(1.-fold)*under;
    let lining=smoothstep(.023,.091,ink.r);
    let pale=vec3(.708,.646,.541)*(.58+.47*t-.145*side);
    let base=mix(ink,pale,open*min(.899,lining));
    return base*(1.-.224*band)*(1.-.58*bar)*(1.+.19*tip);
}

var<private> flight_plane:vec3<f32>;

// Barbs rake back from the rachis. Resolve broad groups first and
// fade out individual filaments and their relief below pixel size.
fn feather(s:VertexOut,q:vec2<f32>,number:f32,dx:vec2<f32>,dy:vec2<f32>) {
    let joint=round(s.uv.x);
    let pixel=abs(dx)+abs(dy);
    let seed=fract(.618034*number+.381966*joint);
    let cover=joint==14.;
    let side=abs(q.x);
    let t=q.y;
    let fan=vec2(select(9.8,4.9,cover),select(69.,25.,cover))*(.93+.14*seed);
    let sweep=side*(1.+.27*t-.23*side);
    let along=t*fan.y-sweep*fan.x;
    let path=vec2(q.x*2.,along+51.21*seed);
    let slope=vec2(-sign(q.x)*fan.x*(1.+.27*t-.46*side),fan.y-.27*side*fan.x);
    let px=length(vec2(dot(dx,slope),dot(dy,slope)));
    var bunch=0.;
    var split=0.;
    var line=0.;
    if px<1.29 {
        bunch=comb(path*vec2(.93,.46))*(1.-smoothstep(.43,1.29,px));
        if px<.37 {
            split=comb(path*vec2(.34,1.71))*(1.-smoothstep(.09,.37,px));
        }
        line=sin(4.389*along+4.*bunch+12.*seed)*(1.-smoothstep(.18,.67,px));
    }
    let radius=mix(.029,.009,t);
    let spread=max(.006,.67*pixel.x);
    let ridge=(1.-smoothstep(radius-spread,radius+spread,side))*min(1.,1.46*radius/spread);
    let taper=1.-smoothstep(.65,.99,t);
    let spine=ridge*taper;
    let edge=smoothstep(.72,.99,side);
    let cut=smoothstep(.26,.54,bunch)*edge;
    let barb=.38*bunch+.35*split+.077*line;
    var ink=bird_ink;
    if !cover {
        flight_plane=normalize((u.view*vec4((u.normal*vec4(s.local_normal,0.)).xyz,0.)).xyz);
        let under=smoothstep(-.114,.114,dot(normalize(s.view_position),flight_plane));
        ink=flight_marks(ink,joint,q,seed,under,pixel.y,barb);
    }
    let tip=smoothstep(.79,1.,t+.068*barb);
    let rim=(.09+.19*seed)*tip;
    let tone=1.+.14*(seed-.5)+barb+rim-.17*edge-.39*cut;
    bird_ink=ink*tone;
    let bone=select(vec3(.374,.261,.19),vec3(.77,.726,.66),u.custom[3].y>.5);
    bird_ink=mix(bird_ink,bone,spine*select(.55,.31,cover));
    down_relief=(.00089*spine+.00069*barb-.00023*cut)*select(1.,.53,cover);
}
