// SPDX-License-Identifier: AGPL-3.0-or-later
struct Frame {
    camera: mat4x4<f32>,
    sun_camera: mat4x4<f32>,
    sun: vec4f,
}
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var shade: texture_depth_2d;
@group(0) @binding(2) var filtering: sampler_comparison;
struct Model {
    @location(0) pos: vec3f,
    @location(1) normal: vec3f,
    @location(2) center: vec3f,
    @location(3) size: vec3f,
    @location(4) yaw: vec2f,
    @location(5) color: vec4f,
}
fn rotate(p:vec3f,yaw:vec2f) -> vec3f {
    return vec3f(dot(p.xz,yaw.yx),p.y,p.z*yaw.y-p.x*yaw.x);
}
fn world(p: Model) -> vec4f {
    return vec4f(p.center + rotate(p.pos*p.size,p.yaw),1.);
}
@vertex fn shadow(p:Model) -> @builtin(position) vec4f {
    return frame.sun_camera*world(p);
}
struct Surface {
    @builtin(position) pos:vec4f,
    @location(0) light:vec3f,
    @location(1) albedo:vec3f,
    @location(2) normal:vec3f,
}
@vertex fn vs(p:Model) -> Surface {
    let v=world(p);
    var out: Surface;
    out.pos=frame.camera*v;
    out.light=(frame.sun_camera*v).xyz;
    out.normal=normalize(rotate(p.normal/p.size,p.yaw));
    out.albedo=pow(p.color.rgb,vec3f(2.2));
    return out;
}
@fragment fn fs(s:Surface) -> @location(0) vec4f {
    let uv=s.light.xy*vec2f(.5,-.5)+.5;
    let texel=1./vec2f(textureDimensions(shade));
    let lambert=max(0.,dot(frame.sun.xyz,s.normal));
    let z=s.light.z-0.00009-0.00032*(1.-lambert);
    var k=0.;
    for(var i=-1;i<=1;i++){
        for(var j=-1;j<=1;j++){
            k+=textureSampleCompareLevel(shade,filtering,uv+vec2f(f32(i),f32(j))*texel,z);
        }
    }
    let lit=mix(1.,k/9.,smoothstep(0.,.04,min(min(uv.x,uv.y),1.-max(uv.x,uv.y))));
    let ambient=vec3f(.45,.51,.61)*(.86+.14*s.normal.y);
    let sunlight=vec3f(.81,.72,.56)*lit*lambert;
    let c=s.albedo*(ambient+sunlight);
    return vec4f(c,1.);
}
