// A shot of light: a white-hot thread in its glow, on a ribbon that faces the
// eye. u.custom[0].y is its age from 0 to 1. u.custom[1] has its radius, and
// where on the whole way this leg begins and how much of that it is.
const GLOW:f32=7.;

fn deform(p:vec3f,n:vec3f,uv:vec2f)->vec3f{
    let ray=(u.model*vec4f(0.,p.y,0.,1.)).xyz-u.camera.xyz;
    let across=normalize(cross(u.model[1].xyz,ray));
    // Far away it keeps the width of a pixel, and at one's hand it is no wedge.
    let far=length(ray);
    let wide=clamp(u.custom[1].x,.0009*far,.0024*far)*GLOW*uv.x;
    return vec3f(dot(across,u.model[0].xyz)*wide,p.y,dot(across,u.model[2].xyz)*wide);
}

// Dust in the air that it lights up on its way.
fn motes(x:f32)->f32{
    let i=floor(x);
    let h=fract(sin(vec2f(i,i+1.)*127.1)*4375.5);
    return mix(h.x,h.y,smoothstep(0.,1.,x-i));
}

fn shade(s:VertexOut,base:vec4f)->vec4f{
    let off=abs(s.uv.x)*GLOW;
    let leg=u.custom[1];
    // Its head is there after a fifth of its life. What it passed goes dark first.
    let since=u.custom[0].y*5.-leg.y-leg.z*s.uv.y;
    // It fades in before the hand, and a wall throws back less than it gets.
    let begin=select(.4,smoothstep(.1,1.1,s.uv.y*length(u.model[1].xyz)),leg.y==0.);
    let power=smoothstep(0.,.04,since)*exp(-1.1*max(since,0.))*begin;
    let core=1.-smoothstep(.4,1.3,off);
    let glow=exp(-.75*off)*(1.-off/GLOW)*(.45+.75*motes(dot(s.position,vec3f(5.3,4.1,6.7))));
    let light=(base.rgb*(2.1*glow+core)+vec3f(.95)*core)*power;
    return vec4f(light,min(1.,(core+.35*glow)*power));
}
