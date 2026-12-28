// Surveys the mountains around the horizon once for each world. First their
// heights on a polar grid around the plain, then for every direction what one
// sees there: which way the ground faces, how far off it is, how deep it lies
// between its neighbours and how high the sun has to stand to reach it.
// Lengths are kilometres, x runs east and y south.
// A compiler puts `ground` in wherever it is called, and it is long. Without a
// graphics card the whole took a minute to compile with eight calls. Each stage
// has one, in a loop.
struct Survey {seed:u32, stage:u32}
@group(0) @binding(0) var<uniform> survey:Survey;
@group(0) @binding(1) var<storage,read_write> sky_pages:array<u32>;
@group(0) @binding(2) var<storage,read_write> heights:array<f32>;
const TAU=6.283185307;
const NEAR=.5;
const FAR=46.;

fn scatter(i:vec2<i32>,salt:u32)->vec2<f32> {
    var h=(u32(i.x)*0x9e3779b9u)^(u32(i.y)*0x85ebca6bu)^(survey.seed*0xc2b2ae35u+salt);
    h=(h^(h>>16u))*0x7feb352du;
    h=(h^(h>>15u))*0x846ca68bu;
    h^=h>>16u;
    return vec2(f32(h&0xffffu),f32(h>>16u))/65535.;
}
// Gradient noise and its slope.
fn swell(p:vec2<f32>,salt:u32)->vec3<f32> {
    let i=vec2<i32>(floor(p)); let f=fract(p);
    let k=f*f*f*(f*(f*6.-15.)+10.); let dk=30.*f*f*(f*(f-2.)+1.);
    let a=scatter(i,salt)*2.-1.; let b=scatter(i+vec2(1,0),salt)*2.-1.;
    let c=scatter(i+vec2(0,1),salt)*2.-1.; let d=scatter(i+vec2(1),salt)*2.-1.;
    let va=dot(a,f); let vb=dot(b,f-vec2(1.,0.)); let vc=dot(c,f-vec2(0.,1.)); let vd=dot(d,f-1.);
    let twist=va-vb-vc+vd;
    return vec3(va+k.x*(vb-va)+k.y*(vc-va)+k.x*k.y*twist,
        a+k.x*(b-a)+k.y*(c-a)+k.x*k.y*(a-b-c+d)+dk*(k.yx*twist+vec2(vb,vc)-va));
}
// Water cuts gullies side by side, straight down the slope. Their crests and
// beds are sharp and the flanks between them flat, as in broken rock.
fn gullies(p:vec2<f32>,slope:vec2<f32>,salt:u32)->vec3<f32> {
    let i=vec2<i32>(floor(p)); let f=fract(p);
    let steep=length(slope);
    let across=vec2(-slope.y,slope.x)/max(steep,1.e-4);
    var wave=vec2(0.); var total=0.;
    for(var y=-1;y<=1;y++) {
        for(var x=-1;x<=1;x++) {
            let o=vec2(x,y);
            let q=f-vec2<f32>(o)-.5-.6*(scatter(i+o,salt)-.5);
            let w=pow(max(0.,1.-dot(q,q)*.55),3.);
            let turn=TAU*dot(q,across);
            wave+=w*vec2(cos(turn),sin(turn));
            total+=w;
        }
    }
    let turn=atan2(wave.y,wave.x);
    let sure=smoothstep(.0,.5,length(wave)/total)*smoothstep(.05,.5,steep);
    return sure*vec3(1.-2.*abs(turn)/3.14159265,-4.*sign(turn)*across);
}
// Woods stand on the plain, a dozen metres high.
fn woods(p:vec2<f32>)->f32 {
    let r=length(p);
    // How often each swell comes, and its share in where woods stand and in their crowns.
    var octaves=array(vec3(.9,1.,0.),vec3(2.3,.5,0.),vec3(8.,.25,0.),vec3(70.,0.,.55),vec3(160.,0.,.45),vec3(23.,0.,.35));
    var stand=0.; var crowns=.62;
    for(var k=0u;k<6u;k++) {
        let high=swell(p*octaves[k].x,81u+k).x;
        stand+=octaves[k].y*high; crowns+=octaves[k].z*high;
    }
    return .015*crowns*smoothstep(.02,.07,stand)*smoothstep(.55,.62,r)*(1.-smoothstep(4.,6.,r));
}
// Height over the plain.
fn ground(p:vec2<f32>)->f32 {
    let r=length(p); let way=p/r;
    // Some sides of the plain are open, and others lie close under the range.
    let open=swell(way*1.35+7.3,11u).x+.5*swell(way*2.7+3.1,12u).x;
    let hills=smoothstep(1.7,4.6,r)*(1.-smoothstep(6.,9.,r))*(.27+.36*open);
    let range=smoothstep(6.2,12.5,r)*(1.-smoothstep(15.,21.,r))*(2.7+2.1*open);
    let beyond=smoothstep(20.,31.,r)*(1.-.6*smoothstep(36.,FAR,r))*(3.7-1.3*open);
    let rise=max(hills,0.)+max(range,0.)+beyond;
    let low=woods(p);
    if rise<.004 {return low;}
    // Farther ranges are broader, as only their outline is left to see.
    let wide=mix(1.,1.9,smoothstep(19.,27.,r));
    let q=(p+.9*vec2(swell(p*.21,21u).x,swell(p*.21,22u).x))/wide;
    let a=swell(q*.17,1u); let b=swell(q*.39,2u); let c=swell(q*.86,3u);
    // A crest where the swell passes zero.
    let crest=1.-2.4*abs(a.x);
    let spur=1.-2.4*abs(b.x);
    var h=.16+.52*crest+.30*spur*(.35+.65*crest)+.16*c.x;
    var slope=-2.4*(.52*.17*sign(a.x)*a.yz+.30*.39*sign(b.x)*b.yz)+.16*.86*c.yz;
    var tall=.125; var often=.52;
    // Low hills are old and round, and the crests stand between the gullies.
    let rough=mix(.30,1.,smoothstep(.35,1.3,rise))*(1.-.72*smoothstep(.55,.95,max(crest,.92*spur)));
    for(var k=0u;k<6u;k++) {
        let g=gullies(q*often,slope*3.,40u+k);
        h+=tall*rough*g.x;
        slope+=tall*rough*often*g.yz;
        tall*=.43; often*=2.07;
    }
    return max(0.,h)*rise+low;
}
fn ring(r:f32)->f32 {return log(r/NEAR)/log(FAR/NEAR)*f32(RINGS-1);}
fn distance_of(k:f32)->f32 {return NEAR*pow(FAR/NEAR,k/f32(RINGS-1));}
fn way_of(column:f32)->vec2<f32> {
    let angle=(column+.5)/f32(RIDGE_SIZE.x)*TAU-3.14159265;
    return vec2(sin(angle),-cos(angle));
}
fn post(x:i32,k:i32)->f32 {
    return heights[(x+2*RIDGE_SIZE.x)%RIDGE_SIZE.x+RIDGE_SIZE.x*clamp(k,0,RINGS-1)];
}
fn surveyed(p:vec2<f32>)->f32 {
    let r=length(p);
    if r<NEAR {return 0.;}
    let at=vec2((atan2(p.x,-p.y)/TAU+.5)*f32(RIDGE_SIZE.x)-.5,ring(r));
    let i=vec2<i32>(floor(at)); let f=fract(at);
    return mix(mix(post(i.x,i.y),post(i.x+1,i.y),f.x),mix(post(i.x,i.y+1),post(i.x+1,i.y+1),f.x),f.y);
}
// How many steps up one sees the ground at a distance. It falls away with the
// bend of the earth.
fn steps_up(height:f32,r:f32)->f32 {return (height-r*r/12742.)/r/RIDGE_TOP*f32(RIDGE_SIZE.y);}
// The way a column looks out over the ground: the distance by which it has risen
// to each step, and how much of the uppermost step it fills.
fn look_out(column:i32) {
    let base=RIDGE_START+u32(column);
    let other=u32(RIDGE_SIZE.x*RIDGE_SIZE.y);
    var line=0;
    var top=0.;
    for(var k=0;k<RINGS && line<RIDGE_SIZE.y;k++) {
        var at=f32(k);
        var seen=steps_up(post(column,k),distance_of(at));
        if seen>top-2. && k+1<RINGS && steps_up(post(column,k+1),distance_of(at+1.))<seen {
            // A crest, which rarely lies on a ring: seven times two places
            // between a and b, then the middle of what is left.
            var a=at-1.; var b=at+1.;
            var before=0.;
            for(var j=0;j<15;j++) {
                let c=mix(a,b,select(select(.618,.382,(j&1)==0),.5,j==14));
                let r=distance_of(c);
                let up=steps_up(ground(way_of(f32(column))*r),r);
                if j==14 {
                    if up>seen {seen=up; at=c;}
                } else if (j&1)==0 {
                    before=up;
                } else if before<up {
                    a=mix(a,b,.382);
                } else {
                    b=c;
                }
            }
        }
        while line<RIDGE_SIZE.y && f32(line)<seen {
            sky_pages[base+u32(line*RIDGE_SIZE.x)]=bitcast<u32>(distance_of(at));
            line++;
        }
        top=max(top,seen);
    }
    for(var y=0;y<RIDGE_SIZE.y;y++) {
        let at=base+u32(y*RIDGE_SIZE.x);
        if y>=line {sky_pages[at]=0u;}
        sky_pages[at+other]=bitcast<u32>(clamp(top-f32(y),0.,1.));
    }
}
fn examine(at:vec2<i32>) {
    let index=RIDGE_START+u32(at.x+at.y*RIDGE_SIZE.x);
    var r=bitcast<f32>(sky_pages[index]);
    let more=index+u32(RIDGE_SIZE.x*RIDGE_SIZE.y);
    let filled=bitcast<f32>(sky_pages[more]);
    if r<=0. {sky_pages[more]=0u; return;}
    let way=way_of(f32(at.x));
    var before=r*pow(NEAR/FAR,1.9/f32(RINGS-1));
    // Five times closer to where the ground reaches this step, then its height
    // there and a little to the east and south.
    var e=0.; var here=0.; var grade=vec2(0.);
    for(var k=0;k<8;k++) {
        let half=.5*(before+r);
        if k==5 {e=max(.012,r*.0016);}
        let high=ground(select(way*r+vec2(select(0.,e,k==6),select(0.,e,k==7)),way*half,k<5));
        switch k {
            case 5: {here=high;}
            case 6: {grade.x=high-here;}
            case 7: {grade.y=high-here;}
            default: {if steps_up(high,half)<f32(at.y) {before=half;} else {r=half;}}
        }
    }
    let p=way*r;
    let normal=normalize(vec3(-grade.x,e,-grade.y));
    var around=0.;
    for(var k=0;k<12;k++) {
        let a=TAU*f32(k)/12.;
        around+=surveyed(p+vec2(cos(a),sin(a))*select(.16,.42,(k&1)==1))/12.;
    }
    let deep=clamp(.5+2.4*(around-here),0.,1.);
    // How high the ground stands against the sky on four sides from east to west,
    // as the sun goes (forecast::Clock with its north at 60 degrees).
    var walls=0u;
    for(var side=0u;side<4u;side++) {
        let a=SUN_SIDES[side];
        let toward=cos(a)*vec2(-.8660254,.5)-sin(a)*vec2(.5,.8660254);
        var high=0.;
        var away=.09;
        for(var k=0;k<14;k++) {
            high=max(high,(surveyed(p+toward*away)-here-.01)/away);
            away*=1.38;
        }
        walls|=u32(63.*clamp(high/1.2,0.,1.)+.5)<<(6u*side);
    }
    let turned=u32(clamp(normal.x*.5+.5,0.,1.)*255.+.5)|(u32(clamp(normal.z*.5+.5,0.,1.)*255.+.5)<<8u);
    sky_pages[index]=turned|(u32(clamp(r/FAR,.004,1.)*255.+.5)<<16u)|(u32(deep*255.+.5)<<24u);
    let grain=clamp(.5+.8*swell(p*7.,71u).x+.55*swell(p*17.,72u).x,0.,1.);
    sky_pages[more]=walls|(u32(grain*31.+.5)<<24u)|(u32(filled*7.+.5)<<29u);
}
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3<u32>) {
    let at=vec2<i32>(id.xy);
    switch survey.stage {
        case 0u: {heights[at.x+at.y*RIDGE_SIZE.x]=ground(way_of(f32(at.x))*distance_of(f32(at.y)));}
        case 1u: {look_out(at.x*8+at.y);}
        default: {examine(at);}
    }
}
