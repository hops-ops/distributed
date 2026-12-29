// A recessed pool of enamel under a carved tooth or faceted compass.
// Both reliefs are geometry. Marks smaller than a pixel fade into the rim.
var<private> charm_relief:f32;
var<private> charm_light:vec3<f32>;
var<private> charm_metal:f32;
fn trinket(uv:vec2<f32>,level:f32,grade:f32,footprint:f32)->vec3<f32>{
    let code=charm_code(level);
    let master=code>=4;
    let amber=(code&3)==1;
    let fire=select(vec3(.041,.888,.807),vec3(1.,.312,.049),amber);
    let edge=select(vec3(.434,.29,.196),vec3(.978,.602,.161),master);
    let part=round(uv.x);
    let q=vec2((uv.x-part)*2.5,uv.y*2.-1.);
    let d=length(q);
    let aa=clamp(footprint,.009,.172);
    let fine=1.-smoothstep(.032,.151,aa);
    let bevel=1.-smoothstep(.724-aa,.724+aa,d);
    if part==26. {
        let a=atan2(q.y,q.x+.0001);
        let fleck=.5+.5*cos(a*32.+d*15.);
        let inside=.5+.5*sin(11.*q.y+5.*q.x);
        let line=abs(d-.869-.041*sin(8.*a));
        let weave=(1.-smoothstep(.009,.04,line))*fine;
        let rim=edge*grade*(.854+.34*fleck*fine+.45*weave);
        let base=fire*(.071+.083*inside)*grade+vec3(.011,.007,.012);
        charm_metal=.79*(1.-bevel);
        charm_relief=.00071*weave;
        charm_light=fire*bevel*(.059+.072*inside)+rim*(1.-bevel)*select(.146,.5,master);
        return mix(rim,base,bevel);
    }
    if part==27. {
        let y=q.y-.21*q.x;
        let cap=smoothstep(.209-aa,.224+aa,y);
        let band=1.-smoothstep(.021,.074+aa,abs(y-.316));
        let cut=.5+.5*sin(q.x*54.+y*6.);
        let root=(edge+fire*.22)*(.73+fine*cut*.44)+band*vec3(.33,.21,.055);
        let ivory=mix(vec3(.73,.302,.074),vec3(1.,.889,.657),smoothstep(-.68,-.06,y));
        charm_relief=.00056*band;
        charm_metal=cap*.62;
        charm_light=fire*.36+ivory*.3*(1.-cap)+edge*band*.31;
        return mix(ivory,root,cap)*grade;
    }
    let spark=1.-smoothstep(.03,.246,d);
    let point=smoothstep(.39,.721,d);
    charm_metal=.21;
    charm_light=fire*(.52+.21*point)+vec3(.52,.65,.6)*spark;
    return mix(vec3(.19,.908,.88),vec3(.834,1.,1.),spark+point*.62)*grade;
}
