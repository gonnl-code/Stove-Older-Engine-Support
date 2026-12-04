use super::*;

pub struct UnlitPlugin;

impl Plugin for UnlitPlugin {
    fn build(&self, app: &mut App) {
        use bevy::asset::embedded_asset;
        embedded_asset!(app, "unlit.wgsl");
        app.add_plugins(MaterialPlugin::<Unlit>::default());
    }
}

#[derive(bevy::render::render_resource::AsBindGroup, Asset, Reflect, Clone)]
pub struct Unlit {
    #[texture(0)]
    #[sampler(1)]
    pub texture: Handle<Image>,
    #[uniform(2)]
    pub tint: LinearRgba,
    #[uniform(3)]
    pub alpha_cutoff: f32,
    pub alpha_mode: AlphaMode,
}

impl Default for Unlit {
    fn default() -> Self {
        Self {
            texture: Handle::default(),
            tint: LinearRgba::WHITE,
            alpha_cutoff: -1.0,
            alpha_mode: AlphaMode::Opaque,
        }
    }
}

impl Material for Unlit {
    fn fragment_shader() -> bevy::render::render_resource::ShaderRef {
        "embedded://stove/unlit.wgsl".into()
    }
}
