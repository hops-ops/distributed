@group(1) @binding(1) var<uniform> turf:GrassFrame;
@group(1) @binding(2) var<storage,read> blades:array<Blade>;
@group(1) @binding(3) var<storage,read> heads:array<array<vec4<f32>,8>>;
var<private> blade_tint:vec4<f32>;
var<private> blade_normal:vec3<f32>;
var<private> blade_t:f32;

// A ripe stalk sheds an occasional husk in dry weather. Keep its motion
// keyed to that particular culm when the draw order changes. The folded
// hull tumbles in the breeze and disappears back into the canopy.
fn grass_chaff(p:vec3<f32>,light:f32,blade:Blade,axis:vec3<f32>,size:f32)->vec3<f32> {
    let wet = climate.field.z+climate.heat.x+climate.haze.w;
    if size<=0. || wet>=.45 || climate.edge.w>0. || turf.eye.w<=0. {return vec3(0.);}
    let v = unpack4x8unorm(grass_hash((blade.finish & 65535u)^bitcast<u32>(blade.tip.w)));
    let age = fract(climate.field.x*(.067+.06*v.x)+v.y)/.175;
    if age>=1. {return vec3(0.);}
    let wind = normalize(climate.wind.xy+vec2(.001,.002));
    let force = turf.eye.w*(.55+climate.field.y);
    let theta = v.w*6.2831853 + age*(10.+v.z*7.);
    let turn = vec2(-wind.y,wind.x);
    let drift = wind*(.72+v.z)*min(force,1.38)*age + turn*(.16*sin(theta*.47)*age);
    let lift = age*((1.-age)*(2.9+v.z*2.5)-.56+.08*cos(theta));
    let center = blade.root.xyz+blade.tip.xyz+axis*.095+vec3(drift.x,lift,drift.y);
    let pivot = vec3(turn.x,0.,turn.y);
    let spin = vec3(wind.x*sin(theta),cos(theta),wind.y*sin(theta));
    blade_normal = cross(pivot,spin);
    blade_tint = vec4(vec3(.94,.71,.25)*light,0.);
    let extent = size * smoothstep(0.,.11,age) * (1.-smoothstep(.67,1.,age))
        * (1.-smoothstep(.09,.45,wet)) * smoothstep(.06,.54,force) * smoothstep(.17,.62,axis.y);
    return center + (pivot*p.x+spin*(p.y-.013)+blade_normal*p.z)*extent;
}

// The petals of a buttercup, an ox-eye daisy, a head of clover, a poppy and a
// cornflower, and what is in their middle.
const PETALS:array<vec3<f32>,5> = array(vec3(.86,.61,.012),vec3(.78,.79,.76),vec3(.50,.085,.23),
    vec3(.80,.030,.010),vec3(.055,.115,.74));
const HEART:array<vec3<f32>,5> = array(vec3(.60,.47,.03),vec3(.82,.47,.012),vec3(.50,.085,.23),
    vec3(.022,.018,.020),vec3(.10,.035,.27));

// How far a head has given way to a dot of its colour, this far from the eye.
fn grass_dot(reach:f32)->f32 {return smoothstep(8.,11.5,reach);}

// The spike is instanced along the tangent of its parent stem. Its position
// follows even a completely flattened footprint without a second wind solve.
fn grass_spike(p:vec3<f32>,uv:vec2<f32>)->vec3<f32>{
    let blade = blades[arrayLength(&blades)-1u-vertex_instance_index];
    let end = blade.tip.xyz;
    let axis = normalize(vec3(end.x*1.82,end.y-.34*length(end.xz),end.z*1.82));
    let angle = unpack2x16unorm(blade.finish).x*6.2831853;
    let a = normalize(cross(axis,vec3(cos(angle),.015,sin(angle)))+vec3(.00001));
    let b = cross(axis,a);
    let fade = 1.-grass_dot(length(u.camera.xyz-blade.root.xyz));
    let size = (.98+.27*cos(angle*3.))*clamp(-blade.root.w/.0029,0.,1.)*fade;
    blade_t = 1.;
    let form = u32(blade.tip.w);
    if uv.y<0. {return grass_chaff(p,uv.x,blade,axis,select(size,0.,form>2u));}
    let flower = heads[u32(uv.y)][form];
    let transverse = a*flower.x+b*flower.z;
    let there = blade.root.xyz+end+(transverse+axis*flower.y)*size;
    if form>2u {
        // A ball of florets, or petals round a shallow cup.
        blade_normal = normalize(select(axis*.012-transverse*.45,transverse+axis*(flower.y-.009),form==5u));
        blade_tint = vec4(select(PETALS[form-3u],HEART[form-3u],flower.w<0.)*abs(flower.w),-1.);
        return there;
    }
    blade_normal = normalize(transverse+axis*.004);
    let shell = select(select(vec3(.88,.67,.29),vec3(.75,.43,.19),form==1u),vec3(.66,.61,.275),form==2u);
    let hull = mix(blade.pigment.rgb,shell,.60);
    blade_t = .83+.17*min(1.,flower.y*7.7);
    blade_tint = vec4(hull*flower.w,0.);
    return there;
}

// The root is fixed to its triangle. Curl increases toward the tip. The
// edge turns around the tangent, with a small view bias at grazing angles.
fn deform(p:vec3<f32>,n:vec3<f32>,uv:vec2<f32>)->vec3<f32> {
    if p.y>=0. {return grass_spike(p,uv);}
    let blade = blades[turf.starts[u32(p.x)] + vertex_instance_index];
    let reach = length(u.camera.xyz-blade.root.xyz);
    var t = grass_row(uv.y,reach,vec3(turf.near_end,turf.middle_end,turf.far_end));
    let tip = blade.tip.xyz;
    // From further off, a flower is a dot on its stem, then a dot.
    let dot_size = select(0.,grass_dot(reach),blade.root.w<0. && blade.tip.w>2.5);
    let head = dot_size>0. && (uv.y>=.75 || reach>=turf.middle_end);
    if dot_size>0. && uv.y<1. && (head || uv.y>=.5) {t = 1.-min(.3,8.*abs(blade.root.w)/length(tip));}
    // Light gets down to the foot of a short one.
    blade_t = mix(1.,t,.5+.5*smoothstep(.07,.16,length(tip)));
    let bow = length(tip.xz)*.34;
    let shape = vec3(tip.x*(.18+.82*t),tip.y+bow*(1.-t),tip.z*(.18+.82*t));
    let tangent = normalize(vec3(tip.x*(.18+1.64*t),tip.y+bow*(1.-2.*t),tip.z*(.18+1.64*t)));
    let finish = unpack2x16unorm(blade.finish);
    let azimuth = finish.x*6.2831853 + select(blade.tip.w,0.,blade.root.w<0.)*t;
    let axis = vec3(-sin(azimuth),0.,cos(azimuth));
    let edge = normalize(axis - tangent*dot(tangent,axis) + vec3(.00001));
    let view = normalize(u.camera.xyz-blade.root.xyz+vec3(.00001));
    let side = cross(tangent,view);
    let flat = side / max(.001,length(side));
    let align = dot(edge,flat);
    let lateral = edge + flat * select(-1.,1.,align>=0.) * (.52-.50*abs(align));
    var profile = select((1.-t)*(.90+.97*t),1.-t*.2,blade.root.w<0.);
    if head {profile = mix(profile,select(5.,9.,blade.tip.w==6.),dot_size);}
    let offset = lateral * abs(blade.root.w) * profile * uv.x;
    blade_normal = normalize(cross(edge,tangent)+edge*(uv.x*.32));
    // The last green stays at the crown. Dry tips become a pale, fibrous
    // buff while the sheaths near the soil weather to a darker umber.
    let dry = finish.y;
    let bleaching = smoothstep(.68,1.39,t+dry*.78)*dry;
    let value = dot(blade.pigment,vec3(.39,.51,.10));
    let paper = value*vec3(1.68,1.29,.72);
    let sheath = mix(vec3(1.),vec3(.84,.54,.39),dry*(1.-t)*(1.-t));
    let pigment = mix(blade.pigment*sheath,paper,bleaching*.85);
    blade_tint = vec4(pigment,1.-smoothstep(3.,14.,reach));
    if head {blade_tint = vec4(mix(pigment,PETALS[u32(blade.tip.w)-3u],dot_size),-1.);}
    return blade.root.xyz + shape*t + offset;
}

fn shade(s:VertexOut,base:vec4<f32>)->vec4<f32>{
    let t = s.uv.y;
    let side = abs(s.uv.x);
    let V = normalize(u.camera.xyz-s.position);
    // The moon takes over from the sun, as in atmosphere.rs.
    let L = select(climate.sun.xyz,climate.moon.xyz,climate.moon.w>.55);
    var N = normalize(s.local_normal);
    if dot(N,V)<0. {N = -N;}
    // Sky light, self-occlusion and a thin translucent margin. Preserve
    // the soil's directional shadows from architecture, rocks and actors.
    let occlusion = .20 + .80*smoothstep(.0,.75,t);
    let diffuse = .27+.73*max(0.,dot(N,L));
    let through = max(0.,dot(-N,L));
    let rim = pow(max(0.,dot(-V,L)),5.);
    let gleam = pow(max(0.,dot(N,normalize(V+L+vec3(.00001)))),19.);
    let sky = mix(vec3(.022,.048,.094),vec3(.26,.365,.45),skylight());
    let evening = 1.-climate.sun.w;
    let day = climate.solar.w;
    var shadow = 1.;
    if RECEIVE_SHADOW {
        for(var i=0u;i<light_count();i++){
            if u.shadow_params[i].x>0. {
                shadow *= shadow_visibility(i,s.position,vec3(0.,1.,0.));
            }
        }
    }
    // Weak enough that a meadow at night is as dark as the stones around it.
    let beam = (day*climate.solar.rgb + evening*climate.optics.w*vec3(.10,.11,.16))*shadow;
    let scatter = vec3(1.18,1.,.50)*through*(.54+rim*.68);
    let spine = 1.-smoothstep(.005,.15,side);
    let edge = smoothstep(.76,.99,side);
    let detail = max(s.color.a,0.)*(.20*edge+.16*spine-.09*side);
    let tip = select(mix(vec3(.61,.68,.60),vec3(1.24,1.14,.84),t),vec3(1.),s.color.a<0.);
    let body = s.color.rgb * tip * (1.+detail);
    let indirect = sky*(.87+.25*max(N.y,0.)) + climate.optics.x*.6;
    // Blades throw the light on to one another, so the shaded side is not dark.
    var fires = vec3(0.);
    for(var i=0u;i<light_count();i++){
        if light_type(i)!=1. || all(u.light_color[i].rgb<=vec3(0.)) {continue;}
        let way = u.light_position[i].xyz-s.position;
        let far = length(way);
        let fades = saturate(1.-pow(far/u.light_params[i].x,4.));
        fires += u.light_color[i].rgb*(over_rim(i,s.position)*fades*fades/max(far*far,.01)*(.3+.7*abs(dot(N,way/max(far,.01)))));
    }
    let light = .31830989*fires + 1.35*indirect + beam * (1.25*diffuse + 1.5*scatter + vec3(.40,.36,.22));
    let wax = (gleam*(.031+.057*climate.haze.w)+.036*rim*edge) * beam;
    // The game targets an unorm canvas. Convert the leaf radiance here
    // before it goes over into the display-space valley fog.
    let color = max((body*light + wax)*occlusion*paw_shade(s.position), vec3(0.));
    let leaf = vec4(select(12.92*color,1.055*pow(color,vec3(1./2.4))-.055,color>vec3(.0031308)),1.);
    let fog = smoothstep(turf.fog.x,turf.fog.y,-s.view_position.z);
    if fog<=0. {return leaf;}
    return vec4(mix(leaf.rgb,air_at(s.position,turf.fog.y),fog),1.);
}
