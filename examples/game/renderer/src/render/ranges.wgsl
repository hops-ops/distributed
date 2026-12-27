// The mountains as mountains.wgsl surveyed them, in the light of this moment.
fn spur(i:vec2<i32>)->vec2<u32> {
    let at=RIDGE_START+u32((i.x+RIDGE_SIZE.x)%RIDGE_SIZE.x+clamp(i.y,0,RIDGE_SIZE.y-1)*RIDGE_SIZE.x);
    return vec2(sky_pages[at],sky_pages[at+u32(RIDGE_SIZE.x*RIDGE_SIZE.y)]);
}
// Whether the sun clears the ground that stands before it.
fn sunlit(walls:u32,sun:vec3<f32>)->f32 {
    let flat=max(length(sun.xz),1.e-4);
    let d=sun.xz/flat;
    let from_noon=atan2(-dot(d,vec2(.5,.8660254)),dot(d,vec2(-.8660254,.5)));
    let at=clamp((from_noon-SUN_SIDES.x)/(SUN_SIDES.y-SUN_SIDES.x),0.,2.999);
    let k=6u*u32(at);
    let high=mix(f32((walls>>k)&63u),f32((walls>>(k+6u))&63u),fract(at))*(1.2/63.);
    return smoothstep(-.06,.08,sun.y/flat-high);
}
fn ranges(ray:vec3<f32>,behind:vec3<f32>)->vec3<f32> {
    let flat=length(ray.xz);
    if ray.y<=0. || ray.y>=RIDGE_TOP*flat {return behind;}
    let slope=ray.y/flat;
    let at=vec2(atan2(ray.x,-ray.z)*.159154943+.5,slope/RIDGE_TOP)*vec2<f32>(RIDGE_SIZE)-.5;
    let i=vec2<i32>(floor(at)); let f=fract(at);
    let posts=array(spur(i),spur(i+vec2(1,0)),spur(i+vec2(0,1)),spur(i+vec2(1)));
    let weights=vec4(1.-f.x,f.x,1.-f.x,f.x)*vec4(1.-f.y,1.-f.y,f.y,f.y);
    var solid=0.; var field=vec4(0.); var more=vec2(0.);
    let sun=climate.sun.xyz;
    for(var k=0;k<4;k++) {
        let post=posts[k];
        if post.x==0u {continue;}
        let w=weights[k]*f32(post.y>>29u)/7.;
        solid+=w;
        field+=w*unpack4x8unorm(post.x);
        more+=w*vec2(sunlit(post.y,sun),f32((post.y>>24u)&31u)/31.);
    }
    if solid<.003 {return behind;}
    field/=solid; more/=solid;
    let turned=field.xy*2.-1.;
    let up=sqrt(max(.0,1.-dot(turned,turned)));
    let n=vec3(turned.x,up,turned.y);
    let r=field.z*46.;
    let high=slope*r+r*r/12742.;
    let deep=field.w; let grain=more.y;

    // Wood up to the tree line, then pasture, scree and bare rock.
    let trees=smoothstep(1.28,1.08,high+.34*(grain-.5)+.25*(.5-deep))*max(smoothstep(.50,.66,up+.2*(grain-.5)),smoothstep(.04,.02,high));
    let green=smoothstep(1.85,1.45,high+.5*(grain-.5))*smoothstep(.62,.80,up+.12*(grain-.5));
    let bare=mix(vec3(.150,.140,.132),vec3(.255,.238,.220),clamp(grain*1.3-.15+.3*(deep-.5),0.,1.));
    let cured=climate.grass.y;
    var stone=mix(bare,mix(vec3(.088,.118,.040),vec3(.21,.165,.07),.8*cured),green);
    stone=mix(stone,mix(vec3(.018,.036,.014),vec3(.040,.066,.022),grain),trees);
    // Snow stays longest in the gullies, on ledges and on the shaded side.
    let line=mix(1.3+.8*cos(6.2831853*(climate.optics.z-.32)),0.,climate.ground.x);
    let kept=high+.75*(deep-.5)+.22*(grain-.5)-.35*max(0.,dot(n,vec3(-.72,0.,.42)));
    let snow=smoothstep(line-.09,line+.13,kept)*smoothstep(.40,.60,up+.35*(deep-.5)+.10*(grain-.5));
    let ground=mix(stone,vec3(.80,.84,.90),snow*(1.-.55*trees));

    let night=climate.moon.w;
    let beam=climate.solar.rgb*climate.solar.w*2.7*more.x*max(0.,dot(n,sun));
    let open=1.-.75*smoothstep(.45,.95,deep);
    let above=climate.gain.w*mix(vec3(.55,.80,1.55),mix(vec3(1.),vec3(.72,.95,1.45),climate.solar.w),climate.sun.w);
    let moon=vec3(.09,.13,.21)*climate.optics.w*max(0.,dot(n,climate.moon.xyz));
    let lit=ground*(beam+above*open*(.55+.45*up)+moon+vec3(1.2,1.4,1.7)*climate.optics.x);

    // Air lies between, thickest over the plain. It takes the blue out of what
    // comes through, and shines in the colour of the sky behind it.
    let thick=vec3(.026,.036,.053)+murk();
    let h=max(high,.004);
    let path=r*(thick*1.9*(1.-exp(-h/1.9))+(.08+murk())*.08*(1.-exp(-h/.08)))/h;
    let through=exp(-path);
    // After sunset the air down here lies in the shadow of the earth, and only
    // the blue above still lights it.
    let day=smoothstep(-.06,.22,sun.y);
    let haze=linear(climate.haze.rgb+sunward(ray)*day);
    let veil=haze*mix(vec3(.74,.86,1.)*mix(.35,1.,day),vec3(1.),1.-through);
    return mix(behind,lit*through+veil*(1.-through),solid);
}
