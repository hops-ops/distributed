// A single model serves every owner. Below three existing appearance
// bits, two select the relief and a third selects the master's trim.
fn charm_code(level:f32)->i32 {
    return i32(fract(level*8.)*8.);
}
fn charm_shown(joint:i32,level:f32)->bool {
    let style=charm_code(level)&3;
    return (style==1 || style==2) && (joint==26 || joint==29 || joint==26+style);
}
