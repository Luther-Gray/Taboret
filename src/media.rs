//! Background media pipeline. Decoding, GIF compositing, resizing and remote
//! fetches all happen off the main thread; only `Image` insertion touches the
//! render world. No base64 anywhere.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use crossbeam_channel::{Receiver, Sender};

use crate::constants::*;
use crate::model::{mime_from_extension, sanitize_media_filename, timestamp_ms};
use crate::remote_media;
use crate::state::ToastKind;

static BATCH_ID: AtomicU64 = AtomicU64::new(1);

pub struct DecodedMedia {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<Image>,
    pub delays: Vec<f32>,
    /// Real on-disk copy that saving can use (original file or temp file).
    pub source_path: PathBuf,
}

pub struct ImportedMedia {
    pub decoded: DecodedMedia,
    /// Item center in board coordinates.
    pub position: Vec2,
    pub suggested_file: String,
}

pub enum LoadEvent {
    BoardMedia {
        generation: u64,
        item_id: String,
        result: Result<DecodedMedia, String>,
    },
    Import {
        generation: u64,
        batch_id: u64,
        index: usize,
        total: usize,
        display_name: String,
        result: Result<ImportedMedia, String>,
    },
    Video {
        generation: u64,
        batch_id: u64,
        index: usize,
        total: usize,
        position: Vec2,
        source: PathBuf,
        suggested_file: String,
    },
    Remote {
        generation: u64,
        display_name: String,
        position: Vec2,
        /// When a clipboard URL fails, the legacy app falls back to a text note.
        clipboard_text: Option<String>,
        result: Result<ImportedMedia, String>,
    },
    Notice(String, ToastKind),
}

struct PathJob {
    generation: u64,
    item_id: String,
    path: PathBuf,
    mime: String,
}

#[derive(Resource)]
pub struct Loader {
    job_tx: Sender<PathJob>,
    event_tx: Sender<LoadEvent>,
    pub event_rx: Receiver<LoadEvent>,
}

impl Loader {
    pub fn new() -> Self {
        let (job_tx, job_rx) = crossbeam_channel::unbounded::<PathJob>();
        let (event_tx, event_rx) = crossbeam_channel::unbounded::<LoadEvent>();

        for worker_idx in 0..4 {
            let job_rx = job_rx.clone();
            let event_tx = event_tx.clone();
            std::thread::Builder::new()
                .name(format!("taboret-media-{worker_idx}"))
                .spawn(move || {
                    while let Ok(job) = job_rx.recv() {
                        let result = decode_file(&job.path, &job.mime);
                        let _ = event_tx.send(LoadEvent::BoardMedia {
                            generation: job.generation,
                            item_id: job.item_id,
                            result,
                        });
                    }
                })
                .expect("spawn media worker");
        }

        Self {
            job_tx,
            event_tx,
            event_rx,
        }
    }

    pub fn load_board_item(&self, generation: u64, item_id: String, path: PathBuf) {
        let mime = mime_from_extension(&path);
        let _ = self.job_tx.send(PathJob {
            generation,
            item_id,
            path,
            mime,
        });
    }

    /// Import a file list on a dedicated thread so the batch layout stays in
    /// order (the grid position depends on each decoded image's size).
    pub fn import_files(
        &self,
        paths: Vec<PathBuf>,
        drop_pos: Vec2,
        generation: u64,
    ) -> Option<u64> {
        if paths.is_empty() {
            return None;
        }
        let batch_id = BATCH_ID.fetch_add(1, Ordering::Relaxed);
        let event_tx = self.event_tx.clone();
        let total = paths.len();
        let max_cols = (total as f32).sqrt().ceil() as usize;
        std::thread::Builder::new()
            .name("taboret-import-batch".into())
            .spawn(move || {
                let spacing = ARRANGE_SPACING;
                let mut cur_x = drop_pos.x;
                let mut cur_y = drop_pos.y;
                let mut row_max_h: f32 = 0.0;
                let mut col = 0usize;

                for (index, path) in paths.into_iter().enumerate() {
                    let display = path
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| format!("Item {}", index + 1));
                    let mime = mime_from_extension(&path);
                    if mime.starts_with("video/") {
                        // Playback is postponed in v1, but keep the reference
                        // (and its source file) so saving round-trips it.
                        let width = 640.0;
                        let height = 360.0;
                        let position = Vec2::new(cur_x + width / 2.0, cur_y + height / 2.0);
                        cur_x += width + spacing;
                        row_max_h = row_max_h.max(height);
                        col += 1;
                        if col >= max_cols {
                            col = 0;
                            cur_x = drop_pos.x;
                            cur_y += row_max_h + spacing;
                            row_max_h = 0.0;
                        }
                        let original = sanitize_media_filename(&display);
                        let _ = event_tx.send(LoadEvent::Video {
                            generation,
                            batch_id,
                            index,
                            total,
                            position,
                            source: path,
                            suggested_file: format!("media/{}_{}", timestamp_ms(), original),
                        });
                        continue;
                    }
                    let result = decode_file(&path, &mime).and_then(|decoded| {
                        let original = sanitize_media_filename(&display);
                        let suggested = format!("media/{}_{}", timestamp_ms(), original);
                        let position = Vec2::new(
                            cur_x + decoded.width as f32 / 2.0,
                            cur_y + decoded.height as f32 / 2.0,
                        );
                        cur_x += decoded.width as f32 + spacing;
                        row_max_h = row_max_h.max(decoded.height as f32);
                        col += 1;
                        if col >= max_cols {
                            col = 0;
                            cur_x = drop_pos.x;
                            cur_y += row_max_h + spacing;
                            row_max_h = 0.0;
                        }
                        Ok(ImportedMedia {
                            decoded,
                            position,
                            suggested_file: suggested,
                        })
                    });
                    let _ = event_tx.send(LoadEvent::Import {
                        generation,
                        batch_id,
                        index,
                        total,
                        display_name: display,
                        result,
                    });
                }
            })
            .expect("spawn import batch");
        Some(batch_id)
    }

    pub fn import_remote_with(
        &self,
        url: String,
        position: Vec2,
        clipboard_text: Option<String>,
        generation: u64,
    ) {
        let event_tx = self.event_tx.clone();
        std::thread::Builder::new()
            .name("taboret-remote-import".into())
            .spawn(move || {
                let display = format!("web link {}", truncate_url(&url));
                let result = remote_media::fetch_remote_media(url).and_then(|remote| {
                    let temp_dir = temp_media_dir();
                    let _ = std::fs::create_dir_all(&temp_dir);
                    let temp_name = format!("{}_{}", timestamp_ms(), remote.filename);
                    let temp_path = temp_dir.join(&temp_name);
                    std::fs::write(&temp_path, &remote.bytes)
                        .map_err(|e| format!("Could not cache downloaded media: {e}"))?;
                    let decoded = decode_bytes(&remote.bytes, &remote.mime).map_err(|e| {
                        let _ = std::fs::remove_file(&temp_path);
                        e
                    })?;
                    Ok(ImportedMedia {
                        decoded,
                        position,
                        suggested_file: format!("media/{}", remote.filename),
                    })
                });
                let _ = event_tx.send(LoadEvent::Remote {
                    generation,
                    display_name: display,
                    position,
                    clipboard_text,
                    result,
                });
            })
            .expect("spawn remote import");
    }

    /// Clipboard: prefer an image, then a URL, then report the miss (L1).
    pub fn paste_clipboard(&self, position: Vec2, generation: u64) {
        let event_tx = self.event_tx.clone();
        std::thread::Builder::new()
            .name("taboret-clipboard".into())
            .spawn(move || {
                let mut clipboard = match arboard::Clipboard::new() {
                    Ok(c) => c,
                    Err(e) => {
                        let _ = event_tx.send(LoadEvent::Notice(
                            format!("Could not read clipboard: {e}"),
                            ToastKind::Error,
                        ));
                        return;
                    }
                };

                if let Ok(img) = clipboard.get_image() {
                    let temp_dir = temp_media_dir();
                    let _ = std::fs::create_dir_all(&temp_dir);
                    let name = format!("paste_{}.png", timestamp_ms());
                    let path = temp_dir.join(&name);
                    if let Err(e) = image::save_buffer(
                        &path,
                        &img.bytes,
                        img.width as u32,
                        img.height as u32,
                        image::ColorType::Rgba8,
                    ) {
                        let _ = event_tx.send(LoadEvent::Notice(
                            format!("Could not cache clipboard image: {e}"),
                            ToastKind::Error,
                        ));
                        return;
                    }
                    let result = decode_file(&path, "image/png").map(|decoded| ImportedMedia {
                        decoded,
                        position,
                        suggested_file: format!("media/{name}"),
                    });
                    let _ = event_tx.send(LoadEvent::Import {
                        generation,
                        batch_id: 0,
                        index: 0,
                        total: 1,
                        display_name: name,
                        result,
                    });
                    return;
                }

                match clipboard.get_text() {
                    Ok(text) if text.starts_with("http://") || text.starts_with("https://") => {
                        let url = text.trim().to_string();
                        let display = format!("web link {}", truncate_url(&url));
                        let result =
                            remote_media::fetch_remote_media(url.clone()).and_then(|remote| {
                                let temp_dir = temp_media_dir();
                                let _ = std::fs::create_dir_all(&temp_dir);
                                let temp_name = format!("{}_{}", timestamp_ms(), remote.filename);
                                let temp_path = temp_dir.join(&temp_name);
                                std::fs::write(&temp_path, &remote.bytes).map_err(|e| {
                                    format!("Could not cache downloaded media: {e}")
                                })?;
                                let decoded = decode_bytes(&remote.bytes, &remote.mime)?;
                                Ok(ImportedMedia {
                                    decoded,
                                    position,
                                    suggested_file: format!("media/{}", remote.filename),
                                })
                            });
                        let _ = event_tx.send(LoadEvent::Remote {
                            generation,
                            display_name: display,
                            position,
                            clipboard_text: Some(url),
                            result,
                        });
                    }
                    Ok(_) => {
                        let _ = event_tx.send(LoadEvent::Notice(
                            "Clipboard has no image or image URL".to_string(),
                            ToastKind::Warning,
                        ));
                    }
                    Err(_) => {
                        let _ = event_tx.send(LoadEvent::Notice(
                            "Clipboard has no image or image URL".to_string(),
                            ToastKind::Warning,
                        ));
                    }
                }
            })
            .expect("spawn clipboard worker");
    }
}

impl Default for Loader {
    fn default() -> Self {
        Self::new()
    }
}

fn truncate_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.chars().count() > 48 {
        format!("{}…", trimmed.chars().take(47).collect::<String>())
    } else {
        trimmed.to_string()
    }
}

pub fn temp_media_dir() -> PathBuf {
    std::env::temp_dir().join("taboret-media")
}

pub fn decode_file(path: &Path, mime: &str) -> Result<DecodedMedia, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("Could not read {}: {e}", path.display()))?;
    let mut decoded = decode_bytes(&bytes, mime)?;
    decoded.source_path = path.to_path_buf();
    Ok(decoded)
}

pub fn decode_bytes(bytes: &[u8], mime: &str) -> Result<DecodedMedia, String> {
    let is_gif =
        mime.contains("gif") || bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a");
    if is_gif {
        match decode_gif(bytes) {
            Ok(frames) if !frames.frames.is_empty() => return Ok(frames),
            Ok(_) => {}
            Err(err) => log::warn!("GIF decode failed, trying still image: {err}"),
        }
    }

    if mime.contains("svg") {
        return decode_svg(bytes);
    }

    decode_still(bytes, mime)
}

fn decode_still(bytes: &[u8], _mime: &str) -> Result<DecodedMedia, String> {
    let mut img =
        image::load_from_memory(bytes).map_err(|e| format!("Invalid or unsupported media: {e}"))?;

    if img.width() > MAX_IMAGE_DIM || img.height() > MAX_IMAGE_DIM {
        let scale = (MAX_IMAGE_DIM as f32 / img.width() as f32)
            .min(MAX_IMAGE_DIM as f32 / img.height() as f32);
        let nw = ((img.width() as f32 * scale).round() as u32).max(1);
        let nh = ((img.height() as f32 * scale).round() as u32).max(1);
        img = img.resize_exact(nw, nh, image::imageops::FilterType::Lanczos3);
    }
    let width = img.width();
    let height = img.height();
    let rgba = img.to_rgba8();
    let data = rgba.into_raw();
    let image = Image::new(
        Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    Ok(DecodedMedia {
        width,
        height,
        frames: vec![image],
        delays: vec![0.0],
        source_path: PathBuf::new(),
    })
}

fn decode_svg(bytes: &[u8]) -> Result<DecodedMedia, String> {
    // Avoid a heavyweight renderer dependency in v1: SVG boards still open,
    // showing a placeholder, and the original file is preserved on save.
    let _ = bytes;
    Err("SVG import is not supported yet in the Bevy build (file is preserved on save)".into())
}

fn decode_gif(bytes: &[u8]) -> Result<DecodedMedia, String> {
    let mut opts = gif::DecodeOptions::new();
    opts.set_color_output(gif::ColorOutput::Indexed);
    let mut decoder = opts
        .read_info(Cursor::new(bytes))
        .map_err(|e| format!("Invalid GIF: {e}"))?;
    let width = decoder.width() as u32;
    let height = decoder.height() as u32;
    let mut screen = gif_dispose::Screen::new_decoder(&decoder);
    let mut frames = Vec::new();
    let mut delays = Vec::new();

    while let Some(frame) = decoder
        .read_next_frame()
        .map_err(|e| format!("Invalid GIF frame: {e}"))?
    {
        screen
            .blit_frame(frame)
            .map_err(|e| format!("GIF compositing failed: {e}"))?;
        let (pixels, _w, _h) = screen.pixels_rgba().to_contiguous_buf();
        let mut data = Vec::with_capacity(width as usize * height as usize * 4);
        for px in pixels.iter() {
            data.extend_from_slice(&[px.r, px.g, px.b, px.a]);
        }
        frames.push(Image::new(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        ));
        let delay_cs = frame.delay as f32;
        let delay_ms = if delay_cs <= 1.0 {
            GIF_MIN_DELAY_MS
        } else {
            (delay_cs * 10.0).max(GIF_MIN_DELAY_MS)
        };
        delays.push(delay_ms);

        if frames.len() >= GIF_MAX_FRAMES {
            break;
        }
    }

    if frames.is_empty() {
        return Err("GIF contained no frames".into());
    }
    Ok(DecodedMedia {
        width,
        height,
        frames,
        delays,
        source_path: PathBuf::new(),
    })
}
