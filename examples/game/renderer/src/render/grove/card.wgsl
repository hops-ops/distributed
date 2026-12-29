// The normal of a corner holds half the side of the picture of a tree, how tall that
// is, and the room in which it stands with a random number behind the point. The UV says
// which corner it is.
// How much is seen of it, which is as much as its room does not show.
fn arriving(n:vec3<f32>)->f32{
    let k=i32(n.z);
    let away=vec2<i32>(round(vec2(u.model[3].x,-u.model[3].z)/40.));
    let there=room_present(vec2(k%ROOMS,k/ROOMS)-ROOMS/2+2+away);
    return 1.-there*there;
}
// The room of the hero is where the axes begin, and the trees may be a few rooms off.
fn placed(at:vec3<f32>)->vec3<f32>{return at-u.model[3].xyz;}
