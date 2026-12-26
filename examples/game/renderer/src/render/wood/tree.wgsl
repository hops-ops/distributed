// An old tree: furrowed bark under moss, and leaves that the sun shines through.
var<private> face:vec3<f32>;
var<private> bark:bool;
var<private> blade:f32;
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let q=s.local_position;
    let away=length(s.view_position);
    let fine=fwidth(s.uv.y);
    let dither=fract(52.982*fract(dot(s.clip.xy,vec2(.06711,.005838))));
    let deposits=deposition(s.position);
    bark=s.uv.y<0.;
    var color=vec3(0.);
    var relief=0.;
    var cover=1.;
    if bark {
        // Furrows run up the stem and join; plates between them are cracked.
        let warp=stone_noise(q,40.)-.5;
        let p=vec3(q.x+.10*warp,q.y*.17+.05*warp,q.z-.10*warp);
        let near=1.-smoothstep(9.,30.,away);
        let furrow=abs(2.*stone_noise(p,280.)-1.);
        let crack=abs(2.*stone_noise(p*vec3(1.,2.6,1.)+3.7,640.)-1.);
        let grain=stone_noise(p*vec3(1.,.6,1.),1700.);
        let plate=smoothstep(.04,.42,furrow)*(.70+.30*smoothstep(.02,.25,crack));
        relief=(.050*plate+.010*grain)*near;
        color=mix(vec3(.038,.026,.018),vec3(.255,.190,.135),plate*(.72+.36*grain));
        let pale=smoothstep(.62,.74,stone_noise(q+5.,60.))*plate;
        color=mix(color,vec3(.34,.36,.28),.45*pale);
        let up=s.local_normal.y;
        let damp=stone_noise(q,30.)*.8+.55*exp(-max(q.y,0.)*.42)+.42*up-.10;
        let moss=smoothstep(.50,.74,damp+.18*(grain-.5)+.10*(1.-plate));
        color=mix(color,mix(vec3(.040,.072,.014),vec3(.150,.235,.045),.35*plate+.65*grain),moss);
        relief+=.022*moss*grain*near;
        // A scar darkens the pigment of the wood.
        color*=clamp(dot(s.color.rgb,vec3(.2126,.7152,.0722))*3.9,.1,1.15);
    } else {
        let leaf=spray(s.uv);
        // From afar a spray is a cloud of clusters no smaller than a few pixels.
        let edge=abs(s.uv.x-8.*floor(s.uv.x*.125+.5))/1.2;
        let fern=s.uv.x< -4.;
        let u_=s.uv.y/select(3.2,1.,fern);
        let cell=exp2(ceil(log2(clamp(fine*1.7,.08,1.))));
        let at=s.uv/cell;
        let one=leaf_hash(floor(at)+31.);
        let blob=length(fract(at)-.5-.3*(vec2(one,fract(one*7.))-.5));
        let cloud=step(blob,.62*sqrt(one)*smoothstep(1.05,.45,edge/max(sin(3.1416*pow(u_*.92+.05,.8)),.05))+.10);
        let far=fine>select(.036,.02,fern);
        let body=step(abs(s.uv.x-8.*floor(s.uv.x*.125+.5)),.80*pow(sin(3.1416*pow(clamp((u_-.1)/.9,0.,1.),.62)),.75));
        cover=select(leaf.x,select(cloud,body,fern),far);
        blade=1.-select(leaf.y,0.,far);
        color=mix(vec3(.10,.07,.045),s.color.rgb*mix(.62,1.18,select(leaf.z,one,far)),blade);
    }
    face=stone_face(normalize(s.normal),s.view_position,relief,1.);
    if cover<.5 || dither<sight_mask(vec2(0.),0.,s.view_position) {discard;}
    let up=smoothstep(.30,.85,s.local_normal.y*select(-1.,1.,s.local_normal.y>0. || bark));
    color*=1.-.30*deposits.y*select(.4,1.,bark);
    return vec4(mix(color,vec3(.79,.87,.95),deposits.x*up*.9),1.);
}
fn sunlit(at:vec3<f32>)->f32{
    var lit=1.;
    if RECEIVE_SHADOW {
        for(var i=0u;i<light_count();i++){
            if u.shadow_params[i].x>0. {lit*=shadow_visibility(i,at,vec3(0.));}
        }
    }
    return lit;
}
fn transform_surface(s:VertexOut,input:LitSurface)->LitSurface{
    var result=input;
    result.metalness=0.;
    let side=select(-1.,1.,dot(s.normal,input.normal)>=0.);
    if bark {
        result.normal=face*side;
        result.roughness=.94-.35*deposition(s.position).y;
        return without_sky(s,result,.5);
    }
    // Each leaf hangs a little differently.
    let key=floor(s.uv*vec2(9.,9.));
    let tilt=vec3(leaf_hash(key),leaf_hash(key+11.),leaf_hash(key+23.))-.5;
    result.normal=normalize(normalize(s.normal)*side+.75*tilt);
    result.roughness=.52;
    let n=(transpose(u.view)*vec4(result.normal,0.)).xyz;
    let view=normalize(u.camera.xyz-s.position);
    let sun=climate.sun.xyz;
    let toward=max(dot(-view,sun),0.);
    let through=max(0.,-dot(n,sun))*(.55+1.5*toward*toward*toward);
    let glow=fragment_diffuse.rgb*vec3(1.45,1.30,.42);
    result.emissive+=blade*glow*climate.solar.rgb*climate.solar.w*through*sunlit(s.position)*(1.-.8*climate.ground.x);
    return without_sky(s,result,.6);
}
