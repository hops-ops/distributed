// What flies when something breaks: dust that swells and drifts off, and bits
// that jump out of it. All of it follows from the time since the blow.
// custom[0]: when that was, how large, how high above the ground, a number.
// custom[1]: out of what was hit, and how fast it rises (m/s).
// custom[2]: colour of the dust, and how thick it is.
// custom[3]: colour of the bits, and what they are.
// custom[4]: in a tunnel, clearance over this jet and height of the soffit.
const CHIPS:f32=0.;
const SPARKS:f32=1.;
const SPLINTERS:f32=2.;
const SHARDS:f32=3.;
const TUFTS:f32=4.;
// A charge throws up soil, or water where it goes off below a surface.
const EARTH:f32=5.;
const SPRAY:f32=6.;
const FOOT_DUST:f32=7.;
// How long it hangs in the air (s): `Blow::lasts`.
fn puff_lasts()->f32{
    if u.custom[3].w>6.5 {return .68+u.custom[0].y;}
    let limit=select(6.,select(3.65,2.35,u.custom[3].w>5.5),u.custom[3].w>4.5);
    return min(1.9+2.4*u.custom[0].y,limit);
}
fn puff_age()->f32{return climate.field.x-u.custom[0].x;}
fn puff_flies(kind:f32)->bool{return abs(u.custom[3].w-kind)<.5;}
fn impact_charge()->bool{return u.custom[3].w>4.5 && u.custom[3].w<6.5;}
// Sparks and splinters fly along their length. Where one is, and that length as
// the camera sees it.
struct Streak {at:vec3<f32>,along:vec2<f32>,wide:f32}
fn streak(k:vec3<f32>,turn:f32,age:f32)->Streak{
    let n=u.custom[1].xyz;
    let a=normalize(cross(n,select(vec3(0.,1.,0.),vec3(1.,0.,0.),abs(n.y)>.9)));
    let way=normalize(n*(.25+.9*k.y)+(a*cos(turn)+cross(n,a)*sin(turn))*(.35+.75*k.z));
    let hot=puff_flies(SPARKS);
    let speed=select(1.2+2.4*k.y,2.6+5.2*k.y*k.y,hot);
    let lasts=select(.75+.5*k.z,.12+.2*k.z,hot);
    let t=min(age,lasts);
    // Sparks are light: the air takes their speed.
    let slow=select(.6,4.,hot);
    let flown=(1.-exp(-slow*t))/slow;
    let v=(way*speed*exp(-slow*t)-vec3(0.,9.81*t,0.))*vec3(1.,1.,-1.);
    let seen=vec2(dot(v,camera_right()),dot(v,camera_up()));
    let left=smoothstep(lasts,.55*lasts,age);
    var s:Streak;
    s.at=way*speed*flown-vec3(0.,4.905*t*t,0.);
    // Not into the ground.
    s.at.y=max(s.at.y,.01-u.custom[0].z);
    s.along=select(vec2(cos(turn+9.*t),sin(turn+9.*t))*(.022+.03*k.z),
        seen*.011+normalize(seen+vec2(1e-4,0.))*.008,hot)*left;
    s.wide=select(.0035+.003*k.y,.0014,hot)*left;
    return s;
}
fn puff_card(r:vec3<f32>)->vec3<f32>{return fract(r*vec3(1.,7.13,3.71)+u.custom[0].w*vec3(1.7,.61,2.3));}
fn deform(r:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let age=max(puff_age(),0.);
    if r.x>=.6 && puff_flies(FOOT_DUST) {return vec3(0.);}
    let size=u.custom[0].y;
    let k=puff_card(r);
    let clearance=u.custom[4].x;
    let turn=6.2832*k.x;
    let out=vec3(cos(turn),0.,sin(turn));
    var at=vec3(0.);
    var wide=0.;
    var spin=turn;
    if r.x<.6 {
        let spread=1.-exp(-3.4*age);
        at=size*(out*(.18+.75*k.y)*spread+vec3(0.,(k.z-.35)*.7*spread,0.));
        // It drifts off and sinks, and runs out over the ground.
        let sinks=.10*age-.05*age*age;
        at+=vec3(select(.10*climate.field.y*age,0.,puff_flies(FOOT_DUST)),max(sinks,-.35*size),0.);
        at+=vec3(0.,u.custom[1].w*age*(.5+k.y)/(1.+.35*age),0.);
        wide=size*(.16+.62*spread*(.6+.6*k.z)+.10*age);
        at+=.16*size*age*out;
        if puff_flies(FOOT_DUST) {
            // Fine dust hangs around ankle height, then drifts on the same
            // local wind vector that bends the grass. The room root flips Z.
            at.y=.12*size+.33*size*spread*k.z;
            at+=vec3(climate.wind.x,0.,-climate.wind.y)*.035*age;
        }
        spin+=(k.y-.5)*age;
        if impact_charge() {
            // The fine fraction skims radially along the lip, ahead of
            // slower, tumbling jets. These have different fall times even
            // when several charges go off together.
            let fan=smoothstep(.24,.42,k.y);
            let spray=puff_flies(SPRAY);
            let lift=select(1.,1.57,spray);
            // Each jet launches along its own axis. Slow its leading
            // edge first so the fine debris curls back over the plume.
            let lobe=(1.-exp(-5.3*age))*(.48+1.78*k.z);
            let roll=sin(min(age*3.6,3.14));
            at+=vec3(0.,lobe*lift,.0)+u.custom[1].xyz*lobe*(.65+.33*roll);
            at.x+=.26*age*climate.field.y;
            let front=1.-exp(-7.2*age);
            let lip=out*front*(1.84+.43*k.x)*size+vec3(0.,.13+.22*spread,0.);
            at=mix(lip,at,fan);
            let settles=1.-smoothstep(.39,1.46,age);
            wide*=mix(.69*settles,.82+.34*spread,fan);
            spin+=(k.z-.5)*front*1.86;
            if clearance>0. {
                // The front spreads along the ceiling, then settles.
                at+=out*.38*max(0.,at.y-.6*clearance);
                at.y=min(at.y,.6*clearance-.17*age*age);
                wide=min(wide,.62+.34*k.z+.14*age);
            }
        }
    } else if impact_charge() {
        let spray=puff_flies(SPRAY);
        let launch=out*(1.13+2.36*k.z)+u.custom[1].xyz*1.75;
        let radius=select(.038+.108*k.x*k.x,.015+.046*k.x,spray);
        let floor_y=select(min(0.,radius-u.custom[0].z),-.03,spray);
        var up=launch.y+2.25+4.9*k.y+select(0.,1.1,spray);
        var start_y=0.;
        var elapsed=age;
        if clearance>0. {
            // Solve the ascending intersection first. The clod comes
            // back down from that same point with a damped velocity.
            let h=max(0.,clearance-radius);
            let speed=sqrt(max(0.,up*up-19.62*h));
            let hit=(up-speed)/9.81;
            if speed>0. && hit<age {
                start_y=h;
                elapsed-=hit;
                up=-.28*speed;
            }
        }
        let speed=sqrt(up*up+19.62*(start_y-floor_y));
        let landed=(up+speed)/9.81;
        let rebound=select(.17+.13*k.z,0.,spray)*speed;
        let hop=2.*rebound/9.81;
        let since=max(0.,elapsed-landed);
        let t=age-since+.36*min(hop,since);
        at=launch*t;
        at.y=select(start_y+elapsed*(up-4.905*elapsed),floor_y+max(0.,since*(rebound-4.905*since)),since>0.);
        wide=radius*(1.-smoothstep(hop,hop+.23,since));
        // The stone shader rotates solid fragments in three dimensions.
        spin=select(0.,turn+t*(6.+9.*k.x),spray);
    } else if puff_flies(SPARKS) || puff_flies(SPLINTERS) {
        let s=streak(k,turn,age);
        let c=vec2(uv.x,2.*uv.y-1.);
        let across=normalize(vec2(-s.along.y,s.along.x)+vec2(0.,1e-6))*s.wide;
        let q=s.along*c.x+across*c.y;
        return s.at+(camera_right()*q.x+camera_up()*q.y)*vec3(1.,1.,-1.);
    } else if puff_flies(TUFTS) {
        // The air holds it: it is thrown a little, and sinks.
        let far=(1.-exp(-3.*age))/3.;
        at=(out*(.4+1.3*k.z)+u.custom[1].xyz*.8+vec3(0.,.9*k.y,0.))*far;
        at+=vec3(.12*climate.field.y*age+.05*sin(2.*age+turn),-(.10+.22*k.z)*age,0.);
        at.y=max(at.y,.02-u.custom[0].z);
        wide=(.018+.055*k.y*k.z)*smoothstep(puff_lasts(),puff_lasts()-.8,age);
        spin+=(k.y-.5)*2.*age;
    } else {
        // It comes down where the ground is, and lies there.
        let up=1.1+2.6*k.y;
        let drop=u.custom[0].z;
        let lands=(up+sqrt(up*up+19.62*max(drop,0.)))/9.81;
        let t=min(age,lands);
        at=out*((.5+1.7*k.z)*t+.4*size*k.y)+vec3(0.,up*t-4.905*t*t,0.);
        wide=(.010+select(.020,.034,puff_flies(SHARDS))*k.y*k.z)*smoothstep(puff_lasts(),puff_lasts()-.5,age);
        // Glass is flat. The rest is solid, and `bit` turns it.
        spin=select(0.,spin+14.*(k.y-.3)*t,puff_flies(SHARDS));
    }
    let c=vec2(uv.x,2.*uv.y-1.);
    let q=vec2(c.x*cos(spin)-c.y*sin(spin),c.x*sin(spin)+c.y*cos(spin));
    // The frame of a room runs the other way along z.
    return at+wide*(camera_right()*q.x+camera_up()*q.y)*vec3(1.,1.,-1.);
}
fn puff_hash(p:vec2<f32>)->f32{return fract(sin(dot(p,vec2(127.1,311.7)))*43758.55);}
fn puff_noise(p:vec2<f32>)->f32{
    let i=floor(p); let f=fract(p); let h=f*f*(3.-2.*f);
    return mix(mix(puff_hash(i),puff_hash(i+vec2(1.,0.)),h.x),mix(puff_hash(i+vec2(0.,1.)),puff_hash(i+1.),h.x),h.y);
}
// Something small and solid, cut from a few planes, that tumbles until it lies. What
// of it the eye sees at a place of its card: its normal, and how light that face is, 0
// beside it.
fn bit(c:vec2<f32>,own:vec2<f32>,age:f32)->vec4<f32>{
    let axis=normalize(vec3(own-.5,.3));
    let turn=6.28*own.x+(9.+12.*own.y)*(1.-exp(-1.7*age))/1.7;
    var front=1e3;
    var back=-1e3;
    var seen=vec4(0.);
    for(var i=0;i<9;i++) {
        let k=f32(i);
        let roll=vec2(puff_hash(own*61.+k),puff_hash(own.yx*37.-k));
        let up=1.-2.*(k+.2+.6*roll.x)/9.;
        let way=vec3(sqrt(1.-up*up)*vec2(cos(2.4*k+roll.y),sin(2.4*k+roll.y)),up);
        let n=way*cos(turn)+cross(axis,way)*sin(turn)+axis*dot(axis,way)*(1.-cos(turn));
        let depth=(.36+.30*roll.y-dot(n.xy,c))/n.z;
        if n.z<0. {
            back=max(back,depth);
        } else if depth<front {
            front=depth;
            seen=vec4(n,.8+.35*roll.x);
        }
    }
    return seen*step(back,front);
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let age=puff_age();
    if age<0. || age>puff_lasts() {discard;}
    // A turning billboard can straddle the rock even when its centre
    // stays below it. Never draw the far edge through the road.
    if u.custom[4].x>0. && s.position.y>u.custom[4].y {discard;}
    let c=vec2(s.uv.x,2.*s.uv.y-1.);
    let day=climate.sun.w;
    let sun=climate.solar.rgb*climate.solar.w*sunbeam(s.position);
    let sky=mix(vec3(.030,.038,.056),vec3(.62,.65,.70),day);
    // A card's own numbers, as `cards` rolled them.
    let light=.6*sky+.55*sun;
    let bits=u.custom[3].rgb;
    if s.color.r<0. && puff_flies(FOOT_DUST) {discard;}
    if s.color.r<0. && puff_flies(SPARKS) {
        // It glows, and cools off.
        let heat=exp(-6.*age)*(1.-abs(c.y))*(.55+.45*c.x);
        return palette_premultiplied(vec4(mix(vec3(1.5,.26,.03),vec3(5.,2.3,.62),heat*heat)*heat*2.,0.));
    }
    if s.color.r<0. && puff_flies(SPLINTERS) {
        return palette_premultiplied(vec4(bits*(.6+.7*s.color.g)*light,1.));
    }
    if s.color.r<0. && puff_flies(TUFTS) {
        let fray=puff_noise(c*3.+s.color.gb*17.);
        let a=smoothstep(.15,.6,1.-length(c)*(.75+.7*fray));
        return palette_premultiplied(vec4(bits*light*a,a)*.9);
    }
    if s.color.r<0. && puff_flies(SHARDS) {
        // Three corners. It flashes when it turns to the light.
        if c.y<-.6 || abs(c.x)*1.7>.95-c.y*(.9+.5*s.color.g) {discard;}
        let flash=pow(abs(sin(age*(9.+14.*s.color.g)+6.28*s.color.b)),24.);
        let a=.30+.5*flash;
        return palette_premultiplied(vec4(bits*light*a+sun*flash*1.6+sky*flash*.5,a));
    }
    if s.color.r<0. {
        if puff_flies(SPRAY) {
            if dot(c,c)>.7 {discard;}
            let glint=smoothstep(.1,.7,c.y);
            return palette_premultiplied(vec4((vec3(.45,.74,.78)+glint)*(sky+.64*sun)*.73,.76));
        }
        // Clods crumble: their outline is not as straight as that of stone.
        let soft=select(.08,.24,puff_flies(EARTH));
        let grain=puff_noise(c*5.+s.color.gb*29.);
        let face=bit(c*(1.+soft*(grain-.5)),s.color.gb,age);
        if face.w<=0. {discard;}
        let n=camera_right()*face.x+camera_up()*face.y-camera_forward()*face.z;
        // Some are of the mortar.
        let stuff=select(mix(bits,u.custom[2].rgb,step(.6,s.color.g)),bits*mix(.22,1.,s.color.g),puff_flies(EARTH));
        let lit=sky*(.9+.3*n.y)+sun*(1.1*max(dot(n,climate.sun.xyz),0.)+.4);
        let ember=vec3f(1.3,.42,.05)*exp(-7.5*age)*smoothstep(.13,.81,-c.y);
        return palette_premultiplied(vec4(stuff*face.w*(.8+.4*grain)*lit+select(vec3f(0.),ember,puff_flies(EARTH)),1.));
    }
    let thick=u.custom[2].w;
    if thick<=0. {discard;}
    let seed=s.color.gb*31.;
    // The larger, the more there is to see in it.
    let fine=.4*smoothstep(1.2,3.,u.custom[0].y);
    let wisp=mix(puff_noise(c*1.7+seed)*.65+puff_noise(c*4.1+seed.yx+.3*age)*.35,
        puff_noise(c*7.3+seed-.4*age)*.6+puff_noise(c*15.1+seed.yx)*.4,fine);
    let body=max(1.-dot(c,c),0.);
    let near=smoothstep(.25,1.1,length(s.view_position));
    let alpha=min(near*smoothstep(0.,.05,age)*pow(1.-age/puff_lasts(),1.7)*.50*thick*smoothstep(.08,.32,u.custom[0].y)*body*smoothstep(.22,.80,wisp*(.45+.8*body)),.95);
    if puff_flies(FOOT_DUST) {
        let drifting=alpha*1.55;
        return palette_premultiplied(vec4(u.custom[2].rgb*(sky+.40*sun)*drifting,drifting));
    }
    if puff_flies(SPRAY) {
        let spray=mix(vec3(.43,.67,.71),vec3(.91,.97,1.),wisp);
        let mist=alpha*(1.-smoothstep(.28,1.4,age));
        return palette_premultiplied(vec4(spray*(sky+.51*sun)*mist,mist));
    }
    if puff_flies(EARTH) {
        let heat=exp(-6.4*age);
        let flash=heat*near*body*body*wisp*clamp(u.custom[0].y-.68,0.,1.)*smoothstep(.025,.17,s.color.g);
        let dust=u.custom[2].rgb*mix(.19,1.11,wisp);
        let light=mix(vec3(1.45,.34,.046),vec3(2.7,1.32,.48),heat*wisp);
        let opacity=min(.92,alpha*(1.08+.64*smoothstep(.12,.45,age)));
        return palette_premultiplied(vec4(dust*(sky+.44*sun)*opacity+light*flash,opacity));
    }
    let color=u.custom[2].rgb*(sky+.40*sun);
    return palette_premultiplied(vec4(color*alpha,alpha));
}
