// The runway paint is measured in metres on the same deck that carries
// the gear. No coplanar decals, floating pads or distant z fighting.
@group(1) @binding(4) var<storage,read> patches:array<u32>;
var<private> slopeNormal:vec3<f32>;

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    slopeNormal=n;
    if uv.x>34.5 {return p;} // the independent FFT water sheet
    let base=patches[vertex_instance_index];
    let at=vec2(base&65535u,base>>16u)+vec2<u32>(p.xz);
    let xy=axisMetres(vec2<f32>(at)-ORIGIN);
    let post=chart[at.y*COLS+at.x];
    let slope=unpack2x16float(post.slope);
    slopeNormal=normalize(vec3(slope.x,1.,slope.y));
    return vec3(xy.x,post.height,-xy.y);
}

fn transform_vertex_normal(n:vec3<f32>)->vec3<f32>{return slopeNormal;}

fn rectangle(p:vec2<f32>,r:vec2<f32>)->f32 {
    let q=abs(p)-r;
    return max(q.x,q.y);
}
fn number(p:vec2<f32>,digit:i32,aa:f32)->f32{
    let v=abs(p);
    let bar=stripe(v.y-1.89,.176,aa)*stripe(p.x,.81,aa);
    let mid=stripe(p.y,.175,aa)*stripe(p.x,.81,aa);
    let left=stripe(p.x+.65,.166,aa)*stripe(p.y,1.88,aa);
    let right=stripe(p.x-.65,.166,aa)*stripe(p.y,1.88,aa);
    if digit==0{return max(max(left,right),bar);}
    if digit==1{return stripe(p.x,.176,aa)*stripe(p.y,1.977,aa);}
    if digit==6{return max(max(left,right*step(p.y,0.)),max(mid,bar));}
    if digit==9{return max(max(left*step(0.,p.y),right),max(mid,bar));}
    if digit==2{return max(max(left*step(p.y,0.),right*step(0.,p.y)),max(mid,bar));}
    if digit==7{return max(right,bar*step(0.,p.y));}
    if digit==3{return max(right,max(bar,mid));}
    return max(max(left,right),max(mid,bar));
}
fn runway(uv:vec2<f32>,len:f32,halfWidth:f32,aa:f32,north:bool)->f32{
    let near=uv.x<len*.5;
    let p=select(vec2(len-uv.x,-uv.y),uv,near);
    let crossTrack=abs(p.y);
    let edge=stripe(crossTrack-halfWidth+.46,.115,aa);
    let bar=stripe(p.x-1.5,.26,aa)*stripe(p.y,halfWidth-.58,aa);
    let keys=stripe(p.x-5.55,2.7,aa)*stripe(crossTrack-3.3,2.38,aa)*
        stripe(repeatLine(crossTrack/.91),.205,aa/.91);
    let mark=stripe(p.x-57.,5.5,aa)*stripe(crossTrack-4.5,.88,aa);
    let dashes=stripe(p.y,.165,aa)*stripe(repeatLine(uv.x/18.),.26,aa/18.)*step(20.,p.x);
    let q=vec2(-p.y,p.x-14.5);
    let first=select(select(2,0,near),select(1,3,near),north);
    let last=select(select(7,9,near),select(8,6,near),north);
    let label=max(number(q+vec2(1.14,0.),first,aa),number(q-vec2(1.14,0.),last,aa));
    return clamp(max(edge,max(mark,max(dashes,max(bar,max(keys,label))))),0.,1.);
}
fn pad(p:vec2<f32>,aa:f32)->vec2<f32>{
    let r=length(p);
    let border=stripe(r-5.45,.11,aa)+stripe(r-5.10,.046,aa);
    let inner=max(stripe(abs(p.x)-1.,.24,aa)*stripe(p.y,1.67,aa),stripe(p.y,.225,aa)*stripe(p.x,1.04,aa));
    let crosshair=stripe(min(abs(p.x),abs(p.y)),.11,aa)*stripe(r-5.47,.46,aa);
    return vec2(inner,clamp(border+crosshair,0.,1.));
}
fn portApron(q:vec2<f32>,aa:f32)->vec2<f32>{
    let helipad=pad(q-vec2(-46.,0.),aa);
    let center=stripe(q.x,.13,aa)*step(q.y,4.);
    let dock=stripe(q.y-4.,.126,aa)*stripe(q.x,2.27,aa);
    let taxi=stripe(abs(q.x)-9.42,.142,aa)*step(q.y,-21.);
    let hold=stripe(abs(q.y+37.)-.3,.121,aa)*step(q.y,-22.);
    let rim=stripe(rectangle(q-vec2(0.,1.),vec2(93.,21.)),.104,aa);
    let walk=stripe(q.y-18.4,1.48,aa)*stripe(q.x,77.,aa);
    let zebra=walk*step(.47,fract(q.x*.738));
    let broken=stripe(abs(q.y-18.4)-1.72,.083,aa)*stripe(q.x,77.,aa);
    let yellow=max(max(center,dock),max(hold,max(rim,taxi)));
    return max(helipad,vec2(max(zebra,broken),yellow));
}
fn apron(p:vec2<f32>,aa:f32)->vec2<f32>{
    if p.x< -14000. {return portApron(p-vec2(-16320.,1689.),aa);}
    let primary=pad(turn2(p-vec2(-8.55,.2),.55),aa);
    let reserve=pad(turn2(p-vec2(-25.,1.),.20),aa);
    let safety=stripe(p.y+7.74,.088,aa)*step(p.x,0.);
    let broken=stripe(p.y+8.07,.070,aa)*step(p.x,0.)*step(.45,fract(p.x*.645));
    let stands=stripe(p.y+14.,.081,aa)*step(-27.,p.x)*step(p.x,6.);
    let tip=stripe(p.x+17.92,.105,aa)*stripe(p.y+14.,2.1,aa);
    let angle=stripe(p.x-6.,.09,aa)*stripe(p.y+11.,3.,aa);
    let limit=stripe(rectangle(p-vec2(-9.,-3.),vec2(34.17,18.27)),.13,aa);
    let zebra=step(.52,fract((p.x+p.y)*.74))*stripe(p.y-14.1,.55,aa)*stripe(p.x+10.,28.,aa);
    let mount=stripe(rectangle(p-vec2(-5.55,14.6),vec2(4.01,1.55)),.078,aa);
    let lane=stripe(p.y+18.53,.065,aa)*step(-28.,p.x);
    let bars=step(.67,fract(p.x*1.2))*stripe(p.y+17.624,.524,aa)*stripe(p.x+1.,6.7,aa);
    let guard=stripe(abs(p.y+17.6)-.784,.065,aa)*stripe(p.x+1.,6.77,aa);
    let walk=max(lane,max(bars,guard));
    let amber=max(limit,max(zebra,max(max(safety,broken),max(angle,max(tip,stands)))));
    return max(max(primary,reserve),vec2(max(mount,walk),amber));
}
fn marketPaving(q:vec2<f32>,aa:f32,grain:f32)->vec3<f32>{
    // Roads pass through the centres of the city's 40 m rooms.
    let a=abs(fract(q/40.+.5)-.5)*40.;
    let lane=min(a.x,a.y);
    let line=stripe(lane-3.59,.076,aa)*step(4.8,max(a.x,a.y));
    let drain=stripe(lane-3.88,.142,aa);
    let paving=q/vec2(.91,.61);
    let grout=stripe(min(repeatLine(paving.x),repeatLine(paving.y)),.018,aa);
    let concrete=vec3(.509,.471,.399)+.144*(grain-.5)+.063*(spark(floor(paving))-.51)
        -.094*grout*(1.-smoothstep(.033,.19,aa));
    let road=vec3(.22,.23,.248)+.073*(billow(q*1.43)-.47)+.38*line-.079*drain;
    let back=smoothstep(100.,104.,max(abs(q.x),abs(q.y)));
    return mix(road,concrete,max(back,smoothstep(4.-aa,4.+aa,lane)));
}
fn pavement(p:vec2<f32>,aa:f32,grain:f32,apronZone:bool,strip:bool,north:bool)->vec3<f32>{
    let east=p.x>1600.;
    var v=select(select(p,p-vec2(2070.,0.),east),vec2(p.y-336.,603.-p.x),north);
    var stripLength=select(select(432.,540.,east),348.,north);
    var halfWidth=select(select(8.,10.,east),9.,north);
    if p.x< -14000. {
        v=p-vec2(-16686.,1620.);
        stripLength=720.;
        halfWidth=11.;
    } else if p.x< -7000. {
        v=p-vec2(-8550.,864.);
        halfWidth=9.;
    }
    let deck=apronZone && !strip;
    let slab=(p+vec2(.67,1.21))/5.6;
    let crack=min(repeatLine(slab.x),repeatLine(slab.y))*5.6;
    let near=1.-smoothstep(.058,.199,aa);
    let sand=value2(p*.81)-.5;
    let chips=value2(p*17.73);
    let pore=value2(turn2(p,.615)*89.1);
    let rubble=(chips-.5)*.066*near+(pore-.5)*.111*(1.-smoothstep(.007,.052,aa));
    let trackDust=value2(vec2(v.x*.074,v.y*31.45));
    let stain=billow(p*.172);
    let joint=stripe(crack+.013*sand-.008*chips,.016,aa)*.209+stripe(crack,.13,aa)*.038;
    let damage=abs(value2(p*.448+.18*value2(p*2.33)+.041*chips)-.474);
    let split=(1.-smoothstep(.0,.004+.135*aa,damage))*smoothstep(.53,.61,stain)*near;
    let tar=(1.-smoothstep(.0,.026+.053*aa,damage))*smoothstep(.55,.68,stain)*near;
    let stone=vec3(.475,.476,.464)+.064*(spark(floor(slab))-.5)+sand*.042-joint;
    let asphalt=vec3(.258,.272,.288)+sand*.021+value2(v*vec2(.04,5.))*.024;
    var rgb=select(asphalt,stone,deck);
    rgb+=.198*(stain-.54)+.111*(grain-.5)+rubble-.152*split-.051*tar;
    var scuff=0.;
    var ink=vec2(0.);
    if strip {
        ink.x=runway(v,stripLength,halfWidth,aa,north);
        let rubber=stripe(abs(v.y)-1.12,.19,.36)*billow(v*vec2(.062,10.));
        let track=stripe(v.y,2.5,1.2)*value2(v*vec2(.038,6.45));
        let touchdown=1.-smoothstep(60.,240.,min(v.x,stripLength-v.x));
        let lane=stripe(abs(v.y)-1.209,.42,.677)*touchdown;
        scuff=.131*rubber+.085*track+lane*trackDust*.23;
        rgb-=.016*(1.-trackDust)*near;
    }
    if deck {
        ink=apron(p,aa);
        let tire=abs(length(p-vec2(-7.5,-1.8))-10.8);
        let arc=stripe(tire-.83,.16,aa+.042)*stripe(p.x-1.,7.,.86);
        let edge=stripe(tire-.72,.016,aa)*.37+stripe(tire-.95,.02,aa)*.53;
        let trail=arc*smoothstep(.243,.642,stain)*(1.-edge);
        let skid=stripe(abs(v.y+13.77)-1.15,.176,aa+.16)*step(v.x,4.);
        let drag=turn2(p-vec2(-8.55,.2),.55);
        let foot=stripe(abs(drag.y)-1.04,.16,.5)*stripe(drag.x-.17,1.06,1.);
        let oil=smoothstep(.463,.658,billow(p*1.46))*(1.-smoothstep(.41,2.53,length(drag*.81)));
        scuff=.086*trail+.087*skid*trackDust+.127*foot+.22*oil;
    }
    if !strip && !apronZone {
        ink=pad(p-select(vec2(-594.,546.),vec2(-2178.,-1278.),p.x< -1500.),aa);
        rgb+=.045;
    }
    let flakes=(1.-smoothstep(.1,.215,chips+.31*grain-.25))*near;
    let wear=clamp(.863+(grain-.5)*.51+(stain-.56)*.734-joint*2.33-.292*flakes-.55*split+1.73*rubble,.08,1.);
    rgb=mix(rgb,vec3(.939,.884,.742),ink.x*wear);
    rgb=mix(rgb,vec3(1.,.648,.102),ink.y*wear);
    return max(rgb-vec3(.89,.91,.87)*scuff,vec3(.052));
}
@group(1) @binding(3) var<storage,read> shadeMap:array<u32>;
fn canopy(p:vec2<u32>)->f32{
    let base=shadeMap[grovePage(p)];
    if base<=1u{return 0.;}
    let i=groveSample(p);
    let bits=(shadeMap[base+(i>>2u)]>>((i&3u)*8u))&255u;
    return f32(countOneBits(bits))*.125;
}
fn groundCover(p:vec2<f32>)->f32{
    let a=p/GROVE_PIXEL-.5;
    if any(abs(a)>vec2<f32>(GROVE_ORIGIN)-2.){return 0.;}
    let i=vec2<u32>(vec2<i32>(floor(a))+GROVE_ORIGIN);
    let w=fract(a);
    return mix(mix(canopy(i),canopy(i+vec2(1u,0u)),w.x),
               mix(canopy(i+vec2(0u,1u)),canopy(i+vec2(1u)),w.x),w.y);
}

// Specular filtering by the projected pixel footprint. Gently advect and
// warp the periodic sample coordinates so the repeating patch isn't visible
// from hundreds of metres up.
fn swellAt(p:vec2<f32>,foot:f32,t:f32)->vec3<f32>{
    let drift=vec2(.174,-.092)*t;
    let shift=vec2(value2(p*.021+drift*.062),value2(p*.017-drift*.05));
    let q=p+13.1*shift;
    let a=sea_band(q,0u);
    let b=sea_band(q+shift*2.37,1u);
    let fetch=vec2(value2(p*.008+drift*.051),value2(p*.007-drift*.071));
    let c=sea_band(p+shift,2u);
    let d=sea_band(p,3u);
    let large=1.-smoothstep(1.2,12.,foot);
    let mid=1.-smoothstep(.51,3.8,foot);
    let fine=1.-smoothstep(.14,.89,foot);
    let micro=1.-smoothstep(.028,.31,foot);
    let jitter=.48+.69*fetch.x;
    let gradient=.122*(fetch-.5)+.071*(shift-.5);
    let ripple=(a.shading.xy*large+b.shading.xy*mid+c.shading.xy*fine+d.shading.xy*micro)*jitter;
    let white=clamp(a.displacement.w+b.displacement.w*mid+c.displacement.w*fine,0.,1.);
    return vec3(gradient+ripple*.83,white);
}

// March only grazing reflections. A coarse hit in the real terrain
// darkens the water below a headland and breaks up the skyline reflection.
fn coastMirror(xz:vec2<f32>,ray:vec3<f32>)->vec3<f32>{
    let sky=mirroredSky(vec3(xz.x,-4.,xz.y),ray);
    var skyline=0.;
    if ray.y<.54 {
        var d=7.;
        for(var i=0;i<11;i++){
            let xy=(xz+d*ray.xz)*vec2(1.,-1.);
            let z=groundAt(chartIndex(chartCell(xy)))+4.;
            skyline=max(skyline,(z-1.)/d);
            d=d*1.59+2.;
        }
    }
    let edge=smoothstep(-.019,.034,skyline-ray.y)*smoothstep(.003,.047,skyline);
    let hills=mix(vec3(.077,.146,.158),vec3(.321,.407,.453),1.-smoothstep(.045,.38,skyline));
    return mix(sky,hills*flight.light.yzw,edge);
}

fn ocean(s:VertexOut,grain:f32,foot:f32)->vec3<f32>{
    let p=s.position.xz;
    let t=clockTime();
    let eye=u.camera.xyz-s.position;
    let toEye=normalize(eye);
    let bed=chartHeight(p*vec2(1.,-1.));
    let depth=max(.01,-4.-bed);
    let chop=billow(p*.064+vec2(-t*.041,t*.016));
    let wave=value2(p*vec2(.66,.95)+vec2(-t*.49,t*.19)+chop);
    let waves=swellAt(p,foot,t);
    var slope=waves.xy;
    slope+=vec2(chop-.5,wave-.5)*vec2(.038,.028)*(1.-smoothstep(58.,530.,length(eye)));
    var foam=.45*waves.z;
    var occlusion=1.;
    for(var i=0u;i<4u;i++){
        let state=flight.craft[i];
        if state.rotor.z==6. && state.impact.w>=0. && state.impact.y<=-3.92 {
            // A pressure wave spreads from the point of entry. Foam
            // lingers on the line between it and the settling hull.
            let age=state.impact.w;
            let delta=p-state.impact.xz;
            if dot(delta,delta)>576. {continue;}
            let path=state.site.xz-state.impact.xz;
            let u=clamp(dot(path,delta)/max(.02,dot(path,path)),0.,1.);
            let slip=delta-u*path;
            let wake=length(slip);
            let r=length(delta);
            let salt=billow(p*3.91+vec2(.51*age,-.073*age)+wave*1.36);
            let radius=1.14+age*(7.4-.74*age);
            let offset=r-radius+.69*(wave-.5);
            let ring=exp(-offset*offset*.46)/(1.+age*.53);
            slope+=delta/max(.08,r)*ring*.62*sin(offset*3.75+salt);
            let crown=1.-smoothstep(1.18,5.17,wake+salt*1.61);
            let within=1.-smoothstep(radius-.47,radius+.19,r);
            let head=smoothstep(.29,.64,salt+wave*.28)*ring;
            let trail=crown*within*(1.52-.21*age)*smoothstep(.27,.68,salt+wave*.14);
            let edge=turn2(p-state.site.xz,state.site.w);
            let hull=length(edge*vec2(.44,1.));
            occlusion*=.48+.52*smoothstep(.56,2.56,hull);
            foam+=head+trail+.36*exp(-4.*abs(hull-.94))*(.25+salt);
        } else if (i%2u)==0u && state.rotor.y>.001 && state.air.z< -3.8 {
            let delta=p-state.site.xz;
            let r=length(delta);
            let front=state.rotor.y*exp(-.052*(r-5.4)*(r-5.4));
            slope+=delta/max(.08,r)*.31*front*sin(r*5.8-t*13.+wave*4.);
            foam+=front*(.53+.48*wave);
        }
    }
    let n=normalize(vec3(slope.x,1.,slope.y));
    let mirror=reflect(-toEye,n);
    let glare=max(0.,dot(SUN,mirror));
    let key=mix(GOLD,vec3(.443,.594,.806),flight.light.x);
    let light=key*(.25*pow(glare,63.)+2.04*pow(glare,735.));
    let reef=exp(-.178*depth)*(.811+chop*.32);
    let scattering=(.79+.35*chop)*(.96+.044*wave);
    let sea=mix(vec3(.026,.178,.248),vec3(.149,.594,.528),reef)*scattering;
    let fresnel=.055+.63*pow(1.-clamp(dot(n,toEye),0.,1.),4.4);
    let reflection=coastMirror(p,mirror);
    let rgb=mix(sea*flight.light.yzw,reflection,fresnel+.058*flight.light.x)+light;
    let wash=sin(2.7*depth-1.84*t+4.1*chop);
    let froth=.39*wave+.61*chop+.19*wash;
    foam+=(1.-smoothstep(.003,3.61,depth))*smoothstep(.32,.61,froth);
    foam+=smoothstep(.78,.96,wave)*smoothstep(.65,.86,chop)*.64;
    let salt=clamp(foam*1.3,0.,1.);
    return mix(rgb,vec3(.841,.906,.855)*flight.light.yzw,salt*.90)*occlusion+(grain-.5)*.014;
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let p=s.position.xz*vec2(1.,-1.);
    let height=s.position.y;
    let r=distance(u.camera.xyz,s.position);
    let foot=length(fwidth(p));
    let aa=clamp(foot*.50,.001,.28);
    let grain=mix(value2(p*133.)*.72+spark(floor(p*375.))*.28,.5,smoothstep(.003,.023,aa));
    if s.uv.x>34.5 {
        let lamps=airfieldLights(s.position);
        return vec4(veil(ocean(s,grain,foot)*(.46+.54*lamps.x)+lamps.y*GOLD*.67,s.position),1.);
    }
    let viewDirection=normalize(u.camera.xyz-s.position);
    var n=normalize(s.local_normal);
    let shade=groundCover(s.position.xz);
    let reliefLight=ridgeLight(s.position);
    let lamps=airfieldLights(s.position);
    // The near map sees the same buildings at higher resolution.
    let visible=min(sunlit(s.position,n),1.-.941*shade)*reliefLight.x*lamps.x;
    let port=rectangle(p-vec2(-16320.,1690.),vec2(94.,22.))<0. ||
        rectangle(p-vec2(-16320.,1650.),vec2(10.,21.))<0.;
    let area=rectangle(p-vec2(-9.,-3.),vec2(35.,19.))<0. || port;
    let east=rectangle(p-vec2(2340.,0.),vec2(270.,10.))<0.;
    let strip=rectangle(p-vec2(216.,0.),vec2(216.,8.))<0. || east ||
        rectangle(p-vec2(-8334.,864.),vec2(216.,9.))<0. ||
        rectangle(p-vec2(-16326.,1620.),vec2(360.,11.))<0.;
    let north=rectangle(p-vec2(603.,510.),vec2(9.,174.))<0.;
    let helipad=length(p-vec2(-594.,546.))<7.25 || length(p-vec2(-2178.,-1278.))<7.25;
    let district=p-vec2(-16320.,1840.);
    let market=rectangle(district,vec2(104.))<0. || rectangle(district+vec2(0.,116.),vec2(94.,12.))<0.;
    let hard=area || strip || north || helipad || market;
    var moisture=0.;
    var color=vec3(0.);
    if hard {
        if market {
            color=marketPaving(district,aa,grain);
        } else {
            color=pavement(p,aa,grain,area,strip||north,north);
        }
        if r<144. {
            let relief=vec2(value2(p*12.),value2(p*12.32+3.))-.5;
            let grit=vec2(value2(p*57.62),value2(p*57.9-2.))-.5;
            let pooling=billow(p*.351)+.084*relief.x+.23*value2(p*.168);
            moisture=smoothstep(.742,.767,pooling)*(1.-smoothstep(83.,144.,r));
            let shape=(relief*.112+grit*.081)*(1.-smoothstep(.013,.066,aa))*(1.-.892*moisture);
            n=normalize(vec3(shape.x,1.,shape.y));
            color*=1.-.23*moisture;
            let truck=rectangle(p-vec2(-5.6,14.63),vec2(2.9,.72));
            let trailer=rectangle(p-vec2(14.4,14.61),vec2(2.83,.487));
            let locker=rectangle(p-vec2(-12.72,14.78),vec2(1.43,.65));
            color*=.518+.482*smoothstep(-.5,1.25,min(min(truck,trailer),locker));
        }
    } else {
        // Break up the slopes along tilted bedding planes. The same
        // domain warps granite, shallow gullies and the wet rock line.
        let basin=billow(p*.009);
        let bend=vec2(basin,billow(p*.031+basin))*6.4;
        let large=billow((p+bend)*.035);
        let crown=billow((p+bend)*.254);
        let moss=billow(p*.81+crown*3.);
        // Two oblique projections retain texture on sheer faces. Fold
        // broad tilted strata, then fracture them on a smaller scale.
        let ledge=p+bend+height*vec2(.437,-.812);
        let stratum=vec2(dot(ledge,vec2(.88,.48)),dot(ledge,vec2(-.48,.88)));
        let weather=billow((p.yx+height*vec2(.513,1.411))*.324+2.*crown);
        let slab=billow(stratum*vec2(.136,.367)+vec2(.38,1.)*(crown*1.671+weather*.398));
        let tooth=billow(stratum*vec2(.732,.462)+slab);
        let mineral=abs(slab-.5)*1.42+.57*abs(tooth-.51);
        let seam=(1.-smoothstep(.023,.136,min(abs(tooth-.38),abs(slab-.52))))*weather;
        let sharp=1.-smoothstep(.16,1.74,foot);
        let grainRock=mineral+.291*(moss-.5);
        let ridge=.167*grainRock+sharp*(.214*(tooth-.47)+.22*(weather-.5)-.111*seam);
        let cliff=smoothstep(.051,.256,(1.-n.y)+.128*(crown-.5)+.133*(basin-.5));
        let alpine=smoothstep(127.,188.,height+68.*(basin-.53));
        let slope=max(cliff,alpine);
        let meadow=mix(vec3(.093,.212,.127),vec3(.482,.459,.213),smoothstep(.187,.814,.56*basin+.44*large));
        let heather=smoothstep(.33,.72,weather*.54+tooth*.46);
        let fescue=meadow*(.62+.38*crown+.181*moss+.152*heather)+vec3(.058,.089,.027)*smoothstep(.56,.83,moss);
        let rock=mix(vec3(.148,.177,.198),vec3(.479,.442,.387),smoothstep(.22,.748,large*.54+slab*.46));
        let lichen=vec3(.267,.291,.164)*(.57+.63*moss);
        let stain=smoothstep(.55,.739,(weather+.223*basin+.368*moss)*.646);
        let stone=max(vec3(.06),mix(rock,lichen,.74*stain)+ridge+vec3(.09,.06,.029)*(crown-.55));
        let salt=smoothstep(-3.9,-2.35,height+.49*slab);
        let beach=mix(vec3(.286,.261,.216),vec3(.641,.536,.397),salt)*(.78+.28*crown+.19*moss);
        let shingle=mix(beach,stone,smoothstep(.035,.244,(1.-n.y)+.151*(large-.46)));
        let shore=smoothstep(-1.59,.472,height+large*2.45+grainRock*.61-1.611);
        color=mix(shingle,mix(fescue,stone,slope),shore);
        let snow=smoothstep(247.,368.,height+158.*(basin-.477)-64.*grainRock);
        let cap=snow*smoothstep(.649,.946,n.y+.167*(slab-.5));
        color=mix(color,vec3(.821,.871,.909),cap);
        color*=.987+.215*(grain-.5);
        let facet=vec2(crown-.5,slab-.5)*(.212+slope*.79)+vec2(weather-.5,tooth-.5)*sharp*(.31+slope*.6);
        n=normalize(n+vec3(facet.x,(crown-tooth)*slope*.39,facet.y));
    }
    let diffuse=max(0.,dot(n,SUN));
    let bank=cloudShadow(s.position);
    let occlusion=reliefLight.y*(1.-.216*shade);
    let ambient=vec3(.446,.558,.677)*(.63+.37*n.y)*occlusion;
    let direct=vec3(1.16,.952,.696)*bank*visible*diffuse;
    let glint=pow(max(0.,dot(reflect(-viewDirection,n),SUN)),23.)*.091;
    var rgb=(color*(ambient+direct)+glint*visible)*flight.light.yzw;
    if hard && r<144. {
        let mirror=reflect(-viewDirection,n);
        let fres=pow(max(0.,1.-viewDirection.y),4.);
        let spec=pow(max(0.,dot(mirror,SUN)),155.);
        let sheen=.034+.218*moisture;
        let rain=mirroredSky(s.position,mirror)*(.64+.36*visible)+GOLD*spec*visible*.911*flight.light.yzw;
        rgb=mix(rgb,rain,sheen*(.117+.883*fres));
        for(var i=0u;i<4u;i++){
            let plane=flight.craft[i];
            let rel=turn2(p-plane.site.xz*vec2(1.,-1.),-plane.site.w);
            let fall=dot(rel*vec2(.44,.77),rel*vec2(.44,.77));
            rgb*=1.-.43*exp(-fall-.87*abs(plane.site.y-s.position.y));
        }
    }
    if flight.light.x>0. && hard {
        let spill=apronFlood(s.position,n,viewDirection);
        rgb+=spill*(color+.036)*flight.light.x;
        if market {
            let streets=vec2(repeatLine(district.x/40.),repeatLine(district.y/40.))*40.;
            let crossing=streets-vec2(3.87);
            let pool=exp(-.038*dot(crossing,crossing));
            rgb+=vec3(.384,.221,.079)*flight.light.x*pool;
        }
    }
    rgb+=lamps.y*(.47+.72*color)*GOLD*(1.+1.62*flight.light.x);
    rgb+=lamps.z*vec3(1.,.722,.416)*(color+.21)*flight.light.x;
    rgb+=lamps.w*vec3(1.,.317,.076)*(color+.132)*(.39+flight.light.x);
    rgb+=(spark(s.clip.xy)-.5)*.011;
    return vec4(veil(rgb,s.position),1.);
}
