// Stamp CC and the three-digit district ID into the plate. The 3×5
// glyphs run from zero to nine, followed by C and the dash.
fn registration(uv:vec2<f32>,number:u32)->vec3<f32> {
    let glyphs=array<u32,12>(
        0x7b6fu, 0x749au, 0x73e7u, 0x79e7u, 0x49edu, 0x79cfu,
        0x7bcfu, 0x4927u, 0x7befu, 0x79efu, 0x724fu, 0x1c0u
    );
    let ink=vec3(.009,.015,.023);
    let paper=vec3(.77,.758,.647);
    if uv.x<.093 {return vec3(.009,.065,.221);}
    let p=(uv-vec2(.14,.164))*vec2(28.3,7.5);
    if any(p<vec2(0.)) || any(p>=vec2(23.,5.)) {return paper;}
    let place=u32(p.x)/4u;
    let text=array<u32,6>(10u,10u,11u,number/100u,number/10u%10u,number%10u);
    let col=u32(p.x)%4u;
    let bit=u32(p.y)*3u+col;
    return select(paper,ink,col<3u && ((glyphs[text[place]]>>bit)&1u)!=0u);
}
// Wheel material coordinates rotate with the hub, even at a standstill
// under power. Tread chevrons flank two nearly continuous rain channels.
fn tyre_paint(uv:vec3<f32>,distance:f32)->vec3<f32> {
    let dir=2.*uv.xy-1.;
    let r=length(dir);
    let a=atan2(dir.y,dir.x);
    let width=abs(uv.z-.5);
    let edge=1.-smoothstep(.25,.45,width);
    let groove=1.-smoothstep(.014,.027,abs(width-.118));
    let tread=1.-smoothstep(.08,.31,abs(sin(26.*a+width*5.11)));
    let codes=step(.61,sin(54.*a))*step(.2,cos(4.*a))*(1.-smoothstep(.018,.039,abs(r-.79)));
    let ridge=1.-smoothstep(.008,.025,abs(r-.91));
    let near=1.-smoothstep(4.,11.,distance);
    let detail=mix(.154+.032*ridge+.112*codes,.213-.077*groove-.055*tread,edge);
    let balance=1.-smoothstep(.036,.065,length(dir-vec2(.698,.32)));
    // Rubber greys, and the road's dust stays in its grooves.
    let rubber=mix(vec3(.066,.063,.060),.42*detail*vec3(1.,.96,.90)+.030*groove*vec3(1.,.88,.72),near);
    return mix(rubber,vec3(.83,.659,.28),balance*near);
}
fn worn_paint(p:vec3<f32>,base:vec3<f32>,wear:f32)->vec3<f32> {
    let half=u.custom[8].x;
    let edge=max(abs(p.x)/max(.1,half),abs(p.z)/max(.1,u.custom[8].y));
    let along=select(p.x,p.z,abs(p.x)>.73*half);
    let grit=fract(sin(dot(floor(p*145.),vec3(16.35,31.37,64.47)))*2854.92);
    let path=p.y+along*.081+.016*sin(2.*along)+.003*grit;
    let score=abs(sin(path*88.+.49*sin(along*10.)+.54*grit));
    let sweep=smoothstep(.58,.79,edge)*(1.-smoothstep(.24,.37,abs(path-.548)));
    let gash=1.-smoothstep(.08,.26,score);
    let scrape=sweep*smoothstep(.03,.34,wear)*(gash+.17*grit);
    let chipped=sweep*smoothstep(.39,.93,wear)*step(.63,grit);
    let scuff=mix(base,vec3(.155,.143,.137),.56*chipped);
    return mix(scuff,vec3(.68,.65,.59),min(.78,scrape));
}
// What stands in a street in all weathers: its paint, and how much of it has worn
// off the wood or the iron.
fn weathered(s:VertexOut,coat:vec3<f32>,iron:bool)->vec4<f32>{
    let p=s.local_position;
    if iron && coat.r>.6 {
        // Brass, dark where nobody touches it.
        return vec4(coat*(.10+.10*grains(p,.05).x+.10*grains(p,.006).y),0.);
    }
    let near=1.-smoothstep(4.,14.,length(s.view_position));
    let blot=grains(p,.17);
    let run=grains(p*vec3(1.,.14,1.),.020);
    let grit=mix(vec3(.5),grains(p*vec3(1.,select(.10,1.,iron),1.),.0048),near);
    let foot=exp(-p.y/.16);
    let thin=.36*blot.x+.30*run.x+.22*grit.x+.10*foot;
    let bare=smoothstep(select(.62,.60,iron),select(.65,.68,iron),thin);
    let under=select(vec3(.250,.215,.170)*(.6+.8*grit.y),mix(vec3(.120,.052,.026),vec3(.235,.100,.040),grit.y),iron);
    var color=coat*(.80+.26*blot.y+.16*run.y)*(.90+.20*grit.x);
    color=mix(color,under,bare*select(.85,.70,iron));
    // Rust runs down from there, and the street throws dirt up.
    color=mix(color,vec3(.105,.090,.065),.6*foot*(.4+.8*blot.z));
    return vec4(color,bare);
}
// What a road throws up, and what rain leaves behind when it dries.
fn grime(p:vec3<f32>,enclosed:bool)->f32 {
    let blot=grains(p,.19);
    // Only the box of a truck is so high that rain runs down it.
    let run=grains(p*vec3(1.,.10,1.),.045).x*smoothstep(1.5,1.6,p.y);
    let speck=grains(p,.011);
    let splash=exp(-max(p.y-.16,0.)/.13)*f32(enclosed);
    return clamp(splash*(.45+.75*blot.x)+.16*smoothstep(.35,.75,.5*blot.y+.5*max(run,blot.z)),0.,.8)*(.70+.5*speck.x);
}
var<private> snow=0.;
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let up=abs(normalize(cross(dpdx(s.position),dpdy(s.position))).y);
    let bare=livery(s,base);
    // It settles on what lies flat, but not on the seats.
    let p=s.local_position-select(vec3(-.25,.88,0.),vec3(1.98,1.4,0.),u.custom[0].x>1.5);
    let cabin=s.uv.x<128. && u.custom[2].x>.1 && all(abs(p)<select(vec3(1.2,.55,.69),vec3(.75,.8,.8),u.custom[0].x>1.5));
    let lumps=grains(s.position,.13).x;
    snow=deposition(s.position).x*smoothstep(.55,.85,up+.35*(lumps-.5))*f32(!cabin);
    return mix(bare,vec4(SNOW*(.90+.14*lumps),1.),.95*snow);
}
fn livery(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if s.uv.x>=128. {
        let pivot=fract(s.uv/64.)*64.-32.;
        let radius=select(0.,.17,fixture_slot(s.uv)<8u && fixture_angle(s.uv)==0.);
        let mask=sight_mask(pivot,radius,s.view_position);
        if fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))))<mask {discard;}
        let finish=u32(s.uv.y/64.);
        if finish==2u || finish==4u {return vec4(weathered(s,base.rgb,finish==4u).rgb,base.a);}
        return base;
    }
    // The driver's eye is behind the windscreen, looking out over the bonnet.
    let finish=i32(round(s.uv.y));
    if u.custom[2].z>.5 && (finish==3 || length(s.view_position)<.32) {discard;}
    // Occupied cabins have their own glazing pass. Keep seals dark and
    // the laminated sun strip denser than the clear centre of the pane.
    if finish==3 && u.custom[11].x>.5 {
        let glass_height=select((s.local_position.y-.88)/.51,(s.local_position.y-1.29)/.78,u.custom[0].x>1.5);
        let opening=smoothstep(.015,.075,glass_height)*(1.-smoothstep(.79,.993,glass_height));
        let veil=.195+.18*smoothstep(.66,.89,glass_height);
        return vec4(base.rgb,mix(1.,veil,opening));
    }
    if finish==13 {
        let p=s.local_position.zy;
        let d=length(s.view_position);
        let cell=p*vec2(52.,96.);
        let row=floor(cell.y);
        let q=abs(fract(cell+vec2(.5*(row%2.),0.))-.5);
        let border=max(q.y*.91,q.x+.38*q.y);
        let mesh=smoothstep(.39,.48,border)*(1.-smoothstep(2.,6.,d));
        return vec4(vec3(.069,.078,.097)+mesh*.13,1.);
    }
    if finish==12 {return vec4(tyre_paint(s.color.rgb,length(s.view_position)),1.);}
    if finish<=2 {
        // Under its clear coat a colour is deeper.
        var color=select(base.rgb,.75*pow(base.rgb,vec3(1.3)),finish==1);
        if u.custom[8].w>.5 {color=worn_paint(s.local_position,color,panel_wear(s.local_position));}
        return vec4(mix(color,vec3(.150,.132,.108),grime(s.local_position,u.custom[2].x>.1)),base.a);
    }
    if finish==9 {return vec4(registration(s.color.rg,u32(abs(u.custom[2].w))),1.);}
    if finish==4 || finish==5 || finish==6 || finish==8 || finish==10 {
        return vec4(base.rgb*.19,base.a);
    }
    return base;
}
