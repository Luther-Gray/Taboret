//! Serializable board model. This is the on-disk contract: do not break it.

use bevy::prelude::*;
use serde::{Deserialize, Serialize, Serializer};
use std::path::PathBuf;

use crate::constants::*;

// ---------------------------------------------------------------------------
// Rounding helpers: JS Taboret writes ints for positions/sizes and 4dp for
// scales/rotation/zoom. Keep byte-compatible semantics.
// ---------------------------------------------------------------------------

fn ser_round_i64<S: Serializer>(v: &f32, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_i64(v.round() as i64)
}

fn ser_fixed4<S: Serializer>(v: &f32, s: S) -> Result<S::Ok, S::Error> {
    let rounded = (v * 10000.0).round() / 10000.0;
    s.serialize_f32(rounded)
}

fn default_version() -> u32 {
    BOARD_VERSION
}
fn default_scale() -> f32 {
    1.0
}
fn default_z() -> i32 {
    1
}
fn default_zoom() -> f32 {
    1.0
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PanRecord {
    pub x: i32,
    pub y: i32,
}

/// A single item as stored in `board.json`. The entity that owns this
/// component also owns the view (sprite / text children). `x`/`y` are the
/// CENTER of the item, in board coordinates (y-down).
#[derive(Component, Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ItemRecord {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(serialize_with = "ser_round_i64")]
    pub x: f32,
    #[serde(serialize_with = "ser_round_i64")]
    pub y: f32,
    #[serde(serialize_with = "ser_round_i64")]
    pub width: f32,
    #[serde(serialize_with = "ser_round_i64")]
    pub height: f32,
    #[serde(
        default = "default_scale",
        rename = "scaleX",
        serialize_with = "ser_fixed4"
    )]
    pub scale_x: f32,
    #[serde(
        default = "default_scale",
        rename = "scaleY",
        serialize_with = "ser_fixed4"
    )]
    pub scale_y: f32,
    #[serde(default, serialize_with = "ser_fixed4")]
    pub rotation: f32,
    #[serde(default, rename = "flipH")]
    pub flip_h: bool,
    #[serde(default, rename = "flipV")]
    pub flip_v: bool,
    #[serde(default = "default_z", rename = "zIndex")]
    pub z_index: i32,
    #[serde(default, rename = "groupId")]
    pub group_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, rename = "fontSize", skip_serializing_if = "Option::is_none")]
    pub font_size: Option<f32>,
    #[serde(default, rename = "textColor", skip_serializing_if = "Option::is_none")]
    pub text_color: Option<String>,
    #[serde(default, rename = "bgColor", skip_serializing_if = "Option::is_none")]
    pub bg_color: Option<String>,
}

#[derive(Component, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GroupRecord {
    pub id: String,
    #[serde(default = "default_group_title")]
    pub title: String,
    #[serde(default)]
    pub color: u32,
}

fn default_group_title() -> String {
    "Group".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardFile {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_board_name")]
    pub name: String,
    #[serde(default)]
    pub pan: PanRecord,
    #[serde(default = "default_zoom")]
    pub zoom: f32,
    #[serde(default)]
    pub items: Vec<ItemRecord>,
    #[serde(default)]
    pub groups: Vec<GroupRecord>,
}

fn default_board_name() -> String {
    DEFAULT_BOARD_NAME.to_string()
}

impl Default for BoardFile {
    fn default() -> Self {
        Self {
            version: BOARD_VERSION,
            name: DEFAULT_BOARD_NAME.to_string(),
            pan: PanRecord::default(),
            zoom: 1.0,
            items: Vec::new(),
            groups: Vec::new(),
        }
    }
}

impl ItemRecord {
    pub fn new_image(id: String, filename: String, x: f32, y: f32, w: f32, h: f32, z: i32) -> Self {
        Self {
            id,
            kind: "image".into(),
            file: Some(filename),
            x,
            y,
            width: w,
            height: h,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            z_index: z,
            group_id: None,
            text: None,
            font_size: None,
            text_color: None,
            bg_color: None,
        }
    }

    pub fn new_video(id: String, filename: String, x: f32, y: f32, w: f32, h: f32, z: i32) -> Self {
        Self {
            id,
            kind: "video".into(),
            file: Some(filename),
            x,
            y,
            width: w,
            height: h,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            z_index: z,
            group_id: None,
            text: None,
            font_size: None,
            text_color: None,
            bg_color: None,
        }
    }

    pub fn new_text(id: String, x: f32, y: f32, text: String, z: i32) -> Self {
        Self {
            id: id.clone(),
            kind: "text".into(),
            file: Some(format!("note_{id}.txt")),
            x,
            y,
            width: TEXT_DEFAULT_WIDTH,
            height: TEXT_DEFAULT_HEIGHT,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation: 0.0,
            flip_h: false,
            flip_v: false,
            z_index: z,
            group_id: None,
            text: Some(text),
            font_size: Some(TEXT_FONT_SIZE),
            text_color: Some(TEXT_COLOR.into()),
            bg_color: Some(TEXT_BG.into()),
        }
    }

    /// Axis-aligned bounds (top-left), ignoring rotation — matches JS.
    pub fn bounds(&self) -> Bounds {
        Bounds {
            x: self.x - self.width * self.scale_x / 2.0,
            y: self.y - self.height * self.scale_y / 2.0,
            w: self.width * self.scale_x,
            h: self.height * self.scale_y,
        }
    }

    pub fn is_text(&self) -> bool {
        self.kind == "text"
    }
    pub fn is_video(&self) -> bool {
        self.kind == "video"
    }
    pub fn is_image(&self) -> bool {
        self.kind == "image"
    }

    pub fn font_size(&self) -> f32 {
        self.font_size.unwrap_or(TEXT_FONT_SIZE)
    }
    pub fn text_content(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }
    pub fn text_color_value(&self) -> Color {
        parse_hex_color(self.text_color.as_deref().unwrap_or(TEXT_COLOR))
    }
    pub fn bg_color_value(&self) -> Color {
        parse_hex_color(self.bg_color.as_deref().unwrap_or(TEXT_BG))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Bounds {
    /// top-left
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Bounds {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> Vec2 {
        Vec2::new(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    pub fn intersects(&self, other: &Bounds) -> bool {
        !(self.right() < other.x
            || self.x > other.right()
            || self.bottom() < other.y
            || self.y > other.bottom())
    }
}

pub fn parse_hex_color(s: &str) -> Color {
    let s = s.trim().trim_start_matches('#');
    let parse = |i: usize| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(255);
    if s.len() >= 6 {
        Color::srgb_u8(parse(0), parse(2), parse(4))
    } else {
        Color::WHITE
    }
}

pub fn group_color_u32(color: u32) -> Color {
    Color::srgb_u8(
        ((color >> 16) & 0xff) as u8,
        ((color >> 8) & 0xff) as u8,
        (color & 0xff) as u8,
    )
}

pub fn group_color_for_index(idx: usize) -> u32 {
    GROUP_PALETTE[idx % GROUP_PALETTE.len()]
}

/// `${prefix}_${ms}_${base36(6)}` — kept because it is embedded in saved note filenames.
pub fn generate_id(prefix: &str) -> String {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut n = fastrand::u64(..);
    let mut suffix = String::with_capacity(6);
    for _ in 0..6 {
        suffix.push(ALPHABET[(n % 36) as usize] as char);
        n /= 36;
    }
    format!("{prefix}_{ms}_{suffix}")
}

pub fn timestamp_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Best-effort text card measurement matching the legacy layout. The engine
/// remeasures glyphs independently; these numbers drive the card and bounds.
pub fn measure_text(text: &str, font_size: f32, wrap_width: f32) -> Vec2 {
    let avg_char_w = (font_size * 0.55).max(1.0);
    let per_line = ((wrap_width.max(1.0)) / avg_char_w).floor().max(1.0) as usize;
    let mut lines = 0usize;
    for raw in text.split('\n') {
        let chars = raw.chars().count();
        lines += ((chars.max(1) + per_line - 1) / per_line).max(1);
    }
    let line_h = font_size * 1.32;
    Vec2::new(
        (text.lines().map(|l| l.chars().count()).max().unwrap_or(1) as f32 * avg_char_w)
            .min(wrap_width),
        lines.max(1) as f32 * line_h,
    )
}

/// Recompute a text item's card size after an edit. Mirrors JS behavior:
/// width wraps at the current card width, minimum 160x60.
pub fn resize_text_item(rec: &mut ItemRecord) {
    let font_size = rec.font_size();
    let wrap = (rec.width - TEXT_PADDING * 2.0).max(40.0);
    let measured = measure_text(rec.text_content(), font_size, wrap);
    rec.width = (measured.x + TEXT_PADDING * 2.0)
        .max(TEXT_MIN_WIDTH)
        .min(rec.width.max(TEXT_MIN_WIDTH));
    rec.height = (measured.y + TEXT_PADDING * 2.0).max(TEXT_MIN_HEIGHT);
}

pub fn sanitize_media_filename(name: &str) -> String {
    std::path::Path::new(name)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| "media_item".to_string())
}

pub fn mime_from_extension(path: &PathBuf) -> String {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "m4v" => "video/x-m4v",
        "webm" => "video/webm",
        "ogg" | "ogv" => "video/ogg",
        _ => "application/octet-stream",
    }
    .to_string()
}

pub fn extension_from_mime(mime: &str) -> &'static str {
    if mime.contains("png") {
        "png"
    } else if mime.contains("gif") {
        "gif"
    } else if mime.contains("webp") {
        "webp"
    } else if mime.contains("avif") {
        "avif"
    } else if mime.contains("svg") {
        "svg"
    } else if mime.contains("mp4") {
        "mp4"
    } else if mime.contains("quicktime") {
        "mov"
    } else if mime.contains("webm") {
        "webm"
    } else if mime.contains("ogg") {
        "ogv"
    } else {
        "jpg"
    }
}
