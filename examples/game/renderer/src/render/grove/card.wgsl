// The normal of a corner holds half the side of the picture of a tree, how tall that
// is and a random number. The UV says which corner it is.
// It comes in as the tree itself is lost.
fn arriving(s:VertexOut)->f32{
    return smoothstep(climate.fog.x,climate.fog.y,s.local_normal.x-s.view_position.z);
}
// Nothing of it is drawn before, and none down in the temple.
fn absent(root:vec3<f32>,n:vec3<f32>)->bool{
    return distance(root,u.camera.xyz)+n.x<climate.fog.x || climate.caves[0].z>1.5;
}
// The room of the hero is where the axes begin, and the trees may be a few rooms off.
fn placed(at:vec3<f32>)->vec3<f32>{return at-u.model[3].xyz;}
