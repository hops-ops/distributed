// Integrate the optical depth once per voxel towards the sun. Layer
// zero also carries the extinction down a vertical column for reflections.
@group(0) @binding(0) var<storage,read_write> density:array<f32>;
@group(0) @binding(1) var<storage,read_write> light:array<u32>;
fn address(p:vec2<i32>,z:u32)->u32{
    let q=vec2<u32>(p+vec2(256))&vec2(255u);
    return q.x+256u*q.y+65536u*z;
}
@compute @workgroup_size(8,8,1)
fn main(@builtin(global_invocation_id) id:vec3<u32>){
    let column=vec2<i32>(id.xy);
    let index=address(column,id.z);
    let amount=density[index];
    var depth=.51*amount;
    var vertical=0.;
    // Sun (-.71695,.4865,.4993), with a 20 m voxel on every axis.
    if amount>.001 || id.z==0u {
        for(var i=id.z+1u;i<24u;i++){
            let ray=vec2(-1.47368,1.02632)*f32(i-id.z);
            depth+=density[address(column+vec2<i32>(round(ray)),i)];
            if id.z==0u {vertical+=density[address(column,i)];}
        }
    }
    let transmission=exp(-.55*depth);
    let indirect=exp(-.132*depth);
    light[index]=pack4x8unorm(vec4(amount,transmission,indirect,1.-exp(-.449*vertical)));
}
