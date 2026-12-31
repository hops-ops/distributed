// Overlapping, wind-bent flame sheets. Roots stay on their dry support,
// while the flame tip follows the wind and rolls back into the rising gas.
struct GrassFlame {
    root: vec4<f32>, // rebased ground XYZ, stable seed
    fuel: vec4<f32>, // gas release (legacy heat), consumed fraction, XZ wind
    traits: vec4<f32>, // legacy/fine/coarse, two world phases, fold orientation
}
struct GrassFire {
    clock: vec4<f32>,
    tongues: array<GrassFlame>,
}
@group(1) @binding(1) var<storage,read> front:GrassFire;

fn spark_hash(p:vec2<f32>)->f32{
    let q=fract(vec3(p.xyx)*vec3(.1031,.1030,.0973));
    let r=q+dot(q,q.yzx+33.33);
    return fract((r.x+r.y)*r.z);
}
fn flame_noise(p:vec2<f32>)->f32{
    let c=floor(p);
    let f=fract(p);
    let u=f*f*(3.-2.*f);
    return mix(mix(spark_hash(c),spark_hash(c+vec2(1.,0.)),u.x),
               mix(spark_hash(c+vec2(0.,1.)),spark_hash(c+1.),u.x),u.y);
}

fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let src=front.tongues[vertex_instance_index];
    let seed=src.root.w;
    let heat=src.fuel.x;
    let t=front.clock.x;
    let h=uv.y;
    let right=normalize(vec2(u.view[0].x,u.view[2].x)+vec2(.00001));
    let up=vec3(u.view[0].y,u.view[1].y,u.view[2].y);
    let wind=src.fuel.zw/(3.8+length(src.fuel.zw));
    let high=abs(u.view[1].z);
    let roll=sin(57.4*seed+8.7*h-t*4.8);
    let rich=src.traits.x>.5;
    let gust_wave=.64*sin(src.traits.y-t*4.18+3.7*h)+.36*sin(src.traits.z+t*5.82);
    let gust=select(cos(16.*seed-5.2*t+h*3.7),gust_wave,rich);
    let fine=pow(clamp(heat,0.,1.25),.70);
    let wood=select(0.,1.,src.traits.x>1.5);
    let old_rise=(.55+1.72*heat)*(.76+.50*seed+.08*gust-.23*src.fuel.y);
    let stand=smoothstep(.09,.91,.5+.26*sin(src.traits.y)+.24*sin(src.traits.z));
    let tuft=.46+.57*stand+.49*pow(seed,1.45);
    let gas_rise=(.075+(1.62+.75*wood)*fine)*tuft*(.92+.21*gust);
    let rise=select(old_rise,gas_rise,rich);
    let lobe_width=(.25+.53*fine+.05*wood)*mix(.74,1.22,src.traits.w);
    let width=select(.73+.40*heat,lobe_width,rich)*(1.-select(.26,.35,rich)*h*h);
    let light=vec2(fract(seed*17.19),fract(seed*37.87))-.5;
    // Tilt the upper flame around the root. Its height in the view plane
    // must remain positive when the orbit passes directly above the bed.
    let anchored=select(1.,smoothstep(0.,.38,h),rich);
    let side=uv.x*width+select(.44,.32,rich)*light.x*anchored+.13*roll*h;
    let sway=wind*(.20+.39*h+select(0.,.16*gust_wave,rich))*h*rise*(1.-select(.70,.28,rich)*high);
    let old_crown=(h-.31)*(1.17+heat*.91)+.37*light.y+uv.x*roll*.22;
    let gas_crown=h*rise*(.36+.091*roll+.096*src.traits.w)+.13*light.y*anchored;
    let crown=up.xz*select(old_crown,gas_crown,rich);
    let yaw=select(0.,(src.traits.w-.5)*(1.36+1.14*high)+.32*roll*h,rich);
    let tangent=right*cos(yaw)+vec2(-right.y,right.x)*sin(yaw);
    let xz=src.root.xz+tangent*side+sway+crown;
    return vec3(xz.x,src.root.y+.035+h*rise,xz.y);
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let src=front.tongues[s.instance_index];
    let heat=src.fuel.x;
    let seed=src.root.w;
    let t=front.clock.x;
    let h=s.uv.y;
    let rich=src.traits.x>.5;
    let lobes=select(3.08,mix(2.33,4.11,src.traits.w),rich);
    let q=vec2(s.uv.x*lobes+seed*103.,h*3.31-t*(2.14+seed));
    let eddy=flame_noise(q);
    let curl=flame_noise(q*vec2(2.22,1.74)+vec2(1.65*eddy,.94*t+eddy));
    let high=flame_noise(q*vec2(5.7,3.2)+1.6*curl+vec2(5.,1.86*t));
    let plume=(.55*eddy+.30*curl+.15*high)-.5;
    let x=abs(s.uv.x+(eddy-.5)*.53*h);
    let low=select(.128+.21*x*x+.17*(high-.5),.036+.16*x*x+.09*(high-.5),rich);
    let shell=length(vec2(x*.91,(h-.31)*1.03));
    let gas=.66-h*.81-.69*shell*shell+1.02*plume+.25*(curl-.5);
    let rim=1.-smoothstep(.54,.995,abs(s.uv.x));
    let base_glow=(1.-smoothstep(.04,.37,h))*(.13+.20*eddy);
    let sheet=1.-smoothstep(.013,.184,abs(gas-.105));
    let body=smoothstep(-.092,.22,gas);
    let colour=clamp(.11*sheet+.53*body+.53*plume+.32*(curl-.5)+.36*heat-.39*h,0.,1.);
    let mantle=mix(vec3(.58,.013,.003),vec3(1.82,.265,.017),smoothstep(.04,.56,colour));
    let flame=mix(mantle,vec3(2.78,1.21,.29),smoothstep(.59,1.,colour));
    let range=length(s.view_position);
    let fade=(1.-smoothstep(37.,48.,range))*smoothstep(.19,.78,range);
    let clear=select(1.,.24+.76*smoothstep(.32,1.5,length(s.view_position.xy)),
        climate.edge.z>.1 && -s.view_position.z<climate.edge.z+1.);
    let taper=select(.68,.53+.19*src.traits.w+.13*eddy,rich);
    let envelope=smoothstep(low-.10,low+.101,h)*(1.-smoothstep(taper,.995,h));
    let strength=(.51*body+.44*sheet+base_glow)*(.59+.63*high);
    // A few bright, rising flecks detach from each rolling tip.
    let cell=vec2(q.x*3.77+eddy*.63,q.y*1.3);
    let fleck=(1.-smoothstep(.024,.19,length((fract(cell)-.5)*vec2(1.,.55))))*
        smoothstep(.76,.99,spark_hash(floor(cell)))*smoothstep(.37,.8,h);
    let emission=(1.-exp(-3.4*heat))*smoothstep(.002,.052,heat);
    let reaction=select(smoothstep(.17,.68,heat),emission,rich);
    let alpha=fade*clear*rim*envelope*reaction*min(.94,strength+fleck);
    if alpha<.004 { discard; }
    return palette_output(vec4(flame+vec3(3.3,1.64,.32)*fleck,alpha));
}
