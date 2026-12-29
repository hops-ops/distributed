// Statues that walk (guardian.rs). Each part of one has its stone or metal by its
// place on that part, so it moves along with the limb. Rain, snow and what a face
// mirrors are those of the building pieces (ruin/stones.wgsl).

// The stone of a body: its colour from one end to the other, and its crystals.
struct Rock {
    dark:vec3<f32>,
    light:vec3<f32>,
    crystal:vec3<f32>,
    // How large those are (m), and how many.
    size:f32,
    many:f32,
    // How rough it was left, how much has gone from it, and how well moss likes
    // it.
    rough:f32,
    worn:f32,
    moss:f32,
};
fn rock_of(tier:i32,other:bool)->Rock{
    var result:Rock;
    switch tier*2+select(0,1,other) {
        // A scarab of soapstone under a back of mossy sandstone.
        case 2: {result=Rock(vec3(.150,.155,.135),vec3(.265,.265,.225),vec3(.42,.42,.36),.006,.25,.86,1.,.75);}
        case 3: {result=Rock(vec3(.135,.140,.100),vec3(.270,.260,.180),vec3(.40,.38,.28),.005,.25,.92,1.,1.25);}
        // Grey granite, and greenstone.
        case 4: {result=Rock(vec3(.255,.250,.240),vec3(.410,.400,.380),vec3(.56,.53,.50),.0048,.30,.70,.8,.40);}
        case 5: {result=Rock(vec3(.120,.150,.115),vec3(.215,.245,.180),vec3(.29,.32,.25),.0042,.22,.80,.9,1.0);}
        // Blue-grey basalt, and alabaster.
        case 6: {result=Rock(vec3(.064,.074,.084),vec3(.122,.138,.151),vec3(.215,.232,.245),.0036,.16,.30,.45,.10);}
        case 7: {result=Rock(vec3(.420,.370,.290),vec3(.560,.510,.420),vec3(.70,.66,.58),.008,.15,.62,.6,.15);}
        // Black granite, and porphyry.
        case 8: {result=Rock(vec3(.084,.076,.071),vec3(.176,.160,.149),vec3(.330,.250,.220),.0060,.22,.34,.6,.25);}
        default: {result=Rock(vec3(.130,.052,.044),vec3(.205,.085,.068),vec3(.40,.27,.24),.0052,.24,.40,.5,.20);}
    }
    return result;
}
// What the shape says of a place: how open it is to the sky, how much of an edge
// it is, and how deep a recess.
struct Place {open:f32,edge:f32,recess:f32};

// What a mason cut into a stone, by `Lines` of guardian.rs: how deep it is there
// (0 to 1). `last` is how far the closer end of the part is (m).
fn engraved(c:Cut,lines:i32,last:f32,scale:f32)->f32{
    let q=c.q/scale;
    let wide=.0026;
    let pixel=c.pixel/scale;
    var far=1.;
    if lines<1 || lines>6 {return 0.;}
    switch lines {
        // Two lines, and between them a row of drops.
        case 1: {
            let on=last/scale;
            let row=vec2((fract(atan2(q.z,q.x)*22./6.2831853)-.5)*.030,on-.036);
            far=min(abs(on-.020),abs(on-.052));
            far=min(far,abs(length(row*vec2(1.,.62+8.*row.y))-.0075));
        }
        case 2: {
            let turn=atan2(q.z,q.x)*30./6.2831853;
            far=abs(fract(turn)-.5)*6.2831853/30.*length(q.xz);
        }
        case 3: {far=signs(vec2(q.z,q.y));}
        case 4: {
            let turn=atan2(q.z,q.y+.12)*5.;
            far=abs(fract(turn)-.5)/5.*length(vec2(q.z,q.y+.12));
        }
        case 5,6: {
            let turn=atan2(q.z,q.x)*8./6.2831853;
            let grid=vec2(select(q.z/.066,turn,lines==6),q.y/.046);
            let row=floor(grid.y);
            let on=vec2(fract(grid.x+.5*(row-2.*floor(.5*row)))-.5,fract(grid.y))*vec2(.066,.046);
            far=abs(length(on-vec2(0.,.046))-.036);
            // A feather has a shaft.
            if lines==6 {far=min(far,max(abs(on.x)+.0008,.016-on.y));}
        }
        default: {}
    }
    return (1.-smoothstep(wide-.5*pixel,wide+.5*pixel+.0014,far))*fine(c,.012*scale);
}
// Signs in columns, that nobody can read any more: the distance to their lines.
fn signs(p:vec2<f32>)->f32{
    let size=vec2(.058,.050);
    let i=floor(p/size+vec2(.5,0.));
    let q=(p/size+vec2(.5,0.)-i-.5)*size;
    let r=roll(vec3(i,5.));
    let sun=length(q);
    var far=abs(sun-.013);
    if r.x<.18 {far=min(far,abs(sun-.003));}
    else if r.x<.36 {far=abs(q.y-.005*abs(fract(q.x/.012)*2.-1.)*2.+.004); far=max(far,abs(q.x)-.020);}
    else if r.x<.52 {far=max(min(abs(q.x),abs(abs(q.x)-.009)),abs(q.y)-.015);}
    else if r.x<.68 {far=min(max(abs(q.x),abs(q.y+.006)-.010),min(max(abs(q.y-.004),abs(q.x)-.010),abs(length(q-vec2(0.,.011))-.006)));}
    else if r.x<.84 {far=max(abs(abs(q.y)-.5*(.017-abs(q.x))),abs(q.x)-.017); far=min(far,abs(sun-.004));}
    else {far=min(max(abs(q.y+.010),abs(q.x)-.018),max(abs(sun-.013),-q.y-.010));}
    return min(far,abs(abs(q.x)-.0285));
}

// Points strewn about, where one is close enough to see them.
fn sown(q:vec3<f32>,size:f32,near:f32)->vec4<f32>{
    // Not all alike, since a direction is made of them.
    if near<=0. {return vec4(size,.5,.5,.6);}
    return strewn(q,size);
}

fn carved(c:Cut,r:Rock,at:Place,lines:i32,last:f32,scale:f32)->Finish{
    let q=c.own;
    let slow=grains(q,.37);
    let lump=grains(q.yzx,.071);
    let dent=detail(c,q.zxy,.017);
    let sand=detail(c,q,.0034);
    var color=mix(r.dark,r.light,clamp(.5+1.1*(slow.x-.5)+.6*(lump.y-.5),0.,1.));
    // Crystals side by side: grey quartz, paler feldspar, black mica.
    let near=fine(c,r.size);
    let grain=sown(q,r.size,near);
    var speck=mix(r.dark*.55,r.light,smoothstep(.06,.30,grain.y));
    speck=mix(speck,r.crystal,step(1.-r.many,grain.y));
    color=mix(color,speck*(.85+.3*grain.z),.42*near);
    color*=.88+.24*sand.x;
    // Rain ran down it for ages and left streaks.
    let runs=grains(vec3(q.x,.16*q.y,q.z),.052);
    color*=1.-.30*smoothstep(.52,.80,runs.x+.55*(lump.z-.5))*smoothstep(.35,.75,at.open);
    // Here and there a large one, as pale as the light on it.
    let close=fine(c,.006);
    let fleck=sown(q.yzx,.021,close);
    color=mix(color,r.crystal*1.25,.75*step(.90,fleck.w)*(1.-smoothstep(.0022,.0050,fleck.x+.004*(dent.z-.5)))*close);
    // Dents side by side from the point of a tool, where the weather left them.
    let dented=fleck.x/.021;
    let pecked=close*dented*dented*smoothstep(.45,.62,slow.y+.35*(lump.x-.5))*(1.-at.edge);
    // Hard ones stand out where the weather took the rest, more in some places.
    let proud=near*r.rough*smoothstep(.45,.90,grain.y)*smoothstep(.30,.62,lump.z+.3*(dent.y-.5))*(1.-smoothstep(.15,.80,grain.x/r.size+.7*(sand.y-.5)));
    // An edge has worn round and pale, and here and there a chip came off.
    let ragged=.85*at.edge+1.1*(lump.x-.5)+.60*(dent.x-.5);
    let worn=smoothstep(.18,.60,ragged)*r.worn;
    let soft=.09+12.*c.pixel;
    let chip=smoothstep(.47-soft,.47+soft,ragged+.18*(dent.z-.5));
    let fresh=mix(r.light,r.crystal,.35)*(.86+.28*sand.y);
    color=mix(color,fresh,.34*worn+.34*chip);
    let holes=pocks(c,q,.034,.6*r.worn)+pocks(c,q.zxy+7.,.013,.5*r.worn);
    color*=1.-min(.55,80.*holes);
    // Few cracks, that go far.
    let vein=abs(slow.z-.5+.10*(lump.z-.5)+.03*(dent.y-.5));
    let crack=(1.-smoothstep(.0008,.0032+.02*c.pixel,vein))*smoothstep(.45,.60,lump.y+.2*(slow.y-.5))*fine(c,.02);
    // Dirt filled what was cut, and weather took some of it.
    let cut=engraved(c,lines,last,scale)*(1.-chip)*smoothstep(.20,.42,lump.z+.25*(dent.y-.5));
    color*=(1.-.55*crack)*(1.-.62*cut);
    let relief=.0010*lump.y+.0006*dent.x+.0003*sand.x+.0009*proud+.0022*pecked-.0040*chip-holes-.0035*crack*close-.0030*scale*cut;
    return Finish(color,relief,vec3(0.),mix(r.rough+.16*(lump.y-.5)+.10*(dent.y-.5),.92,max(max(.45*worn,.8*cut),chip)),0.);
}

// Bronze: bright where hands and rain rub it, brown where it is sheltered, and
// green where water stands and runs. That of the giant had a coat of gold.
fn bronze(c:Cut,gilt:f32,at:Place,cut:f32)->Finish{
    let q=c.own;
    let slow=grains(q,.21);
    let spot=grains(q.yzx,.034);
    let small=detail(c,q.zxy,.0110);
    let dust=detail(c,q,.0042);
    let runs=grains(vec3(q.x,.16*q.y,q.z),.041).x;
    let rubbed=smoothstep(.12,.60,at.edge+.34*(spot.x-.5)+.25*(slow.y-.5)+.20*(small.x-.5));
    let green=smoothstep(.40,.62,.34*slow.x+.26*runs+.14*spot.y+.10*small.y+.20*c.up+.55*at.recess+.16*cut+.45*(1.-at.open)-.07*gilt)*(1.-.90*rubbed);
    let brown=mix(vec3(.150,.082,.038),vec3(.075,.046,.027),spot.z);
    let bright=mix(vec3(.560,.345,.150),vec3(.790,.520,.200),gilt);
    // Leaf after leaf the gold comes off.
    let leaf=gilt*smoothstep(.36,.44,.46*slow.z+.30*spot.y+.24*small.z+.20*rubbed);
    var color=mix(brown,bright,max(.75*rubbed,.88*leaf))*(.80+.40*small.y);
    let patina=mix(vec3(.060,.150,.120),vec3(.215,.370,.300),.40*spot.y+.35*dust.x+.25*small.z);
    color=mix(color,patina,.92*green);
    color*=1.-.6*cut;
    let dents=pocks(c,q,.026,.6);
    // The hammer left its marks.
    let seen=fine(c,.012);
    let beaten=sown(q,.030,seen).x/.030;
    let relief=.0010*seen*beaten*beaten+.0006*spot.x+.0010*green*dust.x+.0002*leaf-.7*dents-.0035*cut;
    let dull=mix(.52,.30,max(rubbed,.7*leaf))+.22*(small.x-.5);
    return Finish(color,relief,vec3(0.),mix(dull,.92,green),.92*(1.-green));
}

// Cells of enamel between ridges of gold. `at` has the place in its cell from its
// middle to its border (0 to 1), and which cell it is; `size` is half of one (m).
fn enamel(c:Cut,cell:vec3<f32>,size:vec2<f32>,at:Place)->Finish{
    let q=c.own;
    let far=min(size.x*(1.-abs(cell.x)),size.y*(1.-abs(cell.y)));
    let wide=.0035;
    let ridge=1.-smoothstep(wide-.5*c.pixel,wide+.5*c.pixel+.0006,far);
    let gold=bronze(c,.9,Place(at.open,.5,0.),0.);
    let own=roll(vec3(cell.z,floor(cell.z*.31),3.));
    let glaze=array<vec3<f32>,6>(vec3(.012,.032,.130),vec3(.016,.040,.150),vec3(.022,.150,.150),vec3(.012,.032,.130),vec3(.016,.040,.150),vec3(.170,.026,.014))[i32(abs(cell.z))%6];
    let cloud=grains(q,.021);
    let dust=detail(c,q,.0036);
    var color=glaze*(.55+.9*cloud.x)*(.8+.5*own.x);
    // Flecks of pyrite and white in lapis.
    color=mix(color,vec3(.38,.33,.22),.5*smoothstep(.72,.82,dust.x)*fine(c,.005));
    // Some of it has chipped, and some cells are empty.
    let gone=smoothstep(.56,.60,.55*cloud.y+.25*own.y+.30*max(at.edge,0.)+.16*(dust.y-.5));
    color=mix(color,vec3(.060,.046,.036)*(.6+.8*dust.z),gone);
    let look=Finish(color,-.0016-.0022*gone+.0002*cloud.z,vec3(0.),mix(.30+.25*cloud.z,.95,gone),0.);
    return Finish(mix(look.color,gold.color,ridge),mix(look.relief,gold.relief,ridge),vec3(0.),mix(look.rough,gold.rough,ridge),gold.metal*ridge);
}
fn cells(x:vec2<f32>)->vec3<f32>{
    let i=floor(x);
    return vec3(2.*(x-i)-1.,i.x+7.*i.y);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    if in_the_way(s) {discard;}
    let tier=clamp(i32(round(u.custom[1].y)),1,4);
    let code=i32(round(s.uv.y));
    let kind=code%8;
    let scale=u.custom[0].w/1.7;
    let q=vec3(s.uv1,s.uv2.x);
    let lump=round(s.uv2.y);
    let v=s.view_position;
    let away=length(v);
    let pixel=max(length(fwidth(v))*.7,1.e-5);
    let outward=normalize((u.normal*vec4(s.local_normal,0.)).xyz);
    let out=normalize((u.view*vec4(outward,0.)).xyz);
    // How far it looked up when it was carved.
    let up=(s.uv.y-f32(code))/.45;
    let high=max(s.color.b,0.);
    let at=Place(clamp(s.color.r,0.,1.),max(s.color.g,0.),max(-s.color.g,0.));
    let own=q+vec3(lump*1.37,f32(tier)*3.1+lump*.71,f32(kind)*2.3);
    var c:Cut;
    c.q=q; c.own=own; c.place=own; c.edge=1.; c.half=vec2(1.); c.up=max(up,0.);
    c.high=high; c.away=away; c.pixel=pixel; c.tone=fract(lump*.618+f32(tier)*.37);

    let radius=array<f32,5>(0.,.055,.128,.080,.250)[tier];
    var look:Finish;
    var stone=false;
    var shine=vec3(0.);
    switch kind {
        case 0,1: {
            look=carved(c,rock_of(tier,kind==1),at,code/8,s.color.a,scale);
            stone=true;
        }
        case 2: {look=bronze(c,select(select(0.,.45,tier==3),1.,tier==4),at,engraved(c,code/8,s.color.a,scale));}
        // Rows of beads that hang around a neck.
        case 3: {
            let around=atan2(q.z,q.x);
            look=enamel(c,cells(vec2(around*9.,(q.y+.065)/.026)),vec2(.016,.013),at);
        }
        // Stripes, across a band and around a head.
        case 4: {
            let half=select(.016,.030,tier==4);
            let row=cells(vec2(.5,q.y/(2.*half)));
            look=enamel(c,vec3(0.,row.y,row.z/7.),vec2(1.,half),at);
        }
        case 5: {
            let far=length(q.yz)/radius;
            let petals=cells(vec2(atan2(q.z,q.y)*16./6.2831853,0.));
            if far>.86 || (far<.34 && far>.27) {
                look=bronze(c,.8,Place(at.open,.55,0.),0.);
            } else if far<.3 {
                look=enamel(c,vec3(0.,0.,5.),vec2(1.),at);
                shine=vec3(1.,.16,.03)*.05;
            } else {
                look=enamel(c,vec3(petals.x,2.*(far-.34)/.52-1.,petals.z),radius*vec2(.196*far,.26),at);
            }
        }
        default: {
            // An ember behind clear stone: brightest in its middle, and a slit
            // burns in that.
            let glows=array<vec3<f32>,5>(vec3(1.),vec3(.60,1.,.13),vec3(1.,.53,.10),vec3(.30,1.,.80),vec3(1.,.23,.04))[tier];
            let facing=clamp(dot(out,-v/away),0.,1.);
            let pulse=(.88+.12*sin(u.custom[0].x*2.8+u.custom[2].z))*(1.-.97*u.custom[6].x);
            let clouds=grains(own,.016);
            let core=smoothstep(.55,.98,facing+.12*(clouds.x-.5));
            shine=(glows*(.16+.95*facing*(.7+.6*clouds.y))+mix(glows,vec3(1.),.45)*1.5*core+glows*.9*u.custom[1].w)*pulse;
            look=Finish(glows*mix(.12,.03,u.custom[6].x),0.,vec3(0.),.18,0.);
        }
    }
    var color=look.color;
    var relief=look.relief;
    rough=look.rough;
    metal=look.metal;

    let settled=deposition(s.position+.12*outward);
    let grit=detail(c,own,.0052);
    if kind!=6 {
        let cloud=grains(own.zxy,.047);
        // Dirt stays where nothing wipes it off.
        let dirt=smoothstep(.38,.78,1.1*(1.-at.open)+.65*at.recess+.34*(cloud.x-.5)+.20*(grit.x-.5));
        color=mix(color,vec3(.070,.056,.040)*(.7+.6*grit.y),.80*dirt);
        rough=mix(rough,.95,dirt);
        metal*=1.-dirt;
        if stone {
            let likes=rock_of(tier,kind==1).moss;
            let crust=lichen(c,own,.34*likes*smoothstep(-.2,.7,up));
            color=mix(color,crust.rgb,.72*crust.a);
            relief+=.0008*crust.a;
            // Moss, on what looks up and in what stays damp.
            let field=grains(own,.115);
            let moss=smoothstep(.50,.66,.46*field.x+.24*cloud.y+.34*up*likes+.20*at.recess-.30*at.edge+.13*(grit.x-.5)-.40+.42*likes)*step(.05,likes);
            let leaf=detail(c,own,.0031);
            color=mix(color,mix(vec3(.040,.062,.014),vec3(.150,.190,.045),.55*leaf.x+.45*cloud.z),.93*moss);
            relief+=moss*(.0045+.0035*leaf.y+.004*cloud.y);
            rough=mix(rough,.96,moss);
        }
        // The earth that it walks on.
        let tall=u.custom[0].w;
        let soil=smoothstep(.42,.72,1.15*exp(-high/(.055*tall))+.42*(cloud.z-.5)+.30*(grit.z-.5));
        color=mix(color,vec3(.115,.082,.052)*(.65+.7*grit.y),.86*soil);
        rough=mix(rough,.96,soil);
        metal*=1.-soil;
    }
    // Deep water wets as rain does.
    let under=smoothstep(-.05,.05,u.custom[3].z-s.position.y)*step(.002,u.custom[2].w);
    let rain=rained(c,outward.y,max(settled.y,under));
    let drinks=rain.x*(1.-metal)*smoothstep(.25,.70,rough);
    color=max(mix(vec3(dot(color,vec3(.2126,.7152,.0722))),color,1.+.35*drinks),vec3(0.))*(1.-.52*drinks);
    rough=mix(rough,.34,.8*rain.x);

    let dx=dpdx(v); let dy=dpdy(v);
    let r=cross(dy,out); let t=cross(out,dx);
    let area=dot(dx,r);
    let lean=sign(area)*(dpdxFine(relief)*r+dpdyFine(relief)*t)/max(abs(area),1.e-12);
    face=normalize(out-lean*min(1.,1.4/max(length(lean),1.e-6)));
    let snow=settled.x*smoothstep(.40,.80,outward.y+.14*(grit.x-.5))*select(1.,0.,kind==6);
    color=mix(color,SNOW,.94*snow);
    rough=mix(rough,.80,snow);
    metal*=1.-snow;

    // Little light gets into a joint.
    hollow=.95*(1.-at.open);
    let warmth=u.custom[1].w*u.custom[1].w;
    let flash=u.custom[3].x;
    color=mix(color+vec3(.85,.09,.014)*warmth*(.35+.9*at.recess+.6*(1.-at.open)),vec3(.99,.82,.57),.75*flash);
    metal*=1.-flash;
    tint=color;
    shines=shine+vec3(1.,.36,.15)*(.7*flash+.29*warmth);
    return vec4(color,1.);
}
