Taboret is a fast, native reference board for Linux (and anywhere Bevy runs), built in Rust with Bevy and egui.

---

![Banner1](https://github.com/Luther-Gray/Taboret/blob/main/readme_images/InfiniteCanvas.png)

### Features

- Infinite canvas with an adaptive power-of-two LOD grid
- Local folder storage with no weird formats: `board.json` + `media/`
- Images, animated GIFs, and text notes
- Move, scale, rotate & flip items with an on-canvas gizmo
- Image groups with inline labels and renaming
- Mass align, distribute, arrange, and normalize
- Undo/redo, unsaved-changes close guard, and a dirty indicator
- Clipboard paste (image or image URL) and an "Add from URL" dialog
- Drag & drop file import with a drop-target affordance
- Background media decode — large boards open without freezing the UI

![Banner2](https://github.com/Luther-Gray/Taboret/blob/main/readme_images/Demo.png)

### Build & Run

Requires Rust 1.97.1 or newer.

```sh
cargo run --release
```

You can open a board folder directly by passing it as an argument:

```sh
cargo run --release -- /path/to/MyBoard
```

The game assets (the grid shader) live in `assets/`. Run from the repository root,
or keep `assets/` next to the built executable.

### Controls

| Action | Input |
| --- | --- |
| Pan | Right-drag / middle-drag / Space + left-drag |
| Zoom | Mouse wheel (anchored under the cursor) |
| Frame all | `F` or `Z` |
| Select | Click; Shift-click to toggle; drag empty canvas for marquee |
| Add note | `T`, or double-click empty canvas |
| Edit note | Double-click a note |
| Rename group | Double-click a group tab |
| Save / Save as | `Ctrl+S` / `Ctrl+Shift+S` |
| Open / New | `Ctrl+O` / `Ctrl+N` |
| Undo / Redo | `Ctrl+Z` / `Ctrl+Shift+Z` |
| Paste image or URL | `Ctrl+V` |
| Flip H / V | `H` / `V` |
| Bring front / send back | `]` / `[` |
| Delete / Deselect | `Del` / `Esc` |
| Shortcuts | `?` |

### Save Format

A board is a folder containing `board.json` and a `media/` directory. The JSON is
the same version-1 format written by the original Tauri/PixiJS app, so existing
boards open without conversion and new boards remain readable by the old app:

- Item centers are stored in board coordinates (`x`, `y`), with `width`/`height`,
  `scaleX`/`scaleY`, `rotation`, flips, `zIndex`, and optional `groupId`.
- Text notes are stored inline in `board.json` (no `.txt` file is written).
- Media files are copied from their source paths on save; existing media is left
  in place unless you use "Save as".

### Planned / Known Limitations

- Video playback is postponed, as in the old app. Video items and their files are
  preserved and shown as placeholders.
- SVG and AVIF files are preserved on save but not rasterized for display yet
  (PNG, JPEG, WebP, GIF and animated GIF are decoded).
- Dragging an image URL from a browser is not supported by the windowing backend;
  use `Ctrl+V` or **From URL…** instead.
- Notes are rasterized by Bevy text, so extreme zoom levels show soft edges.
