// Surfaces on which many pieces lie: walls of bricks or blocks, boards, slates
// and tiles. The mesh has only the surface. Which piece shows at a place, and
// where on it, is worked out here. Then the file of its material shows it like
// any other piece.

// How high a course of bricks is, and one of blocks, as in city/facade.rs (m).
const COURSE:f32=3.12/42.;
const ROW:f32=3.12/10.;
// How pieces lie: one by itself, around an arch, or as a flat one. Otherwise in
// courses.
const ONE:i32=1;
const FAN:i32=2;
const FLAT:i32=3;

// One of them: a place from its middle, half of its size, and what only it is
// called.
fn single(c:Cut,at:vec2<f32>,half:vec2<f32>,name:vec3<f32>)->Cut{
    var o=c;
    let r=roll(name+vec3(0.,0.,16.*floor(c.tone*61.)));
    o.q=vec3(at,0.);
    o.own=vec3(at,0.)+r*vec3(17.3,13.1,11.7);
    o.on=at;
    o.half=half;
    o.edge=min(half.x-abs(at.x),half.y-abs(at.y));
    o.low=half.y+at.y;
    o.tone=r.y;
    return o;
}
// The same place on a face whose longer side runs that way.
fn turned(c:Cut,way:vec2<f32>)->Cut{
    var o=c;
    let x=frame[0]; let y=frame[1];
    frame=mat3x3(way.x*x+way.y*y,way.x*y-way.y*x,frame[2]);
    o.eye=vec3(dot(c.eye.xy,way),way.x*c.eye.y-way.y*c.eye.x,c.eye.z);
    o.on=vec2(dot(c.on,way),way.x*c.on.y-way.y*c.on.x);
    o.half=select(c.half.yx,c.half,abs(way.x)>.5);
    return o;
}
// A row that begins at 0 and ends at `end`, cut about every `long`, not everywhere
// alike, and in every other row between those: the middle and half of the part
// around `x`, and its number.
fn part(x:f32,end:f32,long:f32,row:f32,loose:f32)->vec3<f32>{
    let count=max(round(end/long),1.);
    if count<2. {return vec3(.5*end,.5*end,0.);}
    let step_=end/count;
    let shift=select(0.,.5,fract(.5*row)>.25);
    let t=x/step_+shift;
    let i=floor(t);
    var lo=cutting(i,row,loose); var hi=cutting(i+1.,row,loose);
    var n=i;
    if t<lo {hi=lo; n=i-1.; lo=cutting(n,row,loose);}
    else if t>=hi {lo=hi; n=i+1.; hi=cutting(n+1.,row,loose);}
    lo=select(max((lo-shift)*step_,0.),0.,n<=0.);
    hi=select((hi-shift)*step_,end,n+1.>=count+shift);
    return vec3(.5*(lo+hi),.5*(hi-lo),n);
}
fn cutting(i:f32,row:f32,loose:f32)->f32{
    return i+loose*(roll(vec3(i,row,5.)).x-.5);
}
// The dressed stones at the corners of a house, long and short in turn. Where
// one lies long on this side it lies short on the next.
fn quoin(c:Cut)->Cut{
    let side=sign(c.on.x);
    let high=4.*COURSE;
    let up=(c.on.y+c.half.y)/high;
    let long=select(.31,.47,(fract(.5*floor(up))>.25)==(side>0.));
    let at=vec2(c.on.x-side*(c.half.x-.5*long),(fract(up)-.5)*high);
    return single(c,at,.5*vec2(long,high),vec3(floor(up),side,9.));
}
// Whether the blocks of a wall are of granite.
fn sawn(paint:i32)->bool{return (paint&8)!=0;}
fn cornered(c:Cut)->bool{
    return (c.paint&64)!=0 && quoin(c).edge>=0.;
}
// What a wall looks like from so far that its pieces are finer than a pixel.
fn afar(c:Cut,stone:bool)->Finish{
    let slow=grains(c.place,3.1).x;
    let wall=grains(c.place,1.3);
    var color=select(vec3(.300,.215,.170)*clay(c.tone),vec3(.440,.405,.330),stone);
    color*=(.84+.32*smoothstep(.25,.75,slow))*(.90+.20*wall.x);
    return Finish(color*(1.-.45*soot(c)),0.,vec3(0.),.93,0.);
}
// Bricks of one kiln look alike: red, yellow or brown ones.
fn clay(tone:f32)->vec3<f32>{
    let k=fract(tone*7.3);
    return select(select(vec3(1.10,1.02,.96),vec3(1.30,1.50,1.30),k>.70),vec3(1.32,.90,.76),k<.45);
}
// A wall that was hit parts along cracks. Which side of one a place is on (-.5 to
// .5), 0 on it.
fn hit(c:Cut)->f32{return f32((c.paint>>4)&3);}
fn parted(p:vec2<f32>,tone:f32)->f32{
    let q=vec3(p,tone*43.);
    // The finer it looks, the more often it turns.
    return .66*grains(q,1.5).x+.22*grains(q+9.,.31).x+.09*grains(q+5.,.082).x+.03*grains(q+3.,.021).x-.5;
}
// How open the joint around a piece is: a crack runs where the next one lies on
// its other side, so it steps from joint to joint.
fn gaping(wall:Cut,one:Cut)->f32{
    let at=one.q.xy; let middle=wall.on-at;
    let gap=one.half-abs(at);
    let above=gap.y<gap.x;
    let here=select(middle,vec2(wall.on.x,middle.y),above);
    let next=here+select(vec2(sign(at.x)*(one.half.x+.08),0.),vec2(0.,sign(at.y)*2.*one.half.y),above);
    if parted(here,wall.tone)*parted(next,wall.tone)>0. {return 0.;}
    let wide=(.002+.005*hit(wall))*(.4+1.2*grains(vec3(wall.on,3.),.12).x);
    return covers(wall,min(gap.x,gap.y),wide);
}
fn masonry(surface:Cut)->Finish{
    var c=surface;
    var stone=(c.paint&12)!=0;
    let bond=c.paint&3;
    if bond==ONE {
        c.paint=0;
        var own=brick(c,5);
        own.color*=clay(c.tone);
        return own;
    }
    let share=1.-smoothstep(.40,.95,c.pixel/select(COURSE,ROW,stone));
    if share<=0. {return afar(c,stone);}
    var one:Cut;
    var fired=0;
    if bond>=FAN {
        // Their joints all point to where `on` begins. `half` is how far from
        // there they begin and end, and `q.z` how far the last one leans.
        let lean=surface.q.z;
        let p=c.on;
        let turn=select(p.x/max(p.y,.01),atan2(p.x,p.y),bond==FAN);
        let r=select(p.y,length(p),bond==FAN);
        let count=2.*floor(lean*c.half.x/select(COURSE,.30,stone))+1.;
        let gap=2.*lean/count;
        let i=clamp(floor((turn+lean)/gap),0.,count-1.);
        let middle=(i+.5)*gap-lean;
        c=turned(c,normalize(vec2(select(middle,tan(middle),bond==FAN),1.)));
        var near=surface.half.x; var out=surface.half.y;
        if !stone && out-near>.26 {
            // A brick and a part of one, in turn.
            let cut=select(near+.215,out-.215,fract(.5*i)>.25);
            if r<cut {out=cut;} else {near=cut;}
        }
        let at=vec2(r-.5*(near+out),(middle-turn)*r);
        one=single(c,at,.5*vec2(out-near,gap*r),vec3(i,floor(near*31.),7.));
    } else if cornered(c) {
        one=quoin(c);
        stone=true;
    } else {
        if select(c.rise.x,c.rise.y,c.face==0)>.5 {c=turned(c,vec2(0.,-1.));}
        let place=c.on+c.half;
        let size=2.*c.half;
        // What is only a few rows high has whole ones.
        var high=select(COURSE,ROW,stone);
        if size.y<1. {high=size.y/max(round(size.y/high),1.);}
        let row=floor(place.y/high);
        let y=place.y-(row+.5)*high;
        if stone {
            let x=part(place.x,size.x,.66,row,.36);
            one=single(c,vec2(place.x-x.x,y),vec2(x.y,.5*high),vec3(x.z,row,2.));
        } else {
            // Flemish bond: a long side and a short one in turn, and each short
            // one over the middle of a long one.
            let step=size.x/max(round(size.x/.3375),1.);
            let odd=fract(.5*row)>.25;
            let t=place.x/step-select(0.,.5,odd);
            var ends=select(vec2(2./3.,1.),vec2(0.,2./3.),fract(t)<2./3.)+floor(t)+select(0.,.5,odd);
            // At a corner a short one lies first, and then a narrow strip.
            if odd && place.x<.5*step {ends=select(vec2(1./3.,.5),vec2(0.,1./3.),place.x<step/3.);}
            ends=clamp(ends*step,vec2(0.),vec2(size.x));
            let half=vec2(.5*(ends.y-ends.x),.5*high);
            one=single(c,vec2(place.x-.5*(ends.x+ends.y),y),half,vec3(floor(ends.x*50.),row,1.));
            // Some houses have their short ones from close to the fire.
            let often=select(.04,.70,half.x<.08 && fract(c.tone*13.7)>.55);
            fired=i32(roll(vec3(floor(ends.x*50.),row,4.)).x<often);
        }
    }
    one.paint=select(fired+select(2,4,c.high<.45),i32(!sawn(c.paint)),stone);
    var open=0.; var gone=0.; var loose=0.;
    let lot=roll(vec3(floor(one.tone*4093.),5.,floor(surface.tone*61.)));
    // Where a wall was torn off, those along the edge are as loose as at a crack.
    one.fresh=0.;
    if hit(c)+c.fresh>0. && bond<FAN {
        if hit(c)>0. {
            open=gaping(c,one);
            // Pieces beside a crack have split, or fallen out.
            loose=hit(c)*(1.-smoothstep(.01,.10,abs(parted(c.on-one.q.xy,c.tone))));
        }
        loose=max(loose,.9*c.fresh);
        // Blocks are too heavy for that, and only break.
        gone=step(lot.x,.09*loose)*f32(!stone);
        one.fresh=max(one.fresh,step(lot.y,.30*loose)*smoothstep(.42,.50,grains(one.own,.07).x));
    }
    var look:Finish;
    if stone {
        look=ashlar(one,select(3,1,sawn(c.paint)));
    } else {
        look=brick(one,5);
        look.color*=mix(clay(surface.tone),vec3(1.),ditch.fill);
    }
    if loose+open>0. {
        look.tilt+=(frame*vec3(.09*loose*(lot.yz-.5),0.));
        // What lies behind it: old lime in the shade of the piece above.
        let behind=vec3(.310,.260,.205)*(.5+grains(one.own,.02).x)*(.25+.60*smoothstep(.0,.05,one.half.y-one.q.y));
        look.color=mix(mix(look.color,behind,gone),vec3(.014,.012,.010),.94*open);
        look.relief-=.030*max(gone,open)*fine(c,.03);
    }
    if share<1. {look.color=mix(afar(surface,(surface.paint&12)!=0).color,look.color,share);}
    return look;
}
// Thin strips of split wood, nailed to the posts of a frame to hold render.
fn lathing(c:Cut)->Finish{
    let high=.036;
    let place=c.on+c.half;
    let row=floor(place.y/high);
    let x=part(place.x,2.*c.half.x,1.2,row,.3);
    let at=vec2(place.x-x.x,place.y-(row+.5)*high);
    var one=single(c,at,vec2(x.y,.0135),vec3(x.z,row,8.));
    one.paint=0;
    let lime=vec3(.430,.395,.325)*(.35+.5*grains(one.own,.012).x);
    let lath=covers(c,abs(at.y),.0135)*step(.10+.10*hit(c),roll(vec3(x.z,row,2.)).x);
    var look=lumber(one,8);
    look.color=mix(lime*.45,look.color*.8,lath);
    look.relief=mix(-.008,look.relief,lath)*fine(c,.02);
    return look;
}
// A floor or a panel of boards.
fn boards(c:Cut)->Finish{
    let size=2.*c.half;
    let place=c.on+c.half;
    let wide=size.y/max(round(size.y/.142),1.);
    let row=floor(place.y/wide);
    let x=part(place.x,size.x,2.7,row,.3);
    var one=single(c,vec2(place.x-x.x,place.y-(row+.5)*wide),vec2(x.y,.5*wide),vec3(x.z,row,3.));
    one.q.z=.011;
    return lumber(one,8);
}
// Slates or tiles, each row over the upper part of the one below.
fn roof(c:Cut)->Finish{
    let tiles=c.paint==1;
    let size=select(vec2(.255,.200),vec2(.170,.115),tiles);
    let place=c.on+c.half;
    let up=place.y/size.y;
    let row=floor(up);
    let along=place.x/size.x+.5*row+.12*(roll(vec3(row,1.,1.)).x-.5);
    let share=1.-smoothstep(.40,.95,c.pixel/size.y);
    let wide=grains(c.place,1.7).x;
    var mean=select(vec3(.118,.128,.138),vec3(.300,.170,.108),tiles)*(.75+.5*wide);
    if share<=0. {return Finish(mean,0.,vec3(0.),.75,0.);}
    let name=vec3(floor(along),row,6.);
    let r=roll(name+3.);
    // No two hang alike.
    let slip=.012*(r.x-.5);
    let at=vec2((fract(along)-.5)*size.x,(fract(up)-.5)*size.y);
    var one=single(c,at,.5*size,name);
    one.paint=0;
    one.low=max(at.y+.5*size.y-slip,0.);
    one.edge=min(.5*size.x-abs(at.x),one.low);
    var look=roofing(one,select(13,14,tiles));
    // Its lower edge stands on the next row, which is in its shade there.
    let thick=select(.007,.013,tiles);
    look.relief=look.relief+thick*(1.-fract(up))*fine(c,.05);
    let shade=1.-smoothstep(.0,.012+.5*c.pixel,.5*size.y-at.y);
    look.color*=1.-.62*shade;
    look.tilt+=.05*(r-.5);
    look.color=mix(mean,look.color,share);
    // What tilts within a pixel spreads the sun's glare.
    look.rough=mix(.80,look.rough,share);
    look.tilt*=share;
    return look;
}
