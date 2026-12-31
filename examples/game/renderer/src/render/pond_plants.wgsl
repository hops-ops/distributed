// The skin of what grows in ponds and brooks (botany/mesh/pond.rs), cut out of
// strips like other leaves (leaf.wgsl).
const STRAP:i32=14;
const VELVET:i32=15;
const WOOL:i32=16;
const PLUME:i32=17;
const PAD:i32=18;
const PETAL:i32=19;
const LENTILS:i32=20;
const CANE:i32=21;
const MOSS:i32=23;
// How rough the skin is, and how much light comes through it.
struct PondSkin {color:vec4<f32>,relief:f32,rough:f32,thin:f32}

fn pond_cover(inside:f32,fine:f32)->f32 {
    return mix(clamp(inside/fine+.5,0.,1.),.62,smoothstep(.7,1.6,fine)*step(0.,inside+.3*fine));
}
// `p` is the chart of a leaf, on which a pixel is so `fine`. `facing` is 1 where the eye
// looks straight at it, and half its width is `half` metres.
fn pond_skin(shape:i32,pigment:vec3<f32>,p:vec2<f32>,key:f32,fine:f32,half:f32,facing:f32,front:bool)->PondSkin {
    let x=p.x; let y=p.y/LONG; let out=abs(x);
    let near=1.-smoothstep(.10,.45,fine);
    let long=leaf_noise(vec2(x*1.5+key*31.,p.y*2.+key*17.));
    var result:PondSkin;
    switch shape {
        case STRAP: {
            // As wide as at the foot for more than half of its length.
            let wide=.98*pow(clamp((1.-y)/.45,0.,1.),.62);
            let rib=abs(fract(x*5.5+.5)-.5)*2.;
            let age=y+.35*long+.5*fract(key*7.)-.12*out;
            var color=pigment*(.84+.34*long)*mix(1.,.90+.16*rib,near);
            // The tip dries first, and some leaves with it.
            color=mix(color,vec3(.235,.205,.130)*(.7+.5*long),smoothstep(1.28,1.50,age+.45*step(.92,fract(key*3.))));
            result=PondSkin(vec4(color,pond_cover(wide-out,fine)),half*(.32*(1.-x*x)+.03*rib*near),.52,1.);
        }
        case VELVET: {
            let grain=leaf_noise(vec2(x*24.,p.y*26.)+key*9.);
            let speck=leaf_noise(vec2(x*52.,p.y*50.)+key*5.);
            let tone=.66+.40*long+near*(.55*grain*grain+.35*speck-.32);
            // Its hairs catch the light at the edge.
            let sheen=1.+1.1*pow(1.-facing,2.);
            result=PondSkin(vec4(pigment*tone*sheen,1.),half*.05*grain*near,1.,0.);
        }
        case WOOL: {
            let q=vec2(x,2.*y-1.); let r=length(q); let a=atan2(q.y,q.x);
            let tuft=leaf_noise(q*2.6+key*13.);
            let hair=leaf_noise(vec2(a*14.,r*2.5+key*7.));
            let inside=.50+.45*tuft-r+.42*(hair-.5)*smoothstep(.25,.9,r);
            result=PondSkin(vec4(pigment*(.62+.35*tuft+.35*hair),pond_cover(inside,fine)),half*.30*tuft,1.,.7);
        }
        case PLUME: {
            // Branches that hang to the sides, each of them a row of small ears.
            let q=(p.y-.75*out)*4.2+.5*step(0.,x);
            let row=floor(q);
            let start=clamp((row+.5)/4.2/LONG,0.,1.);
            let far=.98*pow(max(sin(3.14159*pow(start,.72)),0.),.8)*(.65+.4*leaf_hash(vec2(row+40.*step(0.,x),key)));
            let k=min(out/max(far,.02),1.);
            let ear=.5+.5*sin(out*46.+row*2.);
            let inside=min((.44*sqrt(1.-k)*(.45+.55*ear)-abs(fract(q)-.5))/4.2,far-out);
            let stalk=min(.030-out,1.-y);
            result=PondSkin(vec4(pigment*(.62+.40*ear+.35*long),pond_cover(max(inside,stalk),fine)),half*.10*ear*near,.9,1.);
        }
        case PAD: {
            let q=vec2(x,2.*y-1.); let r=length(q); let a=atan2(q.x,q.y);
            let rim=.955+.018*sin(a*4.+key*9.)+.012*sin(a*11.+key*5.);
            // Two lobes with a cut between them.
            let cut=select(1.,out-.32*(-q.y-.05),q.y<-.05);
            let round_=1.-1.6*max(0.,-q.y)*max(0.,.34-out);
            let turn=abs(fract(a*2.23+.5)-.5)/2.23; let fork=abs(fract(a*4.46)-.5)/4.46;
            let vein=max(1.-smoothstep(.008,.030,r*turn),(1.-smoothstep(.006,.020,r*fork))*smoothstep(.42,.60,r)*.7)*(1.-smoothstep(.70,.95,r));
            let blotch=leaf_noise(q*2.6+key*61.); let speck=leaf_noise(q*17.+key*23.);
            // Snails and beetles leave holes and bitten rims.
            let bite=.9*(leaf_noise(q*3.1+key*37.)-.13);
            let inside=min(min(rim*round_-r,cut),bite);
            var color=pigment*(.82+.40*blotch+.14*speck*near);
            // Young and old ones are bronze, some turn yellow and brown from the rim.
            let bronze=smoothstep(.70,.95,fract(key*5.));
            color=mix(color,vec3(.150,.062,.042)*(.6+.6*blotch),bronze*(.45+.45*smoothstep(.2,.9,r)));
            let old=smoothstep(.10,.5,.8*r+.5*blotch-1.5+1.4*step(.91,fract(key*3.)));
            color=mix(color,vec3(.205,.180,.040)*(.6+.6*speck),old);
            color=mix(color,color*vec3(1.35,1.25,1.2)+.008,vein*.75*near);
            color=mix(color,color*vec3(1.0,.52,.45),smoothstep(.10,.02,rim-r)*.7);
            color*=1.-.35*smoothstep(.70,.76,speck)*step(.5,fract(key*11.))*near;
            if !front {color=vec3(.115,.045,.040)*(.7+.5*blotch);}
            result=PondSkin(vec4(color,pond_cover(inside,fine)),half*near*.030*blotch,.50,.5);
        }
        case PETAL: {
            let wide=.97*pow(max(sin(3.14159*pow(clamp(.06+.94*y,0.,1.),1.12)),0.),.50);
            let line=abs(fract(x/max(wide,.1)*4.+.5)-.5)*2.;
            // Its foot is greener, and it is thin at the rim.
            var color=pigment*(.86+.14*long)*mix(1.,.94+.06*line,near);
            color=mix(color,color*vec3(.80,.86,.52),(1.-smoothstep(0.,.30,y))*.8);
            // Its rim is crinkled.
            let fold=sin(p.y*7.+key*9.+2.*x)*out*out;
            result=PondSkin(vec4(color,pond_cover(wide-out,fine)),half*(.05*line*near+.10*fold),.60,.55);
        }
        case LENTILS: {
            let q=vec2(x,2.*y-1.);
            let c=q*9.5; let i=floor(c); let h=leaf_hash(i+key*50.); let g=leaf_hash(i+key*50.+9.);
            let at=fract(c)-.5-.22*(vec2(h,g)-.5);
            // The patch frays out.
            let here=step(length(i+.5)/9.5+.55*(h-.35),.86);
            let one=select(-1.,(.30+.13*g-length(at*vec2(1.,1.+.35*h)))/9.5,here>.5);
            // From afar they are a carpet with a ragged rim.
            let far=smoothstep(.04,.10,fine);
            let inside=mix(one,.72-length(q)+.55*(leaf_noise(q*3.+key*19.)-.5),far);
            let tone=mix(.85+.55*g,.95+.35*(leaf_noise(q*5.+key*7.)-.5),far);
            result=PondSkin(vec4(pigment*vec3(1.25,.80,1.)*tone,pond_cover(inside,fine)),half*.02*(1.-length(at)),.42,.2);
        }
        case MOSS: {
            let q=vec2(x,2.*y-1.);
            let lobe=leaf_noise(q*3.4+key*41.);
            let fades=1.-smoothstep(.014,.050,fine);
            // Tufts of them, which one still sees from farther away.
            let tuft=mix(.5,.6*leaf_noise(q*9.+key*23.)+.4*leaf_noise(q*21.+key*5.),1.-smoothstep(.05,.16,fine));
            // A patch is some 40 cm wide.
            let shoot=mix(.5,moss_shoots(q*.20+key*11.).z,fades);
            let inside=.72-length(q)+.62*(lobe-.5)+.20*(shoot-.5)+.25*(tuft-.5);
            // The leaves on top are young and pale.
            let tone=(.40+.50*lobe)*(.10+1.80*shoot)*(.25+1.50*tuft);
            let color=pigment*mix(vec3(.46,.38,.55),vec3(.52,.40,.44),shoot);
            result=PondSkin(vec4(color*tone,pond_cover(inside,fine)),half*(.10*lobe+.06*tuft+.020*shoot),.97,0.);
        }
        default: {
            // A stalk, with a ring here and there where a leaf left it.
            let ring=smoothstep(.030,.0,abs(fract(p.y*1.3+key)-.5));
            result=PondSkin(vec4(pigment*(.80+.35*long)*(1.-.35*ring),1.),half*.05*ring,.55,.15);
        }
    }
    return result;
}
