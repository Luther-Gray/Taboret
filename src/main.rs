//! Taboret — a fast, native reference board for artists.
//!
//! The Bevy rewrite keeps the legacy folder save format (`board.json` +
//! `media/`) and the same interaction conventions as the Tauri/PixiJS app.

mod app;
mod board_io;
mod constants;
mod grid;
mod items;
mod layout;
mod media;
mod model;
mod remote_media;
mod state;
mod ui;
mod viewport;

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::window::WindowPlugin;
use bevy_egui::EguiPlugin;

use app::TaboretPlugin;
use grid::GridPlugin;
use ui::BoardUiPlugin;

/// Bevy resolves a relative asset root next to the executable. During
/// development the assets live in the crate root; packaged builds may ship
/// them next to the executable or in the working directory.
fn assets_root() -> String {
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("assets"));
        }
    }
    candidates.push(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets"));
    for candidate in candidates {
        if candidate.is_dir() {
            return candidate.to_string_lossy().into_owned();
        }
    }
    "assets".to_string()
}

fn main() {
    App::new()
        .add_plugins(
            DefaultPlugins
                .set(AssetPlugin {
                    file_path: assets_root(),
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        title: "Taboret".to_string(),
                        resolution: (1280u32, 800u32).into(),
                        ..default()
                    }),
                    close_when_requested: false,
                    ..default()
                }),
        )
        .add_plugins(EguiPlugin::default())
        .add_plugins((GridPlugin, TaboretPlugin, BoardUiPlugin))
        .run();
}
