// Compact stroke masks. A nibble is one row of the sign, top first.
// The same procedural lettering goes on the enamel and the instruments.
const NUM=array<u32,10>(0x6999996u,0x2622227u,0x691248fu,0xe11611eu,0x999f111u,0xf88e11eu,0x688e996u,0xf112244u,0x6996996u,0x6997116u);
const NORTH_LETTER=0x99ddb99u;
const EAST_LETTER=0xf88e88fu;
const SOUTH_LETTER=0x788611eu;
const WEST_LETTER=0x999fff9u;
fn glyph(p:vec2<f32>,bits:u32,aa:f32)->f32{
    let q=p*vec2(7.,-7.)+vec2(2.,3.5);
    if any(q<vec2(0.)) || any(q>=vec2(4.,7.)) {return 0.;}
    let n=27u-u32(q.x)-u32(q.y)*4u;
    let mask=f32((bits>>n)&1u);
    return mask*stripe(p.x,.287,aa)*stripe(p.y,.501,aa);
}
fn inscription(p:vec2<f32>,size:f32,bits:array<u32,5>,aa:f32)->f32{
    let cell=p/size;
    let col=round(cell.x*1.2);
    if abs(col)>2. {return 0.;}
    return glyph(cell-vec2(col/1.2,0.),bits[u32(col+2.)],aa/size);
}
fn digital(p:vec2<f32>,value:f32,count:f32,size:f32)->f32{
    let q=p/size;
    let index=round(.5*(count-1.)-q.x*1.46);
    if index<0. || index>=count {return 0.;}
    let digit=u32(floor(abs(round(value))/pow(10.,index)))%10u;
    return glyph(q+vec2((index-.5*(count-1.))/1.46,0.),NUM[digit],.06);
}
fn needle(v:vec2<f32>,angle:f32,width:f32)->f32 {
    let q=turn2(v,angle);
    return stripe(q.x,width*(1.04-q.y*.49),.012)*stripe(q.y-.30,.48,.015);
}
fn bearing(st:AirframeState)->f32{
    return fract(.25-st.site.w/TAU_F+1.)*TAU_F;
}
fn flightDial(p:vec2<f32>,k:i32,st:AirframeState)->vec3<f32>{
    let r=length(p);
    let angle=atan2(p.x,p.y+.00001);
    let rose=bearing(st);
    let orange=vec3(1.,.457,.115);
    let white=vec3(.861,.884,.795);
    var color=vec3(.056,.072,.082);
    var major=0.;
    var minor=0.;
    var label=0.;
    var index=0.;
    var pointer=0.;
    let brass=vec3(.99,.656,.238);
    if k==1 {
        let q=turn2(p,-st.engine.y);
        let elevation=q.y+st.engine.x*1.34;
        color=mix(vec3(.352,.207,.108),vec3(.10,.435,.677),smoothstep(-.015,.015,elevation));
        color+=stripe(elevation,.014,.011);
        let ladder=stripe(repeatLine(elevation*4.),.041,.036)*stripe(q.x,.238,.015);
        color+=ladder*(1.-smoothstep(.72,.83,r));
        let wings=stripe(abs(p.x)-.345,.232,.022)*stripe(p.y,.033,.017);
        color=mix(color,orange,max(wings,stripe(r,.067,.013)));
        minor=stripe(repeatLine(angle*24./TAU_F),.067,.05);
        major=stripe(repeatLine(angle*12./TAU_F),.04,.049);
    }else if k==4 {
        let a=angle+rose;
        minor=stripe(repeatLine(a*72./TAU_F),.086,.064);
        major=stripe(repeatLine(a*12./TAU_F),.051,.025);
        let sector=round(a*4./TAU_F);
        let b=sector*TAU_F*.25-rose;
        let letter=array<u32,4>(NORTH_LETTER,EAST_LETTER,SOUTH_LETTER,WEST_LETTER);
        let card=glyph((p-vec2(sin(b),cos(b))*.627)/.184,letter[u32(sector+4.)%4u],.055);
        color=mix(color,white,card);
        let wing=stripe(p.x,.31,.016)*stripe(p.y-.053,.029,.018);
        color=mix(color,brass,max(wing,stripe(p.x,.034,.02)*stripe(p.y,.295,.023)));
        label=digital(p+vec2(0.,.386),rose*360./TAU_F,3.,.144);
        color+=vec3(.88,.29,.04)*stripe(p.x,.04,.014)*step(.817,p.y);
    }else{
        let knots=st.air.x*1.943844;
        let feet=(st.site.y+4.)*3.28084;
        let rpm=st.engine.z*100.;
        let climb=st.air.y;
        var span=2.54;
        var steps=8.;
        var factor=20.;
        var reading=knots;
        var value=clamp(knots/160.,0.,1.)*(span*2.)-span;
        if k==2 {
            value=feet*TAU_F/1000.;
            span=TAU_F*.5;
            steps=10.;
            factor=1.;
            reading=feet;
            color+=needle(p*1.68,value*.1,.095)*.67;
        }
        if k==3 {
            steps=10.;
            factor=10.;
            value=rpm*.02*span-span;
            reading=rpm;
        }
        if k==5 {
            span=2.36;
            steps=8.;
            factor=5.;
            value=clamp(climb/20.,-1.,1.)*span-1.5707963;
            reading=abs(climb);
        }
        let a=select(angle,(fract(angle/TAU_F+.75)-.5)*TAU_F,k==5);
        let scale=(a/span+.99999)*steps*.5;
        let range=step(abs(a),span+.013);
        minor=stripe(repeatLine(scale*5.),.092,.064)*range;
        major=stripe(repeatLine(scale),.035,.021)*range;
        let i=round(scale);
        let theta=(2.*i/steps-1.)*span-select(0.,1.5707963,k==5);
        var marking=i*factor;
        if k==5 {marking=abs(i-4.)*factor;}
        if k==2 {marking=(i+5.)%10.;}
        let at=p-vec2(sin(theta),cos(theta))*.627;
        let number=select(1.,select(2.,3.,marking>99.),marking>9.);
        label=digital(at,marking,number,.137)*step(0.,i)*step(i,steps);
        let band=stripe(r-.902,.046,.016)*step(-1.58,a)*step(a,1.92);
        if k==0 || k==3 {color+=band*vec3(.047,.53,.269);}
        if k==3 {color+=stripe(r-.902,.046,.016)*stripe(a-2.339,.205,.02)*vec3(.89,.15,.051);}
        let center=p-vec2(0.,select(-.348,.379,k==5));
        color+=vec3(.041,.092,.083)*stripe(center.x,.29,.015)*stripe(center.y,.119,.015);
        index=digital(center,reading,select(3.,4.,k==2),.158);
        pointer=needle(p,value,.036);
    }
    let ring=max(major*stripe(r-.849,.09,.02),minor*stripe(r-.892,.042,.017));
    color=mix(color,white,max(label,ring));
    color=mix(color,vec3(.675,.968,.788),index);
    color=mix(color,white,pointer);
    color=mix(color,orange,stripe(r,.071,.011));
    let rim=stripe(r-.964,.015,.014)*.31;
    return color*(1.-.29*smoothstep(.891,1.,r))+rim+vec3(.91,.967,1.)*(.032+p.y*.031);
}

// Heading-up display with chart contours, a 750 m range ring, actual
// runway geometry, the peak pad and a rotating north index.
fn navigation(v:vec2<f32>,st:AirframeState)->vec3<f32>{
    if st.rotor.z<3. || st.rotor.z>=5. {return vec3(.057,.086,.097);}
    let p=v*vec2(1.45,1.);
    let north=turn2(p,st.site.w-1.5707963)*945.+st.site.xz*vec2(1.,-1.);
    let grid=stripe(repeatLine(north.x/250.),.009,.02)+stripe(repeatLine(north.y/250.),.009,.02);
    let h=chartHeight(north);
    let water=mix(vec3(.01,.087,.157),vec3(.051,.259,.341),smoothstep(-60.,-4.,h));
    let land=mix(vec3(.126,.316,.241),vec3(.603,.46,.28),smoothstep(30.,200.,h));
    let contour=stripe(repeatLine(h/50.),.055,.11)*smoothstep(23.,85.,h);
    var rgb=mix(water,land-contour*.076,smoothstep(-6.,-2.,h))+.037*grid;
    let home=stripe(north.x-216.,211.,8.)*stripe(north.y,17.,7.);
    let remote=stripe(north.x-603.,17.,7.)*stripe(north.y-510.,176.,8.);
    let ridge=stripe(length(north-vec2(-594.,546.))-33.,10.,9.);
    let east=stripe(north.x-2340.,265.,9.)*stripe(north.y,17.,7.);
    let point=stripe(length(north-vec2(-2178.,-1278.))-33.,10.,9.);
    let wing=stripe(p.y,.017,.01)*stripe(p.x,.114,.011);
    let fuselage=stripe(p.x,.017,.011)*stripe(p.y,.116,.009);
    let tail=stripe(p.y+.082,.014,.01)*stripe(p.x,.053,.011);
    let ring=stripe(length(p)-.794,.006,.006);
    let poles=turn2(p,-bearing(st));
    let marker=glyph((poles-vec2(0.,.881))/.092,NORTH_LETTER,.044);
    rgb=mix(rgb,vec3(.213,.924,.794),max(max(max(max(home,remote),ridge),max(east,point)),max(ring,marker)));
    rgb+=vec3(.851,.843,.664)*digital((p-vec2(0.,.921)),bearing(st)*360./TAU_F,3.,.098);
    return mix(rgb,vec3(1.,.746,.164),max(max(wing,fuselage),tail));
}
