@group(1) @binding(2) var<storage,read> sheet:array<u32>;

struct Finish {
    n:vec3<f32>,
    pigment:f32,
    polish:f32,
}

fn coatTexel(i:vec2<u32>)->vec4<f32>{
    let p=i&vec2(1023u);
    return unpack4x8unorm(sheet[p.y*1024u+p.x]);
}

fn coating(q:vec2<f32>)->vec4<f32>{
    let uv=fract(q/vec2(1.536,1.056))*1024.+1023.5;
    let a=vec2<u32>(floor(uv));
    let t=fract(uv);
    return mix(mix(coatTexel(a),coatTexel(a+vec2(1u,0u)),t.x),
               mix(coatTexel(a+vec2(0u,1u)),coatTexel(a+1u),t.x),t.y);
}

fn sheetFinish(p:vec3<f32>,localNormal:vec3<f32>,n:vec3<f32>,aa:f32)->Finish {
    let top=abs(localNormal.y)>.59;
    let front=abs(localNormal.x)>.74;
    let uAxis=select(vec3(1.,0.,0.),vec3(0.,0.,1.),front);
    let vAxis=select(vec3(0.,1.,0.),vec3(0.,0.,1.),top && !front);
    // Broad oil canning remains visible in the highlights after the fine
    // detail has faded away. Keep the pattern attached to the moving part.
    let uv=vec2(dot(p,uAxis),dot(p,vAxis))+vec2(.123,.095);
    let cell=uv/vec2(.768,.528);
    let grain=spark(floor(cell));
    let sheetWave=sin(cell*TAU_F);
    let fine=1.-smoothstep(.0027,.014,aa);
    var detail=vec4(.5,.5,.763,.49);
    if fine>0. {detail=mix(detail,coating(uv),fine);}
    let roll=sheetWave*(.010+.005*grain);
    let slope=detail.xy-vec2(.5)+roll;
    let gradient=(u.model*vec4(slope.x*uAxis+slope.y*vAxis,0.)).xyz;
    let stain=value2(uv*vec2(23.,2.9)+p.z*1.41);
    let pigment=detail.z*1.31*(.919+.048*grain+.089*stain);
    return Finish(normalize(n+gradient),pigment,detail.w);
}

// The hangars and tower occupy the same world bounds used by the walk
// and flight probes. Trace the first face hit by the curved windscreen.
fn apronReflection(at:vec3<f32>,ray:vec3<f32>,background:vec3<f32>)->vec3<f32>{
    if abs(at.x)>108. || abs(at.z)>105. || at.y>72. {return background;}
    let boxes=array<vec4<f32>,4>(vec4(-30.,-28.,13.,8.),vec4(-1.,-32.,12.,8.),
        vec4(24.,-24.,3.8,3.8),vec4(-42.,10.,5.,10.));
    let high=array<f32,4>(7.8,7.2,16.8,5.4);
    let inv=select(vec3(-1.),vec3(1.),ray>=vec3(0.))/max(abs(ray),vec3(.0001));
    var best=130.;
    var tint=background;
    for(var i=0u;i<4u;i++){
        let low=vec3(boxes[i].x-boxes[i].z,0.,boxes[i].y-boxes[i].w);
        let size=vec3(boxes[i].z*2.,high[i],boxes[i].w*2.);
        let a=(low-at)*inv;
        let b=a+size*inv;
        let l=min(a,b);
        let h=max(a,b);
        let t=max(l.x,max(l.y,l.z));
        if t>.0 && t<best && t<min(h.x,min(h.y,h.z)){
            best=t;
            let hit=at+t*ray-low;
            let panel=select(hit.x,hit.z,l.x>l.z);
            let upper=hit.y/size.y;
            let sky=vec3(.558,.585,.542);
            let mullion=smoothstep(.0,.074,repeatLine(panel*.45));
            let wall=mix(sky,vec3(.084,.143,.165),mullion*stripe(upper-.697,.098,.022));
            tint=mix(wall,vec3(.787,.282,.092),stripe(upper-.904,.043,.019))*.76;
            tint=tint*flight.light.yzw+vec3(.617,.387,.149)*mullion*stripe(upper-.697,.098,.022)*flight.light.x;
        }
    }
    return mix(tint,background,smoothstep(48.,104.,best));
}
