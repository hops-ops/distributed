// What a piece is made of, by its number. Powder is none of them: it has a
// program of its own, which is `litter.wgsl` in place of all of these.
fn finish(cut:Cut,material:i32)->Finish{
    var c=cut;
    var mouth=vec4(0.,0.,0.,1.);
    if c.paint>=128 && material<26 {
        c.paint-=128;
        if max(c.half.x,c.half.y)<1. {mouth=look_into(&c);}
    }
    var look:Finish;
    switch material {
        case 0,1,3: {look=ashlar(c,material);}
        case 2,8,9: {look=lumber(c,material);}
        case 4,7: {look=polished(c,material);}
        case 5: {look=brick(c);}
        case 6: {look=concrete(c);}
        case 10,11: {look=lining(c,material);}
        case 12: {look=opal(c);}
        case 13,14,15: {look=roofing(c,material);}
        case 17: {look=ceramic(c);}
        case 18: {look=tin(c);}
        case 19: {look=paper(c);}
        case 20: {look=food(c);}
        case 21: {look=leaf(c);}
        case 24: {look=poured(c);}
        case 25: {look=steel(c);}
        case 26,27,28,29,30,31: {look=front(c,material);}
        default: {look=iron(c);}
    }
    look.color*=mouth.w;
    look.tilt+=mouth.xyz;
    return look;
}
fn hides(on:vec2<f32>,thick:f32,pixel:f32)->f32{return 1.;}
