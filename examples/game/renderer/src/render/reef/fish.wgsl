// Each body is authored x-forward. Its integer longitudinal UV identifies
// a member of the shoal; the other chart records fins and their hinges.
// The turn of the fish: across, up, and the way it swims; and how its body bends there.
var<private> posture:vec4<f32>;
var<private> bent:f32=0.;
// From the frame of a fish to that of its school, for a way.
fn posed(v:vec3<f32>)->vec3<f32>{
    let pitch=posture.x; let roll=posture.y; let heading=posture.zw;
    let nose=vec3(v.x*cos(pitch)-v.y*sin(pitch),v.x*sin(pitch)+v.y*cos(pitch),v.z);
    let bank=vec3(nose.x,nose.y*cos(roll)-nose.z*sin(roll),nose.y*sin(roll)+nose.z*cos(roll));
    return vec3(bank.x*heading.x-bank.z*heading.y,bank.y,bank.x*heading.y+bank.z*heading.x);
}
fn transform_vertex_normal(n:vec3<f32>)->vec3<f32>{return normalize(posed(vec3(n.x-bent*n.z,n.yz)));}
fn fish_hash(x:f32)->f32{return fract(sin(x*173.19+0.71)*43758.5453);}
fn fish_direction(v:vec2<f32>,fallback:vec2<f32>)->vec2<f32>{
    return select(fallback,v/max(length(v),.0001),length(v)>.0001);
}
fn fish_escape(centre:vec2<f32>,vertical:f32,contact:vec4<f32>,fallback:vec2<f32>)->vec2<f32>{
    if contact.w<=.0 {return vec2(0.);}
    let delta=centre-contact.xz;
    let near=1.-smoothstep(.20,contact.w,length(delta));
    let depth=1.-smoothstep(.32,.76+contact.w*.36,abs(vertical-contact.y));
    return fish_direction(delta,fallback)*near*depth*contact.w*.70;
}
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let school=u.custom[0];
    let motion=u.custom[1];
    let species=motion.x;
    let id=floor(uv.x);
    let phase=school.z;
    let time=school.x;
    // The measured radius includes each animal's entire body, tail and fins.
    let safe=max(.42,school.y-motion.y*.97-.025);
    // A broad meander with an analytic tangent. The fish turn gradually
    // with their leader rather than orbiting sideways in an exact circle.
    let turn=time*motion.z+phase;
    let secondary=turn*2.+phase*.71;
    let leader=vec2(cos(turn)+.13*sin(secondary),.66*sin(turn)+.07*cos(secondary))*safe*.43;
    let velocity=vec2(-sin(turn)+.26*cos(secondary),.66*cos(turn)-.14*sin(secondary));
    let forward=fish_direction(velocity,vec2(-sin(turn),cos(turn)));
    let across=vec2(-forward.y,forward.x);
    let rank=sqrt((id+.5)/max(1.,school.w));
    let member=id*2.399963+phase;
    let breathe=1.+.11*sin(time*.73+phase+id*.39);
    let loosely=select(.36,.45,species<3.5);
    let formation=rank*breathe*safe*loosely*(forward*cos(member)+across*sin(member)*.76);
    let individual=sin(time*1.18+id*1.43+phase)*.04;
    let centre=leader+formation+across*individual;
    let vertical=u.custom[4].y*(.09*sin(member+time*.66)+.045*sin(time*1.23+id*.91)+.06*(fish_hash(id+phase)-.5));
    let spread=fish_escape(centre,vertical,u.custom[2],across)+fish_escape(centre,vertical,u.custom[3],across);
    let escaped=centre+spread;
    let occupied=escaped*min(1.,safe/max(.001,length(escaped)));
    let alarm=smoothstep(.04,.72,length(spread));
    let escape_dir=fish_direction(spread,forward);
    let heading=fish_direction(forward+escape_dir*alarm*1.40+across*individual*2.8,forward);
    // From the snout at .49 to the tail at -.8.
    let along=(fract(uv.x)-.02)*1.479-.85;
    let part=floor(uv.y);
    let flex=fract(uv.y);
    let beat=motion.w*(1.+.19*fish_hash(id+phase)+alarm*.28);
    let wave=time*beat+id*1.73-p.x/max(.06,motion.y)*3.7;
    let peduncle=pow(1.-smoothstep(-.66,.05,along),1.8);
    var body=p;
    // Stroke amplitude follows body length. A tiny anthias no longer has
    // the same exaggerated absolute tail movement as a large cod.
    let amplitude=motion.y*select(.16,.20,species>1.5)*(1.+alarm*.21);
    body.z+=sin(wave)*peduncle*amplitude;
    bent=-cos(wave)*3.7*peduncle*amplitude/motion.y;
    if part==2. {
        // Paired pectoral fins sweep around their real root. Membrane tips
        // move more than the hinge and the left and right strokes differ.
        let stroke=sin(time*(motion.w*.61)+id*.71+sign(p.z)*.38);
        body.y+=stroke*flex*abs(p.z)*.42;
        body.z+=sign(p.z)*flex*abs(p.z)*(.18*stroke-.05);
        body.x-=flex*abs(p.z)*(.14+.15*stroke);
    }else if part==3. {
        body.z+=sin(wave+.7)*flex*motion.y*.021;
    }
    let roll=.09*sin(time*.81+id*.97+phase)+alarm*.05;
    let pitch=.075*u.custom[4].y*sin(time*.66+member);
    posture=vec4(pitch,roll,heading);
    return vec3(occupied.x,vertical,occupied.y)+posed(body);
}
fn fish_noise(p:vec2<f32>)->f32{
    let i=floor(p);let f=fract(p);let h=f*f*(3.-2.*f);
    let k=vec4(0.,1.,57.,58.)+i.x+i.y*57.;
    return mix(mix(fish_hash(k.x),fish_hash(k.y),h.x),mix(fish_hash(k.z),fish_hash(k.w),h.x),h.y);
}
// Round spots in the cells of a grid, for a share of the cells: 1 in the middle, 0 from its rim on.
fn fish_spots(p:vec2<f32>,share:f32)->f32{
    let cell=floor(p); let key=cell.x+cell.y*57.;
    let d=length(p-cell-.35-.3*vec2(fish_hash(key+3.),fish_hash(key+9.)));
    return clamp(1.-d/(.22+.12*fish_hash(key+5.)),0.,1.)*step(fish_hash(key),share);
}
// The skin at a place, in lengths of the fish. `v` goes from -1 at the belly to 1 at the back. The
// last number is how much it is a mirror, as the flanks of most fish are.
fn livery(kind:i32,p:vec2<f32>,v:f32,own:f32)->vec4<f32>{
    let q=p+own*vec2(13.,7.);
    let blot=fish_noise(q*17.)*.6+fish_noise(q*41.)*.4;
    if kind==0 {
        // Blue tang: a black palette on royal blue, with a yellow wedge into the tail.
        let blue=mix(vec3(.014,.066,.31),vec3(.030,.125,.44),smoothstep(-.9,.5,-v));
        let back=smoothstep(.05,.13,p.y-.055+.35*max(0.,p.x-.10)*step(.0,p.x)+.05*smoothstep(-.1,-.4,p.x)*sign(p.x));
        let hole=1.-smoothstep(.85,1.,length((p-vec2(-.03,.065))/vec2(.15,.045)));
        let black=clamp(back*(1.-hole)*smoothstep(-.47,-.42,p.x)*(1.-smoothstep(.30,.40,p.x)),0.,1.);
        let wedge=smoothstep(.0,.02,(-.34-p.x)*.42-abs(p.y));
        return vec4(mix(mix(blue,vec3(.008,.011,.022),black),vec3(.74,.46,.03),wedge),.10);
    }
    if kind==1 {
        // Butterflyfish: cream with thin leaning lines, yellow behind, a bar over the eye.
        var c=mix(vec3(.80,.77,.62),vec3(.90,.56,.05),smoothstep(-.02,-.30,p.x+.30*v*.3));
        let line=abs(fract((p.x*.86+abs(p.y+.02)*.75)*19.)-.5);
        c=mix(c,vec3(.16,.13,.12),.75*(1.-smoothstep(.07,.15,line))*smoothstep(.24,.20,p.x)*smoothstep(-.40,-.30,p.x));
        let bar=1.-smoothstep(.024,.032,abs(p.x-.345-.10*p.y));
        return vec4(mix(c,vec3(.015,.014,.016),bar),.22);
    }
    if kind==2 {
        // Wrasse: green scales with a red bar on each, and red bands on a turquoise head.
        let head=smoothstep(.17,.22,p.x);
        var c=mix(vec3(.045,.30,.20),vec3(.10,.46,.40),smoothstep(.6,-.8,v));
        let bar=pow(.5+.5*sin(p.x*170.+1.5*sin(p.y*90.)),3.);
        c=mix(c,vec3(.42,.07,.12),.60*bar*(1.-head)*smoothstep(-.9,-.3,v));
        let band=sin(p.y*88.+9.*sin(p.x*13.));
        return vec4(mix(c,mix(vec3(.03,.27,.28),vec3(.42,.10,.12),smoothstep(-.1,.4,band)),head),.18);
    }
    if kind==3 {
        // Anthias: orange to magenta, with a violet line from the eye to the breast.
        var c=mix(vec3(.86,.34,.10),vec3(.66,.10,.16),smoothstep(-.35,.75,v));
        let line=abs(p.y-.045-.42*(p.x-.36));
        c=mix(c,vec3(.44,.14,.52),(1.-smoothstep(.006,.014,line))*smoothstep(.14,.18,p.x)*smoothstep(.37,.35,p.x));
        return vec4(c,.07);
    }
    if kind==4 {
        // Cod: brown marbling, a white belly, and a pale line along its side.
        var c=mix(vec3(.20,.16,.075),vec3(.075,.062,.032),smoothstep(.40,.62,blot));
        c=mix(vec3(.47,.47,.42),c,smoothstep(-.62,-.10,v+.4*(blot-.5)));
        let line=abs(p.y-.018-.055*smoothstep(-.12,.12,p.x));
        return vec4(mix(c,vec3(.62,.60,.48),.8*(1.-smoothstep(.004,.010,line))*smoothstep(.24,.18,p.x)),.10);
    }
    // Brown trout: black and red spots in pale rings on brass.
    var c=mix(vec3(.45,.29,.085),vec3(.105,.088,.036),smoothstep(-.05,.80,v+.25*(blot-.5)));
    c=mix(vec3(.72,.66,.48),c,smoothstep(-.85,-.30,v));
    let dark=fish_spots(q*24.,.62)*smoothstep(-.25,.10,v);
    let red=fish_spots(q*17.+31.,.40)*(1.-smoothstep(.25,.45,abs(v)))*step(p.x,.18);
    c=mix(c,vec3(.68,.58,.36),.55*max(smoothstep(.0,.25,dark),smoothstep(.0,.2,red)));
    c=mix(c,vec3(.018,.016,.014),smoothstep(.28,.45,dark));
    return vec4(mix(c,vec3(.52,.055,.030),smoothstep(.25,.45,red)),.20);
}
// A fin at a place, and how far out on it that is.
fn fin_skin(kind:i32,p:vec2<f32>,out:f32,tail:bool,breast:bool)->vec3<f32>{
    if kind==0 {
        if breast {return mix(vec3(.02,.07,.32),vec3(.80,.50,.04),smoothstep(.3,.6,out));}
        if tail {return mix(vec3(.85,.54,.03),vec3(.010,.012,.022),smoothstep(.018,.026,abs(p.y)-.10-.30*(-.47-p.x)));}
        return mix(vec3(.014,.070,.33),vec3(.008,.010,.018),smoothstep(.78,.86,out));
    }
    if kind==1 {
        let line=1.-smoothstep(.03,.05,abs(out-.80));
        return mix(vec3(.90,.58,.07),vec3(.06,.04,.03),line*select(.85,0.,breast));
    }
    if kind==2 {return mix(vec3(.30,.085,.12),vec3(.045,.25,.31),smoothstep(.50,.62,out+.12*sin(p.x*60.)));}
    if kind==3 {return mix(vec3(.82,.25,.13),vec3(.50,.10,.48),smoothstep(.55,.95,out));}
    if kind==4 {return mix(vec3(.20,.17,.090),vec3(.095,.080,.045),fish_noise(p*46.));}
    let spots=fish_spots(p*30.,.6)*select(1.,0.,breast);
    return mix(mix(vec3(.34,.24,.10),vec3(.46,.20,.07),out*.6),vec3(.03,.025,.02),smoothstep(.2,.45,spots));
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let kind=i32(u.custom[1].x+.5);
    let own=fish_hash(floor(s.uv.x)+u.custom[0].z);
    let part=i32(floor(s.uv.y)); let out=fract(s.uv.y);
    let p=s.color.xy;
    // How much of the length of the fish a pixel is.
    let pixel=max(length(dpdx(p)),length(dpdy(p)));
    let eye=normalize(u.camera.xyz-s.position);
    var n=normalize(s.local_normal);
    n*=select(-1.,1.,dot(n,eye)>=0.);
    let day=climate.sun.w;
    let clear=clamp(1.-climate.air.x*.58,0.,1.);
    let depth=exp(-u.custom[4].x*.31);
    var c=vec3(0.);
    var silver=0.; var wet=.5; var through=0.;
    if part==0 {
        let v=cos(out*6.4114);
        let skin=livery(kind,p,v,own);
        c=skin.rgb*(.88+.24*s.color.z); silver=skin.a;
        // Scales lie over each other like tiles, in rows, and leave the head bare.
        let near=1.-smoothstep(.002,.007,pixel);
        let grid=p*vec2(58.,66.);
        let row=floor(grid.y);
        let at=vec2(fract(grid.x+.5*(row-2.*floor(row*.5)))-.5,fract(grid.y)-.5);
        let rim=length(vec2(at.x-.35,at.y)*vec2(.9,1.));
        let bare=smoothstep(.16,.20,p.x);
        let tile=near*(1.-bare);
        c*=1.-.38*tile*smoothstep(.62,.84,rim);
        n=normalize(n+tile*.10*normalize(s.local_normal.zxy)*(at.x+.3));
        silver*=1.+tile*(.9*fish_hash(floor(grid.x+.5*(row-2.*floor(row*.5)))+row*57.)-.45);
        // The gill cover ends in an arc, and the mouth goes back from the lips.
        let deep=array<f32,6>(.245,.29,.150,.180,.160,.130)[kind];
        let cover=length((p-vec2(.315,-.02))/vec2(.115,deep*.80))-1.;
        let crease=exp(-pow(cover*16.,2.))*smoothstep(.29,.25,p.x)*(1.-smoothstep(.45,.80,abs(v)));
        c*=1.-.62*crease;
        c*=1.-.25*smoothstep(.0,.10,cover)*(1.-smoothstep(.10,.30,cover))*step(p.x,.25);
        let lips=array<vec2<f32>,6>(vec2(.455,-.01),vec2(.505,-.047),vec2(.455,-.020),vec2(.445,.010),vec2(.415,-.035),vec2(.42,-.020))[kind];
        let mouth=(1.-smoothstep(.003,.006+pixel,abs(p.y-lips.y-.25*(p.x-.49))))*smoothstep(lips.x-.008,lips.x+.008,p.x);
        c*=1.-.80*mouth;
        // Fish are dark above and pale below, so that light from above evens them out.
        c*=mix(1.12,.80,smoothstep(-.6,.9,v));
    } else if part==4 {
        let r=s.color.z;
        let iris=array<vec3<f32>,6>(vec3(.10,.09,.07),vec3(.05,.045,.04),vec3(.62,.30,.08),vec3(.52,.24,.42),vec3(.42,.36,.20),vec3(.55,.42,.15))[kind];
        c=mix(vec3(.004),iris,smoothstep(.50,.56,r));
        c=mix(c,vec3(.02),smoothstep(.88,.97,r));
        wet=3.;
    } else {
        c=fin_skin(kind,p,out,part==1,part==2);
        // Rays of bone that fork on their way out, and thin skin between them.
        let count=select(select(15.,9.,part==2),17.,part==1);
        let fork=step(.55,out);
        let ray=abs(fract(s.color.z*count*(1.+fork)+.5*fork)-.5)*2.;
        let sharp=1.-smoothstep(.010,.035,pixel*count*.5);
        let bone=smoothstep(.60,.86,ray)*sharp;
        c=mix(c*1.10,c*.62,bone*(1.-.4*out));
        through=.75*(1.-.7*bone);
        // The skin ends a little before the bones do.
        if sharp>.3 && out>.90+.035*ray+.03*fish_noise(vec2(s.color.z*40.,own*91.)) {discard;}
        wet=.25;
    }
    // Below the water light comes from all around, most from above.
    let sun=climate.sun.xyz;
    let ray=sin(s.position.x*5.7+s.position.z*3.9+climate.ground.y*.73);
    let cross_ray=sin(s.position.z*6.4-s.position.x*3.1-climate.ground.y*.48);
    let ripple=.70+1.5*pow(max(0.,1.-abs(ray+cross_ray)),4.)*clear;
    let direct=ripple*depth*clear*(max(0.,dot(n,sun))+through*max(0.,-dot(n,sun)));
    let light=.10+day*(.24+.36*(.5+.5*n.y)+through*.12+.80*direct);
    let water=vec3(.10,.29,.33)*(.08+.92*day);
    let graze=pow(1.-max(0.,dot(n,eye)),4.);
    var seen=mix(c*light,water*1.5+c*.25*light,clamp(silver*(1.-abs(n.y))+.30*graze*(1.-through),0.,.8));
    let shine=pow(max(0.,dot(n,normalize(eye+normalize(sun+vec3(0.,.6,0.))))),70.);
    seen+=vec3(.80,.90,.88)*shine*wet*day*depth*(.4+clear)*(.35+silver);
    return palette_output(vec4(max(vec3(.004),seen),1.));
}
