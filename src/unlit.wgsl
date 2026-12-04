#import bevy_pbr::forward_io::VertexOutput

@group(2) @binding(0) var texture: texture_2d<f32>;
@group(2) @binding(1) var tsampler: sampler;
@group(2) @binding(2) var<uniform> tint: vec4<f32>;
@group(2) @binding(3) var<uniform> alpha_cutoff: f32;

@fragment
fn fragment(
    mesh: VertexOutput,
) -> @location(0) vec4<f32> {
    let base = textureSample(texture, tsampler, mesh.uv) * tint;
    if alpha_cutoff >= 0.0 && base.a < alpha_cutoff {
        discard;
    }
    let n = normalize(mesh.world_normal);
    let light = dot(n, normalize(vec3<f32>(0.45, 0.85, 0.35))) * 0.5 + 0.5;
    let shade = mix(0.62, 1.05, light);
    return vec4<f32>(base.rgb * shade, base.a);
}
