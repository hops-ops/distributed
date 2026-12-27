@group(1) @binding(1) var<storage,read> grove:array<vec4<f32>>;
fn deform(p:vec3<f32>,normal:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let tree=grove[vertex_instance_index];
    let seed=spark(tree.xz);
    let angle=seed*TAU_F;
    let offset=turn2(p.xz,angle)*(.782+.522*spark(tree.zx+.06));
    let gust=sin(clockTime()*1.38+tree.z*.061+tree.x*.049)*p.y*.009;
    return tree.xyz+vec3(offset.x+gust+p.y*(seed-.5)*.061,p.y-.022,offset.y)*tree.w;
}
fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let tree=grove[s.instance_index];
    let v=s.uv1;
    let h=clamp(v.y*.5+.5,0.,1.);
    let w=abs(v.x);
    let bark=w<.041*(1.-h) && h<.63;
    let seed=spark(tree.xz);
    let side=select(-1.,1.,v.x>0.);
    let id=seed*43.1+side*.84;
    // Construct boughs on each side of the trunk independently. Vary
    // their droop, span and density to break the regular cone profile.
    let far=smoothstep(64.,420.,distance(u.camera.xyz,s.position));
    let frost=spark(floor(v*vec2(101.,212.)+id));
    let mass=value2(v*vec2(7.4,17.)+id);
    let twigs=value2(v*vec2(28.,63.)+id+mass);
    let up=h+w*(.077+.093*seed)+.049*mass;
    let rank=up*(15.+11.*seed)+id;
    let branch=spark(vec2(floor(rank),id));
    let plume=sin(3.141592*fract(rank));
    let opening=.074+.174*spark(tree.zx+.12);
    let skirt=smoothstep(opening-.087,opening+.028,up);
    let tips=pow(max(0.,1.12-up),.783);
    let limit=skirt*tips*(.781+.271*mass)*(.51+.46*branch+.21*plume);
    let needles=(.79+twigs*.43)*limit+(.5-frost)*.135;
    let gap=twigs*.44+.20*plume+.16*mass+frost*.25;
    let silhouette=mix(needles,limit,far);
    if !bark && (w>silhouette || gap<.344-.22*far){discard;}
    let dir=normalize(s.position.xz-tree.xz+vec2(.0001));
    let facing=dot(dir,SUN.xz);
    let light=.33+.54*h+.28*facing+.35*twigs+.27*mass;
    let bough=(.596+.36*plume+.19*frost)*light;
    let tint=mix(vec3(.039,.135,.123),vec3(.237,.308,.143),seed*seed);
    let leaf=tint*bough+vec3(.091,.066,.022)*max(0.,facing+.33)*smoothstep(.15,.93,h);
    let trunk=vec3(.138,.109,.073)*(.64+.42*frost);
    let rgb=select(leaf,trunk,bark && (gap<.41 || limit<.06));
    return vec4(veil(rgb*(.316+.684*cloudShadow(tree.xyz)),s.position),1.);
}
