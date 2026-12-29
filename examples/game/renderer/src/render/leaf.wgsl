// Leaves that are cut out of a strip (botany/mesh.rs). The chart runs across a
// strip from 0 to 1, with the midrib in the middle, and along it from the foot
// of the leaf to its tip. Each leaf of a plant has its own number, that is added
// to the chart twice.
struct Leaf {
    // How far inside of the outline, in halves of the width. Negative: outside.
    inside:f32,
    // 1 on a vein, and how high the skin stands between the veins.
    vein:f32,
    quilt:f32,
}
fn leaf_hash(p:vec2<f32>)->f32{
    var q=fract(p.xyx*vec3(.1031,.1030,.0973));
    q+=dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}
fn leaf_noise(p:vec2<f32>)->f32{
    let i=floor(p); let f=fract(p); let w=f*f*(3.-2.*f);
    return mix(mix(leaf_hash(i),leaf_hash(i+vec2(1.,0.)),w.x),mix(leaf_hash(i+vec2(0.,1.)),leaf_hash(i+1.),w.x),w.y);
}
// Half the width of a blade that begins at `foot`: 0 at both ends. The bigger
// `low`, the higher its widest place.
fn blade_width(y:f32,foot:f32,low:f32,full:f32)->f32{
    return pow(max(sin(3.14159*pow(clamp((y-foot)/(1.-foot),0.,1.),low)),0.),full);
}
// A line where q is a whole number.
fn ridge(q:f32,wide:f32)->f32{return 1.-smoothstep(0.,wide,abs(fract(q+.5)-.5));}
// Side veins that leave the midrib in pairs and bend up to the margin.
fn feathered(x:f32,v:f32,often:f32,slant:f32)->vec2<f32>{
    let q=(v-slant*pow(abs(x),1.35))*often;
    // Small veins in between make a net.
    let net=leaf_noise(vec2(x*9.,v*9.));
    let rib=max(ridge(q,.075)*(1.-.5*abs(x)),1.-smoothstep(.012,.045,abs(x)));
    return vec2(max(rib,.16*(1.-smoothstep(.02,.12,abs(net-.5)))),pow(abs(sin(3.14159*q)),.6)*(.8+.4*net));
}
// One oval leaflet from `foot` towards `way`, so long.
fn leaflet(p:vec2<f32>,foot:vec2<f32>,way:vec2<f32>,long:f32,wide:f32)->vec2<f32>{
    let q=p-foot;
    let l=vec2(dot(q,way),q.x*way.y-q.y*way.x)/long;
    let edge=wide*blade_width(l.x,0.,.85,.7);
    return vec2(min(edge-abs(l.y),min(l.x,1.-l.x))*long,abs(l.y));
}

// Every leaf is bent a little, and no two halves are the same.
fn cut_leaf(shape:i32,p:vec2<f32>,key:f32)->Leaf{
    let warp=vec2(leaf_noise(p*1.1+key*7.),leaf_noise(p*1.1+key*7.+40.))-.5;
    let fine=vec2(leaf_noise(p*4.+key*3.),leaf_noise(p*4.+key*3.+70.))-.5;
    let x=p.x+.13*warp.x*p.y/LONG+.035*fine.x;
    let v=p.y+.22*warp.y+.05*fine.y;
    let y=clamp(v/LONG,0.,1.);
    let out=abs(x);
    // Ends at the ground and at the tip of the strip.
    let end=min(p.y,LONG-p.y)+.02;
    let stalk=min(.050-.034*y-out,end);
    // Returning from individual switch cases is very slow in Chromium 159
    // on Metal. Keep one exit here and in the other material switches.
    var result:Leaf;
    switch shape {
        case 2: { // dock: long, with waves at the edge
            let waves=.040*sin(v*8.+key*5.+x)+.026*sin(v*17.+key*3.);
            let w=(.90*blade_width(y,.13,.68,.58)+waves*smoothstep(.13,.3,y)*smoothstep(1.,.8,y));
            let f=feathered(x,v,3.1,.62);
            result=Leaf(max(min(w-out,y-.13),stalk),f.x,f.y);
        }
        case 3: { // nettle: a saw
            let tooth=fract(v*3.4-out*.42);
            let w=.98*blade_width(y,.09,.56,.85)*(.76+.24*sqrt(tooth)*smoothstep(1.,.86,tooth));
            let f=feathered(x,v,2.3,.80);
            result=Leaf(max(min(w-out,y-.09),stalk),f.x,f.y);
        }
        case 4: { // plantain: ribs from end to end
            let w=.93*blade_width(y,.24,.82,.66);
            let rib=out/max(w,.05)*2.6;
            result=Leaf(max(min(w-out,y-.24),stalk),ridge(rib,.10)*.8,pow(abs(sin(3.14159*rib)),.7));
        }
        case 5: { // dandelion: teeth that point back
            let back=fract(v*1.75+out*.95+.2+.25*warp.x);
            let tip=smoothstep(.70,.80,y);
            let lobe=mix(.22+.78*pow(1.-abs(2.*back-1.),.75),1.,tip);
            let w=.93*blade_width(y,.02,1.35,.70)*lobe;
            let f=feathered(x,v,1.75,-.95);
            result=Leaf(max(min(w-out,end),stalk*1.5),f.x*.6,.7+.3*f.y);
        }
        case 6: { // ivy, vine, geranium: a hand
            let q=vec2(x,(y-.36)*2.)/.98;
            let r=length(q); let a=atan2(q.x,q.y);
            let far=.60+.36*pow(abs(cos(a*2.5)),.7)-.045*fract(a*6.);
            let open=smoothstep(3.14,2.55,abs(a));
            let turn=abs(fract(a/1.25664+.5)-.5)*1.25664;
            let line=1.-smoothstep(.012,.035,r*sin(turn));
            result=Leaf(max(min(far*open-r,end),min(stalk,.36-y)),line,.6+.4*sqrt(abs(sin(r*9.-turn*3.))));
        }
        case 7: { // clover: three leaflets with a pale mark
            let q=vec2(x,(y-.42)*2.);
            var best=vec2(-1.,0.);
            for(var i=-1;i<=1;i++){
                let a=f32(i)*1.95;
                let l=leaflet(q,vec2(0.),vec2(sin(a),cos(a)),.96,.42);
                if l.x>best.x {best=l;}
            }
            let r=length(q);
            let mark=smoothstep(.10,.02,abs(r-.42-.25*best.y));
            result=Leaf(max(best.x,min(stalk*.6,.42-y)),max(mark*.5,(1.-smoothstep(.008,.025,best.y))*.7),1.);
        }
        case 8: { // yarrow, carrot: feathers on a feather
            let q=(v-out*.55)*3.4+.5*step(0.,x);
            let i=floor(q);
            let start=clamp((i+.5)/3.4/LONG,0.,1.);
            let long=.97*blade_width(start,.10,.72,.8)*(.82+.3*leaf_hash(vec2(i,key)));
            let k=min(out/max(long,.02),1.);
            // Each side feather is cut into fingers that point outward.
            let across=fract(q)-.5;
            let finger=abs(2.*fract(out*6.5-abs(across)*1.5+i*.37)-1.);
            let w=.52*sqrt(max(1.-k*k,0.));
            let cut=min((w-abs(across))/3.4,(finger-.42)*.07);
            let rib=.018-abs(across)/3.4;
            let on=min(max(cut,rib),long-out);
            if stalk*.6>on {result=Leaf(stalk*.6,.4,1.);}
            else {result=Leaf(on,ridge(q+.5,.06)*.5,1.);}
        }
        case 9: { // vetch, rose: leaflets in pairs, and one at the tip
            let q=(v-out*.42)*2.1;
            let i=clamp(floor(q),1.,5.);
            let turn=1.2+.35*(leaf_hash(vec2(i+9.*step(0.,x),key))-.5);
            let foot=vec2(0.,(i+.5)/2.1);
            let side=leaflet(vec2(out,v),foot,vec2(sin(turn),cos(turn)),.96*(1.-.05*i),.23);
            let end_=leaflet(vec2(x,v),vec2(0.,.76*LONG),vec2(0.,1.),.24*LONG,.32);
            let l=select(side,end_,end_.x>side.x);
            result=Leaf(max(l.x,min(stalk*.6,.8-y)),(1.-smoothstep(.008,.03,l.y))*.8,1.);
        }
        case 10: { // fern: leaflets with round lobes, close together
            let q=(v-out*.40)*5.6+.5*step(0.,x);
            let i=floor(q);
            let start=clamp((i+.5)/5.6/LONG,0.,1.);
            // The foot of the stalk is bare, and the end runs out into a point.
            let long=.97*blade_width(start,.14,.62,.95)*(.88+.18*leaf_hash(vec2(i,key)));
            let k=out/max(long,.02);
            let across=fract(q)-.5;
            let lobe=fract(out*11.-abs(across)*1.1)-.5;
            let round=sqrt(max(1.-3.6*lobe*lobe,0.));
            let w=.52*pow(max(1.-k,0.),.42)*(.40+.60*round);
            let on=min((w-abs(across))/5.6,long-out);
            if stalk*.7>on {result=Leaf(stalk*.7,.4,1.);}
            else {result=Leaf(on,(1.-smoothstep(.01,.12,abs(across)))*.4,.65+.35*round);}
        }
        case 11: { // butterbur: a kidney on a stalk
            let q=vec2(x,(y-.34)*1.62);
            let r=length(q); let a=atan2(q.x,q.y);
            let far=.95-.52*smoothstep(2.45,3.14,abs(a))+.025*sin(a*17.)+.02*sin(a*7.+key*6.);
            let turn=abs(fract(a*1.91+.5)-.5)/1.91;
            let fork=abs(fract(a*3.82)-.5)/3.82;
            let line=max(1.-smoothstep(.010,.035,r*turn),(1.-smoothstep(.008,.022,r*fork))*step(.5,r)*.7);
            result=Leaf(min(far-r,end),line,.5+.5*leaf_noise(vec2(a*9.,r*8.)));
        }
        case 12: { // box, privet: small leaves in pairs along a twig
            let q=(v-out*.68)*1.9;
            let i=clamp(floor(q),0.,4.);
            let turn=.96+.45*(leaf_hash(vec2(i+9.*step(0.,x),key))-.5);
            let side=leaflet(vec2(out,v),vec2(0.,(i+.5)/1.9),vec2(sin(turn),cos(turn)),1.02-.07*i,.27);
            let end_=leaflet(vec2(x,v),vec2(0.,.74*LONG),vec2(0.,1.),.25*LONG,.30);
            let l=select(side,end_,end_.x>side.x);
            result=Leaf(max(l.x,min(stalk*.6,2.7-v)),(1.-smoothstep(.01,.05,l.y))*.8,1.-smoothstep(0.,.3,l.y));
        }
        case IVY: { // five points, from where the stalk ends
            let q=vec2(out,v-1.);
            var inside=-1.; var line=q.x;
            for(var i=0;i<5;i++) {
                let a=IVY_RIM[i]; let b=IVY_RIM[i+1];
                // Between the lines from the end of the stalk to both.
                if (q.y+.28)*a.x<=q.x*(a.y+.28) && q.x*(b.y+.28)<=(q.y+.28)*b.x+1.e-5 {
                    let way=normalize(b-a);
                    inside=way.x*(a.y-q.y)-way.y*(a.x-q.x);
                }
                if i%2==0 {
                    let rib=normalize(a+vec2(0.,.28)); let on=q+vec2(0.,.28);
                    line=min(line,select(1.,abs(rib.x*on.y-rib.y*on.x),dot(rib,on)>0.));
                }
            }
            result=Leaf(max(inside,min(.05-out,-.2-q.y)),1.-smoothstep(.012,.045,line),.45+.55*smoothstep(0.,.18,line));
        }
        default: { // oval, with a point
            let w=.92*blade_width(y,.05,.80,.85);
            let f=feathered(x,v,2.6,.70);
            result=Leaf(max(min(w-out,y-.05),stalk),f.x*.7,.5+.5*f.y);
        }
    }
    return result;
}
// How long a leaf is in halves of its width.
const LONG=3.4;
const IVY:i32=22;
const IVY_RIM=array(vec2(0.,.97),vec2(.30,.36),vec2(.74,.25),vec2(.56,-.10),vec2(.51,-.46),vec2(0.,-.36));
