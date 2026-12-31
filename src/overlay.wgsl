// SPDX-License-Identifier: AGPL-3.0-or-later

@group(0) @binding(0) var atlas: texture_2d<f32>;
@group(0) @binding(1) var filtering: sampler;
override srgb_target: bool;

struct Pixel {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) color: vec4f,
}

@vertex
fn vertex(@location(0) pos: vec2f, @location(1) uv: vec2f, @location(2) color: vec4f) -> Pixel {
    return Pixel(vec4f(pos, 0.0, 1.0), uv, color);
}

@fragment
fn fragment(pixel: Pixel) -> @location(0) vec4f {
    let c = pixel.color * textureSample(atlas, filtering, pixel.uv);
    if !srgb_target { return c; }

    // egui premultiplies in sRGB. Undo that before linearization and
    // premultiply again for the linear blend performed by the sRGB target.
    let opacity = select(1.0, c.a, c.a > 0.0);
    let rgb = c.rgb / opacity;
    let linear = select(pow((rgb + 0.055) / 1.055, vec3f(2.4)),
                        rgb / 12.92, rgb <= vec3f(0.04045));
    return vec4f(linear * opacity, c.a);
}
