// What only the houses of a town have: render, copper, and windows seen from so
// far that nobody can tell how deep their bars are.

// What a wall falls to in the end: lime, sand, and crumbs of brick.
fn crumbs(c:Cut)->Finish{
    let q=c.own;
    let cloud=grains(q,.38);
    let dent=detail(c,q,.030);
    let sand=detail(c,q,.0025);
    var color=mix(vec3(.420,.375,.305),vec3(.330,.215,.160),smoothstep(.35,.70,.7*cloud.x+.3*dent.x));
    var relief=.012*dent.y+.0010*sand.y;
    for(var i=0;i<2;i++) {
        let size=select(.052,.017,i==1);
        let one=grains(q+7.*f32(i),size);
        let chip=smoothstep(.60,.64,one.x+.16*(dent.z-.5))*fine(c,.3*size);
        color=mix(color,mix(vec3(.300,.165,.115),vec3(.460,.420,.345),smoothstep(.45,.6,one.y))*(.7+.5*one.z),.45*chip);
        relief+=.12*size*chip;
    }
    return Finish(color*(.62+.76*sand.x),relief,vec3(0.),.95,0.);
}
// Lime render, floated by hand and washed with colour every few years. Rain
// takes it off again, soot sticks to it, and where it got damp behind it falls
// off the bricks.
fn stucco(c:Cut)->Finish{
    if c.paint>=128 {return crumbs(c);}
    // What it was laid on: bricks, or laths between the posts of a frame. No rain
    // and no soot got there.
    var under=c;
    under.paint=c.paint&112;
    under.inside=1.;
    if cornered(c) {return masonry(under);}
    const WASH=array<vec3<f32>,6>(vec3(.540,.385,.195),vec3(.610,.545,.420),vec3(.350,.385,.290),
        vec3(.340,.375,.375),vec3(.640,.490,.250),vec3(.520,.300,.200));
    let q=c.own;
    let slow=grains(c.place,2.6);
    let cloud=grains(q,.44);
    let hand=grains(q*vec3(1.,1.7,1.),.085);
    let dent=detail(c,q.yzx,.012);
    let sand=detail(c,q,.0022);
    let out=1.-c.inside;
    let foot=exp(-c.high/.38);
    var color=WASH[min(c.paint&7,5)]*(.84+.32*slow.x)*(.93+.14*cloud.y);
    // Where the last coats have gone the lime under them is pale.
    color=mix(color,vec3(.600,.565,.490)*(.85+.3*dent.z),.42*smoothstep(.50,.74,.55*cloud.x+.30*hand.x+.15*dent.y));
    color*=1.+.16*(sand.x-.5)+.13*(dent.x-.5);
    var relief=.0042*cloud.z+.0021*hand.y+.0008*dent.y+.0004*sand.y;
    // It shrank, and has cracked since.
    let bent=q+.05*(hand-.5)+.012*(dent-.5);
    let line=abs(grains(bent,.62).x-.5);
    var split=(1.-smoothstep(.0006,.0030+.8*c.pixel,line))*smoothstep(.45,.62,cloud.y)*fine(c,.006);
    var shaken=0.;
    if hit(c)>0. {
        let far=abs(parted(c.on+.02*(hand.xy-.5),c.tone));
        shaken=hit(c)*(1.-smoothstep(0.,.13,far));
        split=max(split,1.-smoothstep(.0,.0022*hit(c)+.7*c.pixel,far));
    }
    color*=1.-.62*split;
    relief-=.0020*split;
    // Streaks of soot, and mud that rain threw up.
    color*=1.-.62*soot(c)*(.7+.3*dent.y);
    color=mix(color,vec3(.160,.135,.100),out*.70*foot*(.35+.9*cloud.x));
    var look=Finish(color,relief,vec3(0.),.94,0.);
    // Where it is gone.
    let weak=.58*grains(q,.92).x+.26*grains(q.yzx,.21).x+.10*hand.z+.06*dent.x+.10*foot+.075*shaken+.02*hit(c)+.30*c.fresh;
    let edge=weak-mix(.735,.665,fract(c.tone*5.1));
    let gone=smoothstep(-.0015,.0015+.05*c.pixel,edge)*out;
    // Its rim shows clean lime.
    look.color=mix(look.color,vec3(.560,.525,.450)*(.8+.4*sand.y),.55*smoothstep(-.016,-.002,edge)*fine(c,.012)*out);
    if gone>0. {
        var wall:Finish;
        if (c.paint&8)!=0 {wall=lathing(under);} else {wall=masonry(under);}
        // The coat keeps the light off the bricks right below it.
        let above=.58*grains(q+vec3(0.,.018,0.),.92).x+.26*grains(q.yzx+vec3(.018,0.,0.),.21).x;
        let shade=smoothstep(.0,.020,.58*grains(q,.92).x+.26*grains(q.yzx,.21).x-above)*(1.-smoothstep(.004,.022,edge));
        hollow=max(hollow,.7*gone*shade*fine(c,.03));
        look.color=mix(look.color,mix(wall.color,vec3(.520,.480,.400),.30*cloud.x)*(1.-.45*shade*fine(c,.03)),gone);
        look.relief=mix(look.relief,wall.relief-.016,gone);
        look.tilt=wall.tilt*gone;
    }
    return look;
}
// Iron that is painted black every ten years. It rusts first where two pieces
// meet and rain stands, in pinholes that run out below.
fn railing(c:Cut)->Finish{
    let q=c.own;
    let slow=grains(q,.31);
    let brush=detail(c,q*vec3(.15,1.,1.),.0028);
    let hole=strewn(q,.021);
    let rim=exp(-max(c.edge,0.)/.0030);
    let weak=.5*slow.x+.3*slow.y+.10*rim+.10*(1.-c.inside);
    let near=fine(c,.006);
    let pin=(1.-smoothstep(.3,1.,hole.x/(.0045*hole.y+.0004)))*smoothstep(.46,.62,weak)*near;
    let run=detail(c,vec3(q.x*.10,q.yz),.0032).x;
    let rust=clamp(pin+.55*smoothstep(.62,.78,weak+.16*(run-.5)),0.,1.);
    var color=vec3(.020,.021,.023)*(.85+.30*brush.x)+vec3(.012)*smoothstep(.4,.8,slow.z);
    color=mix(color,mix(vec3(.060,.029,.017),vec3(.150,.066,.030),run),.75*rust);
    color=mix(color,vec3(.330,.330,.335),.8*c.fresh);
    let relief=.00014*brush.y*near-.0005*pin+.0004*slow.y*near+eased(c,.0016);
    return Finish(color,relief,vec3(0.),mix(.36+.14*slow.x,.9,rust),0.);
}
// Copper turns brown, and green where rain runs. Brass (1) has been gilded.
fn copper(c:Cut)->Finish{
    let q=c.own;
    town=1.;
    let slow=grains(q,.42);
    let spot=grains(q,.047);
    let dust=detail(c,q,.0036);
    if c.paint==1 {
        var worn=smoothstep(.52,.78,.6*slow.x+.3*spot.x+.1*dust.x);
        // Gold leaf, on what is as thin as a letter.
        let leaf=c.half.y<.03;
        if leaf {worn*=.2;}
        let color=mix(vec3(.780,.520,.175),vec3(.250,.165,.075),worn)*(.88+.24*spot.y);
        return Finish(color,.0006*spot.z*fine(c,.02),vec3(0.),mix(.30,.62,worn),select(mix(.92,.55,worn),.45,leaf));
    }
    let runs=grains(vec3(c.place.x+c.place.z,.10*c.place.y,c.place.x-c.place.z),.13).x;
    let green=smoothstep(.20,.46,.40*slow.x+.35*runs+.25*spot.x+.10*c.up);
    let brown=mix(vec3(.150,.080,.050),vec3(.090,.060,.048),spot.y);
    let patina=mix(vec3(.150,.300,.245),vec3(.290,.455,.385),.6*spot.z+.4*dust.x);
    let color=mix(brown,patina,green)*(1.-.25*soot(c));
    return Finish(color,.0012*spot.x*fine(c,.02)+.0002*dust.y,vec3(0.),mix(.45,.86,green),.75*(1.-green));
}
// The dyes of `woven`, and how much a place on cloth in folds stands out (0 to 1).
const DYES=array<vec3<f32>,3>(vec3(.335,.058,.044),vec3(.640,.560,.425),vec3(.060,.088,.165));
fn fold(x:f32,own:f32)->f32{return .5+.5*cos(x*88.+1.6*sin(x*23.+own*40.));}
// A window with its frame, its bars and its panes, and what one sees of the room
// behind it: `q.z` is how far its arch rises.
fn window(c:Cut)->Finish{
    let rise=c.q.z;
    let count=vec2(f32((c.paint>>2)&3),f32((c.paint>>4)&7))+1.;
    let shop=(c.paint&128)!=0;
    let on=c.on; let half=c.half;
    // `hangs` in city/facade.rs, and whether somebody is home.
    let own=fract(2.*c.tone);
    let home=step(c.tone,.4999);
    let key=roll(vec3(floor(own*991.),3.,8.));
    var edge=min(half.x-abs(on.x),on.y+half.y);
    if rise>0. {
        let r=(half.x*half.x+rise*rise)/(2.*rise);
        if on.y>half.y-rise {edge=min(edge,r-length(vec2(on.x,on.y-half.y+r)));}
    } else {edge=min(edge,half.y-on.y);}
    // How far a bar stands out hides some of the pane beside it.
    let aside=c.eye.xy/max(c.eye.z,.25)*.028;
    let cell=2.*half/count;
    let at=(on+half)/cell;
    let to=abs(at-round(at))*cell;
    let k=round(at);
    let inner=step(vec2(.5),k)*step(k,count-.5);
    let post=vec2(select(.011,.035,count.x==2.),select(.011,.022,count.y==4. && k.y==2.));
    let over=max(vec2(0.),sign(at-round(at))*aside)*.5;
    let bars=vec2(covers(c,max(to.x-over.x,0.),post.x),covers(c,max(to.y-over.y,0.),post.y))*inner;
    let border=1.-smoothstep(.055-.5*c.pixel,.055+.5*c.pixel,edge);
    let wood=max(border,max(bars.x,bars.y));
    const COATS=array<vec3<f32>,4>(vec3(.640,.625,.580),vec3(.045,.090,.065),vec3(.250,.060,.050),vec3(.045,.046,.050));
    var coat=COATS[c.paint&3]*(.82+.36*grains(c.own,.11).x);
    coat*=1.-.45*soot(c);

    // Into the room: its walls, its floor and its ceiling.
    let ray=vec3(-c.eye.xy,max(c.eye.z,.02));
    let start=vec3(on.x+1.2*(key.x-.5),on.y+half.y+.72,0.);
    // A hall is as high as its windows.
    let room=vec3(2.1,max(2.9,2.*half.y+1.),3.6);
    let way=select(ray,vec3(1.e-4),abs(ray)<vec3(1.e-4));
    let ends=vec3((sign(way.x)*room.x-start.x)/way.x,(select(0.,room.y,way.y>0.)-start.y)/way.y,room.z/way.z);
    let far=min(ends.x,min(ends.y,ends.z));
    let hit=start+way*far;
    var paper=mix(vec3(.420,.360,.270),mix(vec3(.260,.300,.250),vec3(.370,.210,.150),key.y),step(.4,key.z));
    if ends.y<=far {paper=select(vec3(.200,.115,.060),vec3(.560,.540,.490),way.y>0.);}
    // Pictures, a cupboard, a door: something dark against the walls.
    let thing=roll(vec3(floor(hit.xz/vec2(.85,.9)+key.xy*9.),floor(hit.y/1.1)));
    if ends.y>far {paper=mix(paper,paper*thing.y*.9,.75*step(.55,thing.x)*step(hit.y,2.1));}
    if shop {
        // Shelves with goods in many colours.
        let shelf=hit.y/.42; let item=floor(hit.x/.13+hit.z/.13);
        let r=roll(vec3(item,floor(shelf),key.x*37.));
        if ends.y>far && fract(shelf)<.45+.45*r.x {paper=mix(vec3(.350,.120,.070),vec3(.110,.200,.230),r.y)*(.5+r.z);}
    }
    // By day only what is close to the window is bright.
    let day=.055+.30*exp(-1.3*hit.z);
    var inside=paper*day;
    let lit=evening()*home;
    let lamp=hit-vec3(0.,room.y-.8,1.7);
    // Each room has a light of its own: a bright one, or a small one in a corner.
    let burns=mix(vec3(1.05,.70,.40),vec3(.98,.88,.72),key.z)*(.55+1.5*key.x*key.x);
    var light=paper*burns*2.1/(.30+dot(lamp,lamp));
    // Its shade, and the ceiling over it.
    let shade=vec3(0.,room.y-.9,1.7)-start;
    let off=shade-way*max(dot(shade,way)/dot(way,way),0.);
    let bulb=(1.-smoothstep(.13,.16+c.pixel,length(off*vec3(1.,1.4,1.))))*step(shade.z/way.z,far);
    light=mix(light,burns*2.6,bulb);
    // Curtains, drawn back more or less, as `curtains` there.
    let hangs=on.x+aside.x*7.;
    let open=half.x*(.25+.75*fract(own*7.));
    let folds=fold(hangs,own);
    let drawn=f32(!shop && half.x<.8)*clamp((abs(hangs)-open)/c.pixel+.5,0.,1.);
    let cloth=DYES[min(i32(own*3.),2)];
    inside=mix(inside,cloth*(.12+.18*folds),drawn);
    light=mix(light,cloth*burns*.62*(.45+.55*folds),drawn);
    // The bars throw a shadow on what is right behind them, and dirt lies in the
    // corners of the panes.
    let gap=min(min(to.x-post.x,to.y-post.y),edge-.055);
    let pane=roll(vec3(floor(at),floor(c.tone*991.)));
    let film=grains(c.own,.050);
    let dirt=clamp(.10*film.x+.45*exp(-max(gap,0.)/.012)*(.3+film.y),0.,.7)*fine(c,.03);
    inside=mix(inside,vec3(.170,.155,.130),dirt);
    var look=Finish(mix(inside,coat,wood),.010*wood*fine(c,.03),vec3(0.),mix(.05+.25*dirt,.55,wood),0.);
    shines=light*lit*(1.-wood)*(1.-dirt);
    // Panes were blown and rolled, so each has waves of its own and sits askew.
    let wave=grains(c.own*vec3(1.,.45,1.),.095).xy-.5;
    let lean=(.018*wave+.026*(pane.xy-.5))*(1.-wood);
    look.tilt=(vec4(frame*vec3(lean,0.),0.)*u.view).xyz;
    town=1.;
    return look;
}
