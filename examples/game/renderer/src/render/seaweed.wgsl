// The skin of seaweed (botany/mesh/seaweed.rs), cut out of sheets like other leaves (leaf.wgsl).
const KELP:i32=24;
const FAN:i32=25;
const QUILL:i32=26;
// The branches of cactus alga: where each begins, its way, and how many joints it has.
const TWIGS=array(vec4(0.,0.,0.,7.),vec4(.0,.26,.95,4.),vec4(.0,.39,-.85,4.),vec4(.0,.52,.62,3.),vec4(.16,.37,.05,4.),vec4(-.17,.52,-.10,3.));
const JOINT=.128;

fn sea_skin(shape:i32,pigment:vec3<f32>,p:vec2<f32>,key:f32,fine:f32,half:f32)->PondSkin {
    let x=p.x; let y=p.y/LONG; let out=abs(x);
    let near=1.-smoothstep(.10,.45,fine);
    let blotch=leaf_noise(vec2(x*1.3+key*31.,p.y*1.7+key*17.));
    var result:PondSkin;
    switch shape {
        case KELP: {
            // It is pleated from the middle outward, and ruffled at the rim.
            let pleat=leaf_noise(vec2(out*2.2+key*9.,p.y*6.5-out*2.6+20.*step(0.,x)));
            let ruffle=.045*sin(p.y*8.+key*40.+2.*x)+.030*sin(p.y*15.+key*70.);
            let grown=clamp((y-.07)/.93,0.,1.);
            let wide=.90*pow(max(sin(3.14159*pow(grown,.60)),0.),.62)+ruffle*smoothstep(.02,.20,grown);
            let float_=.36*(1.-length(vec2(x/.36,(y-.052)/.052)));
            // The sea tears the old ones from the tip.
            let torn=.5-1.1*smoothstep(.35,1.,y)*smoothstep(.55,.95,fract(key*7.))*leaf_noise(vec2(x*2.3+key*5.,p.y*.8));
            let inside=max(min(wide-out,torn),float_);
            var color=pigment*(.60+.40*pleat*near+.20*(1.-near)+.35*blotch);
            color=mix(color,pigment*1.5+.01,step(0.,float_)*.7);
            // Sea mats grow on them in white crusts.
            let crust=smoothstep(.70,.76,leaf_noise(p*vec2(2.6,2.2)+key*23.))*step(.6,fract(key*11.))*near;
            color=mix(color,vec3(.30,.29,.25)*(.6+.6*leaf_noise(p*19.)),crust*.6);
            result=PondSkin(vec4(color,pond_cover(inside,fine)),half*(.50*pleat*near+.25*max(float_,0.)),.34,1.);
        }
        case FAN: {
            let q=vec2(x,y); let r=length(q); let a=atan2(x,max(y,1.e-4));
            let c=a*1.5+key*6.; let own=leaf_hash(vec2(floor(c),key));
            // Old fans are split into lobes.
            let start=.40+.45*own;
            let split=select(1.,(.5-abs(fract(c)-.5))/1.5*r-.010-.09*(r-start),r>start);
            let rim=.94-.14*own+.022*sin(a*11.+key*20.)+.03*(leaf_noise(vec2(a*5.,key*9.))-.5);
            let inside=min(min(rim-r,split),(1.42-abs(a))*r);
            // Chalk between dark lines of hair, that follow the rim.
            let ring=(rim-r)*7.+.25*leaf_noise(vec2(a*4.+key*7.,r*3.));
            let line=(1.-smoothstep(.04,.22,abs(fract(ring)-.5)))*(.35+.65*leaf_noise(vec2(a*9.,floor(ring)*3.+key*8.)));
            let ray_=leaf_noise(vec2(a*34.,r*5.+key*3.));
            var color=pigment*(.62+.45*blotch+.30*(ray_-.5)*near);
            color=mix(color,color*1.45+.030,.45*smoothstep(.15,.7,r)*(.5+.5*sin(ring*6.28)));
            color*=1.-.38*line*near;
            color=mix(color,color*1.5+.03,smoothstep(.05,.02,rim-r));
            result=PondSkin(vec4(color,pond_cover(inside,fine)),half*near*(.05*line+.03*ray_),.62,.8);
        }
        case QUILL: {
            let pairs=21.;
            let q=y*pairs-out*1.5+.5*step(0.,x);
            let i=floor(q);
            let at=clamp((i+.5)/pairs,0.,1.);
            let far=.94*pow(max(sin(3.14159*pow(at,.55)),0.),.40)*(.85+.2*leaf_hash(vec2(i,key+step(0.,x))));
            let k=min(out/max(far,.02),1.);
            let leaflet_=min((.31*sqrt(1.-k*k)-abs(fract(q)-.5))*LONG/pairs,far-out);
            let stalk=min(.075-out,.99-y);
            result=PondSkin(vec4(pigment*(.70+.45*k+.25*blotch),pond_cover(max(leaflet_,stalk),fine)),half*.12*sqrt(1.-k*k)*near,.45,1.);
        }
        default: {
            // Metres of a branch that is one high.
            let g=vec2(x*.42,y);
            var inside=-1.; var tone=0.; var high=0.;
            for(var b=0;b<6;b++) {
                let twig=TWIGS[b];
                let turn=twig.z+.35*(leaf_hash(vec2(f32(b),key))-.5);
                let way=vec2(sin(turn),cos(turn));
                let d=g-twig.xy;
                let along=dot(d,way)/JOINT;
                let i=clamp(floor(along),0.,twig.w-1.);
                let id=leaf_hash(vec2(f32(b)*9.+i,key*7.));
                let e=vec2(dot(d,vec2(way.y,-way.x))/(.066+.016*id),(along-i-.5)/.56);
                let one=.07*(1.-length(e*vec2(1.,1.+.18*e.y)));
                if one>inside && (inside<=0. || id>tone) {inside=one; tone=id; high=sqrt(max(1.-dot(e,e),0.));}
            }
            let chalk=leaf_noise(p*13.+key*9.);
            let color=mix(pigment*(.70+.45*tone),pigment*1.25+.05,.5*chalk*near+.4*smoothstep(.016,.0,inside));
            result=PondSkin(vec4(color,pond_cover(inside*2.4,fine)),half*near*.10*high,.72,.35);
        }
    }
    return result;
}
