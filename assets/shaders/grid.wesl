//! Infinite LOD grid. One full-viewport quad, one fragment shader.
//!
//! The fragment stage only consumes the standard mesh2d `world_position`
//! varying (location 0); the other varyings are left unconsumed.

@if(SRGB_OUTPUT)
import bevy_render::color_operations::linear_to_srgb;

struct GridInput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
}

struct GridParams {
    cell: f32,
    half_line: f32,
    snapped_zoom: f32,
    _pad: f32,
    bg: vec4<f32>,
    line: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: GridParams;

@fragment
fn fragment(in: GridInput) -> @location(0) vec4<f32> {
    // Board space is y-down; Bevy world space is y-up.
    let board = vec2<f32>(in.world_position.x, -in.world_position.y);
    let spacing = params.cell / params.snapped_zoom;
    let p = board / spacing;
    let fw = fwidth(p);
    let nearest = abs(fract(p + vec2<f32>(0.5)) - vec2<f32>(0.5));
    let dist = min(nearest.x / max(fw.x, 1e-6), nearest.y / max(fw.y, 1e-6));
    let alpha = 1.0 - smoothstep(params.half_line, params.half_line + 1.0, dist);
    var color = mix(params.bg.rgb, params.line.rgb, alpha);
@if(SRGB_OUTPUT)
    color = linear_to_srgb(color);
    return vec4<f32>(color, 1.0);
}
