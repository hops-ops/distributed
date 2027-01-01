// All that is built of pieces. Each fragment tells what it shows of its piece
// (`Cut`), and the file of its material how that looks (`Finish`). Then rain,
// moss and snow lie on all of them alike. A pattern belongs to the piece, so it
// stays on it when it falls.
struct Cut {
    // Where on the piece, from its middle: along its longest, its second and
    // its thinnest side (m).
    q:vec3<f32>,
    // The same, but no two pieces have the same place: for noise.
    own:vec3<f32>,
    // The place on this face, along its longer side and across that (m), and
    // half of what it measures.
    on:vec2<f32>,
    half:vec2<f32>,
    // Along which of its edges nothing was laid: along both, 1 at the lower end and
    // 2 at the upper one.
    bare:vec2<f32>,
    // Which side of the piece the face is across: 0 is a short end, 1 a narrow
    // side, 2 a wide one, and 3 is a break.
    face:i32,
    // To the closest edge of the face, where the next piece may begin (m).
    edge:f32,
    // A random number of the piece.
    tone:f32,
    paint:i32,
    // How fresh it broke.
    fresh:f32,
    // How much the face looked up when it was built, and its height over the
    // ground (m).
    up:f32,
    high:f32,
    // 1 where it is out of the weather.
    inside:f32,
    // To the eye, and how large a pixel is there (m).
    away:f32,
    pixel:f32,
    // Which way the eye is: along both sides of the face, and out of it.
    eye:vec3<f32>,
    // Its place in the room, only for what the weather brings.
    place:vec3<f32>,
    // Its height in the building, for what was laid down level (m).
    level:f32,
    // Which side of the piece stood upright (1), and how far this is below its
    // top on an upright face (m).
    rise:vec3<f32>,
    below:f32,
    // And over the lower edge of this face, if it has one (m).
    low:f32,
};
struct Finish {
    color:vec3<f32>,
    // How far it stands out (m), and how a facet leans.
    relief:f32,
    tilt:vec3<f32>,
    rough:f32,
    metal:f32,
};
var<private> face:vec3<f32>;
// The two sides of a face and the way out of it, as the eye sees them.
var<private> frame:mat3x3<f32>;
var<private> rough:f32;
var<private> metal:f32;
// What a metal gives back of the light (0 to 1).
var<private> tint:vec3<f32>;
// Which of its lines a brush left there (-1 to 1).
var<private> brush:f32=0.;
// Which way the face climbed when it was built, along both of its sides.
var<private> ascent:vec2<f32>=vec2(0.);
// How deep it lies between what stands out around it, out of the light of the
// sky (0 to 1).
var<private> hollow:f32=0.;
// Light that comes out of it, and whether it stands in a street and mirrors that.
var<private> shines:vec3<f32>;
var<private> town:f32=0.;
// How much of the light on its other side comes through cloth.
var<private> sheer:f32=0.;
// How much of a break of something hard it is (0 to 1).
var<private> broke:f32=0.;
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{return p;}
// 1 within `wide` of the edge of a face, and less where that is finer than a
// pixel.
fn joint(c:Cut,wide:f32)->f32{
    return line(c,wide,c.edge);
}
fn line(c:Cut,wide:f32,far:f32)->f32{
    return (1.-smoothstep(wide-.5*c.pixel,wide+.5*c.pixel+.0008,far))*min(1.,2.5*wide/c.pixel);
}
// How visible something of that size still is.
fn fine(c:Cut,size:f32)->f32{return 1.-smoothstep(.3,.9,c.pixel/size);}
// Noise that fades to its mean before it is finer than a pixel.
fn detail(c:Cut,q:vec3<f32>,size:f32)->vec3<f32>{
    let share=fine(c,size);
    if share<=0. {return vec3(.5);}
    return mix(vec3(.5),grains(q,size),share);
}
// Small holes, a few large and most of them tiny: how deep it is there (m).
// `size` is how far apart they are.
fn pocks(c:Cut,q:vec3<f32>,size:f32,often:f32)->f32{
    let share=fine(c,.3*size);
    if share<=0. {return 0.;}
    let hole=strewn(q,size);
    let wide=size*(.04+.24*hole.y*hole.y*hole.y);
    return .6*wide*(1.-smoothstep(.3,1.,hole.x/wide))*step(hole.z,often)*share;
}
// How much of a pixel lies less than `wide` from a line that is `far` away.
fn covers(c:Cut,far:f32,wide:f32)->f32{
    let h=.5*c.pixel;
    return clamp((min(far+h,wide)-max(far-h,-wide))/c.pixel,0.,1.);
}
// To the edge of a face whose corners have worn round, from a place on it.
fn rim(half:vec2<f32>,on:vec2<f32>,worn:f32)->f32{
    let far=abs(half-abs(on));
    let turn=max(vec2(worn)-far,vec2(0.));
    return select(min(far.x,far.y),worn-length(turn),min(turn.x,turn.y)>0.);
}
// To the closest edge along which nothing was laid (1) or something was (0), or far away.
fn nearest(c:Cut,bare:f32)->f32{
    let far=vec4(c.half+c.on,c.half-c.on)+9.*abs(bare-vec4(c.bare%2.,floor(.5*c.bare)));
    return min(min(far.x,far.y),min(far.z,far.w));
}
fn free(c:Cut)->f32{return nearest(c,1.);}
// The mortar between two pieces. It lies behind their faces, so one sees it
// from aside less than from in front, and their edges cast a shadow on it.
struct Bed {
    // How much of the pixel it fills.
    fill:f32,
    // From there to the worn edge of the piece (m).
    edge:f32,
    // How far it stands out, less than 0 (m).
    relief:f32,
};
struct Ditch {on:vec2<f32>,half:vec2<f32>,deep:f32,wide:f32,worn:f32,fill:f32,pixel:f32};
var<private> ditch:Ditch;
fn mortar(c:Cut,wide:f32,deep:f32,worn:f32)->Bed{
    // Where nothing was laid against it the face might as well go on for a metre.
    let low=c.bare%2.;
    let high=floor(.5*c.bare);
    let half=c.half+.5*(low+high);
    let place=c.on+.5*(low-high);
    let here=rim(half,place,worn);
    let near=1.-smoothstep(.5,1.6,c.pixel/wide);
    let on=place-c.eye.xy/max(c.eye.z,.3)*deep*near;
    let there=rim(half,on,worn);
    let fill=covers(c,here,wide)*mix(1.,covers(c,there,wide),near);
    let edge=min(here-wide,rim(c.half,c.on,worn));
    let round=1.-smoothstep(0.,worn,edge);
    ditch=Ditch(on,half,deep,wide,worn,fill,c.pixel);
    let down=1.-smoothstep(-1.5,1.5,(here-wide)/c.pixel);
    return Bed(fill,edge,-deep*down*fine(c,3.*wide)-.35*worn*round*round*fine(c,worn));
}
// How much of the sun gets past the edges of its pieces into a joint.
fn into_joint()->f32{
    if ditch.fill<=0. {return 1.;}
    let l=(u.view*vec4(sun_ray(),0.)).xyz*frame;
    let at=ditch.on+l.xy/max(l.z,.08)*ditch.deep;
    let edge=rim(ditch.half,at,ditch.worn)-ditch.wide;
    let soft=.0012+.5*ditch.pixel;
    return 1.-ditch.fill*smoothstep(-soft,soft,edge);
}

// City walls carry the face data in the tangent (facade_mesh). Undo the
// model-view direction transform. Works::bent uses the local height as level.
fn piece_surface(surface:VertexOut)->VertexOut {
    var s=surface;
    if FACADE {
        let data=shadow_payload(s);
        s.color=vec4(data.w,s.local_position.y,data.xy);
    }
    return s;
}

fn shade(surface:VertexOut,base:vec4<f32>)->vec4<f32>{
    let s=piece_surface(surface);
    // From afar the sides of a rough piece are flat, and marked below 0
    // (`Skin::slab`).
    let mark=i32(round(s.uv1.y));
    let plain=mark<0;
    let code=select(mark,-1-mark,plain);
    let dressed=code>=8192;
    let away=length(s.view_position);
    let pixel=max(length(fwidth(s.view_position))*.7,1.e-5);
    let close=1.-smoothstep(12.,34.,away);
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    let v=s.view_position;
    let side=code/8192-1;
    let q=vec3(s.uv,s.uv1.x);
    let on=select(select(q.xy,q.xz,side==1),q.yz,side==0);
    // How the place on the face changes with the place in the view.
    let dx=dpdx(v); let dy=dpdy(v);
    var out=normalize(s.normal);
    if !dressed && code%32<2 {
        // A rough stone was split, so it has flat sides. Where it broke, they
        // would show the cells that it is made of.
        let flat_=normalize(cross(dx,dy));
        out=normalize(mix(flat_*sign(dot(flat_,out)),out,.15+.85*smoothstep(0.,.3,s.color.a)));
    } else if s.color.a>.4 && code%32<10 {
        // And splinters are flat, as is what comes off a stone.
        let flat_=normalize(cross(dx,dy));
        out=normalize(mix(out,flat_*sign(dot(flat_,out)),.75*smoothstep(.4,.7,s.color.a)));
    }
    let r=cross(dy,out); let t=cross(out,dx);
    let turn=select(-1.,1.,dot(dx,r)>0.);
    let ox=dpdx(on); let oy=dpdy(on);
    let level=select(s.uv.y,s.color.g,dressed);
    let miss=abs(dpdx(q)-dpdx(level))+abs(dpdy(q)-dpdy(level));
    let rise=select(vec3(0.),vec3(1.),miss==vec3(min(miss.x,min(miss.y,miss.z))));
    let tall=select(select(rise.xy,rise.xz,side==1),rise.yz,side==0);
    frame=mat3x3(normalize(turn*(r*ox.x+t*oy.x)+vec3(1.e-12)),normalize(turn*(r*ox.y+t*oy.y)+vec3(0.,1.e-12,0.)),out);
    let climbs=uphill(on,s.color.g);
    ascent=climbs;
    // Not in the material without holes: `ruin::solid`.
    if ALPHA_MASK && dither<opened(s) {discard;}

    let tone=s.color.r; let up=max(s.color.b,0.);
    let inside=1.-smoothstep(-.6,0.,s.color.b);
    var built=vec3(s.uv.x,s.uv.y,s.uv1.x);
    if dressed {built+=vec3(tone*17.3,fract(tone*7.3)*13.,fract(tone*3.7)*11.);}
    let grit=stone_grit(built,away).x;
    // A break is only as fresh as the noise lets it be near its rim.
    var fresh=0.;
    if s.color.a>.12 {
        let ragged=s.color.a+.35*(stone_noise(built,900.)-.5);
        fresh=smoothstep(.30,.62,ragged);
        // What is hard chips there.
        if !dressed || (code%32<8 && code%32!=2) {
            let chips=ragged+.18*(stone_noise(built.zxy,2600.)-.5);
            fresh=mix(fresh,smoothstep(.43,.49,chips),1.-smoothstep(.004,.016,pixel));
            broke=fresh;
        }
    }
    hollow=.7*max(-s.color.a,0.);
    let high=max(select(s.uv.y,s.color.g,dressed)-climate.ground.w,0.);
    var look:Finish;
    // How well moss takes hold.
    var bed=1.;
    // On a rough piece a corner carries how near an edge it is, or where it is
    // on a flat side and half of that. The stones on those have round corners.
    let bare=select(vec2(0.),floor(s.uv2/128.),dressed);
    let size=s.uv2-128.*bare;
    let gap=select(size,-s.color.ga,plain)-abs(select(on,s.uv2,plain));
    var edge=min(gap.x,gap.y);
    if plain {
        let bend=.95*min(-s.color.g,-s.color.a);
        if edge<bend {edge=bend-length(max(bend-gap,vec2(0.)));}
        edge=min(edge,.07);
    } else if !dressed {
        edge=.07-.14*s.color.g;
    }
    let steep=length(climbs);
    let over=select((dot(on,climbs)+dot(size,abs(climbs)))/max(steep,.1),50.,steep<.1);
    let cut=Cut(q,built,on,size,bare,side,edge,tone,(code%8192)/32,fresh,up,high,inside,away,pixel,-v/away*frame,select(built,s.position,dressed),level,rise,dot(tall,size-on),over);
    if dressed {
        let material=code%32;
        look=finish(cut,material);
        // No cushions grow on boards and on bricks out of a factory, and roofs have moss of
        // their own.
        bed=select(select(.35,0.,material>=8),1.,material==0||material==1||material==3||material==5||material==6||material==26);
        if material==5 && cut.paint>15 {bed=0.;}
    } else {
        look=rubble(cut,code%32);
        if plain {
            // Its joints, of which no two are as deep but where three stones meet,
            // and the shade on its bumps.
            let joint=min(1.,.024/pixel)*(1.-smoothstep(0.,1.4*max(pixel,.024),cut.edge));
            look.color=.97*mix(look.color,vec3(.150,.146,.135),mix(.25+.65*fract(tone*7.7),.95,smoothstep(0.,.02,-cut.edge))*joint);
            hollow*=.5;
        }
        bed=select(1.,.8,code%32==3);
    }
    var color=look.color;
    var relief=look.relief;
    rough=look.rough;
    metal=look.metal;
    let smoke=max(-s.color.b-1.,0.)*step(-2.5,s.color.b)*(1.-fresh);
    if smoke>0. {
        let black=smoothstep(.10,.80,smoke+.30*(stone_noise(built,7.)-.5)+.25*(stone_noise(built,45.)-.5));
        color=mix(color,vec3(.017,.015,.013)*(.6+.8*grit),.92*black);
        rough=mix(rough,.97,black);
        metal*=1.-black;
    }
    tint=look.color;
    // What fell is dusty, and has earth on it, most where it lies on the ground
    // and below.
    let fell=smoothstep(.04,.25,abs(s.position.y-level));
    if fell>0. {
        let low=1.-smoothstep(.05,.45,s.position.y-climate.ground.w);
        let under=.5-.5*(vec4(out,0.)*u.view).y;
        let spot=stone_noise(built,45.)-.5+.4*grit;
        // Less of it stays on wood and iron, and hardly any on cloth.
        let kind=code%32;
        let smooth_=dressed && (kind==2||kind==8||kind==9||(kind>=16&&kind<26));
        let cloth=dressed && kind==11 && code%8192>=32;
        let hold=select(select(.55,.25,smooth_),.08,cloth);
        let dust=hold*fell*smoothstep(-.3,.3,spot);
        let earth=.80*fell*smoothstep(.77,1.1,max(low,under)+.6*spot)*(1.-indoors(s.position));
        color=mix(color,vec3(.400,.360,.300),dust);
        color=mix(color,vec3(.150,.110,.075)*(.6+.8*grit),earth);
        rough=mix(rough,.95,max(dust,earth));
        metal*=1.-max(dust,earth);
    }
    // Moss keeps to the damp foot of the wall and to ledges.
    let outward=transpose(mat3x3(u.view[0].xyz,u.view[1].xyz,u.view[2].xyz))*normalize(s.normal);
    // No snow gets into a room of the city.
    // The lower edge of a slate looks down, but is out in the open above the next.
    let open=vec3(outward.x,select(outward.y,abs(outward.y),side<2),outward.z);
    let settled=deposition(s.position+.12*open)*step(-2.5,s.color.b);
    let room=(1.-fresh)*(1.-inside)*bed;
    if room>0. {
        let damp=stone_noise(select(built,s.position,dressed),60.);
        let foot=exp(-1.5*high)*step(.9,bed);
        let corner=select(max(s.color.g,0.),0.,dressed);
        let moss=smoothstep(.56,.74,.64*damp+.24*foot+.13*up+.16*grit+.10*corner)*room;
        if moss>0. {
            color=mix(color,mix(vec3(.060,.085,.022),vec3(.165,.215,.062),stone_noise(built,1500.)),.82*moss);
            relief+=.012*moss*close;
            rough=mix(rough,.95,moss);
            metal*=1.-moss;
        }
    }
    let rain=rained(cut,outward.y,settled.y);
    let drinks=rain.x*(1.-metal)*smoothstep(.25,.70,rough);
    color=max(mix(vec3(dot(color,vec3(.2126,.7152,.0722))),color,1.+.35*drinks),vec3(0.))*(1.-.52*drinks);
    rough=mix(mix(rough,.36,.8*rain.x),.07,rain.y);
    relief*=1.-.85*rain.y;
    let snow=snowed(cut,settled.x,outward.y+.12*grit,dressed,dressed && bed==1.);
    if snow>0. {
        // It fills the joints, and lies smooth.
        relief=mix(relief,.002*grit,snow);
        look.tilt*=1.-snow;
        hollow*=1.-snow;
        ditch.fill*=1.-snow;
    }
    let drops=dripped(s.position.xz,pixel);
    // Over an edge it is round.
    let heap=mix(out,(u.view*vec4(0.,1.,0.,0.)).xyz,.85*snow*(1.-smoothstep(-.2,.3,outward.y)));
    let n=normalize(heap+(u.view*vec4(mix(look.tilt,vec3(drops.x,0.,drops.y),rain.y),0.)).xyz);
    let lean=turn*(dpdxFine(relief)*r+dpdyFine(relief)*t)/max(abs(dot(dx,r)),1.e-12);
    face=normalize(n-lean*min(1.,1.6/max(length(lean),1.e-6)));
    rough=mix(rough,.80,snow);
    metal*=1.-snow;
    color=mix(color,SNOW,.94*snow);
    let burnt=burn(s.position,built);
    color=scorched(color,burnt.x);
    rough=mix(rough,.92,burnt.x);
    metal*=1.-burnt.x;
    glows=burnt.y;
    if outward.y>.35 && away<34. {
        color*=1.-ground_contact(s.position)*smoothstep(.35,.85,outward.y);
    }
    return vec4(color,hides(q.xy,s.color.a,pixel));
}
var<private> glows:f32;
fn transform_surface(surface:VertexOut,input:LitSurface)->LitSurface{
    let s=piece_surface(surface);
    var result=input;
    result.metalness=metal;
    result.normal=face*select(-1.,1.,dot(s.normal,input.normal)>=0.);
    // The moon is brighter here than a real one, and would glare on a floor.
    result.roughness=max(rough,.55*(1.-climate.sun.w));
    // All light but that of the sun and of lamps close by.
    let up=dot(result.normal,(u.view*vec4(0.,1.,0.,0.)).xyz)*.5+.5;
    var light=outdoors(up);
    if broke>0. {
        // From one facet to the next it goes back and forth, until all have one hue.
        let about=outdoors(.5);
        let grey=vec3(.2126,.7152,.0722);
        let mixed=mix(light,about*dot(light,grey)/max(dot(about,grey),1.e-5),.75*broke);
        result.emissive+=fragment_diffuse.rgb*(1.-metal)*.31830989*(mixed-light);
        light=mixed;
    }
    let sky=fragment_diffuse.rgb*(1.-metal)*.31830989*light;
    roofed=smoothstep(.6,1.,-s.color.b);
    result=without_sky(s,result,.6);
    // Little of the day gets into a room, and the eye is used to the street as
    // long as one stands there.
    let left=roofed*(1.-indoors(s.position));
    result.emissive-=.45*left*sky;
    // A lamp under each ceiling, where somebody is home.
    if abs(s.color.b+3.)<.5 {
        // Each corner of a floor has a light of its own.
        let own=grains(vec3(s.position.xz,floor(s.color.g/3.12)*7.),3.4);
        let burns=mix(vec3(1.05,.70,.40),vec3(.98,.88,.72),smoothstep(.3,.7,own.y))*(.35+1.5*smoothstep(.25,.75,own.x));
        result.emissive+=left*evening()*fragment_diffuse.rgb*(1.-metal)*burns*(.42+.45*exp(-abs(fract(s.color.g/3.12)*3.12-2.1)));
    }
    dazzle*=into_joint();
    // Less of it gets into a joint that is deep for its width.
    let pit=ditch.fill*ditch.deep/max(ditch.deep+4.*ditch.wide,1.e-5);
    result.emissive-=.85*max(hollow,pit)*(sky+result.emissive-input.emissive);
    if metal>.4 {
        // It mirrors the room or the street here, and not once more what is behind the eye.
        material_reflection_owned=true;
        // The rougher it is, the more a brush draws out what it mirrors.
        let smear=1.1*rough*rough*(u.view*vec4(0.,1.,0.,0.)).xyz;
        // And the more of it is only the light that comes from everywhere.
        let blurred=.6*smoothstep(.10,.32,rough);
        let n=(vec4(result.normal,0.)*u.view).xyz;
        let about=mix(outdoors(up),room_light(s.position,n),indoors(s.position));
        for(var k=-3;k<4;k++) {result.emissive+=.143*metal*(1.-blurred)*mirrored(s,normalize(result.normal+(f32(k)+brush)*smear));}
        // Where dust lies on it that much less of it is metal.
        result.emissive+=metal*blurred*tint*.31830989*about;
        if town>0. {
            let ray=reflect((vec4(s.view_position,0.)*u.view).xyz,n);
            result.emissive+=(1.-roofed)*metal*tint*gleam(s.position,normalize(ray),.3);
        }
        return result;
    }
    let gloss=1.-smoothstep(.30,.55,rough);
    if gloss>0. {result.emissive+=gloss*mirrored(s,result.normal);}
    if sheer>0. {result.emissive+=sheer*through_cloth(s.position,(vec4(result.normal,0.)*u.view).xyz);}
    result.emissive+=shines+glows*mix(vec3(1.7,.20,.02),vec3(5.,2.6,.9),glows);
    return result;
}
// What cloth that looks along `n` shows of the light behind it. At a window that is the
// day, with the shadows of its bars, and from the street a lamp in the room.
fn through_cloth(p:vec3<f32>,n:vec3<f32>)->vec3<f32>{
    let at=p-.03*n;
    let sky=mix(outdoors(.5),room_light(at,-n),indoors(at-.12*n));
    let sun=climate.solar.rgb*climate.solar.w*max(-dot(n,climate.sun.xyz),0.);
    return fragment_diffuse.rgb*(.31830989*sky+sunlit(at,-n)*sun);
}
// What a polished face shows of the sky, or of a room and its bright windows.
fn mirrored(s:VertexOut,normal:vec3<f32>)->vec3<f32>{
    let eye=normalize((vec4(s.view_position,0.)*u.view).xyz);
    let n=normalize((vec4(normal,0.)*u.view).xyz);
    let ray=reflect(eye,n);
    let facing=clamp(-dot(eye,n),0.,1.);
    if town>0. && metal<=.4 {return sheen(facing,2.4)*across(ray,0.);}
    let least=mix(vec3(.04),tint,step(.4,metal));
    // What is not polished never becomes a mirror, however flat one looks at it.
    let dull=rough*step(metal,.4);
    let much=least+(1.-least)*(1.-dull)*(1.-dull)*pow(1.-facing,5.);
    var around=overhead(ray);
    if town>0. {around=across(ray,1.);}
    let inside=indoors(s.position);
    // From the street one sees no sky in the floor of a room.
    if inside<=0. {return much*around*(1.-.8*roofed);}
    // White walls, and a ceiling that is bright over a lamp.
    let far=ends(s.position,ray);
    let long=min(far.x,min(far.y,far.z));
    let walls=vec3(.26,.24,.21)*room_light(s.position+.97*long*ray,-sign(ray)*step(far,vec3(long)));
    return much*mix(around,hall(s.position,ray,walls,dull),inside);
}
// How wet rain makes a face that looks this far up, and how much water stands on
// it. It runs down a wall in streaks, and splashes up at its foot.
fn rained(c:Cut,up:f32,wet:f32)->vec2<f32>{
    if wet<=0. {return vec2(0.);}
    let bend=grains(c.place,.7);
    let runs=grains(vec3(c.place.x+c.place.z,.07*c.place.y,c.place.x-c.place.z)+.05*bend,.19).x;
    let wall=.30+.70*smoothstep(.36,.66,.5*runs+.5*bend.y+.35*exp(-2.5*c.high));
    let level=smoothstep(.55,.90,up);
    return wet*vec2(mix(wall*smoothstep(-.7,-.1,up),1.,level),smoothstep(.985,.998,up)*smoothstep(.46,.58,bend.x));
}
// How much of a face snow hides that looks so far up. It melts in patches.
fn snowed(c:Cut,deep:f32,up:f32,dressed:bool,stone:bool)->f32{
    if deep<=0. {return 0.;}
    // It hangs over the lower edges of the boards, tiles and slates of a roof.
    let steep=length(ascent);
    let below=(dot(c.half,abs(ascent))-dot(c.on,ascent))/max(steep,.1);
    let lip=(1.-smoothstep(.030,.045,below))*f32(dressed && c.face<2)*smoothstep(-.85,-.80,up)*(1.-smoothstep(-.12,-.02,up));
    var lies=max(smoothstep(.35,.80,up),lip);
    if lies<=0. {return 0.;}
    if stone {
        // It slid off in places where a stone slopes, and along the lower edge. What
        // is level and wide lies under a blanket (blanket.wgsl).
        let keeps=.55*stone_noise(c.place,110.)+.30*stone_noise(c.place,420.)+.15*stone_noise(c.place,1600.);
        lies*=smoothstep(-.03,.03,keeps-mix(.52,.42,smoothstep(.75,.95,up)));
        lies*=max(smoothstep(-.004,.004,below-.22*(.60-keeps)),f32(steep<.1));
    }
    if deep>.9 {return lies;}
    let bare=.65*stone_noise(c.place,36.)+.35*stone_noise(c.place,150.);
    return lies*smoothstep(-.09,.09,1.2*deep-.1-bare);
}
// Where water runs down a wall, soot sticks: few streaks, none like the next.
// Each begins somewhere in its storey, under a ledge or a leak, and thins out
// further down.
fn soot(c:Cut)->f32{
    if c.inside>.99 {return 0.;}
    let bend=grains(c.place,.55);
    let along=(c.place.x+c.place.z+.11*(bend.x-.5))/2.1;
    let up=c.high/3.1;
    let r=roll(vec3(floor(along),floor(up),7.));
    let more=roll(vec3(floor(along),floor(up),11.));
    let down=1.-fract(up)-.45*r.y;
    let wide=mix(.05,.36,r.z*r.z)*(.45+1.1*bend.y)*(.5+.5*min(down*3.,1.));
    let far=abs(fract(along)-.2-.6*r.x)*2.1;
    let run=step(.45,more.x)*smoothstep(0.,.14,down)*(1.-smoothstep(.25+.3*more.y,.98-.45*r.y,down))*(1.-smoothstep(.1,1.,far/wide+.5*(detail(c,c.place*vec3(1.,.25,1.),.05).x-.5)));
    // And narrow runs side by side, frayed by the grain of the stone, that end
    // where the water did.
    let thin=grains(vec3(c.place.x+c.place.z,.05*c.place.y,c.place.x-c.place.z)+.07*(bend-.5),.11);
    let rag=detail(c,c.place*vec3(1.,.45,1.),.030).x+.6*detail(c,c.place,.009).y;
    let wet=smoothstep(.44,.70,grains(c.place*vec3(1.,.55,1.),1.3).x);
    let runs=smoothstep(.44,.80,thin.x+.25*(bend.z-.5)+.30*(rag-.8))*wet;
    let stain=smoothstep(.55,.85,grains(c.place*vec3(1.,.8,1.),2.7).x);
    return max(max(.48*run,.55*runs),.50*stain)*(1.-c.inside);
}
// How dark algae made a high wall: long ragged curtains, side by side, that hang
// from its top and thin out toward the ground.
fn curtain(c:Cut)->f32{
    let high=smoothstep(1.6,6.2,c.high);
    if high<=0. || c.inside>.99 {return 0.;}
    let bend=grains(c.place,.8);
    let along=vec3(c.place.x+c.place.z,.05*c.place.y,c.place.x-c.place.z)+.10*(bend-.5);
    let wide=grains(along,.55).x;
    let narrow=grains(along.yzx,.13).x;
    let rag=grains(c.place*vec3(1.,.22,1.),.045).x;
    return high*smoothstep(.66,.98,.46*wide+.46*narrow+.16*rag+.38*high)*(1.-c.inside);
}
// Crusts of lichen: discs that each grew around the place where it began, and
// where many met, ragged patches. The last number is how much they cover.
fn lichen(c:Cut,q:vec3<f32>,much:f32)->vec4<f32>{
    if much<=0. || c.inside>.99 {return vec4(0.);}
    let field=grains(q,.047);
    let torn=detail(c,q,.011);
    let dust=detail(c,q.yzx,.0032);
    let ragged=.34*(torn.x-.5)+.20*(dust.x-.5);
    let spot=strewn(q,.052);
    let size=.08+.40*spot.y*spot.y;
    let soft=.03+.5*c.pixel/.052;
    let disc=step(spot.w,much)*(1.-smoothstep(size-soft,size+soft,spot.x/.052+.45*ragged));
    let grown=smoothstep(-.03,.05,field.x+ragged-1.05+.75*much);
    var color=mix(vec3(.330,.340,.290),vec3(.560,.560,.510),.5*field.y+.5*torn.z);
    color=mix(color,vec3(.360,.325,.120),step(.82,spot.z)*disc);
    // Stone shows through between its crumbs.
    let there=max(disc*.80,.70*grown)*smoothstep(.22,.62,.6*dust.z+.4*torn.y);
    return vec4(color*(.78+.44*dust.y),there*(1.-c.inside)*(1.-c.fresh));
}
