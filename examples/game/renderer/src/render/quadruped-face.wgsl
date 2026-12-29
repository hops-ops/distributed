// Coordinates run from the inner to outer corner on each eye. A glance
// moves both pupils in the same physical direction. Lids stay attached to
// the socket and cover the iris from above and below, including reflections.
var<private> cornea:f32;
var<private> catchlight:f32;
var<private> lid_light:f32;
fn eye_color(s:VertexOut,skin:vec3<f32>,width:f32,spread:f32)->vec3<f32>{
    let info=u.custom[0];
    let cat=info.x==4.;
    let goat=info.x==5.;
    let side=sign(s.uv2.x);
    let a=clamp(2.5*(s.uv.x-4.),-1.,1.);
    let h=s.uv.y*2.-1.;
    let arch=pow(max(0.,1.-a*a),.70);
    let tilt=select(select(.195,.194,cat),.11,goat);
    let b=h*arch+tilt*a;
    let blink=clamp(u.custom[2].w,0.,1.);
    let narrowing=select(select(.223,.131,cat),.157,goat);
    let closed=.115-.397*arch+.067*a;
    // Dogs have a higher inner brow. The cat's eye opens toward
    // the temple, and the goat looks out under a flatter upper lid.
    let lift=select(select(.096,-.056,cat),.039,goat)*a;
    let inner=1.-smoothstep(-.86,-.19,a);
    let upper=mix(.877-lift-narrowing+.29*u.custom[13].w-.083*inner,closed-.01,blink);
    let lower=mix(-.84+.133*a+.39*narrowing+.108*inner,closed+.014,blink);
    let margin=min(upper-h,h-lower);
    let water=min(margin*arch,.95-abs(a));
    let aa=clamp(1.9*width,.018,.113);
    cornea=smoothstep(-aa,aa,water)*(1.-smoothstep(.94,1.,blink));
    // Continue the short hair on the cheek and brow over the moving
    // lids. Keep the waterline narrow even when the two edges meet.
    let p=vec3(s.uv1,s.uv2.x);
    damp=coat_water(2,p.y);
    let dry=1.-.622*damp-.168*smoothstep(.50,.94,damp);
    let hair=grain(s,2,p,spread);
    let liner=vec3(.012,.006,.005);
    let seam=smoothstep(-.164-aa,-.044+aa,water);
    let crease=1.-smoothstep(.028,.19,abs(h-upper-.253)*arch);
    let fold=1.-.22*crease*(1.-blink)-.27*smoothstep(-.41,-.08,water);
    let color_lid=coat_pigment(2,skin,s,spread)*max(.28,.98+.9*hair);
    let lid=mix(color_lid*fold*dry,liner,seam);
    fibre_height=(1.-cornea)*(.00039*hair-.00064*seam);
    let point=vec2(a,b+.012*(1.-a*a));
    let canthus=1.-smoothstep(.02,.16,length(point+vec2(.944,.19)));
    let ahead=select(select(.137,.043,cat),.03,goat);
    let glance=vec2(.53*side*u.custom[12].w,select(1.29,.42,goat)*u.custom[13].w);
    let look=point+vec2(ahead,0.)-glance;
    let iris=look*select(select(vec2(1.127,.895),vec2(1.157,.992),cat),vec2(1.13,.985),goat);
    let coat=i32(fract(info.y)*4.);
    let dark=max(evening(),.71*indoors(s.position));
    let surprise=clamp(abs(info.w),0.,1.);
    let radius=length(iris);
    let angle=atan2(iris.y,iris.x+.00001);
    let rays=comb(vec2(angle*31.,radius*3.4))+.65*comb(vec2(angle*13.,radius*5.1));
    let limbus=1.-smoothstep(.784,.995,radius+.035*rays);
    let honey=select(vec3(.193,.065,.017),vec3(.273,.166,.075),coat==2);
    let moss=select(select(vec3(.24,.368,.15),vec3(.084,.297,.379),coat==1),vec3(.417,.263,.067),coat==2);
    let topaz=vec3(.426,.208,.053);
    let shade=select(select(honey,moss,cat),topaz,goat);
    let fibers=(.9+.78*rays*(1.-smoothstep(.021,.084,width)))*(.75+.29*radius);
    let glow=1.-.54*smoothstep(-.53,.73,iris.y);
    let hood=smoothstep(-.086,.73,(upper-h)*arch);
    lid_light=hood*smoothstep(-.01,.26,water);
    let color=shade*fibers*glow*(.14+.86*hood);
    let ring=1.-smoothstep(.02,.103,abs(radius-.698+.071*rays));
    let glint=color*vec3(1.31,.94,.68)*ring*.23;
    let iris_ink=mix(vec3(.008,.005,.003),color+glint,limbus);
    let resting=select(.646,.337,cat);
    let pupil_size=mix(resting,.837,dark)+(.078+.054*dark)*surprise;
    var pupil=length(iris/vec2(pupil_size,select(.681,.757,cat)+.11*dark));
    if goat {
        // A grazing goat counter-rotates the eye inside the socket.
        // The horizontal axis of this eye plane points toward the ear.
        let pitch=clamp(u.custom[2].x+u.custom[2].y,-.91,.91);
        let q=abs(animal_turn(iris,-pitch)/vec2(.869,.253+.19*dark));
        pupil=pow(dot(q*q,q*q),.25)+.074*rays;
    }
    let black=1.-smoothstep(.91-aa,1.+aa,pupil);
    let pupil_ink=mix(iris_ink,vec3(.0027,.0019,.0032),black);
    let rim=1.-smoothstep(0.,.068+aa,water);
    let red=mix(vec3(.106,.043,.035),vec3(.06,.02,.018),canthus);
    let eye=mix(pupil_ink,red,max(canthus*.89,.46*rim));
    // A broad reflected patch of sky with a bright glint on its edge.
    // Anchor to the dome, independent of pupil motion and eye colour.
    let light=vec2(a+.236*side+.133,b-select(.25,.319,goat));
    let flare=length(light*vec2(1.14,.909));
    let pin=length(light+vec2(.162*side,.051));
    let line=1.-smoothstep(.003,.046,abs(water-.048));
    catchlight=cornea*(1.05*(1.-smoothstep(.018,.094+aa,flare))+
               .42*(1.-smoothstep(.007,.047+aa,pin))+.121*line*smoothstep(0.,.62,-b));
    return mix(lid,eye,cornea);
}

// The philtrum and lip split lie on the moving skin, including the
// cleft between the two cat whisker pads. Width is in model metres.
fn lip(p:vec3<f32>,width:f32,c:vec3<f32>)->vec4<f32> {
    let cat=u.custom[0].x==4.;
    let goat=u.custom[0].x==5.;
    let z=abs(p.z);
    let gate=select(select(.51,.515,cat),.589,goat);
    if p.x<gate {return vec4(c,0.);}
    var edge=.644 + .012*smoothstep(.047,.073,z) + .008*smoothstep(.601,.643,p.x);
    var nose=.698;
    var thickness=.0048;
    var ink=vec3(.006,.004,.007);
    if cat {
        edge=.53+.013*(1.-smoothstep(.0,.032,z))+.002*smoothstep(.033,.059,z);
        nose=.579;
        thickness=.00111;
        ink=vec3(.073,.02,.017);
    } else if goat {
        edge=.663+.008*(1.-smoothstep(.0,.043,z))+.0017*cos(z*131.);
        nose=.704;
        thickness=.00131;
        ink=vec3(.037,.014,.013);
    }
    let philtrum=max(z-.00094,max(edge-p.y,p.y-nose));
    let hairs=(.000117*sin(p.z*835.+p.y*73.)+.000136*sin(p.z*367.-p.x*179.))*
              (1.-smoothstep(.0011,.0034,width));
    let crack=min(philtrum,abs(p.y-edge+hairs)-thickness);
    let aa=clamp(width*.58,.00038,.0027);
    let end=smoothstep(gate,gate+.031,p.x);
    let fade=1.-smoothstep(-aa,aa,crack);
    let cushion=1.-smoothstep(.0,.006,crack);
    let cheek=1.-smoothstep(.021,.058,z)*select(.21,.982,cat || goat);
    let mouth=end*cheek;
    // Soften the shadow around the crease and roll a low ridge along
    // the lower lip. Both follow the skin as the jaw moves.
    let below=edge-p.y;
    let roll=1.-smoothstep(.0,.0062,abs(below-.0049));
    let plane=1.-smoothstep(.003,.016,abs(below-.0008));
    let lift=.00081*roll-.0021*cushion-.00063*fade;
    let shadow=(.091*plane+.141*roll)*mouth;
    let split=mix(c*(1.-shadow),ink,mouth*(.417*cushion+.505*fade));
    return vec4(split,mouth*lift*(1.-smoothstep(.002,.009,width)));
}

// Raised, irregular plates of nose leather. The two closest centres
// are equidistant in a groove. Round the bead towards the nearer one.
fn bead(q:vec2<f32>)->f32 {
    let warp=q+.143*sin(q.yx*vec2(1.68,1.259)+q*.732);
    let tile=floor(warp);
    let at=fract(warp);
    var first=3.;
    var second=3.;
    for(var y=-1;y<=1;y++) {
        for(var x=-1;x<=1;x++) {
            let d=vec2(f32(x),f32(y));
            let key=tile+d;
            let site=vec2(strand_hash(key),strand_hash(key+vec2(47.,-33.)));
            let delta=d+.092+.816*site-at;
            let r=dot(delta,delta);
            second=min(second,max(first,r));
            first=min(first,r);
        }
    }
    let seam=sqrt(second)-sqrt(first);
    let rise=smoothstep(-.063,.291,seam);
    return .6*rise+.4*(1.-smoothstep(.0,.47,first))-.64;
}

// UV density is higher on the front of the nose than on its underside.
// Fade the creases together before a single pixel spans multiple beads.
var<private> nose_gloss:f32;
var<private> nose_rough:f32;
fn nose_detail(s:VertexOut,ink:vec3<f32>,pixels:vec2<f32>,spread:f32)->vec3<f32>{
    let p=vec3(s.uv1,s.uv2.x);
    let uv=vec2((s.uv.x-5.)*1.25,s.uv.y);
    let kind=u.custom[0].x;
    let cat=kind==4.;
    let goat=kind==5.;
    let scale=select(select(vec2(63.,27.),vec2(47.,18.),cat),vec2(81.,23.),goat);
    let span=pixels*scale;
    let hair=saturate(-1.-s.uv2.y);
    let footprint=max(span.x,span.y);
    let fine=1.-smoothstep(.106,.311,footprint);
    let coarse=1.-smoothstep(.37,.94,footprint);
    let tint=select(select(.0208,.571,cat),.087,goat);
    let skin=(1.-hair)*smoothstep(.144,.89,ink.r/tint);
    let wet=coat_water(2,p.y);
    var bump=0.;
    if skin*coarse>0. {
        let q=(uv-vec2(0.,.5))*scale;
        bump=.32*coarse*comb(q*.28);
        if fine>0. {bump+=fine*(.85*bead(q)+.19*comb(q*1.22));}
        bump*=skin;
        fibre_height=bump*select(.000208,.000091,cat);
    }
    nose_gloss=clamp(skin*(1.+.12*wet)+.47*bump,0.,1.);
    nose_rough=mix(.48,.324,skin)-.045*wet-.092*bump;
    let leather=ink*(1.+.32*bump-.15*wet);
    if hair>0. {
        damp=wet;
        let short=grain(s,2,p,spread);
        let furred=coat_pigment(2,ink,s,spread)*max(.28,.98+.9*short);
        fibre_height+=.00039*short*hair;
        nose_rough=mix(nose_rough,.76-.23*short-.431*wet,hair);
        return mix(leather,furred*(1.-.622*wet-.168*smoothstep(.50,.94,wet)),hair);
    }
    return leather;
}
