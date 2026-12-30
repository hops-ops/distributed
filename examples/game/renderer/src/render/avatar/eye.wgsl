// A wet ball with a cornea, and an iris behind it. Lengths are millimetres in
// the frame of the eye: x away from the nose, y up, z where it looks. The sizes
// are those of ../../vesper/eyes.mjs, which lays the map flat on the front of
// the eye and puts the distances to the upper and lower lid in TEXCOORD_1.
// The shade of the lids, the stripes of the lashes and the line of tears are
// adapted from threepipe's EyePlugin, copyright 2026 repalash, Apache-2.0
// (vesper/THIRD_PARTY_LICENSES.md).
const EYE_BALL=14.6;
const EYE_DOME=vec2(6.5,9.); // middle and radius of the cornea in the mesh
const EYE_CURVE=7.8; // radius of a real one, which the lids of the mesh leave no room for
const EYE_IRIS=vec3(5.9,12.9,1.65); // radius, height, radius of the painted pupil
const EYE_MAP=29.;

struct VesperEye {
    normal:vec3<f32>, // of what the light falls on, behind the film
    wet:vec3<f32>, // of the film
    clear:f32, // share of the mirrored light that lids and lashes let through
    tears:f32,
    hole:f32, // the pupil
}
var<private> vesper_eye:VesperEye;

// The iris opens in the dark. Millimetres.
fn vesper_pupil()->f32 {
    var light=vesper_luma(u.ambient.rgb);
    for(var i=0u;i<light_count();i++) {
        if light_type(i)==3. {light+=vesper_luma(u.light_color[i].rgb);}
    }
    return mix(2.9,1.8,smoothstep(.15,1.24,light));
}

// Light that comes past the lids. Skin lets the red through.
fn vesper_lids(up:f32,low:f32)->vec3<f32> {
    let shade=(1.-.75*exp(-up/1.4))*(1.-.55*exp(-up/4.2))*(1.-.45*exp(-low/.45))*mix(.12,1.,smoothstep(.3,7.5,up+low));
    return pow(vec3(shade),vec3(.82,1.06,1.1));
}

fn vesper_look(s:VertexOut,painted:vec3<f32>,pigment:vec3<f32>)->vec3<f32> {
    let p=(s.uv-.5)*EYE_MAP;
    let dx=dpdx(s.uv);
    let dy=dpdy(s.uv);
    let r=length(p);
    // Expressions move the lids, most above the middle, and a gaze moves the ball.
    let lift=u.custom[10].xy*max(0.,1.-p.x*p.x/140.)-u.custom[10].z;
    let up=max(s.uv1.x+lift.x,0.);
    let dye=pow(pigment,vec3(2.1))*.64;
    let iris=1.-smoothstep(EYE_IRIS.x-.45,EYE_IRIS.x+.35,r);
    let pupil=vesper_pupil();
    // The map alone would blur the pupil away before the face is small.
    let pixel=.5*EYE_MAP*max(length(dx),length(dy));
    let edge=.08+.7*pixel;
    let n=normalize(s.normal);
    vesper_eye=VesperEye(n,n,smoothstep(.2,1.1,up),0.,0.);
    if u.custom[7].y==0. || abs(s.tangent.w)<.5 {
        return painted*vesper_lids(up,max(s.uv1.y-lift.y,0.))*mix(vec3(1.),dye*smoothstep(-edge,edge,r-pupil),iris);
    }

    // Normal and tangent are those of a ball. Turn them back by the place on it.
    let ball=vec3(p,sqrt(max(EYE_BALL*EYE_BALL-r*r,1.)))/EYE_BALL;
    let k=length(ball.xz);
    let t=normalize(s.tangent.xyz);
    let b=normalize(s.bitangent);
    let x=ball.x*n+(ball.z*t-ball.x*ball.y*b)/k;
    let y=ball.y*n+k*b;
    let z=ball.z*n-(ball.x*t+ball.y*ball.z*b)/k;
    let axes=mat3x3(x,y,z);

    // The film follows the cornea and, past its edge, the ball.
    let rise=sqrt(max(EYE_DOME.y*EYE_DOME.y-r*r,1.));
    let cornea=smoothstep(-.35,.35,EYE_DOME.x+rise-EYE_BALL*ball.z);
    let curve=vec3(p,sqrt(max(EYE_CURVE*EYE_CURVE-r*r,1.)))/EYE_CURVE;
    var wet=normalize(mix(ball,curve,cornea));

    // The way into the eye bends at the cornea and ends on the iris.
    let ray=normalize(s.view_position)*axes;
    let bent=refract(ray,wet,1./1.376);
    let height=max(EYE_DOME.x+rise,EYE_BALL*ball.z);
    let hit=p+bent.xy*(EYE_IRIS.y-height)/min(bent.z,-.1);
    let out=max(length(hit),.001);
    let far=EYE_IRIS.x-.45;
    let at=select(mix(EYE_IRIS.z,far,(out-pupil)/(far-pupil)),out*EYE_IRIS.z/pupil,out<pupil);
    let seen=hit/out*min(at,far);
    let inside=textureSampleGrad(color_map,color_sampler,.5+seen/EYE_MAP,dx,dy).rgb;
    // The white begins under the edge of the iris.
    let beyond=p*max(1.,(EYE_IRIS.x+.35)/max(r,.001));
    let white=textureSampleGrad(color_map,color_sampler,.5+beyond/EYE_MAP,dx,dy).rgb;
    let hole=1.-smoothstep(-edge,edge,out-pupil);
    let dyed=inside*dye*(1.-hole);
    var color=mix(white,mix(vec3(vesper_luma(dyed)),dyed,.85),iris);

    // Under the lids the white is pink, and flesh fills the corners. The lower lid
    // stands .9 mm in front of the ball and hides more of it from below.
    let low=max(s.uv1.y-lift.y+.9*ray.y/min(ray.z,-.3),0.);
    let gap=smoothstep(.3,5.5,up+low);
    let pink=(1.-iris)*max(max(exp(-up/1.3),exp(-low/1.1)),1.-gap);
    color*=vesper_lids(up,low)*mix(vec3(1.),vec3(1.05,.66,.58),.75*pink)
        *mix(vec3(.5,.24,.13),vec3(1.),smoothstep(.2,2.6,up+low));

    // Light also bends on its way in and gathers across from where it came.
    let bowl=normalize(vec3(-vec2(.25,.15)*seen/EYE_IRIS.x,1.));
    let soft=normalize(mix(ball,vec3(0.,0.,1.),.12));

    // Lashes cut stripes into what is mirrored close to the upper lid.
    let lash=vesper_noise(vec2(p.x*2.3,7.));
    let wide=max(.15,2.*pixel);
    let tears=exp(-vesper_sq((low-.2)/wide))*min(1.,.2/wide)*gap;
    wet=normalize(mix(wet,normalize(vec3(.25*wet.x,.62,.78)),.85*tears));
    let clear=mix(smoothstep(.3,.8,(up-.9*lash*lash)/1.2)*mix(.3,1.,iris),.9,tears);
    vesper_eye=VesperEye(normalize(axes*mix(soft,bowl,iris)),normalize(axes*wet),clear,tears,hole);
    return color;
}

// What the film mirrors: the surroundings, and every key light as a softbox. The
// line of tears is round, so some of it always faces a light.
fn vesper_reflected(view:vec3<f32>)->vec3<f32> {
    let tears=vesper_eye.tears;
    let ray=reflect(-view,vesper_eye.wet);
    let fresnel=.025+.975*pow(1.-clamp(dot(vesper_eye.wet,view),0.,1.),5.);
    // The room is darker behind whoever looks into the eye.
    let room=vesper_horizon(ray,.04)*mix(1.,.4,clamp(dot(ray,view),0.,1.));
    var lamps=vec3(0.);
    for(var i=0u;i<light_count();i++) {
        if !vesper_key(i) {continue;}
        // A lamp hangs so high that the lid would hide it. Photographers lower it.
        let to=normalize((u.view*vec4(u.light_position[i].xyz,0.)).xyz*vec3(1.,.45,1.));
        let side=normalize(cross(vec3(0.,1.,0.),to));
        let along=dot(ray,to);
        let q=vec2(dot(ray,side),dot(ray,cross(to,side)))/max(along,.3);
        let edge=abs(q)-vec2(.2,.28);
        let d=length(max(edge,vec2(0.)))+min(max(edge.x,edge.y),0.)-.05;
        let blur=.03+min(fwidth(d),.2);
        let box=(1.-smoothstep(-blur,blur,d))*step(.3,along);
        lamps+=u.light_color[i].rgb*mix(13.*box,2.5*vesper_sq(max(along,0.)),tears);
    }
    // By the nose a lamp from behind would shine through the bridge.
    return (room*mix(fresnel,.2,tears)+lamps*min(mix(fresnel,.08,tears),.1))*vesper_eye.clear;
}
