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
// 4 by 7 masks used on the engraved warning lenses and dial faces.
const A=0x699f999u; const E=0xf88e88fu; const F=0xf88e888u;
const G=0x698b996u; const H=0x999f999u; const I=0x7222227u;
const K=0x99aca99u; const L=0x888888fu; const M=0x9ff9999u;
const N=0x99ddb99u; const O=0x6999996u; const P=0xe99e888u;
const R=0xe99ea99u; const S=0x788611eu; const T=0xf222222u;
const U=0x9999996u; const V=0x9999966u; const W=0x9999ff9u;

fn annunciator(uv:vec2<f32>,st:AirframeState,heli:bool)->vec3<f32>{
    let x=(uv.x+1.)*2.5;
    let id=i32(clamp(floor(x),0.,4.));
    let q=vec2((fract(x)-.5)*4.49,uv.y);
    let live=st.rotor.z==3.;
    let fired=st.systems.x>.19 && st.flow.w<.5;
    let fall=heli && st.air.y< -4.6 && st.site.y-st.air.z<32.;
    let warning=st.systems.w>.12 || fall;
    let low=st.engine.z<select(.18,.82,heli);
    var words=array(0u,R,U,N,0u);
    var lit=fired;
    var tone=vec3(.225,.972,.738);
    switch id {
        case 1: {
            words=array(0u,R,P,M,0u);
            tone=vec3(1.,.64,.123);
            lit=low;
        }
        case 2: {
            words=array(0u,F,U,E,L);
            tone=vec3(1.,.28,.057);
            lit=st.flow.w>.5;
        }
        case 3: {
            words=array(F,R,A,M,E);
            tone=vec3(1.,.164,.073);
            lit=st.systems.y>.01;
        }
        case 4: {
            words=array(S,T,A,L,L);
            if heli {words=array(0u,S,I,N,K);}
            tone=vec3(1.,.097,.02);
            lit=warning;
        }
        default: {}
    }
    let frame=max(abs(q.x)*.444,abs(q.y));
    let mask=1.-smoothstep(.862,.97,frame);
    let lettering=inscription(q-vec2(select(0.,.335,id==2 || (heli && id==4)),0.),.86,words,.04);
    let tile=vec3(.059,.064,.069)+.085*lettering;
    let hot=mix(tone*(.922-.25*frame*frame),vec3(.052,.039,.021),lettering);
    let lens=select(tile,hot,live && lit);
    return mix(vec3(.029,.034,.04),lens,mask);
}

fn standbyCompass(p:vec2<f32>,st:AirframeState)->vec3<f32>{
    let radius=length(p);
    let deg=bearing(st)*(360./TAU_F);
    let x=p.x*(1.+p.x*p.x*.154);
    let heading=deg+x*24.;
    let tick=repeatLine(heading/5.);
    let run=round(heading/30.);
    let y=p.y+.088*p.x*p.x+clamp(st.engine.x*.145,-.089,.089);
    let stop=round(heading/5.)*5.;
    let major=repeatLine(stop/30.)<.022;
    let dash=stripe(tick,.076,.05)*stripe(y+.248,select(.058,.135,major),.019);
    let point=(run+12.)%12.;
    let face=vec2((heading-run*30.)/24.,y-.116);
    var letter=digital(face,point*3.,select(1.,2.,point>3.),.359);
    if point%3.==0. {
        let card=array(NORTH_LETTER,EAST_LETTER,SOUTH_LETTER,WEST_LETTER);
        letter=glyph(face/.422,card[u32(point/3.)],.043);
    }
    let graduations=max(dash,letter)*(1.-.51*x*x);
    let hairline=stripe(p.x,.017,.011)*stripe(p.y,.516,.031);
    let metal=vec3(.109,.122,.131);
    let tape=mix(vec3(.028,.042,.052),vec3(.931,.944,.82),graduations);
    let slot=stripe(abs(p.y)+p.x*p.x*.105,.509,.043)*stripe(radius,.857,.031);
    let trim=stripe(radius-.898,.021,.037)*.152;
    return mix(metal,mix(tape,vec3(.987,.389,.089),hairline),slot)+trim;
}

fn flightDial(p:vec2<f32>,k:i32,st:AirframeState,heli:bool)->vec3<f32>{
    let r=length(p);
    let angle=atan2(p.x,p.y+.00001);
    let rose=bearing(st);
    let orange=vec3(1.,.457,.115);
    let white=vec3(.861,.884,.795);
    var color=vec3(.039,.053,.065);
    // Fine circular tooling around the scale and a recessed dial face.
    color+=.016*(1.-r)+.007*sin(156.*r)*smoothstep(.73,.88,r);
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
        let knots=st.flow.z*1.943844;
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
        label=digital(at,marking,number,.148)*step(0.,i)*step(i,steps);
        let band=stripe(r-.942,.043,.016);
        if k==0 {
            let lower=select(-1.352,-2.55,heli);
            color+=band*vec3(.047,.53,.269)*step(lower,a)*step(a,1.225);
            color+=band*vec3(.98,.652,.08)*step(1.225,a)*step(a,1.918);
            color+=band*vec3(.96,.165,.034)*stripe(a-1.971,.052,.013);
        }
        if k==3 {
            let edge=select(-1.543,1.729,heli);
            color+=band*vec3(.046,.67,.29)*step(edge,a)*step(a,2.554);
            color+=band*vec3(1.,.45,.063)*step(edge-.487,a)*step(a,edge);
            let drive=(st.systems.x*2.-1.)*span;
            color=mix(color,brass,needle(p*1.21,drive,.054));
        }
        var units=array(K,N,O,T,S);
        if k==2 {units=array(0u,F,E,E,T);}
        if k==3 {units=array(0u,R,P,M,0u);}
        if k==5 {units=array(0u,V,S,I,0u);}
        let stamp=vec2(select(0.,.04,k==2),select(.29,-.28,k==5));
        color+=vec3(.51,.559,.537)*inscription(p-stamp,.103,units,.028);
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
fn navigation(v:vec2<f32>,st:AirframeState,own:bool)->vec3<f32>{
    if st.rotor.z<3. || st.rotor.z>=5. {return vec3(.057,.086,.097);}
    let p=v*vec2(1.45,1.);
    let heading=st.site.w-1.5707963;
    let xy=st.site.xz*vec2(1.,-1.);
    let course=flight.waypoint.xy-xy;
    let range=length(course);
    let halfStrip=abs(flight.waypoint.w);
    let pad=halfStrip<1.;
    // Ease down to a 64 m wide plan view for the final hover. The runway
    // view keeps both thresholds and a little of the approach in frame.
    let zoom=select(halfStrip*1.40,22.,pad);
    let scale=select(945.,clamp(1.36*range+zoom*.6,zoom,1790.),own);
    let north=turn2(p,heading)*scale+xy;
    let gridM=select(250.,25.,scale<190.);
    let grid=stripe(repeatLine(north.x/gridM),.009,.02)+stripe(repeatLine(north.y/gridM),.009,.02);
    let h=chartHeight(north);
    let water=mix(vec3(.01,.087,.157),vec3(.051,.259,.341),smoothstep(-60.,-4.,h));
    let land=mix(vec3(.126,.316,.241),vec3(.603,.46,.28),smoothstep(30.,200.,h));
    let contour=stripe(repeatLine(h/50.),.055,.11)*smoothstep(23.,85.,h);
    var rgb=mix(water,land-contour*.076,smoothstep(-6.,-2.,h))+.037*grid;
    // Precipitation on the terrain display uses the same cells as the
    // flight model. Draw the course and runway marks above the returns.
    let cell=rainAt(north);
    let wx=mix(vec3(.082,.697,.406),vec3(.993,.561,.079),smoothstep(.52,.94,cell));
    rgb=mix(rgb,wx,.46*smoothstep(.061,.23,cell));
    let pen=max(.48,scale*.009);
    let width=max(10.,scale*.018);
    let home=stripe(north.x-216.,216.,pen)*stripe(north.y,width,pen);
    let remote=stripe(north.x-603.,width,pen)*stripe(north.y-510.,174.,pen);
    let ringM=max(6.,scale*.034);
    let ridge=stripe(length(north-vec2(-594.,546.))-ringM,pen,pen);
    let east=stripe(north.x-2340.,270.,pen)*stripe(north.y,width,pen);
    let point=stripe(length(north-vec2(-2178.,-1278.))-ringM,pen,pen);
    let relay=stripe(north.x+8334.,216.,pen)*stripe(north.y-864.,width,pen);
    let port=stripe(north.x+16326.,360.,pen)*stripe(north.y-1620.,width,pen);
    let ramp=stripe(length(north-vec2(-16366.,1689.))-ringM,pen,pen);
    let blocks=abs(north-vec2(-16320.,1840.));
    if all(blocks<vec2(100.)) {
        let streets=min(repeatLine(blocks.x/40.),repeatLine(blocks.y/40.));
        rgb=mix(vec3(.287,.299,.342),vec3(.658,.58,.436),1.-smoothstep(.049,.17,streets));
    }
    let wing=stripe(p.y,.017,.01)*stripe(p.x,.114,.011);
    let fuselage=stripe(p.x,.017,.011)*stripe(p.y,.116,.009);
    let tail=stripe(p.y+.082,.014,.01)*stripe(p.x,.053,.011);
    let ring=stripe(length(p)-.794,.006,.006);
    let poles=turn2(p,-bearing(st));
    let marker=glyph((poles-vec2(0.,.881))/.092,NORTH_LETTER,.044);
    rgb=mix(rgb,vec3(.213,.924,.794),max(max(max(max(home,remote),ridge),max(east,point)),max(max(ring,marker),max(relay,max(port,ramp)))));
    rgb+=vec3(.851,.843,.664)*digital((p-vec2(0.,.921)),bearing(st)*360./TAU_F,3.,.098);
    if own {
        // Heading-up course line and ground track are independent. Near
        // a helipad the cyan pip shows where neutral cyclic would stop us.
        let delta=turn2(course,-heading);
        let dir=delta/max(range,.001);
        let bullseye=dir*min(range/scale,.77);
        let along=dot(p,dir);
        let line=stripe(dot(p,vec2(-dir.y,dir.x)),.009,.009)
            *step(.13,along)*step(along,length(bullseye))*stripe(repeatLine(along*8.),.31,.03);
        let aim=stripe(length(p-bullseye)-.083,.019,.012);
        rgb=mix(rgb,vec3(1.,.655,.185),max(line,aim));
        if !pad {
            let axis=select(vec2(1.,0.),vec2(0.,1.),flight.waypoint.w<0.);
            let offset=north-flight.waypoint.xy;
            let edge=abs(dot(offset,axis))-halfStrip;
            let lateral=dot(offset,axis.yx);
            let guide=stripe(lateral,pen,pen)*stripe(edge-180.,180.,pen)
                *stripe(repeatLine(edge/49.),.31,.04);
            rgb=mix(rgb,vec3(.86,1.,.93),guide);
        }
        let speed=length(flight.track.xy);
        let seconds=select(4.,.63+speed*(.054-.000655*speed),pad);
        let drift=turn2(flight.track.xy,-heading)*seconds/scale;
        let stem=clamp(dot(p,drift)/max(dot(drift,drift),.0001),0.,1.);
        let trail=stripe(length(p-stem*drift),.013,.008);
        let tip=stripe(length(p-drift),.046,.012);
        rgb=mix(rgb,vec3(.44,.926,1.),max(tip,trail)*smoothstep(.08,.14,length(drift)));
        let readout=digital(p-vec2(1.124,.862),range,select(4.,5.,range>9999.),.143);
        let wind=turn2(st.flow.xy*vec2(1.,-1.),-heading);
        let mag=length(wind);
        let vane=turn2(p-vec2(-1.205,.695),atan2(wind.x,wind.y+.0001));
        let shaft=stripe(vane.x,.012,.007)*stripe(vane.y,.172,.008);
        let head=stripe(abs(vane.x)+vane.y-.174,.017,.009)*stripe(vane.y-.124,.054,.011);
        let windKt=digital(p-vec2(-1.205,.362),mag*1.943844,2.,.154);
        let label=inscription(p-vec2(-1.216,.162),.1,array(0u,W,I,N,0xd99999eu),.03);
        rgb=mix(rgb,vec3(.872,.939,.93),max(max(windKt,label),max(head,shaft)*smoothstep(.12,.44,mag)));
        let belowSite=st.site.y<flight.waypoint.z-1.;
        rgb=mix(rgb,select(vec3(1.,.83,.42),vec3(1.,.38,.18),belowSite),readout);
    }
    return mix(rgb,vec3(1.,.967,.843),max(max(wing,fuselage),tail));
}
