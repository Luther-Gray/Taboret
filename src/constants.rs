//! All magic numbers from the legacy app, in one place.
//! Values are normative: see TECH_REPORT.md Appendix B.

use bevy::prelude::Color;

pub const PAN_LERP: f32 = 0.25;
pub const ZOOM_WHEEL_STEP: f32 = 1.15;
pub const MIN_ZOOM: f32 = 0.05;
pub const MAX_ZOOM: f32 = 20.0;
pub const PAN_MOVE_THRESHOLD: f32 = 4.0;
pub const PAN_MENU_SUPPRESS_SECS: f32 = 0.120;
pub const FRAME_ALL_PADDING: f32 = 100.0;
pub const FRAME_ALL_MAX_ZOOM: f32 = 1.5;

pub const GRID_CELL: f32 = 80.0;
pub const GRID_THICKNESS: f32 = 2.0;
pub const GRID_BG: Color = Color::srgb(0.078, 0.078, 0.078); // #141414
pub const GRID_LINE: Color = Color::srgb(0.165, 0.165, 0.165); // #2a2a2a

pub const ITEM_DRAG_THRESHOLD: f32 = 3.0;
pub const MARQUEE_MIN: f32 = 4.0;
pub const GIZMO_HANDLE_SIZE: f32 = 10.0;
pub const GIZMO_ROTATE_OFFSET: f32 = 30.0;
pub const GIZMO_HIT_THRESHOLD: f32 = 16.0;
pub const ROTATE_SNAP: f32 = std::f32::consts::PI / 12.0; // 15 degrees
pub const SCALE_MIN: f32 = 0.05;

pub const SELECTION_OUTLINE_COLOR: Color = Color::srgba(0.231, 0.510, 0.965, 0.9); // #3b82f6 @ 90%
pub const SELECTION_OUTLINE_WIDTH: f32 = 2.5;
pub const GIZMO_COLOR: Color = Color::srgb(0.220, 0.741, 0.973); // #38bdf8
pub const GIZMO_HANDLE_FILL: Color = Color::WHITE;
pub const GIZMO_HANDLE_STROKE: Color = Color::srgb(0.008, 0.518, 0.780); // #0284c7
pub const MARQUEE_FILL: Color = Color::srgba(0.231, 0.510, 0.965, 0.15);
pub const MARQUEE_STROKE: Color = Color::srgb(0.376, 0.647, 0.980); // #60a5fa

pub const ARRANGE_SPACING: f32 = 24.0;
pub const DISTRIBUTE_GAP_FLOOR: f32 = 24.0;
pub const GRID_SORT_TOLERANCE: f32 = 40.0;
pub const MAX_IMAGE_DIM: u32 = 4096;
pub const GIF_MAX_FRAMES: usize = 120;
pub const GIF_MIN_DELAY_MS: f32 = 100.0;

pub const TEXT_DEFAULT_WIDTH: f32 = 260.0;
pub const TEXT_DEFAULT_HEIGHT: f32 = 120.0;
pub const TEXT_MIN_WIDTH: f32 = 160.0;
pub const TEXT_MIN_HEIGHT: f32 = 60.0;
pub const TEXT_FONT_SIZE: f32 = 20.0;
pub const TEXT_PADDING: f32 = 12.0;
pub const TEXT_COLOR: &str = "#ffffff";
pub const TEXT_BG: &str = "#252528";
pub const TEXT_BORDER: Color = Color::srgb(0.267, 0.267, 0.298); // #44444c

pub const GROUP_PADDING: f32 = 20.0;
pub const GROUP_TAB_HEIGHT: f32 = 24.0;
pub const GROUP_TAB_PAD_H: f32 = 10.0;
pub const GROUP_TAB_MIN_WIDTH: f32 = 80.0;
pub const GROUP_FILL_ALPHA: f32 = 0.08;
pub const GROUP_STROKE_ALPHA: f32 = 0.40;
pub const GROUP_TAB_ALPHA: f32 = 0.85;
pub const GROUP_PALETTE: [u32; 6] = [0x3b82f6, 0x10b981, 0x8b5cf6, 0xf59e0b, 0xec4899, 0x06b6d4];

pub const TOAST_DURATION_SECS: f64 = 3.0;
pub const TOAST_STALL_SECS: f64 = 10.0;
pub const UNDO_CAP: usize = 100;

pub const BOARD_VERSION: u32 = 1;
pub const DEFAULT_BOARD_NAME: &str = "Untitled Board";
