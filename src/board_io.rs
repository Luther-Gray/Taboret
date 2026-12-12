//! Folder-based board I/O: `board.json` + `media/`, byte-compatible with the
//! JS Taboret. Manifest reads are instant; media is loaded by the pipeline.

use std::path::{Path, PathBuf};

use crate::model::{BoardFile, sanitize_media_filename};

pub struct LoadedBoard {
    pub folder: PathBuf,
    pub board: BoardFile,
}

pub struct SaveMedia {
    pub file: String,
    pub source_path: Option<PathBuf>,
}

pub fn read_board_file(folder_path: &Path) -> Result<LoadedBoard, String> {
    let mut board_dir = folder_path.to_path_buf();
    if board_dir.is_file() {
        if let Some(parent) = board_dir.parent() {
            board_dir = parent.to_path_buf();
        }
    }
    if !board_dir.is_dir() {
        return Err("Selected path is not a board folder".into());
    }
    let board_file = board_dir.join("board.json");
    if !board_file.exists() {
        return Err(
            "No board.json found in this directory. Pick a valid Taboret board folder.".into(),
        );
    }
    let text = std::fs::read_to_string(&board_file)
        .map_err(|e| format!("Failed to read board.json: {e}"))?;
    let mut board: BoardFile =
        serde_json::from_str(&text).map_err(|e| format!("Invalid board.json: {e}"))?;

    if board.name.trim().is_empty() || board.name == "Untitled Board" {
        if let Some(name) = board_dir.file_name() {
            board.name = name.to_string_lossy().to_string();
        }
    }
    Ok(LoadedBoard {
        folder: board_dir,
        board,
    })
}

/// Writes board.json and copies media files. `force` marks every file dirty
/// (Save As). Media is copied from the original source whenever possible.
pub fn save_board(
    folder_path: &Path,
    board: &BoardFile,
    media: &[SaveMedia],
    force: bool,
) -> Result<Vec<String>, String> {
    let board_dir = folder_path;
    std::fs::create_dir_all(board_dir)
        .map_err(|e| format!("Failed to create board folder: {e}"))?;
    let media_dir = board_dir.join("media");
    std::fs::create_dir_all(&media_dir)
        .map_err(|e| format!("Failed to create media folder: {e}"))?;

    let json = serde_json::to_string_pretty(board)
        .map_err(|e| format!("Failed to serialize board: {e}"))?;
    std::fs::write(board_dir.join("board.json"), json)
        .map_err(|e| format!("Failed to write board.json: {e}"))?;

    let mut warnings = Vec::new();
    for item in media {
        let clean = sanitize_media_filename(&item.file);
        let dest = media_dir.join(&clean);
        if dest.exists() && !force {
            continue;
        }
        if let Some(source) = &item.source_path {
            if source.is_file() && source != &dest {
                if let Err(e) = std::fs::copy(source, &dest) {
                    warnings.push(format!("Could not copy {}: {e}", source.display()));
                }
                continue;
            }
        }
        if dest.exists() {
            // Already in place; nothing to do.
            continue;
        }
        warnings.push(format!(
            "Missing media source for '{}' — the file was not copied",
            clean
        ));
    }
    Ok(warnings)
}

/// Existing folders in `parent` matching `name` are promoted to `name (2)`.
pub fn unique_board_folder(parent: &Path, name: &str) -> PathBuf {
    let safe = sanitize_media_filename(name);
    let candidate = parent.join(&safe);
    if !candidate.exists() {
        return candidate;
    }
    for i in 2..1000 {
        let candidate = parent.join(format!("{safe} ({i})"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{safe} ({})", crate::model::timestamp_ms()))
}

pub fn pick_folder(title: &str) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(title).pick_folder()
}

pub fn pick_media_files() -> Vec<PathBuf> {
    rfd::FileDialog::new()
        .set_title("Import Media — Choose images or videos")
        .add_filter(
            "Images & Videos",
            &[
                "png", "jpg", "jpeg", "webp", "gif", "svg", "avif", "mp4", "webm",
            ],
        )
        .pick_files()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BoardFile, GroupRecord, ItemRecord, PanRecord};

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("taboret-boardio-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn legacy_json() -> &'static str {
        r##"{
          "name": "Legacy Board",
          "pan": { "x": 320, "y": 240 },
          "zoom": 1.25,
          "version": 1,
          "items": [
            {
              "id": "img_1_abc", "type": "image", "file": "media/1_bunny.png",
              "x": 100, "y": 200, "width": 26, "height": 37,
              "scaleX": 1.5, "scaleY": 2.25, "rotation": 0.5236,
              "flipH": true, "flipV": false, "zIndex": 3, "groupId": null
            },
            {
              "id": "text_2_def", "type": "text", "file": "note_text_2_def.txt",
              "x": 10, "y": 20, "width": 260, "height": 120,
              "scaleX": 1, "scaleY": 1, "rotation": 0,
              "flipH": false, "flipV": false, "zIndex": 4,
              "groupId": "group_3_ghi",
              "text": "hello\nworld", "fontSize": 20,
              "textColor": "#ffffff", "bgColor": "#252528"
            }
          ],
          "groups": [ { "id": "group_3_ghi", "title": "Refs", "color": 3894256 } ]
        }"##
    }

    #[test]
    fn reads_legacy_board_json() {
        let dir = scratch("read");
        std::fs::write(dir.join("board.json"), legacy_json()).unwrap();
        let loaded = read_board_file(&dir).unwrap();
        assert_eq!(loaded.board.name, "Legacy Board");
        assert_eq!(loaded.board.pan, PanRecord { x: 320, y: 240 });
        assert!((loaded.board.zoom - 1.25).abs() < 1e-6);
        assert_eq!(loaded.board.items.len(), 2);
        let img = &loaded.board.items[0];
        assert!(img.is_image());
        assert_eq!(img.file.as_deref(), Some("media/1_bunny.png"));
        assert!((img.scale_x - 1.5).abs() < 1e-6);
        assert!((img.rotation - 0.5236).abs() < 1e-6);
        assert!(img.flip_h && !img.flip_v);
        assert_eq!(img.z_index, 3);
        let note = &loaded.board.items[1];
        assert!(note.is_text());
        assert_eq!(note.text_content(), "hello\nworld");
        assert_eq!(note.group_id.as_deref(), Some("group_3_ghi"));
        assert_eq!(loaded.board.groups[0].title, "Refs");
    }

    #[test]
    fn saves_legacy_shape_and_copies_media() {
        let dir = scratch("save");
        let src = dir.join("source.png");
        let image = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        image.save(&src).unwrap();

        let board = BoardFile {
            version: 1,
            name: "Round Trip".into(),
            pan: PanRecord { x: 100, y: 50 },
            zoom: 0.75,
            items: vec![
                ItemRecord::new_image(
                    "img_9_x".into(),
                    "media/9_source.png".into(),
                    12.4,
                    -8.6,
                    3.0,
                    2.0,
                    5,
                ),
                ItemRecord::new_text("text_9_y".into(), 30.0, 40.0, "note".into(), 6),
            ],
            groups: vec![GroupRecord {
                id: "group_9_z".into(),
                title: "Mood".into(),
                color: 0x3b82f6,
            }],
        };
        let media = vec![SaveMedia {
            file: "media/9_source.png".into(),
            source_path: Some(src),
        }];
        let target = dir.join("out");
        let warnings = save_board(&target, &board, &media, true).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(target.join("media/9_source.png").is_file());
        assert!(!target.join("media/media/9_source.png").exists());

        let loaded = read_board_file(&target).unwrap();
        assert_eq!(loaded.board.name, "Round Trip");
        assert_eq!(loaded.board.items.len(), 2);
        assert_eq!(loaded.board.groups.len(), 1);
        // Rounded ints, fixed-4dp floats survive the round trip.
        assert_eq!(loaded.board.items[0].x.round() as i32, 12);
        assert!((loaded.board.zoom - 0.75).abs() < 1e-6);

        let json = std::fs::read_to_string(target.join("board.json")).unwrap();
        for key in [
            "\"scaleX\"",
            "\"scaleY\"",
            "\"zIndex\"",
            "\"groupId\"",
            "\"fontSize\"",
            "\"textColor\"",
            "\"bgColor\"",
            "\"version\"",
        ] {
            assert!(json.contains(key), "missing {key} in {json}");
        }
        assert!(!json.contains("scale_x"));
    }

    #[test]
    fn derives_name_from_folder_when_missing() {
        let dir = scratch("name");
        let board_dir = dir.join("Named Folder");
        std::fs::create_dir_all(&board_dir).unwrap();
        std::fs::write(
            board_dir.join("board.json"),
            r#"{ "name": "", "items": [], "groups": [] }"#,
        )
        .unwrap();
        let loaded = read_board_file(&board_dir).unwrap();
        assert_eq!(loaded.board.name, "Named Folder");
    }

    #[test]
    fn unique_folder_avoids_collisions() {
        let dir = scratch("unique");
        std::fs::create_dir_all(dir.join("Board")).unwrap();
        assert_eq!(unique_board_folder(&dir, "Board"), dir.join("Board (2)"));
        assert_eq!(unique_board_folder(&dir, "Fresh"), dir.join("Fresh"));
    }
}
