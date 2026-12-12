//! Viewport/camera math, ported verbatim from board.js.
//! Board space is y-down (the saved format's convention); Bevy world is y-up,
//! so rendering converts with `board_to_bevy` (x, -y).

use bevy::prelude::*;

use crate::constants::*;
use crate::model::Bounds;

#[derive(Resource, Debug)]
pub struct Viewport {
    pub pan: Vec2,
    pub pan_target: Vec2,
    pub zoom: f32,
    pub zoom_target: f32,
    pub screen: Vec2,
    /// > 0 while a pan just ended; suppresses the context menu (120ms).
    pub menu_suppress: f32,
    pub initialized: bool,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            pan: Vec2::ZERO,
            pan_target: Vec2::ZERO,
            zoom: 1.0,
            zoom_target: 1.0,
            screen: Vec2::new(1280.0, 720.0),
            menu_suppress: 0.0,
            initialized: false,
        }
    }
}

impl Viewport {
    pub fn ensure_initialized(&mut self, screen: Vec2) {
        self.screen = screen.max(Vec2::ONE);
        if !self.initialized {
            self.pan = screen / 2.0;
            self.pan_target = self.pan;
            self.initialized = true;
        }
    }

    pub fn board_to_screen(&self, board: Vec2) -> Vec2 {
        self.pan + board * self.zoom
    }

    pub fn screen_to_board(&self, screen: Vec2) -> Vec2 {
        (screen - self.pan) / self.zoom
    }

    pub fn screen_center_board(&self) -> Vec2 {
        self.screen_to_board(self.screen / 2.0)
    }

    pub fn lerp_tick(&mut self, dt: f32) -> bool {
        // Legacy ticked at the display rate with a fixed 0.25 factor. Make it
        // frame-rate independent while keeping the 60Hz feel.
        let factor = 1.0 - (1.0 - PAN_LERP).powf((dt * 60.0).clamp(0.0, 4.0));
        let old = (self.pan, self.zoom);
        self.pan += (self.pan_target - self.pan) * factor;
        self.zoom += (self.zoom_target - self.zoom) * factor;
        if self.menu_suppress > 0.0 {
            self.menu_suppress = (self.menu_suppress - dt).max(0.0);
        }
        let changed =
            (self.pan - old.0).length_squared() > 0.0001 || (self.zoom - old.1).abs() > 0.00001;
        if !changed {
            // Snap when close to avoid endless subpixel redraws.
            if (self.pan_target - self.pan).length_squared() < 0.0025 {
                self.pan = self.pan_target;
            }
            if (self.zoom_target - self.zoom).abs() < 0.0001 {
                self.zoom = self.zoom_target;
            }
        }
        changed
    }

    /// Zoom by `steps` wheel notches (positive = in), anchored under the
    /// cursor. Fractional steps keep trackpad scrolling smooth.
    pub fn zoom_by(&mut self, mouse: Vec2, steps: f32) {
        if steps.abs() < 0.001 {
            return;
        }
        let delta = ZOOM_WHEEL_STEP.powf(steps);
        let new_zoom = (self.zoom_target * delta).clamp(MIN_ZOOM, MAX_ZOOM);
        if (new_zoom - self.zoom_target).abs() > 0.0001 {
            let factor = new_zoom / self.zoom_target;
            self.pan_target = mouse - (mouse - self.pan_target) * factor;
            self.zoom_target = new_zoom;
        }
    }

    pub fn frame_all(&mut self, bounds: Option<Bounds>) {
        match bounds {
            Some(b) if b.w > 0.0 && b.h > 0.0 => {
                let screen_w = (self.screen.x - FRAME_ALL_PADDING * 2.0).max(1.0);
                let screen_h = (self.screen.y - FRAME_ALL_PADDING * 2.0).max(1.0);
                let scale_x = screen_w / b.w;
                let scale_y = screen_h / b.h;
                let target_zoom = FRAME_ALL_MAX_ZOOM.min(MIN_ZOOM.max(scale_x.min(scale_y)));
                let center = b.center();
                self.zoom_target = target_zoom;
                self.pan_target = self.screen / 2.0 - center * target_zoom;
            }
            _ => {
                self.zoom_target = 1.0;
                self.pan_target = self.screen / 2.0;
            }
        }
    }

    pub fn set_viewport(&mut self, pan: Vec2, zoom: f32) {
        self.pan = pan;
        self.pan_target = pan;
        if zoom > 0.0 {
            self.zoom = zoom;
            self.zoom_target = zoom;
        }
    }

    pub fn suppress_menu(&mut self) {
        self.menu_suppress = PAN_MENU_SUPPRESS_SECS;
    }
}

/// Keep the 2D camera in sync with the viewport resource every frame.
pub fn sync_camera(
    mut viewport: ResMut<Viewport>,
    window: Single<&Window>,
    mut camera: Single<(&mut Transform, &mut Projection), With<Camera2d>>,
    time: Res<Time>,
) {
    let screen = Vec2::new(window.width(), window.height());
    viewport.ensure_initialized(screen);
    viewport.screen = screen;
    viewport.lerp_tick(time.delta_secs());

    let center = viewport.screen_center_board();
    let (transform, projection) = &mut *camera;
    transform.translation.x = center.x;
    transform.translation.y = -center.y;
    transform.translation.z = 0.0;
    if let Projection::Orthographic(ortho) = &mut **projection {
        ortho.scale = 1.0 / viewport.zoom.max(MIN_ZOOM);
        ortho.near = -1_000_000.0;
        ortho.far = 1_000_000.0;
    }
}
