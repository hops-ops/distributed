// The land far off, for whoever shows it. It is long, and a shader takes in all of it, so
// what only fades into it makes do with `plain`.

// Whether one of the 4×4 parts of a room is under water.
fn country_pool(c:vec2<i32>)->f32 {
    let k=u32((c.x&3)+4*(c.y&3));
    return f32((country_room(c>>vec2(2u))>>k)&1u);
}
// How much of the water at a place is that of the sea.
fn country_sea(q:vec2<f32>)->f32 {
    let c=q-.5; let i=vec2<i32>(floor(c)); let k=smoothstep(vec2(0.),vec2(1.),fract(c));
    let at=vec4(f32((country_room(i)>>19u)&1u),f32((country_room(i+vec2(1,0))>>19u)&1u),
        f32((country_room(i+vec2(0,1))>>19u)&1u),f32((country_room(i+vec2(1))>>19u)&1u));
    return mix(mix(at.x,at.y,k.x),mix(at.z,at.w,k.x),k.y);
}
// Noise that repeats after 32 rooms, with `n` cells in them.
fn country_noise(at:vec2<f32>,n:f32)->f32 {
    let p=at*n; let i=floor(p); let f=p-i; let h=f*f*(3.-2.*f);
    let a=i-n*floor(i/n); let b=(i+1.)-n*floor((i+1.)/n);
    return mix(mix(sky_rand(a),sky_rand(vec2(b.x,a.y)),h.x),
               mix(sky_rand(vec2(a.x,b.y)),sky_rand(b),h.x),h.y);
}
// Whether a path leads there, from a gate to the middle of a room where somebody
// settled. Each bends its own way.
fn country_path(q:vec2<f32>,wide:f32)->f32 {
    let i=vec2<i32>(floor(q));
    let room=country_room(i);
    if ((room>>18u)&15u)!=0u {return 0.;}
    let p=(fract(q)-.5)*40.;
    let own=vec2<f32>((climate.rooms[0].xy+vec2<u32>(i))%32u);
    var off=9.;
    for(var k=0;k<2;k++) {
        let side=f32(k)*2.+step(0.,p[k]);
        let roll=sky_rand(own+37.*(side+1.));
        if roll>.80 {continue;}
        let bend=7.*(fract(roll*17.)-.5)*sin(3.14159*min(1.,abs(p[k])/20.));
        off=min(off,abs(p[1-k]-bend)/(1.+.02*abs(bend)));
    }
    let edge=.3+.7*wide;
    return 1.-smoothstep(.95-edge,.95+edge,off);
}
// As in city.wgsl: two roads cross in a room, with pavement in between.
fn country_street(q:vec2<f32>,at:vec2<f32>,wide:f32)->vec3<f32> {
    let p=abs(fract(q)-.5)*40.;
    let lane=min(p.x,p.y); let along=max(p.x,p.y);
    let out=length(max(vec2(4.06)-p,vec2(0.)))-1.;
    let soft=.05+.6*wide;
    let worn=.86+.28*country_noise(at,2048.);
    let flags=vec3(.440,.425,.385)*worn;
    var tar=vec3(.185,.185,.182)*worn;
    tar=mix(tar,vec3(.58,.56,.49),.5*(1.-smoothstep(.79-.5*soft,.79+.5*soft,abs(along-4.72)))*(1.-smoothstep(2.68-soft,2.68+soft,lane)));
    return mix(flags,tar,smoothstep(-soft,soft,out));
}
// Level ground so far away, and what is on it.
fn country(ray:vec3<f32>,away:f32)->vec3<f32> {
    let end=land_end(ray);
    let way=normalize(ray);
    let up=vec3(0.,1.,0.);
    let level=max(length(way.xz),.0001);
    let eye=vec2(climate.beholder.x,-climate.beholder.y)/40.+COUNTRY*.5;
    let toward=vec2(way.x,-way.z)/level;
    let q=eye+toward*away*level/40.;
    let gone=lost(away,0.);
    if gone>.995 {return end;}
    // Past the map nothing is known of it.
    let rim=max(abs(q.x-COUNTRY*.5),abs(q.y-COUNTRY*.5));
    if rim>COUNTRY*.5 {return mix(daylit(grown(),up,away*way),end,gone);}
    // Of a pixel's size on the ground, along the view.
    let wide=away*.0011/max(-way.y,.02);
    let at=(vec2<f32>(climate.rooms[0].xy)+q-COUNTRY*.5)/32.;
    let rough=vec2(country_noise(at,128.),country_noise(at+.5,128.))-.5;
    // Patches, tufts and what is too small to be told apart, until pixels are wider.
    let broad=country_noise(at,224.)-.5;
    var patchy=0.;
    var tufts=0.;
    if wide<12. {patchy=(country_noise(at,832.)-.5)*exp(-.25*wide);}
    if wide<3. {tufts=(country_noise(at,3072.)-.5)*exp(-1.1*wide);}

    // What grows there. It changes within a few metres of the edge of a room.
    let c=q-.5+.10*rough; let i=vec2<i32>(floor(c)); let k=smoothstep(vec2(.42),vec2(.58),fract(c));
    var soil=country_soil(country_room(i+vec2<i32>(k)));
    if any(k*(1.-k)>vec2(0.)) {
        soil=mix(mix(country_soil(country_room(i)),country_soil(country_room(i+vec2(1,0))),k.x),
            mix(country_soil(country_room(i+vec2(0,1))),country_soil(country_room(i+vec2(1))),k.x),k.y);
    }
    var base=mix(soil.rgb,vec3(.34,.27,.12),.75*climate.grass.y*(1.-.5*soil.a));
    // Between the plants the earth shows.
    let earth=smoothstep(.10,.42,.8*broad+.9*patchy+.5*tufts);
    base=mix(base,vec3(.205,.150,.090),(.30+.35*soil.a)*earth)*(1.+.35*broad+.45*patchy+.75*tufts);
    let path=country_path(q,wide);
    if path>0. {base=mix(base,vec3(.290,.268,.210)*(.80+.45*country_noise(at,2048.)),.8*path);}
    if (country_room(vec2<i32>(floor(q)))&(1u<<20u))!=0u {base=country_street(q,at,wide);}
    base=mix(base,vec3(.80,.86,.93),clamp(climate.ground.x*1.4,0.,1.));
    var lit=daylit(base,up,away*way);

    // Rivers, ponds and the sea.
    let w=4.*q-.5+.9*rough; let j=vec2<i32>(floor(w)); let m=smoothstep(vec2(0.),vec2(1.),fract(w));
    let wet=mix(mix(country_pool(j),country_pool(j+vec2(1,0)),m.x),
        mix(country_pool(j+vec2(0,1)),country_pool(j+vec2(1)),m.x),m.y);
    if wet>0. {
        let soft=.06+.05*wide;
        // The waves of the sea turn their faces to the eye, which looks deeper into it,
        // and higher up into the sky, than in still water.
        let sea=country_sea(q);
        let steep=min(1.,.17*sea-way.y);
        let mirror=heaven(vec3(way.x,steep,way.z))+sunward(ray);
        let clear=mix(.03,1.,pow(1.-steep,5.));
        let blue=vec3(.032,.325,.465)*mix(.13,.92,climate.field.w)*(1.-.26*climate.air.x)*(1.+.25*broad+.35*patchy);
        let water=mix(mix(daylit(vec3(.050,.085,.080),up,away*way),blue,sea),mirror,clear);
        lit=mix(lit,daylit(base*vec3(.62,.60,.60),up,away*way),smoothstep(.22,.45,wet));
        lit=mix(lit,water,smoothstep(.5-soft,.5+soft,wet));
    }

    // Walls between the rooms, from where the view is no higher than they are.
    let fall=max(-way.y,.0001)/level*40.; // for each room
    let high=1.6;
    let last=away*level/40.;
    let first=max(0.,last-high/fall);
    let on=select(vec2(-1),vec2(1),toward>=vec2(0.));
    let pace=1./max(abs(toward),vec2(1.e-5));
    let start=eye+toward*first;
    var room=vec2<i32>(floor(start));
    var next=first+select(fract(start),1.-fract(start),toward>=vec2(0.))*pace;
    for(var n=0;n<8;n++) {
        let y=select(1,0,next.x<next.y); // the axis along which it leaves a room
        let s=next[y];
        if s>=last {break;}
        let hit=eye+toward*s;
        // A wall belongs to the room northeast of it.
        var owner=room;
        owner[y]+=max(on[y],0);
        if ((country_room(owner)>>(22u+u32(y)))&1u)!=0u && abs(fract(hit[1-y])-.5)*40.>2.5 {
            let face=select(vec3(0.,0.,f32(on.y)),vec3(-f32(on.x),0.,0.),y==0);
            let stone=vec3(.40,.375,.325)*(.85+.3*country_noise(at+.25,2048.));
            let rise=(last-s)*fall;
            lit=daylit(mix(stone,vec3(.80,.86,.93),climate.ground.x*smoothstep(high-.3,high-.1,rise)),face,away*way);
            break;
        }
        next[y]+=pace[y];
        room[y]+=on[y];
    }
    let known=1.-smoothstep(COUNTRY*.5-2.,COUNTRY*.5,rim);
    if known<1. {lit=mix(daylit(grown(),up,away*way),lit,known);}
    return mix(lit,end,gone);
}
