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
// How the boards of an old door lean, for the light.
var<private> carved:vec3<f32>;
// An old board, and how far it stands out (m). `d` is how far it is from the hinge
// and how high, `outside` how much the weather gets at it, and `near` how much of
// its grain one sees.
fn old_board(d:vec2<f32>,c:vec3<f32>,outside:f32,near:f32)->vec4<f32>{
    let lean=c.g*1.5707963;
    let run=vec2(sin(lean),cos(lean));
    let along=dot(d,run);
    let x=dot(d,vec2(run.y,-run.x))-c.b;
    let tone=vec3(fract(c.r*5.3),fract(c.r*9.1),fract(c.r*17.7));
    // One branch at most to each stretch of it, and the grain goes around that.
    let i=floor(along/.52+9.*c.r);
    let r=roll(vec3(i,997.*c.r,7.));
    let size=.007+.013*r.z*r.z;
    let to=vec2(along-(i+.25+.5*r.x-9.*c.r)*.52,x-(r.y-.5)*.13);
    let far=length(to*vec2(.7,1.))/size;
    let knot=1.-smoothstep(.85,1.1,far);
    let slow=grains(vec3(along*.30,x,c.r*40.),.09);
    let heart=vec2(x-(tone.y-.5)*.20,.035+.05*tone.z);
    let rings=(length(heart)+.030*(slow.x-.5)+1.6*size*exp(-.22*far*far))*130.;
    let late=smoothstep(.25,.85,fract(rings))*(1.-smoothstep(.88,1.,fract(rings)));
    let fibre=mix(vec3(.5),grains(vec3(along*.030,x,c.r*9.),.0017),near);
    let streak=grains(vec3(along*.055,x,c.r*23.),.010);
    let split=smoothstep(.80,.88,grains(vec3(along*.035,x,c.r*31.),.011).y)*smoothstep(.45,.65,slow.y);
    // Brown where it stays dry. Sun and rain wash that out and leave silver.
    let brown=mix(vec3(.165,.098,.054),vec3(.270,.172,.098),tone.x);
    let silver=mix(vec3(.270,.258,.235),vec3(.440,.420,.385),.5*tone.y+.5*streak.z);
    let washed=outside*clamp(.95-.60*smoothstep(1.45,2.15,d.y)+.5*(slow.z-.5),0.,1.);
    var color=mix(brown,silver,washed)*(.66+.36*streak.x+.32*fibre.x)*(1.-.34*late*mix(.5,1.,near));
    color=mix(color,color*(.45+.4*fract(2.5*far)),knot);
    // Pale and smooth around the ring, where hands were, and dirty with what the
    // rain threw up at its foot.
    let hand=exp(-dot((d-vec2(1.12,1.10))*vec2(1.,.62),(d-vec2(1.12,1.10))*vec2(1.,.62))/.030);
    color=mix(color,vec3(.520,.400,.270)*(.80+.40*streak.x)*(1.-.25*late),.85*hand*(1.-knot));
    let foot=exp(-max(d.y-.15,0.)/.17)*(.55+.9*slow.x);
    color=mix(color,vec3(.085,.080,.062)*(.7+.6*fibre.y),clamp(.85*foot,0.,.9)*mix(.45,1.,outside));
    color*=1.-.80*split;
    let worn=1.-.8*hand;
    return vec4(color,worn*(.0011*late+.0007*fibre.x*near+.0010*knot)-.0030*split);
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
// The gaps around the doors, the bonnet, the lid of the boot and that of the tank.
fn gaps(p:vec3<f32>,away:f32)->f32 {
    let z=abs(p.z);
    var d=1.;
    if p.y<.86 && z>.70 {
        let back=-.895-.238*clamp((p.y-.475)/.325,0.,1.);
        d=min(abs(p.x+.23),min(abs(p.x-.853),.85*abs(p.x-back)));
        if p.y<.21 {d=1.;}
        if p.z>0. {d=min(d,abs(length(p.xy-vec2(-1.72,.71))-.065));}
    }
    if p.x>.95 && p.y>.70 {d=min(d,abs(z-.74+.07*(p.x-1.)));}
    if p.x>1.9 && z<.67 {d=min(d,abs(p.y-.712));}
    if p.x< -1.5 && p.y>.53 && p.y<.878 {d=min(d,abs(z-.62));}
    let pixel=.0015*away;
    return clamp(1.+(.002-d)/pixel,0.,1.)*min(1.,.007/pixel);
}
// Pillars and roof have a lining on the inside. They bulge all around the middle of
// the cabin, so what points away from there is their outside.
fn lined(s:VertexOut)->bool {
    let truck=u.custom[0].x>1.5;
    let p=s.local_position;
    let from_middle=p-select(vec3(-.35,1.1,0.),vec3(1.98,1.8,0.),truck);
    let above=p.y>select(.90,1.29,truck) && abs(p.z)<.85 && abs(from_middle.x)<select(1.6,.9,truck);
    let way=(transpose(u.model)*vec4(s.position-u.camera.xyz,0.)).xyz;
    let n=s.local_normal;
    return above && u.custom[2].x>.1 && dot(n,from_middle)*dot(n,way)>0.;
}
var<private> lining=false;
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
        if finish==11u {
            let to=s.local_position.xz-pivot;
            let far=length(to);
            let d=vec2(far,s.position.y-climate.ground.w);
            let out=normalize((vec4(s.normal,0.)*u.view).xyz)*select(-1.,1.,fragment_front);
            let outside=1.-indoors(s.position+.15*out);
            let away=length(s.view_position);
            let near=1.-smoothstep(2.5,7.,away);
            let step=max(.0006,.0012*away);
            let here=old_board(d,s.color.rgb,outside,near);
            let over=old_board(d+vec2(step,0.),s.color.rgb,outside,near).a-here.a;
            let up=old_board(d+vec2(0.,step),s.color.rgb,outside,near).a-here.a;
            carved=-(vec3(to.x,0.,to.y)/far*over+vec3(0.,up,0.))/step;
            return vec4(here.rgb,base.a);
        }
        // No globe of milk glass survives the fall of its lamp.
        if finish==7u && fixture_angle(s.uv)!=0. {discard;}
        if finish==2u || finish==4u {return vec4(weathered(s,base.rgb,finish==4u).rgb,base.a);}
        return base;
    }
    // The driver's eye is behind the windscreen, looking out over the bonnet.
    let finish=i32(round(s.uv.y));
    if u.custom[2].z>.5 && (finish==3 || length(s.view_position)<.32) {discard;}
    // Detailed cabins have their own glazing pass. Keep seals dark and
    // the laminated sun strip denser than the clear centre of the pane.
    if finish==3 && u.custom[11].z>.5 {
        let glass_height=select((s.local_position.y-.88)/.51,(s.local_position.y-1.29)/.78,u.custom[0].x>1.5);
        let opening=smoothstep(.015,.075,glass_height)*(1.-smoothstep(.79,.993,glass_height));
        // A more reflective edge at grazing angles, and a smoked back pane.
        let edge=1.-abs(dot(normalize(s.view_position),normalize(s.normal)));
        let rear=1.-smoothstep(-.82,-.38,s.local_position.x);
        let veil=.203+.19*edge*edge+.087*rear+.18*smoothstep(.66,.89,glass_height);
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
        color=mix(color,vec3(.150,.132,.108),grime(s.local_position,u.custom[2].x>.1));
        lining=finish==1 && lined(s);
        if lining {return vec4(vec3(.235,.225,.205),base.a);}
        if finish==1 && u.custom[2].x>.1 && u.custom[0].x<1.5 {
            color*=1.-.93*gaps(s.local_position,length(s.view_position));
        }
        return vec4(color,base.a);
    }
    if finish==9 {return vec4(registration(s.color.rg,u32(abs(u.custom[2].w))),1.);}
    if finish==4 || finish==5 || finish==6 || finish==8 || finish==10 {
        return vec4(base.rgb*.19,base.a);
    }
    return base;
}
