//! Screen-covering LOD grid. One quad, one fragment shader. The shader
//! reproduces the legacy tiling-sprite rule:
//!   snapped = 2^round(log2(zoom)); cell_screen = 80 * zoom / snapped.

use bevy::prelude::*;
use bevy::reflect::TypePath;
use bevy::render::render_resource::{AsBindGroup, ShaderType};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dPlugin};

use crate::constants::{GRID_BG, GRID_CELL, GRID_LINE, GRID_THICKNESS};
use crate::viewport::Viewport;

const SHADER: &str = "shaders/grid.wesl";

#[derive(ShaderType, Clone, Debug)]
pub struct GridParams {
    /// Base board-space cell size (80).
    pub cell: f32,
    /// Half line width as a fraction of a cell (1px / 80px).
    pub half_line: f32,
    pub snapped_zoom: f32,
    pub _pad: f32,
    /// Linear-space background and line colors.
    pub bg: Vec4,
    pub line: Vec4,
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct GridMaterial {
    #[uniform(0)]
    pub params: GridParams,
}

impl Material2d for GridMaterial {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Opaque
    }
}

#[derive(Component)]
pub struct GridQuad;

pub struct GridPlugin;

impl Plugin for GridPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(Material2dPlugin::<GridMaterial>::default())
            .add_systems(Startup, spawn_grid)
            // Follow the same lerped viewport the camera uses this frame.
            .add_systems(Update, update_grid.after(crate::viewport::sync_camera));
    }
}

fn linear(color: Color) -> Vec4 {
    let l = color.to_linear();
    Vec4::new(l.red, l.green, l.blue, l.alpha)
}

fn spawn_grid(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<GridMaterial>>,
) {
    let material = materials.add(GridMaterial {
        params: GridParams {
            cell: GRID_CELL,
            half_line: GRID_THICKNESS * 0.5,
            snapped_zoom: 1.0,
            _pad: 0.0,
            bg: linear(GRID_BG),
            line: linear(GRID_LINE),
        },
    });

    commands.spawn((
        Mesh2d(meshes.add(Rectangle::new(2.0, 2.0))),
        MeshMaterial2d(material.clone()),
        Transform::from_xyz(0.0, 0.0, -100_000.0),
        GridQuad,
    ));
}

fn update_grid(
    viewport: Res<Viewport>,
    mut material_query: Query<&MeshMaterial2d<GridMaterial>, With<GridQuad>>,
    mut transform_query: Query<&mut Transform, With<GridQuad>>,
    mut assets: ResMut<Assets<GridMaterial>>,
) {
    let zoom = viewport.zoom.max(0.0001);
    let snapped = 2.0f32.powf(zoom.log2().round());
    let world = viewport.screen / zoom;

    if let Ok(mut transform) = transform_query.single_mut() {
        let center = viewport.screen_center_board();
        transform.translation.x = center.x;
        transform.translation.y = -center.y;
        // Rectangle::new(2, 2) spans 2x2, so scale by half extents.
        transform.scale = Vec3::new(world.x * 0.5 + 2.0, world.y * 0.5 + 2.0, 1.0);
    }

    if let Ok(handle) = material_query.single_mut() {
        if let Some(mut material) = assets.get_mut(&handle.0) {
            if (material.params.snapped_zoom - snapped).abs() > 0.0001 {
                material.params.snapped_zoom = snapped;
            }
        }
    }
}
