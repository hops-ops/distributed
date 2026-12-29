fn strand_hash(q:vec2<f32>)->f32 {
    var a=fract(q.xyx*vec3(.1031,.103,.0973));
    a+=dot(a,a.yzx+33.33);
    return fract((a.x+a.y)*a.z);
}
fn comb(q:vec2<f32>)->f32 {
    let cell=floor(q);
    let t=smoothstep(vec2(0.),vec2(1.),fract(q));
    return mix(mix(strand_hash(cell),strand_hash(cell+vec2(1.,0.)),t.x),
               mix(strand_hash(cell+vec2(0.,1.)),strand_hash(cell+vec2(1.)),t.x),t.y)-.5;
}

fn has_coat(j:i32)->bool {
    if j>=14 && j<=17 && u.custom[0].x==5. {return false;}
    return j<4 || j==6 || j==7 || (j>=10 && j<=17) || j==22;
}
// The mesh stores pigment in linear light. Keep its painted stripe and
// saddle boundaries, the darker roots and the original grain of each lock.
// A single species mesh can serve players with different coats side by side.
fn coat_pigment(j:i32,c:vec3<f32>)->vec3<f32>{
    let info=u.custom[0];
    let coat=i32(fract(info.y)*4.);
    if coat==0 || !has_coat(j) {return c;}
    let dog=info.x==3.;
    let cat=info.x==4.;
    let y=dot(c,vec3(.25,.65,.10));
    let cream=smoothstep(.33,.62,c.b/max(c.r,.001))*smoothstep(.115,.40,y);
    var outc=c;
    if dog {
        let tan=smoothstep(.18,.51,(c.r-c.b)/max(c.r,.001));
        let soot=vec3(.033,.042,.060)*(.24+5.5*y);
        let wheat=vec3(.66,.41,.205)*(.18+1.36*y);
        if coat==1 {
            // Deep black saddle and muzzle, biscuit cheeks and lower legs.
            outc=mix(soot,wheat,tan*smoothstep(.145,.54,y));
        } else {
            // A pale coat with a smoky saddle and dark points.
            let frost=vec3(.94,.91,.86)*(.52+.66*y);
            let slate=vec3(.305,.355,.405)*(.39+4.6*y);
            outc=mix(slate,frost,max(tan,cream));
        }
    } else if cat {
        let white=max(cream,smoothstep(.44,.70,c.g));
        if coat==1 {
            // Silver mackerel. Preserve the dark bars in the tail and flanks.
            outc=vec3(.78,.84,.93)*pow(y,.85);
        } else {
            // Tuxedo. Leave a little of the stripe in the charcoal guard hairs.
            outc=vec3(.024,.030,.045)*(.38+y);
        }
        outc=mix(outc,vec3(.95,.91,.84)*(.24+.89*y),white);
    } else {
        if coat==1 {
            let oat=vec3(.93,.84,.67)*(.40+.76*sqrt(y));
            outc=mix(vec3(.32,.19,.106),oat,smoothstep(.014,.12,y));
        } else {
            let steel=vec3(.031,.041,.054)*(.52+2.7*y);
            outc=mix(steel,vec3(.77,.79,.80)*(.15+y),smoothstep(.19,.50,c.g));
        }
    }
    // Keep warm skin in the ears and mouth, dark seams and paw pads.
    let skin=smoothstep(.13,.30,c.r-c.g)*smoothstep(.47,.81,c.b/max(c.g,.001));
    let preserve=select(0.,skin,j==3 || j==6 || (j>=14 && j<=17));
    return mix(c,outc,(1.-preserve)*smoothstep(.002,.021,y));
}

fn transform_vertex_normal(n:vec3<f32>)->vec3<f32>{
    let delta=pose_point(bind_point+.002*n,joint_uv)-posed_point;
    return delta*inverseSqrt(max(1.e-18,dot(delta,delta)));
}

// Lay several lengths of hair over one another. Coordinates are metres
// in the rest pose. Fade only the frequencies finer than a screen pixel.
fn undercoat(q:vec2<f32>,footprint:f32)->f32 {
    let drift=.0021*sin(q.y*57.+q.x*18.)+.0015*sin(q.x*59.-q.y*41.);
    let tuft=q+vec2(drift,0.);
    let strand=tuft+vec2(.00065*sin(q.x*147.+q.y*74.),0.);
    return comb(strand*vec2(942.,68.))*.93*(1.-smoothstep(.00055,.0022,footprint))+
           comb(tuft*vec2(402.,34.))*.61*(1.-smoothstep(.0014,.0048,footprint))+
           comb(q*vec2(142.,19.))*.36*(1.-smoothstep(.004,.013,footprint));
}

fn grain(s:VertexOut,part:i32,p:vec3<f32>,width:f32)->f32 {
    let cat=u.custom[0].x==4.;
    let goat=u.custom[0].x==5.;
    let z=abs(p.z);
    if part==0 {
        let y=p.y-select(select(.48,.39,cat),.493,goat);
        let fall=smoothstep(.006,.147,z);
        let back=.159*atan2(y,z+.001)-.43*fall*p.x;
        let bib=.14*atan2(z,p.x-.235);
        let breast=smoothstep(.198,.369,p.x-.26*z);
        let down=max(breast,s.uv.y);
        let leg=clamp(2.5*s.uv.x,0.,1.);
        let flank=undercoat(vec2(back,p.x),width);
        let mane=undercoat(vec2(bib-.088*p.y,p.y),width);
        let limb=undercoat(vec2(p.x-.21*p.y+z*sign(p.x)*.58,p.y)*1.62,width*1.62);
        return mix(mix(flank,mane,down),limb,leg);
    }
    if part==2 {
        let crown=select(select(.735,.606,cat),.818,goat);
        let y=p.y-crown;
        let sweep=.128*atan2(y,z+.0005)-.29*p.x*smoothstep(.008,.109,z);
        let size=mix(1.1,1.97,smoothstep(.411,.526,p.x));
        return undercoat(vec2(sweep,p.x)*size,width*size);
    }
    let around=(s.uv.x-round(s.uv.x))*1.25;
    let scale=select(vec2(.337,.19),vec2(.32,.62),part==7);
    return undercoat(vec2(around,s.uv.y)*scale,width);
}

var<private> pigment:vec3<f32>;
var<private> fur:f32;
var<private> fibre_height:f32;
fn shade(s:VertexOut, base:vec4<f32>)->vec4<f32>{
    let part=round(s.uv.x);
    let around=(s.uv.x-part)*1.25;
    let lengthwise=s.uv.y;
    let width=fwidth(around);
    let distance=length(s.view_position);
    let p=vec3(s.uv1,s.uv2.x);
    let spread=max(length(dpdx(p)),length(dpdy(p)));
    let dither=fract(52.9829189*fract(dot(floor(s.clip.xy),vec2(.06711056,.00583715))));
    let focus=fract(u.custom[0].y*4.)>.25;
    let fade=select(1.,.32,focus);
    if smoothstep(.26*fade,.65*fade,distance)<=dither {discard;}
    pigment=coat_pigment(i32(part),base.rgb);
    fur=0.;
    if has_coat(i32(part)) && distance<11. {
        if s.uv2.y>=0. {
            // A tapered tuft carries several finer streaks, each lit along
            // the interpolated root normal instead of the card's flat face.
            let t=s.uv2.y;
            let phase=s.uv1.y;
            let across=s.uv1.x/(1.01-t);
            let stripe=comb(vec2(across*4.6+phase*74.+.42*t,t*1.76+phase*13.));
            fur=stripe*.49+.11*(phase-.5);
        } else {
            fur=grain(s,i32(part),p,spread);
        }
        fur*=1.-smoothstep(7.,11.,distance);
    }
    fibre_height=fur*select(.00089,.00031,s.uv2.y>=0.);
    if part==5. && distance<4. {
        // Fine pores break up the wet reflection across the nose leather.
        let leather=comb(vec2(around*90., lengthwise*45.))*(1.-smoothstep(.006,.023,width));
        fibre_height=leather*.00017;
        return vec4(base.rgb*(1.+leather*.36),base.a);
    }
    if part==4. && distance<4. {
        let radial=vec2(around*2.+.19,lengthwise*2.-1.);
        let iris=atan2(radial.y,radial.x);
        let spokes=comb(vec2(iris*21.,length(radial)*3.6));
        let hood=1.-.56*smoothstep(.21,.94,radial.y);
        let iris_light=(1.+spokes*.39*(1.-smoothstep(.011,.049,width)))*hood;
        return vec4(base.rgb*iris_light,base.a);
    }
    return vec4(pigment*max(.39,.96+fur),base.a);
}
