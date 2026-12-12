//! Application wiring: ECS setup, pointer/keyboard state machines, board
//! actions, undo, save/open, import drain, and window-close guard.

use std::path::PathBuf;

use bevy::asset::RenderAssetUsages;
use bevy::input::mouse::{MouseScrollUnit, MouseWheel};
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use bevy::window::{
    CursorIcon, FileDragAndDrop, PrimaryWindow, SystemCursorIcon, WindowCloseRequested,
};
use bevy_egui::input::EguiWantsInput;

use crate::board_io;
use crate::constants::*;
use crate::items::{
    AnimatedGif, BoardRevision, GroupVisuals, Groups, ItemExtras, TextureCache, hit_group_tab,
    spawn_item, sync_group_visuals, sync_item_visuals,
};
use crate::layout::{
    AlignMode, LayoutItem, NormalizeDimension, align, arrange_column, arrange_grid, arrange_row,
    normalize,
};
use crate::media::{DecodedMedia, LoadEvent, Loader};
use crate::model::{
    BoardFile, Bounds, GroupRecord, ItemRecord, PanRecord, generate_id, group_color_for_index,
    resize_text_item,
};
use crate::state::*;
use crate::viewport::{Viewport, sync_camera};

#[derive(Resource)]
pub struct PlaceholderImage(pub Handle<Image>);

/// Board folder passed on the command line (or via `TABORET_BOARD`), opened
/// once at startup. Handy for shortcuts and for scripted smoke tests.
#[derive(Resource, Default, Debug)]
pub struct StartupBoard(pub Option<PathBuf>);

pub struct TaboretPlugin;

impl Plugin for TaboretPlugin {
    fn build(&self, app: &mut App) {
        let mut startup = StartupBoard(None);
        if let Some(arg) = std::env::args().nth(1) {
            let path = PathBuf::from(arg);
            if path.exists() {
                startup.0 = Some(path);
            }
        }
        if startup.0.is_none() {
            if let Ok(env) = std::env::var("TABORET_BOARD") {
                let path = PathBuf::from(env);
                if path.exists() {
                    startup.0 = Some(path);
                }
            }
        }

        app.insert_resource(startup)
            .init_resource::<Loader>()
            .init_resource::<ActionQueue>()
            .init_resource::<BoardMeta>()
            .init_resource::<Selection>()
            .init_resource::<UndoStack>()
            .init_resource::<SpawnQueue>()
            .init_resource::<ImportBatches>()
            .init_resource::<ClickTracker>()
            .init_resource::<DragState>()
            .init_resource::<GizmoState>()
            .init_resource::<BoardRevision>()
            .init_resource::<SaveChannel>()
            .init_resource::<UiState>()
            .init_resource::<TextureCache>()
            .init_resource::<Groups>()
            .init_resource::<GroupVisuals>()
            .init_resource::<Viewport>()
            .add_systems(Startup, (setup, open_startup_board).chain())
            .add_systems(
                Update,
                (
                    handle_close_requests,
                    handle_actions,
                    file_drop_events,
                    shortcut_input,
                    wheel_zoom,
                    pointer_input,
                    pointer_motion,
                    update_cursor,
                    drain_loader,
                    drain_save_results,
                    apply_spawn_queue,
                    retain_selection,
                    tick_toasts,
                    sync_window_title,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    crate::items::animate_gifs,
                    sync_item_visuals,
                    sync_group_visuals,
                    sync_camera,
                )
                    .chain()
                    .after(apply_spawn_queue),
            );
    }
}

fn setup(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    commands.insert_resource(ClearColor(GRID_BG));
    commands.spawn((Camera2d, Name::new("Board Camera")));
    let placeholder = images.add(Image::new(
        Extent3d {
            width: 2,
            height: 2,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        vec![
            60, 60, 68, 255, 60, 60, 68, 255, 60, 60, 68, 255, 60, 60, 68, 255,
        ],
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    ));
    commands.insert_resource(PlaceholderImage(placeholder));
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

fn now(world: &World) -> f64 {
    world.resource::<Time>().elapsed_secs_f64()
}

fn toast(world: &mut World, message: impl Into<String>, kind: ToastKind) {
    let t = now(world);
    world
        .resource_mut::<UiState>()
        .add_toast(message, kind, t, TOAST_DURATION_SECS);
}

fn set_dirty(world: &mut World) {
    world.resource_mut::<BoardMeta>().mark_dirty();
}

fn capture_snapshot(world: &mut World) -> BoardSnapshot {
    let (items, groups, selection_ids) = {
        let mut q = world.query::<(Entity, &ItemRecord)>();
        let mut items: Vec<ItemRecord> = q.iter(world).map(|(_, r)| r.clone()).collect();
        items.sort_by_key(|r| r.z_index);
        let groups = world.resource::<Groups>().records();
        let selection = world.resource::<Selection>();
        let mut ids = Vec::new();
        for e in &selection.items {
            if let Some(r) = world.get::<ItemRecord>(*e) {
                ids.push(r.id.clone());
            }
        }
        (items, groups, ids)
    };
    BoardSnapshot {
        items,
        groups,
        selection_ids,
    }
}

fn source_path_for(world: &World, rec: &ItemRecord) -> Option<PathBuf> {
    if rec.is_text() {
        return None;
    }
    if let Some(entry) = world.resource::<TextureCache>().entries.get(&rec.id) {
        if let Some(path) = &entry.source_path {
            return Some(path.clone());
        }
    }
    let meta = world.resource::<BoardMeta>();
    let folder = meta.folder.as_ref()?;
    let file = rec.file.as_ref()?;
    let path = folder.join(file);
    path.is_file().then_some(path)
}

fn for_each_selected_mut(world: &mut World, mut f: impl FnMut(&mut ItemRecord)) {
    let selected = world.resource::<Selection>().items.clone();
    for entity in selected {
        if let Some(mut rec) = world.get_mut::<ItemRecord>(entity) {
            f(&mut rec);
        }
    }
}

fn selected_records(world: &mut World) -> Vec<(Entity, ItemRecord)> {
    let selected = world.resource::<Selection>().items.clone();
    selected
        .into_iter()
        .filter_map(|e| world.get::<ItemRecord>(e).map(|r| (e, r.clone())))
        .collect()
}

fn group_records(world: &mut World) -> Vec<GroupRecord> {
    world.resource::<Groups>().records()
}

fn cleanup_empty_groups(world: &mut World) {
    let mut q = world.query::<&ItemRecord>();
    let used: Vec<String> = q.iter(world).filter_map(|r| r.group_id.clone()).collect();
    let mut groups = world.resource_mut::<Groups>();
    let empty: Vec<String> = groups
        .order
        .iter()
        .filter(|id| !used.iter().any(|u| u == *id))
        .cloned()
        .collect();
    for id in empty {
        groups.remove(&id);
    }
}

fn despawn_all_items(world: &mut World) {
    let entities: Vec<Entity> = {
        let mut q = world.query_filtered::<Entity, With<ItemRecord>>();
        q.iter(world).collect()
    };
    for e in entities {
        world.despawn(e);
    }
    despawn_group_visuals(world);
    world.resource_mut::<Selection>().clear();
}

fn despawn_group_visuals(world: &mut World) {
    let entities: Vec<Entity> = {
        let visuals = world.resource::<GroupVisuals>();
        visuals
            .map
            .values()
            .flat_map(|v| {
                [
                    Some(v.card),
                    Some(v.tab),
                    Some(v.label),
                    Some(v.borders[0]),
                    Some(v.borders[1]),
                    Some(v.borders[2]),
                    Some(v.borders[3]),
                ]
                .into_iter()
                .flatten()
            })
            .collect()
    };
    for e in entities {
        world.despawn(e);
    }
    world.resource_mut::<GroupVisuals>().map.clear();
}

fn reset_board(world: &mut World) {
    despawn_all_items(world);
    world.resource_mut::<Groups>().clear();
    world.resource_mut::<TextureCache>().entries.clear();
    world.resource_mut::<UndoStack>().clear();
    world.resource_mut::<ImportBatches>().map.clear();
    world.resource_mut::<SpawnQueue>().0.clear();
    *world.resource_mut::<DragState>() = DragState::None;
    *world.resource_mut::<GizmoState>() = GizmoState::Idle;
    world.resource_mut::<Selection>().pending_ids.clear();
    let mut ui = world.resource_mut::<UiState>();
    ui.toasts.clear();
    ui.open_toast = None;
    ui.open_remaining = 0;
    ui.text_editor = None;
    ui.group_rename = None;
    ui.confirm = None;
    ui.save_prompt = None;
    ui.context_menu = None;
    ui.cancelled_batches.clear();
}

fn restore_snapshot(world: &mut World, snapshot: BoardSnapshot) {
    despawn_all_items(world);
    world
        .resource_mut::<Groups>()
        .replace(snapshot.groups.clone());
    let mut max_z = 0;
    for rec in &snapshot.items {
        max_z = max_z.max(rec.z_index);
    }
    {
        let mut meta = world.resource_mut::<BoardMeta>();
        meta.next_z = max_z + 1;
    }
    {
        let mut selection = world.resource_mut::<Selection>();
        selection.pending_ids = snapshot.selection_ids.clone();
    }
    let spawns: Vec<(ItemRecord, ItemExtras)> = snapshot
        .items
        .into_iter()
        .map(|rec| {
            let source = source_path_for(world, &rec);
            (
                rec,
                ItemExtras {
                    source_path: source,
                },
            )
        })
        .collect();
    world.resource_mut::<SpawnQueue>().0.extend(spawns);
    world.resource_mut::<BoardMeta>().mark_dirty();
    world.resource_mut::<UndoStack>().restoring = false;
}

fn record_undo(world: &mut World, snapshot: BoardSnapshot) {
    world.resource_mut::<UndoStack>().record(snapshot);
}

// ---------------------------------------------------------------------------
// Actions
// ---------------------------------------------------------------------------

fn handle_actions(world: &mut World) {
    let actions = std::mem::take(&mut world.resource_mut::<ActionQueue>().0);
    for action in actions {
        handle_action(world, action);
    }
}

fn handle_action(world: &mut World, action: Action) {
    // While a dialog/shortcut sheet is open, only the actions its own buttons
    // emit are honored. This keeps the top bar from acting behind a modal.
    let locked = {
        let ui = world.resource::<UiState>();
        ui.modal_open() || ui.shortcuts_open
    };
    if locked {
        let allowed = matches!(
            action,
            Action::CloseSave
                | Action::CloseDiscard
                | Action::CloseCancel
                | Action::ConfirmNew
                | Action::CancelNew
                | Action::CommitText(..)
                | Action::RenameGroup(..)
                | Action::AddUrl(..)
                | Action::SaveToParent(..)
        );
        if !allowed {
            return;
        }
    }
    match action {
        Action::NewBoard => {
            if world.resource::<BoardMeta>().saving {
                toast(
                    world,
                    "Please wait for the current save to finish",
                    ToastKind::Info,
                );
                return;
            }
            if world.resource::<BoardMeta>().dirty {
                world.resource_mut::<UiState>().confirm = Some(ConfirmState {
                    kind: ConfirmKind::NewBoard,
                    message: "Start a new board? Any unsaved changes will be lost.".into(),
                });
            } else {
                do_new_board(world);
            }
        }
        Action::ConfirmNew => {
            let kind = world
                .resource_mut::<UiState>()
                .confirm
                .take()
                .map(|confirm| confirm.kind);
            match kind {
                Some(ConfirmKind::NewBoard) => do_new_board(world),
                Some(ConfirmKind::OpenBoard) => do_open_board(world),
                None => {}
            }
        }
        Action::CancelNew => {
            world.resource_mut::<UiState>().confirm = None;
        }
        Action::OpenBoard => {
            if world.resource::<BoardMeta>().saving {
                toast(
                    world,
                    "Please wait for the current save to finish",
                    ToastKind::Info,
                );
                return;
            }
            if world.resource::<BoardMeta>().dirty {
                world.resource_mut::<UiState>().confirm = Some(ConfirmState {
                    kind: ConfirmKind::OpenBoard,
                    message: "Open another board? Unsaved changes will be lost.".into(),
                });
            } else {
                do_open_board(world);
            }
        }
        Action::SaveBoard => start_save(world),
        Action::SaveBoardAs => prompt_save(world),
        Action::SaveToParent(name) => {
            let name = name.trim().to_string();
            if name.is_empty() {
                toast(
                    world,
                    "Enter a board name before saving",
                    ToastKind::Warning,
                );
                return;
            }
            let Some(parent) = board_io::pick_folder("Choose where to create the board folder")
            else {
                world.resource_mut::<BoardMeta>().pending_exit_after_save = false;
                toast(world, "Save cancelled: No folder chosen", ToastKind::Info);
                return;
            };
            let folder = board_io::unique_board_folder(&parent, &name);
            world.resource_mut::<BoardMeta>().name = name;
            world.resource_mut::<UiState>().save_prompt = None;
            save_to_folder(world, folder, true);
        }
        Action::AddMedia => do_add_media(world),
        Action::AddText => {
            let center = world.resource::<Viewport>().screen_center_board();
            create_text_item(world, center, "Double click to edit note...".into());
        }
        Action::AddTextAt(pos) => {
            create_text_item(world, pos, "New note...".into());
        }
        Action::AddUrl(url) => {
            let url = url.trim().to_string();
            if !url.starts_with("http://") && !url.starts_with("https://") {
                toast(world, "Enter a full http(s) image URL", ToastKind::Warning);
                return;
            }
            let center = world.resource::<Viewport>().screen_center_board();
            let generation = world.resource::<BoardMeta>().open_generation;
            world.resource::<Loader>().import_remote_with(
                url.clone(),
                center,
                Some(url),
                generation,
            );
            toast(world, "Downloading web reference...", ToastKind::Info);
        }
        Action::FrameAll => {
            let bounds = overall_bounds(world);
            world.resource_mut::<Viewport>().frame_all(bounds);
        }
        Action::Undo => do_undo(world),
        Action::Redo => do_redo(world),
        Action::SelectAll => {
            let entities: Vec<Entity> = {
                let mut q = world.query_filtered::<Entity, With<ItemRecord>>();
                q.iter(world).collect()
            };
            let mut selection = world.resource_mut::<Selection>();
            selection.clear();
            for e in entities {
                selection.add(e);
            }
        }
        Action::ClearSelection => {
            world.resource_mut::<Selection>().clear();
            world.resource_mut::<GizmoState>().reset();
        }
        Action::DeleteSelected => delete_selected(world),
        Action::FlipH => {
            if world.resource::<Selection>().is_empty() {
                return;
            }
            let before = capture_snapshot(world);
            for_each_selected_mut(world, |r| r.flip_h = !r.flip_h);
            record_undo(world, before);
            set_dirty(world);
        }
        Action::FlipV => {
            if world.resource::<Selection>().is_empty() {
                return;
            }
            let before = capture_snapshot(world);
            for_each_selected_mut(world, |r| r.flip_v = !r.flip_v);
            record_undo(world, before);
            set_dirty(world);
        }
        Action::Group => {
            let selected = world.resource::<Selection>().items.clone();
            if selected.len() < 2 {
                return;
            }
            let before = capture_snapshot(world);
            let group_id = generate_id("group");
            let index = world.resource::<Groups>().map.len();
            world.resource_mut::<Groups>().insert(GroupRecord {
                id: group_id.clone(),
                title: "Group".into(),
                color: group_color_for_index(index),
            });
            for entity in selected {
                if let Some(mut rec) = world.get_mut::<ItemRecord>(entity) {
                    rec.group_id = Some(group_id.clone());
                }
            }
            record_undo(world, before);
            set_dirty(world);
            toast(world, "Group created", ToastKind::Success);
        }
        Action::Ungroup => {
            let selected = world.resource::<Selection>().items.clone();
            if selected.is_empty() {
                return;
            }
            let before = capture_snapshot(world);
            for entity in selected {
                if let Some(mut rec) = world.get_mut::<ItemRecord>(entity) {
                    rec.group_id = None;
                }
            }
            cleanup_empty_groups(world);
            record_undo(world, before);
            set_dirty(world);
            toast(world, "Ungrouped items", ToastKind::Info);
        }
        Action::BringToFront => {
            if world.resource::<Selection>().is_empty() {
                return;
            }
            let before = capture_snapshot(world);
            let selected = world.resource::<Selection>().items.clone();
            for entity in selected {
                let z = world.resource_mut::<BoardMeta>().next_z();
                if let Some(mut rec) = world.get_mut::<ItemRecord>(entity) {
                    rec.z_index = z;
                }
            }
            record_undo(world, before);
            set_dirty(world);
        }
        Action::SendToBack => {
            if world.resource::<Selection>().is_empty() {
                return;
            }
            let before = capture_snapshot(world);
            let selected: Vec<Entity> = world.resource::<Selection>().items.clone();
            let count = selected.len() as i32;
            {
                let mut q = world.query::<(Entity, &mut ItemRecord)>();
                for (entity, mut rec) in q.iter_mut(world) {
                    if !selected.contains(&entity) {
                        rec.z_index += count;
                    }
                }
            }
            for (i, entity) in selected.into_iter().enumerate() {
                if let Some(mut rec) = world.get_mut::<ItemRecord>(entity) {
                    rec.z_index = i as i32 + 1;
                }
            }
            record_undo(world, before);
            set_dirty(world);
        }
        Action::Align(mode) => do_align(world, mode),
        Action::Arrange(mode) => do_arrange(world, mode),
        Action::Normalize(dim) => do_normalize(world, dim),
        Action::EditText(entity) => {
            if let Some(rec) = world.get::<ItemRecord>(entity) {
                if rec.is_text() {
                    world.resource_mut::<UiState>().text_editor = Some(TextEditorState {
                        entity,
                        text: rec.text_content().to_string(),
                        just_opened: true,
                    });
                }
            }
        }
        Action::CommitText(entity, text) => commit_text(world, entity, text),
        Action::RenameGroup(id, title) => {
            if title.trim().is_empty() {
                return;
            }
            let before = capture_snapshot(world);
            {
                let mut groups = world.resource_mut::<Groups>();
                if let Some(group) = groups.map.get_mut(&id) {
                    if group.title == title {
                        return;
                    }
                    group.title = title;
                    groups.revision += 1;
                } else {
                    return;
                }
            }
            record_undo(world, before);
            set_dirty(world);
        }
        Action::CloseSave => {
            let meta = world.resource::<BoardMeta>();
            if !meta.dirty && !meta.saving {
                world.write_message(AppExit::Success);
                return;
            }
            world.resource_mut::<BoardMeta>().pending_exit_after_save = true;
            world.resource_mut::<UiState>().close_prompt = false;
            start_save(world);
        }
        Action::CloseDiscard => {
            world.resource_mut::<BoardMeta>().pending_exit_after_save = false;
            world.write_message(AppExit::Success);
        }
        Action::CloseCancel => {
            world.resource_mut::<BoardMeta>().pending_exit_after_save = false;
            world.resource_mut::<UiState>().close_prompt = false;
        }
        Action::PasteClipboard => {
            let center = world.resource::<Viewport>().screen_center_board();
            let generation = world.resource::<BoardMeta>().open_generation;
            world
                .resource::<Loader>()
                .paste_clipboard(center, generation);
        }
    }
}

fn open_startup_board(world: &mut World) {
    let folder = world.resource::<StartupBoard>().0.clone();
    let Some(folder) = folder else {
        return;
    };
    // The window exists by now; seed the viewport before the first
    // `sync_camera` pass so `ensure_initialized` keeps the saved pan/zoom.
    let screen = {
        let mut q = world.query_filtered::<&Window, With<PrimaryWindow>>();
        q.iter(world)
            .next()
            .map(|w| Vec2::new(w.width(), w.height()))
            .unwrap_or(Vec2::new(1280.0, 800.0))
    };
    {
        let mut viewport = world.resource_mut::<Viewport>();
        viewport.screen = screen.max(Vec2::ONE);
        viewport.initialized = true;
    }
    load_board_folder(world, folder);
}

fn do_new_board(world: &mut World) {
    if world.resource::<BoardMeta>().saving {
        return;
    }
    world.resource_mut::<BoardMeta>().open_generation += 1;
    reset_board(world);
    {
        let mut meta = world.resource_mut::<BoardMeta>();
        meta.folder = None;
        meta.name = DEFAULT_BOARD_NAME.to_string();
        meta.dirty = false;
        meta.next_z = 1;
    }
    let screen = world.resource::<Viewport>().screen;
    let mut viewport = world.resource_mut::<Viewport>();
    viewport.set_viewport(screen / 2.0, 1.0);
    toast(world, "Created new Mood Board", ToastKind::Info);
}

fn do_open_board(world: &mut World) {
    let Some(folder) = board_io::pick_folder("Open Taboret Board Folder") else {
        return;
    };
    load_board_folder(world, folder);
}

/// Open a board folder, queueing its items and media for loading. Shared by
/// the Open dialog, drag/drop, and the startup command-line argument.
fn load_board_folder(world: &mut World, folder: PathBuf) {
    if world.resource::<BoardMeta>().saving {
        return;
    }
    world.resource_mut::<BoardMeta>().open_generation += 1;
    let generation = world.resource::<BoardMeta>().open_generation;
    let loaded = match board_io::read_board_file(&folder) {
        Ok(board) => board,
        Err(err) => {
            toast(world, err, ToastKind::Error);
            return;
        }
    };

    reset_board(world);
    let name = loaded.board.name.clone();
    let mut media_total = 0usize;

    {
        let mut viewport = world.resource_mut::<Viewport>();
        viewport.set_viewport(
            Vec2::new(loaded.board.pan.x as f32, loaded.board.pan.y as f32),
            loaded.board.zoom,
        );
    }
    {
        let mut meta = world.resource_mut::<BoardMeta>();
        meta.folder = Some(loaded.folder.clone());
        meta.name = name.clone();
        meta.dirty = false;
    }

    let mut max_z = 0;
    for rec in &loaded.board.items {
        max_z = max_z.max(rec.z_index);
        let source = if rec.is_text() {
            None
        } else {
            rec.file
                .as_ref()
                .map(|f| loaded.folder.join(f))
                .filter(|p| p.is_file())
        };
        if rec.is_image() {
            if let Some(path) = &source {
                media_total += 1;
                world.resource::<Loader>().load_board_item(
                    generation,
                    rec.id.clone(),
                    path.clone(),
                );
            }
        }
        world.resource_mut::<SpawnQueue>().0.push((
            rec.clone(),
            ItemExtras {
                source_path: source,
            },
        ));
    }
    world.resource_mut::<BoardMeta>().next_z = max_z + 1;
    world
        .resource_mut::<Groups>()
        .replace(loaded.board.groups.clone());

    if media_total > 5 {
        let t = now(world);
        let id = world.resource_mut::<UiState>().add_progress(
            format!("Opening \"{name}\"…"),
            media_total,
            t,
        );
        let mut ui = world.resource_mut::<UiState>();
        if let Some(toast) = ui.toast_mut(id) {
            toast.batch = Some(u64::MAX);
        }
        ui.open_toast = Some(id);
        ui.open_remaining = media_total;
    }
    toast(
        world,
        format!("Loaded \"{name}\" ({} items)", loaded.board.items.len()),
        ToastKind::Success,
    );
}

fn start_save(world: &mut World) {
    if world.resource::<BoardMeta>().saving {
        return;
    }
    match world.resource::<BoardMeta>().folder.clone() {
        Some(folder) => save_to_folder(world, folder, false),
        None => prompt_save(world),
    }
}

fn prompt_save(world: &mut World) {
    if world.resource::<BoardMeta>().saving {
        return;
    }
    let name = world.resource::<BoardMeta>().name.clone();
    world.resource_mut::<UiState>().save_prompt = Some(SavePromptState {
        name,
        just_opened: true,
    });
}

fn save_to_folder(world: &mut World, folder: PathBuf, force: bool) {
    if world.resource::<BoardMeta>().saving {
        return;
    }
    let (items, media) = {
        let mut q = world.query::<(&ItemRecord, &ItemExtras)>();
        let mut rows: Vec<(ItemRecord, ItemExtras)> = q
            .iter(world)
            .map(|(r, extras)| (r.clone(), extras.clone()))
            .collect();
        rows.sort_by_key(|(r, _)| r.z_index);
        let mut media = Vec::new();
        for (rec, extras) in &rows {
            if rec.is_text() {
                continue;
            }
            let Some(file) = rec.file.clone() else {
                continue;
            };
            if let Some(source) = &extras.source_path {
                media.push(board_io::SaveMedia {
                    file,
                    source_path: Some(source.clone()),
                });
            } else if rec.is_video() {
                // Video placeholders can still round-trip an existing file.
                let path = folder.join(&file);
                if path.is_file() {
                    media.push(board_io::SaveMedia {
                        file,
                        source_path: Some(path),
                    });
                }
            }
        }
        (rows.into_iter().map(|(r, _)| r).collect::<Vec<_>>(), media)
    };

    let viewport = world.resource::<Viewport>();
    let meta = world.resource::<BoardMeta>();
    let board = BoardFile {
        version: BOARD_VERSION,
        name: meta.name.clone(),
        pan: PanRecord {
            x: viewport.pan.x.round() as i32,
            y: viewport.pan.y.round() as i32,
        },
        zoom: (viewport.zoom * 10000.0).round() / 10000.0,
        items,
        groups: group_records(world),
    };

    let tx = world.resource::<SaveChannel>().tx.clone();
    let save_folder = folder.clone();
    let generation = world.resource::<BoardMeta>().edit_generation;
    world.resource_mut::<BoardMeta>().saving = true;
    std::thread::Builder::new()
        .name("taboret-save".into())
        .spawn(move || {
            let (warnings, error) = match board_io::save_board(&save_folder, &board, &media, force)
            {
                Ok(warnings) => (warnings, None),
                Err(err) => (Vec::new(), Some(err)),
            };
            let _ = tx.send(SaveResult {
                folder: save_folder,
                warnings,
                error,
                generation,
            });
        })
        .expect("spawn save thread");
    toast(world, "Saving Mood Board to folder...", ToastKind::Info);
}

fn do_add_media(world: &mut World) {
    let paths = board_io::pick_media_files();
    if paths.is_empty() {
        return;
    }
    let center = world.resource::<Viewport>().screen_center_board();
    start_import(world, paths, center, "Importing");
}

fn start_import(world: &mut World, paths: Vec<PathBuf>, position: Vec2, title: &str) {
    let total = paths.len();
    let generation = world.resource::<BoardMeta>().open_generation;
    if let Some(batch) = world
        .resource::<Loader>()
        .import_files(paths, position, generation)
    {
        if total > 1 {
            let t = now(world);
            let id = world.resource_mut::<UiState>().add_progress(
                format!("{title} {total} items…"),
                total,
                t,
            );
            let mut ui = world.resource_mut::<UiState>();
            if let Some(toast) = ui.toast_mut(id) {
                toast.batch = Some(batch);
            }
        }
    }
}

fn create_text_item(world: &mut World, position: Vec2, text: String) {
    let before = capture_snapshot(world);
    let id = generate_id("text");
    let z = world.resource_mut::<BoardMeta>().next_z();
    let mut rec = ItemRecord::new_text(id.clone(), position.x, position.y, text, z);
    resize_text_item(&mut rec);
    world
        .resource_mut::<SpawnQueue>()
        .0
        .push((rec, ItemExtras { source_path: None }));
    {
        let mut selection = world.resource_mut::<Selection>();
        selection.clear();
        selection.pending_ids = vec![id];
    }
    record_undo(world, before);
    set_dirty(world);
}

fn commit_text(world: &mut World, entity: Entity, text: String) {
    let unchanged = world
        .get::<ItemRecord>(entity)
        .map(|rec| !rec.is_text() || rec.text_content() == text)
        .unwrap_or(true);
    if unchanged {
        return;
    }
    let before = capture_snapshot(world);
    let Some(mut rec) = world.get_mut::<ItemRecord>(entity) else {
        return;
    };
    rec.text = Some(text);
    resize_text_item(&mut rec);
    record_undo(world, before);
    set_dirty(world);
}

fn delete_selected(world: &mut World) {
    let selected = world.resource::<Selection>().items.clone();
    if selected.is_empty() {
        return;
    }
    let before = capture_snapshot(world);
    for entity in selected {
        world.despawn(entity);
    }
    world.resource_mut::<Selection>().clear();
    world.resource_mut::<GizmoState>().reset();
    *world.resource_mut::<DragState>() = DragState::None;
    world.resource_mut::<BoardRevision>().0 += 1;
    cleanup_empty_groups(world);
    record_undo(world, before);
    set_dirty(world);
}

fn layout_items_from(_world: &mut World, records: &[(Entity, ItemRecord)]) -> Vec<LayoutItem> {
    records
        .iter()
        .map(|(_, r)| LayoutItem {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
            scale_x: r.scale_x,
            scale_y: r.scale_y,
        })
        .collect()
}

fn writeback_layout(world: &mut World, records: &[(Entity, ItemRecord)], items: &[LayoutItem]) {
    for (entry, item) in records.iter().zip(items.iter()) {
        if let Some(mut rec) = world.get_mut::<ItemRecord>(entry.0) {
            rec.x = item.x;
            rec.y = item.y;
            rec.scale_x = item.scale_x;
            rec.scale_y = item.scale_y;
        }
    }
}

fn do_align(world: &mut World, mode: AlignMode) {
    let records = selected_records(world);
    if records.len() < 2 {
        return;
    }
    let before = capture_snapshot(world);
    let mut items = layout_items_from(world, &records);
    align(&mut items, mode);
    writeback_layout(world, &records, &items);
    record_undo(world, before);
    set_dirty(world);
}

fn do_arrange(world: &mut World, mode: ArrangeMode) {
    let selected = selected_records(world);
    let records = if selected.len() > 1 {
        selected
    } else {
        let mut q = world.query::<(Entity, &ItemRecord)>();
        q.iter(world).map(|(e, r)| (e, r.clone())).collect()
    };
    if records.len() < 2 {
        return;
    }
    let before = capture_snapshot(world);
    let mut items = layout_items_from(world, &records);
    match mode {
        ArrangeMode::Grid => arrange_grid(&mut items),
        ArrangeMode::Row => arrange_row(&mut items),
        ArrangeMode::Column => arrange_column(&mut items),
    }
    writeback_layout(world, &records, &items);
    record_undo(world, before);
    set_dirty(world);
    let label = match mode {
        ArrangeMode::Grid => "grid",
        ArrangeMode::Row => "row",
        ArrangeMode::Column => "column",
    };
    toast(
        world,
        format!("Arranged references in {label}"),
        ToastKind::Info,
    );
}

fn do_normalize(world: &mut World, dim: NormalizeDimension) {
    let records = selected_records(world);
    if records.len() < 2 {
        return;
    }
    let before = capture_snapshot(world);
    let mut items = layout_items_from(world, &records);
    normalize(&mut items, dim);
    writeback_layout(world, &records, &items);
    record_undo(world, before);
    set_dirty(world);
    let label = match dim {
        NormalizeDimension::Height => "heights",
        NormalizeDimension::Width => "widths",
    };
    toast(world, format!("Normalized item {label}"), ToastKind::Info);
}

fn do_undo(world: &mut World) {
    let snapshot = {
        let mut undo = world.resource_mut::<UndoStack>();
        let Some(snapshot) = undo.undo.pop_back() else {
            return;
        };
        undo.restoring = true;
        snapshot
    };
    let current = capture_snapshot(world);
    world.resource_mut::<UndoStack>().redo.push(current);
    restore_snapshot(world, snapshot);
}

fn do_redo(world: &mut World) {
    let snapshot = {
        let mut undo = world.resource_mut::<UndoStack>();
        let Some(snapshot) = undo.redo.pop() else {
            return;
        };
        undo.restoring = true;
        snapshot
    };
    let current = capture_snapshot(world);
    world.resource_mut::<UndoStack>().undo.push_back(current);
    restore_snapshot(world, snapshot);
}

fn overall_bounds(world: &mut World) -> Option<Bounds> {
    let mut q = world.query::<&ItemRecord>();
    let mut iter = q.iter(world);
    let first = iter.next()?.bounds();
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.right();
    let mut max_y = first.bottom();
    for rec in iter {
        let b = rec.bounds();
        min_x = min_x.min(b.x);
        min_y = min_y.min(b.y);
        max_x = max_x.max(b.right());
        max_y = max_y.max(b.bottom());
    }
    Some(Bounds {
        x: min_x,
        y: min_y,
        w: max_x - min_x,
        h: max_y - min_y,
    })
}

// ---------------------------------------------------------------------------
// Window close
// ---------------------------------------------------------------------------

fn handle_close_requests(
    mut close: MessageReader<WindowCloseRequested>,
    mut meta: ResMut<BoardMeta>,
    mut ui: ResMut<UiState>,
    mut exit: MessageWriter<AppExit>,
) {
    if close.read().next().is_none() {
        return;
    }
    if meta.saving {
        // Already writing; let the save finish, then exit.
        meta.pending_exit_after_save = true;
    } else if meta.dirty {
        ui.close_prompt = true;
    } else {
        exit.write(AppExit::Success);
    }
}

// ---------------------------------------------------------------------------
// File drops
// ---------------------------------------------------------------------------

fn file_drop_events(
    mut events: MessageReader<FileDragAndDrop>,
    mut ui: ResMut<UiState>,
    loader: Res<Loader>,
    meta: Res<BoardMeta>,
    viewport: Res<Viewport>,
    window: Single<&Window>,
    time: Res<Time>,
) {
    let mut paths = Vec::new();
    for event in events.read() {
        match event {
            FileDragAndDrop::DroppedFile { path_buf, .. } => {
                ui.drop_hover = false;
                paths.push(path_buf.clone());
            }
            FileDragAndDrop::HoveredFile { .. } => ui.drop_hover = true,
            FileDragAndDrop::HoveredFileCanceled { .. } => ui.drop_hover = false,
        }
    }
    if paths.is_empty() {
        return;
    }
    if ui.modal_open() {
        ui.drop_hover = false;
        return;
    }
    let pos = window
        .cursor_position()
        .map(|p| viewport.screen_to_board(p))
        .unwrap_or_else(|| viewport.screen_center_board());
    let total = paths.len();
    if let Some(batch) = loader.import_files(paths, pos, meta.open_generation) {
        if total > 1 {
            let id = ui.add_progress(
                format!("Importing {total} items…"),
                total,
                time.elapsed_secs_f64(),
            );
            if let Some(toast) = ui.toast_mut(id) {
                toast.batch = Some(batch);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Wheel zoom
// ---------------------------------------------------------------------------

fn wheel_zoom(
    mut wheel: MessageReader<MouseWheel>,
    wants: Res<EguiWantsInput>,
    ui: Res<UiState>,
    window: Single<&Window>,
    mut viewport: ResMut<Viewport>,
) {
    let mut delta = 0.0f32;
    for event in wheel.read() {
        delta += match event.unit {
            MouseScrollUnit::Line => event.y,
            MouseScrollUnit::Pixel => event.y / 40.0,
        };
    }
    // Avoid a violent jump on a single huge trackpad/free-spin event.
    let steps = delta.clamp(-4.0, 4.0);
    if steps.abs() < 0.001 {
        return;
    }
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let screen = Vec2::new(cursor.x, cursor.y);
    if ui.modal_open()
        || ui.shortcuts_open
        || ui.context_menu.is_some()
        || wants.wants_pointer_input()
        || screen.y < ui.canvas_top
    {
        return;
    }
    viewport.zoom_by(screen, steps);
}

// ---------------------------------------------------------------------------
// Keyboard
// ---------------------------------------------------------------------------

fn shortcut_input(
    keys: Res<ButtonInput<KeyCode>>,
    wants: Res<EguiWantsInput>,
    mut ui: ResMut<UiState>,
    mut actions: ResMut<ActionQueue>,
    mut exit: MessageWriter<AppExit>,
    meta: Res<BoardMeta>,
) {
    if ui.keyboard_blocked() || wants.wants_keyboard_input() {
        return;
    }
    if ui.context_menu.is_some() {
        if keys.just_pressed(KeyCode::Escape) {
            ui.context_menu = None;
        }
        return;
    }
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
        || keys.any_pressed([KeyCode::SuperLeft, KeyCode::SuperRight]);
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);

    if ctrl && keys.just_pressed(KeyCode::KeyS) {
        if shift {
            actions.push(Action::SaveBoardAs);
        } else {
            actions.push(Action::SaveBoard);
        }
        return;
    }
    if ctrl && keys.just_pressed(KeyCode::KeyO) {
        actions.push(Action::OpenBoard);
        return;
    }
    if ctrl && keys.just_pressed(KeyCode::KeyN) {
        actions.push(Action::NewBoard);
        return;
    }
    if ctrl && keys.just_pressed(KeyCode::KeyZ) {
        if shift {
            actions.push(Action::Redo);
        } else {
            actions.push(Action::Undo);
        }
        return;
    }
    if ctrl && keys.just_pressed(KeyCode::KeyY) {
        actions.push(Action::Redo);
        return;
    }
    if ctrl && keys.just_pressed(KeyCode::KeyA) {
        actions.push(Action::SelectAll);
        return;
    }
    if ctrl && keys.just_pressed(KeyCode::KeyG) {
        if shift {
            actions.push(Action::Ungroup);
        } else {
            actions.push(Action::Group);
        }
        return;
    }
    if ctrl && keys.just_pressed(KeyCode::KeyV) {
        actions.push(Action::PasteClipboard);
        return;
    }

    if keys.just_pressed(KeyCode::Delete) || keys.just_pressed(KeyCode::Backspace) {
        actions.push(Action::DeleteSelected);
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        if ui.context_menu.is_some() || ui.shortcuts_open {
            ui.context_menu = None;
            ui.shortcuts_open = false;
        } else {
            actions.push(Action::ClearSelection);
        }
        return;
    }
    if keys.just_pressed(KeyCode::KeyH) && !ctrl {
        actions.push(Action::FlipH);
        return;
    }
    if keys.just_pressed(KeyCode::KeyV) && !ctrl {
        actions.push(Action::FlipV);
        return;
    }
    if keys.just_pressed(KeyCode::BracketRight) {
        actions.push(Action::BringToFront);
        return;
    }
    if keys.just_pressed(KeyCode::BracketLeft) {
        actions.push(Action::SendToBack);
        return;
    }
    if keys.just_pressed(KeyCode::KeyT) && !ctrl {
        actions.push(Action::AddText);
        return;
    }
    if (keys.just_pressed(KeyCode::KeyF) || keys.just_pressed(KeyCode::KeyZ)) && !ctrl {
        actions.push(Action::FrameAll);
        return;
    }
    if keys.just_pressed(KeyCode::Slash) && shift {
        ui.shortcuts_open = !ui.shortcuts_open;
        return;
    }
    if keys.just_pressed(KeyCode::KeyQ) && ctrl {
        if meta.dirty || meta.saving {
            ui.close_prompt = true;
        } else {
            exit.write(AppExit::Success);
        }
    }
}

// ---------------------------------------------------------------------------
// Pointer input
// ---------------------------------------------------------------------------

fn pointer_taken(ui: &UiState, wants: &EguiWantsInput, screen: Vec2) -> bool {
    ui.modal_open()
        || ui.shortcuts_open
        || ui.context_menu.is_some()
        || wants.wants_pointer_input()
        || screen.y < ui.canvas_top
}

/// Point-in-item test in the item's local (rotated) space. Pixi's hit test
/// respects rotation; an AABB check would grab corners that are visually empty.
fn item_contains(rec: &ItemRecord, pos: Vec2) -> bool {
    let hw = rec.width * rec.scale_x / 2.0;
    let hh = rec.height * rec.scale_y / 2.0;
    let dx = pos.x - rec.x;
    let dy = pos.y - rec.y;
    let (sin, cos) = rec.rotation.sin_cos();
    let lx = dx * cos + dy * sin;
    let ly = -dx * sin + dy * cos;
    lx >= -hw && lx <= hw && ly >= -hh && ly <= hh
}

fn item_hit(records: &[(Entity, ItemRecord)], pos: Vec2) -> Option<Entity> {
    let mut best: Option<(i32, Entity)> = None;
    for (entity, rec) in records {
        if item_contains(rec, pos) && best.map(|(z, _)| rec.z_index > z).unwrap_or(true) {
            best = Some((rec.z_index, *entity));
        }
    }
    best.map(|(_, e)| e)
}

fn gizmo_hit(
    records: &[(Entity, ItemRecord)],
    selection: &Selection,
    pos: Vec2,
    zoom: f32,
) -> Option<GizmoHandle> {
    if selection.is_empty() {
        return None;
    }
    let threshold = GIZMO_HIT_THRESHOLD / zoom;
    let rotate_offset = GIZMO_ROTATE_OFFSET / zoom;
    if selection.items.len() == 1 {
        let (entity, rec) = records.iter().find(|(e, _)| *e == selection.items[0])?;
        let _ = entity;
        let cos = rec.rotation.cos();
        let sin = rec.rotation.sin();
        let hw = rec.width * rec.scale_x / 2.0;
        let hh = rec.height * rec.scale_y / 2.0;
        let dx = pos.x - rec.x;
        let dy = pos.y - rec.y;
        let lx = dx * cos + dy * sin;
        let ly = -dx * sin + dy * cos;
        if (lx * lx + (ly + hh + rotate_offset).powi(2)).sqrt() <= threshold {
            return Some(GizmoHandle::Rotate);
        }
        if ((lx + hw).powi(2) + (ly + hh).powi(2)).sqrt() <= threshold {
            return Some(GizmoHandle::ScaleTl);
        }
        if ((lx - hw).powi(2) + (ly + hh).powi(2)).sqrt() <= threshold {
            return Some(GizmoHandle::ScaleTr);
        }
        if ((lx - hw).powi(2) + (ly - hh).powi(2)).sqrt() <= threshold {
            return Some(GizmoHandle::ScaleBr);
        }
        if ((lx + hw).powi(2) + (ly - hh).powi(2)).sqrt() <= threshold {
            return Some(GizmoHandle::ScaleBl);
        }
        return None;
    }
    let bounds = selection_bounds(records, selection)?;
    let corners = [
        (bounds.x, bounds.y, GizmoHandle::ScaleTl),
        (bounds.right(), bounds.y, GizmoHandle::ScaleTr),
        (bounds.right(), bounds.bottom(), GizmoHandle::ScaleBr),
        (bounds.x, bounds.bottom(), GizmoHandle::ScaleBl),
    ];
    for (x, y, handle) in corners {
        if ((pos.x - x).powi(2) + (pos.y - y).powi(2)).sqrt() <= threshold {
            return Some(handle);
        }
    }
    None
}

fn selection_bounds(records: &[(Entity, ItemRecord)], selection: &Selection) -> Option<Bounds> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut any = false;
    for (entity, rec) in records {
        if !selection.contains(*entity) {
            continue;
        }
        any = true;
        let b = rec.bounds();
        min_x = min_x.min(b.x);
        min_y = min_y.min(b.y);
        max_x = max_x.max(b.right());
        max_y = max_y.max(b.bottom());
    }
    any.then_some(Bounds {
        x: min_x,
        y: min_y,
        w: max_x - min_x,
        h: max_y - min_y,
    })
}

fn snapshot_from_records(
    records: &[(Entity, ItemRecord)],
    groups: &Groups,
    selection: &Selection,
) -> BoardSnapshot {
    let mut items: Vec<ItemRecord> = records.iter().map(|(_, r)| r.clone()).collect();
    items.sort_by_key(|r| r.z_index);
    let selection_ids = records
        .iter()
        .filter(|(e, _)| selection.contains(*e))
        .map(|(_, r)| r.id.clone())
        .collect();
    BoardSnapshot {
        items,
        groups: groups.records(),
        selection_ids,
    }
}

#[allow(clippy::too_many_arguments)]
fn pointer_input(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    wants: Res<EguiWantsInput>,
    window: Single<&Window>,
    time: Res<Time>,
    mut viewport: ResMut<Viewport>,
    mut selection: ResMut<Selection>,
    mut drag: ResMut<DragState>,
    mut gizmo: ResMut<GizmoState>,
    mut ui: ResMut<UiState>,
    mut click: ResMut<ClickTracker>,
    groups: Res<Groups>,
    all_items: Query<(Entity, &ItemRecord)>,
    mut actions: ResMut<ActionQueue>,
    mut undo: ResMut<UndoStack>,
    mut meta: ResMut<BoardMeta>,
) {
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let screen = Vec2::new(cursor.x, cursor.y);
    let board = viewport.screen_to_board(screen);
    let taken = pointer_taken(&ui, &wants, screen);

    let records: Vec<(Entity, ItemRecord)> =
        all_items.iter().map(|(e, r)| (e, r.clone())).collect();

    let space =
        keys.pressed(KeyCode::Space) && !ui.keyboard_blocked() && !wants.wants_keyboard_input();

    // Start panning.
    if matches!(&*drag, DragState::None) && !taken {
        let right = mouse.just_pressed(MouseButton::Right);
        let middle = mouse.just_pressed(MouseButton::Middle);
        let space_left = mouse.just_pressed(MouseButton::Left) && space;
        if right || middle || space_left {
            let button = if right {
                MouseButton::Right
            } else if middle {
                MouseButton::Middle
            } else {
                MouseButton::Left
            };
            *drag = DragState::Pan {
                button,
                start_screen: screen,
                start_target: viewport.pan_target,
                moved: false,
            };
            return;
        }
    }

    // Left press selection / gizmo / marquee.
    if mouse.just_pressed(MouseButton::Left) && !space && !taken {
        let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
        let now_t = time.elapsed_secs_f64();
        let hit_now = item_hit(&records, board);

        // Double click handling.
        let is_double = now_t - click.last_press < 0.35
            && (screen - click.last_pos).length() < 6.0
            && hit_now == click.last_item;
        if is_double {
            let group_hit = hit_group_tab(&records, &groups, board);
            if let Some((gid, layout)) = group_hit {
                let pos = viewport.board_to_screen(Vec2::new(layout.tab.x, layout.tab.y));
                let title = groups
                    .map
                    .get(&gid)
                    .map(|g| g.title.clone())
                    .unwrap_or_else(|| "Group".into());
                ui.group_rename = Some(GroupRenameState {
                    group_id: gid,
                    title,
                    screen_pos: pos,
                    width: (layout.tab.w * viewport.zoom).max(100.0),
                    just_opened: true,
                });
                click.last_press = 0.0;
                return;
            }
            if let Some(entity) = hit_now {
                if let Some((_, rec)) = records.iter().find(|(e, _)| *e == entity) {
                    if rec.is_text() {
                        actions.push(Action::EditText(entity));
                        click.last_press = 0.0;
                        return;
                    }
                }
            } else {
                actions.push(Action::AddTextAt(board));
                click.last_press = 0.0;
                return;
            }
        }

        click.last_press = now_t;
        click.last_pos = screen;
        click.last_item = hit_now;

        if !selection.is_empty() {
            if let Some(handle) = gizmo_hit(&records, &selection, board, viewport.zoom) {
                let before = snapshot_from_records(&records, &groups, &selection);
                start_gizmo(
                    &records,
                    &selection,
                    handle,
                    board,
                    viewport.zoom,
                    &mut gizmo,
                    before,
                );
                return;
            }
        }

        let group_hit = hit_group_tab(&records, &groups, board);
        if let Some((gid, _layout)) = group_hit {
            selection.clear();
            for (entity, rec) in &records {
                if rec.group_id.as_deref() == Some(gid.as_str()) {
                    selection.add(*entity);
                }
            }
            let start_positions: Vec<(Entity, Vec2)> = records
                .iter()
                .filter(|(e, _)| selection.contains(*e))
                .map(|(e, r)| (*e, Vec2::new(r.x, r.y)))
                .collect();
            let before = snapshot_from_records(&records, &groups, &selection);
            *drag = DragState::Items {
                start_positions,
                start_screen: screen,
                start_board: board,
                moved: false,
                pending_single: None,
                before: Some(before),
            };
            return;
        }

        if let Some(entity) = hit_now {
            let mut pending_single = None;
            if shift {
                selection.toggle(entity);
            } else if !selection.contains(entity) {
                selection.clear();
                selection.set_single(entity);
            } else {
                pending_single = Some(entity);
            }
            let start_positions: Vec<(Entity, Vec2)> = records
                .iter()
                .filter(|(e, _)| selection.contains(*e))
                .map(|(e, r)| (*e, Vec2::new(r.x, r.y)))
                .collect();
            let before = snapshot_from_records(&records, &groups, &selection);
            *drag = DragState::Items {
                start_positions,
                start_screen: screen,
                start_board: board,
                moved: false,
                pending_single,
                before: Some(before),
            };
        } else {
            if !shift {
                selection.clear();
                gizmo.reset();
            }
            *drag = DragState::Marquee {
                start: board,
                current: board,
                additive: shift,
            };
        }
        return;
    }

    // Release: finish pan / drag / marquee.
    if mouse.just_released(MouseButton::Left)
        || mouse.just_released(MouseButton::Right)
        || mouse.just_released(MouseButton::Middle)
    {
        let released = if mouse.just_released(MouseButton::Left) {
            MouseButton::Left
        } else if mouse.just_released(MouseButton::Right) {
            MouseButton::Right
        } else {
            MouseButton::Middle
        };
        let next = DragState::None;
        match &*drag {
            DragState::Pan { button, moved, .. } if *button == released => {
                if released == MouseButton::Right && !*moved {
                    if viewport.menu_suppress <= 0.0 {
                        ui.context_menu = Some(screen);
                    }
                } else if *moved {
                    viewport.suppress_menu();
                }
            }
            DragState::Items {
                moved,
                pending_single,
                before,
                ..
            } if released == MouseButton::Left => {
                if !*moved {
                    if let Some(single) = pending_single {
                        selection.clear();
                        selection.set_single(*single);
                    }
                } else if let Some(snapshot) = before.clone() {
                    undo.record(snapshot);
                    meta.mark_dirty();
                }
            }
            DragState::Marquee {
                start,
                current,
                additive,
            } if released == MouseButton::Left => {
                let start_screen = viewport.board_to_screen(*start);
                let end_screen = viewport.board_to_screen(*current);
                let size = (end_screen - start_screen).abs();
                if size.x >= MARQUEE_MIN || size.y >= MARQUEE_MIN {
                    let b = Bounds {
                        x: start.x.min(current.x),
                        y: start.y.min(current.y),
                        w: (current.x - start.x).abs(),
                        h: (current.y - start.y).abs(),
                    };
                    if !*additive {
                        selection.clear();
                    }
                    for (entity, rec) in &records {
                        if rec.bounds().intersects(&b) {
                            selection.add(*entity);
                        }
                    }
                }
            }
            _ => {}
        }
        *drag = next;

        if matches!(*gizmo, GizmoState::Single { .. } | GizmoState::Multi { .. }) {
            let changed = gizmo.changed();
            let before = gizmo.take_before();
            if changed {
                if let Some(snapshot) = before {
                    undo.record(snapshot);
                    meta.mark_dirty();
                }
            }
            *gizmo = GizmoState::Idle;
        }
        return;
    }
}

// ---------------------------------------------------------------------------
// Cursor feedback
// ---------------------------------------------------------------------------

fn update_cursor(
    keys: Res<ButtonInput<KeyCode>>,
    wants: Res<EguiWantsInput>,
    window: Single<(&Window, &mut CursorIcon)>,
    viewport: Res<Viewport>,
    ui: Res<UiState>,
    drag: Res<DragState>,
    selection: Res<Selection>,
    groups: Res<Groups>,
    items: Query<(Entity, &ItemRecord)>,
) {
    let (window, mut icon) = window.into_inner();
    let screen = window.cursor_position().map(|p| Vec2::new(p.x, p.y));
    let desired = match screen {
        Some(screen) if screen.y >= ui.canvas_top && !ui.modal_open() => {
            if matches!(*drag, DragState::Pan { .. }) {
                SystemCursorIcon::Grabbing
            } else if keys.pressed(KeyCode::Space) {
                SystemCursorIcon::Grab
            } else if ui.context_menu.is_none() && !wants.wants_pointer_input() {
                let board = viewport.screen_to_board(screen);
                let records: Vec<(Entity, ItemRecord)> =
                    items.iter().map(|(e, r)| (e, r.clone())).collect();
                match gizmo_hit(&records, &selection, board, viewport.zoom) {
                    Some(GizmoHandle::ScaleTl | GizmoHandle::ScaleBr) => {
                        SystemCursorIcon::NwseResize
                    }
                    Some(GizmoHandle::ScaleTr | GizmoHandle::ScaleBl) => {
                        SystemCursorIcon::NeswResize
                    }
                    Some(GizmoHandle::Rotate) => SystemCursorIcon::Crosshair,
                    None => {
                        if hit_group_tab(&records, &groups, board).is_some() {
                            SystemCursorIcon::Pointer
                        } else {
                            SystemCursorIcon::Default
                        }
                    }
                }
            } else {
                SystemCursorIcon::Default
            }
        }
        _ => SystemCursorIcon::Default,
    };
    *icon = CursorIcon::System(desired);
}

// ---------------------------------------------------------------------------
// Continuous drag / gizmo updates (needs item mutation + Time)
// ---------------------------------------------------------------------------

fn pointer_motion(
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<&Window>,
    mut viewport: ResMut<Viewport>,
    mut drag: ResMut<DragState>,
    mut gizmo: ResMut<GizmoState>,
    mut items: Query<(Entity, &mut ItemRecord)>,
) {
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    let screen = Vec2::new(cursor.x, cursor.y);
    let board = viewport.screen_to_board(screen);

    match &mut *drag {
        DragState::Pan {
            start_screen,
            start_target,
            moved,
            ..
        } => {
            let delta = screen - *start_screen;
            if delta.length() > PAN_MOVE_THRESHOLD {
                *moved = true;
            }
            viewport.pan_target = *start_target + delta;
        }
        DragState::Items {
            start_positions,
            start_screen,
            start_board,
            moved,
            ..
        } => {
            if !*moved && (screen - *start_screen).length() > ITEM_DRAG_THRESHOLD {
                *moved = true;
            }
            if *moved {
                let delta = board - *start_board;
                for (entity, start) in start_positions.iter() {
                    if let Ok((_, mut rec)) = items.get_mut(*entity) {
                        rec.x = start.x + delta.x;
                        rec.y = start.y + delta.y;
                    }
                }
            }
        }
        DragState::Marquee { current, .. } => {
            *current = board;
        }
        DragState::None => {}
    }

    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    match &mut *gizmo {
        GizmoState::Single {
            handle,
            item,
            start,
            start_mouse,
            changed,
            ..
        } => {
            update_single_gizmo(
                *handle,
                *item,
                start,
                *start_mouse,
                board,
                shift,
                &mut items,
                changed,
            );
        }
        GizmoState::Multi {
            pivot,
            initial_dist,
            items: starts,
            changed,
            ..
        } => {
            let current_dist = (board - *pivot).length();
            if *initial_dist > 0.001 {
                let factor = (current_dist / *initial_dist).max(SCALE_MIN);
                for entry in starts.iter() {
                    if let Ok((_, mut rec)) = items.get_mut(entry.entity) {
                        rec.x = pivot.x + (entry.x - pivot.x) * factor;
                        rec.y = pivot.y + (entry.y - pivot.y) * factor;
                        rec.scale_x = (entry.scale_x * factor).max(SCALE_MIN);
                        rec.scale_y = (entry.scale_y * factor).max(SCALE_MIN);
                    }
                }
                *changed = true;
            }
        }
        GizmoState::Idle => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn update_single_gizmo(
    handle: GizmoHandle,
    item: Entity,
    start: &GizmoStart,
    start_mouse: Vec2,
    board: Vec2,
    shift: bool,
    items: &mut Query<(Entity, &mut ItemRecord)>,
    changed: &mut bool,
) {
    let Ok((_, mut rec)) = items.get_mut(item) else {
        return;
    };
    if handle == GizmoHandle::Rotate {
        let current_angle = (board.y - start.y).atan2(board.x - start.x);
        let mut angle = start.rotation + (current_angle - start.start_angle);
        if shift {
            angle = (angle / ROTATE_SNAP).round() * ROTATE_SNAP;
        }
        if (rec.rotation - angle).abs() > 0.0001 {
            rec.rotation = angle;
            *changed = true;
        }
        return;
    }
    let center = Vec2::new(start.x, start.y);
    let initial_dist = (start_mouse - center).length();
    let current_dist = (board - center).length();
    if initial_dist > 0.001 {
        let factor = current_dist / initial_dist;
        rec.scale_x = (start.scale_x * factor).max(SCALE_MIN);
        rec.scale_y = (start.scale_y * factor).max(SCALE_MIN);
        *changed = true;
    }
}

fn start_gizmo(
    records: &[(Entity, ItemRecord)],
    selection: &Selection,
    handle: GizmoHandle,
    board: Vec2,
    _zoom: f32,
    gizmo: &mut GizmoState,
    before: BoardSnapshot,
) {
    if selection.items.len() == 1 {
        let Some((_, rec)) = records.iter().find(|(e, _)| *e == selection.items[0]) else {
            return;
        };
        let start_angle = (board.y - rec.y).atan2(board.x - rec.x);
        *gizmo = GizmoState::Single {
            handle,
            item: selection.items[0],
            start: GizmoStart {
                x: rec.x,
                y: rec.y,
                width: rec.width,
                height: rec.height,
                scale_x: rec.scale_x,
                scale_y: rec.scale_y,
                rotation: rec.rotation,
                start_angle,
            },
            start_mouse: board,
            before: Some(before),
            changed: false,
        };
        return;
    }
    let Some(bounds) = selection_bounds(records, selection) else {
        return;
    };
    let pivot = match handle {
        GizmoHandle::ScaleBr => Vec2::new(bounds.x, bounds.y),
        GizmoHandle::ScaleBl => Vec2::new(bounds.right(), bounds.y),
        GizmoHandle::ScaleTr => Vec2::new(bounds.x, bounds.bottom()),
        GizmoHandle::ScaleTl | GizmoHandle::Rotate => Vec2::new(bounds.right(), bounds.bottom()),
    };
    let initial_dist = (board - pivot).length();
    let starts = records
        .iter()
        .filter(|(e, _)| selection.contains(*e))
        .map(|(e, r)| MultiItemStart {
            entity: *e,
            x: r.x,
            y: r.y,
            scale_x: r.scale_x,
            scale_y: r.scale_y,
        })
        .collect();
    *gizmo = GizmoState::Multi {
        pivot,
        initial_dist,
        items: starts,
        before: Some(before),
        changed: false,
    };
}

// A small helper shim so the state enum stays plain data.
impl GizmoState {
    pub fn reset(&mut self) {
        *self = GizmoState::Idle;
    }
    pub fn changed(&self) -> bool {
        match self {
            GizmoState::Single { changed, .. } | GizmoState::Multi { changed, .. } => *changed,
            GizmoState::Idle => false,
        }
    }
    pub fn take_before(&mut self) -> Option<BoardSnapshot> {
        match self {
            GizmoState::Single { before, .. } | GizmoState::Multi { before, .. } => before.take(),
            GizmoState::Idle => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Loader drain
// ---------------------------------------------------------------------------

fn snapshot_from_item_query(
    items: &Query<(Entity, &mut ItemRecord, &mut Sprite)>,
    groups: &Groups,
    selection: &Selection,
) -> BoardSnapshot {
    let mut records: Vec<ItemRecord> = items.iter().map(|(_, r, _)| r.clone()).collect();
    records.sort_by_key(|r| r.z_index);
    let selection_ids = items
        .iter()
        .filter(|(e, _, _)| selection.contains(*e))
        .map(|(_, r, _)| r.id.clone())
        .collect();
    BoardSnapshot {
        items: records,
        groups: groups.records(),
        selection_ids,
    }
}

fn cache_media(
    cache: &mut TextureCache,
    images: &mut Assets<Image>,
    id: &str,
    decoded: DecodedMedia,
) -> (Handle<Image>, Vec<Handle<Image>>, Vec<f32>) {
    let source_path = decoded.source_path.clone();
    let delays = decoded.delays.clone();
    let mut frames = Vec::with_capacity(decoded.frames.len());
    for frame in decoded.frames {
        frames.push(images.add(frame));
    }
    let first = frames.first().cloned().unwrap_or_default();
    cache.entries.insert(
        id.to_string(),
        crate::items::TextureEntry {
            image: first.clone(),
            frames: frames.clone(),
            delays_ms: delays.clone(),
            source_path: (!source_path.as_os_str().is_empty()).then_some(source_path),
        },
    );
    (first, frames, delays)
}

#[allow(clippy::too_many_arguments)]
fn drain_loader(
    mut commands: Commands,
    loader: Res<Loader>,
    mut images: ResMut<Assets<Image>>,
    mut cache: ResMut<TextureCache>,
    mut items: Query<(Entity, &mut ItemRecord, &mut Sprite)>,
    placeholder: Option<Res<PlaceholderImage>>,
    mut meta: ResMut<BoardMeta>,
    mut selection: ResMut<Selection>,
    mut ui: ResMut<UiState>,
    mut batches: ResMut<ImportBatches>,
    mut spawn_queue: ResMut<SpawnQueue>,
    groups: Res<Groups>,
    mut undo: ResMut<UndoStack>,
    time: Res<Time>,
) {
    let now_t = time.elapsed_secs_f64();
    while let Ok(event) = loader.event_rx.try_recv() {
        match event {
            LoadEvent::BoardMedia {
                generation,
                item_id,
                result,
            } => {
                if generation != meta.open_generation {
                    // The user opened another board while this decode was in
                    // flight; drop the stale result.
                    continue;
                }
                let mut remaining_done = false;
                if let Some(id) = ui.open_toast {
                    ui.open_remaining = ui.open_remaining.saturating_sub(1);
                    if ui.open_remaining == 0 {
                        if let Some(toast) = ui.toast_mut(id) {
                            toast.finished = true;
                            toast.kind = ToastKind::Success;
                            toast.expires_at = now_t + 2.0;
                            toast.progress = toast.progress.map(|(_, total)| (total, total));
                        }
                        ui.open_toast = None;
                        remaining_done = true;
                    } else if let Some(toast) = ui.toast_mut(id) {
                        if let Some((done, total)) = toast.progress {
                            toast.progress = Some((done + 1, total));
                        }
                    }
                }
                let _ = remaining_done;
                match result {
                    Ok(decoded) => {
                        let (first, frames, delays) =
                            cache_media(&mut cache, &mut images, &item_id, decoded);
                        let entity = items
                            .iter_mut()
                            .find(|(_, rec, _)| rec.id == item_id)
                            .map(|(e, _, _)| e);
                        if let Some(entity) = entity {
                            if let Ok((_, _, mut sprite)) = items.get_mut(entity) {
                                sprite.image = first;
                            }
                            if frames.len() > 1 {
                                commands.entity(entity).insert(AnimatedGif {
                                    frames,
                                    delays_ms: delays,
                                    frame: 0,
                                    elapsed_ms: 0.0,
                                });
                            }
                        }
                    }
                    Err(err) => {
                        ui.add_toast(
                            format!("Failed to load media: {err}"),
                            ToastKind::Error,
                            now_t,
                            TOAST_DURATION_SECS,
                        );
                    }
                }
            }
            LoadEvent::Import {
                generation,
                batch_id,
                index,
                total,
                display_name,
                result,
            } => {
                if generation != meta.open_generation {
                    continue;
                }
                let cancelled = ui.is_batch_cancelled(batch_id);
                match result {
                    Ok(imported) if !cancelled => {
                        if index == 0 {
                            undo.record(snapshot_from_item_query(&items, &groups, &selection));
                        }
                        let rec = ItemRecord::new_image(
                            generate_id("img"),
                            imported.suggested_file.clone(),
                            imported.position.x,
                            imported.position.y,
                            imported.decoded.width as f32,
                            imported.decoded.height as f32,
                            meta.next_z(),
                        );
                        let id = rec.id.clone();
                        let (_first, _frames, _delays) =
                            cache_media(&mut cache, &mut images, &id, imported.decoded);
                        let extras = ItemExtras {
                            source_path: cache.entries.get(&id).and_then(|e| e.source_path.clone()),
                        };
                        if let Some(placeholder) = &placeholder {
                            let entity =
                                spawn_item(&mut commands, &cache, &placeholder.0, &rec, extras);
                            if batch_id == 0 {
                                selection.clear();
                                selection.set_single(entity);
                            } else {
                                batches.map.entry(batch_id).or_default().push(entity);
                            }
                        }
                        meta.mark_dirty();
                        if batch_id == 0 {
                            ui.add_toast(
                                "Pasted image from clipboard",
                                ToastKind::Success,
                                now_t,
                                TOAST_DURATION_SECS,
                            );
                        }
                    }
                    Ok(_) => {}
                    Err(err) if !cancelled => {
                        ui.add_toast(
                            format!("Failed importing {display_name}: {err}"),
                            ToastKind::Error,
                            now_t,
                            TOAST_DURATION_SECS,
                        );
                    }
                    Err(_) => {}
                }

                if let Some(toast) = ui.toasts.iter_mut().find(|t| t.batch == Some(batch_id)) {
                    toast.progress = Some((index + 1, total));
                    toast.expires_at = now_t + TOAST_STALL_SECS;
                    if index + 1 >= total {
                        toast.finished = true;
                        toast.expires_at = now_t + 2.0;
                        toast.message = format!("Imported {total} items");
                        toast.kind = ToastKind::Success;
                    }
                }
                if index + 1 >= total {
                    if batch_id != 0 {
                        if let Some(entities) = batches.map.remove(&batch_id) {
                            if !entities.is_empty() {
                                selection.clear();
                                for e in entities {
                                    selection.add(e);
                                }
                            }
                        }
                    }
                }
            }
            LoadEvent::Video {
                generation,
                batch_id,
                index,
                total,
                position,
                source,
                suggested_file,
            } => {
                if generation != meta.open_generation {
                    continue;
                }
                if batch_id != 0 && ui.is_batch_cancelled(batch_id) {
                    continue;
                }
                if index == 0 {
                    undo.record(snapshot_from_item_query(&items, &groups, &selection));
                }
                let rec = ItemRecord::new_video(
                    generate_id("vid"),
                    suggested_file,
                    position.x,
                    position.y,
                    640.0,
                    360.0,
                    meta.next_z(),
                );
                if let Some(placeholder) = &placeholder {
                    // Remember the source file even though video has no
                    // texture, so undo/redo can still save the original.
                    cache.entries.insert(
                        rec.id.clone(),
                        crate::items::TextureEntry {
                            image: Handle::default(),
                            frames: Vec::new(),
                            delays_ms: Vec::new(),
                            source_path: Some(source.clone()),
                        },
                    );
                    let entity = spawn_item(
                        &mut commands,
                        &cache,
                        &placeholder.0,
                        &rec,
                        ItemExtras {
                            source_path: Some(source),
                        },
                    );
                    if batch_id == 0 {
                        selection.clear();
                        selection.set_single(entity);
                    } else {
                        batches.map.entry(batch_id).or_default().push(entity);
                    }
                    meta.mark_dirty();
                }
                if let Some(toast) = ui.toasts.iter_mut().find(|t| t.batch == Some(batch_id)) {
                    toast.progress = Some((index + 1, total));
                    toast.expires_at = now_t + TOAST_STALL_SECS;
                    if index + 1 >= total {
                        toast.finished = true;
                        toast.expires_at = now_t + 2.0;
                        toast.message = format!("Imported {total} items");
                        toast.kind = ToastKind::Success;
                    }
                }
                if index + 1 >= total && batch_id != 0 {
                    if let Some(entities) = batches.map.remove(&batch_id) {
                        if !entities.is_empty() {
                            selection.clear();
                            for e in entities {
                                selection.add(e);
                            }
                        }
                    }
                }
            }
            LoadEvent::Remote {
                generation,
                display_name,
                position,
                clipboard_text,
                result,
            } => {
                if generation != meta.open_generation {
                    continue;
                }
                match result {
                    Ok(imported) => {
                        undo.record(snapshot_from_item_query(&items, &groups, &selection));
                        let rec = ItemRecord::new_image(
                            generate_id("img"),
                            imported.suggested_file.clone(),
                            position.x,
                            position.y,
                            imported.decoded.width as f32,
                            imported.decoded.height as f32,
                            meta.next_z(),
                        );
                        let id = rec.id.clone();
                        cache_media(&mut cache, &mut images, &id, imported.decoded);
                        let extras = ItemExtras {
                            source_path: cache.entries.get(&id).and_then(|e| e.source_path.clone()),
                        };
                        if let Some(placeholder) = &placeholder {
                            let entity =
                                spawn_item(&mut commands, &cache, &placeholder.0, &rec, extras);
                            selection.clear();
                            selection.set_single(entity);
                        }
                        meta.mark_dirty();
                        ui.add_toast(
                            "Added reference from web!",
                            ToastKind::Success,
                            now_t,
                            TOAST_DURATION_SECS,
                        );
                    }
                    Err(err) => {
                        if let Some(text) = clipboard_text {
                            undo.record(snapshot_from_item_query(&items, &groups, &selection));
                            let mut rec = ItemRecord::new_text(
                                generate_id("text"),
                                position.x,
                                position.y,
                                text,
                                meta.next_z(),
                            );
                            resize_text_item(&mut rec);
                            selection.clear();
                            selection.pending_ids = vec![rec.id.clone()];
                            spawn_queue.0.push((rec, ItemExtras { source_path: None }));
                            meta.mark_dirty();
                            ui.add_toast(
                                format!("Could not fetch link; added it as a note ({err})"),
                                ToastKind::Warning,
                                now_t,
                                TOAST_DURATION_SECS,
                            );
                        } else {
                            ui.add_toast(
                                format!("Could not download {display_name}: {err}"),
                                ToastKind::Error,
                                now_t,
                                TOAST_DURATION_SECS,
                            );
                        }
                    }
                }
            }
            LoadEvent::Notice(message, kind) => {
                ui.add_toast(message, kind, now_t, TOAST_DURATION_SECS);
            }
        }
    }
}

fn apply_spawn_queue(
    mut commands: Commands,
    mut queue: ResMut<SpawnQueue>,
    cache: Res<TextureCache>,
    placeholder: Option<Res<PlaceholderImage>>,
    mut selection: ResMut<Selection>,
    mut meta: ResMut<BoardMeta>,
) {
    let Some(placeholder) = &placeholder else {
        return;
    };
    for (rec, extras) in queue.0.drain(..) {
        let entity = spawn_item(&mut commands, &cache, &placeholder.0, &rec, extras);
        if selection.pending_ids.iter().any(|id| id == &rec.id) {
            selection.add(entity);
        }
        meta.next_z = meta.next_z.max(rec.z_index + 1);
    }
    selection.pending_ids.clear();
}

fn sync_window_title(meta: Res<BoardMeta>, window: Single<&mut Window>) {
    let title = if meta.dirty {
        format!("● {} — Taboret", meta.name)
    } else {
        format!("{} — Taboret", meta.name)
    };
    let mut window = window.into_inner();
    if window.title != title {
        window.title = title;
    }
}

fn retain_selection(mut selection: ResMut<Selection>, question: Query<Entity, With<ItemRecord>>) {
    selection.retain_existing(|e| question.contains(e));
}

fn tick_toasts(mut ui: ResMut<UiState>, time: Res<Time>) {
    let now_t = time.elapsed_secs_f64();
    ui.toasts
        .retain(|t| t.expires_at > now_t || (t.progress.is_some() && !t.finished));
    for toast in &mut ui.toasts {
        if let Some((_, _)) = toast.progress {
            if !toast.finished && toast.expires_at <= now_t {
                toast.kind = ToastKind::Warning;
                toast.message = "Stalled…".to_string();
                toast.expires_at = now_t + TOAST_STALL_SECS;
                break;
            }
        }
    }
}

fn drain_save_results(
    channel: Res<SaveChannel>,
    mut meta: ResMut<BoardMeta>,
    mut ui: ResMut<UiState>,
    mut exit: MessageWriter<AppExit>,
    time: Res<Time>,
) {
    for result in channel.rx.try_iter() {
        meta.saving = false;
        if let Some(err) = result.error {
            meta.pending_exit_after_save = false;
            ui.add_toast(
                format!("Failed to save: {err}"),
                ToastKind::Error,
                time.elapsed_secs_f64(),
                TOAST_DURATION_SECS,
            );
            continue;
        }
        meta.folder = Some(result.folder.clone());
        let edited_during_save = meta.edit_generation != result.generation;
        meta.dirty = edited_during_save;
        let pending_exit = meta.pending_exit_after_save;
        meta.pending_exit_after_save = false;
        ui.add_toast(
            format!("Board saved successfully ({})", result.folder.display()),
            ToastKind::Success,
            time.elapsed_secs_f64(),
            TOAST_DURATION_SECS,
        );
        for warning in result.warnings {
            ui.add_toast(
                warning,
                ToastKind::Warning,
                time.elapsed_secs_f64(),
                TOAST_DURATION_SECS,
            );
        }
        if pending_exit {
            if edited_during_save {
                ui.close_prompt = true;
            } else {
                exit.write(AppExit::Success);
            }
        }
    }
}
