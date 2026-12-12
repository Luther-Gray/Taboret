//! Shared runtime state: selection, input state machines, board metadata,
//! undo snapshots, and the action queue that connects egui to the board.

use std::collections::VecDeque;
use std::path::PathBuf;

use bevy::prelude::*;

use crate::layout::{AlignMode, NormalizeDimension};
use crate::model::{GroupRecord, ItemRecord};

// ---------------------------------------------------------------------------
// Selection
// ---------------------------------------------------------------------------

#[derive(Resource, Default, Debug)]
pub struct Selection {
    pub items: Vec<Entity>,
    /// Item ids the spawn queue should select when those records appear
    /// (used by undo/redo restore).
    pub pending_ids: Vec<String>,
}

impl Selection {
    pub fn contains(&self, entity: Entity) -> bool {
        self.items.contains(&entity)
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
    pub fn len(&self) -> usize {
        self.items.len()
    }
    pub fn clear(&mut self) {
        self.items.clear();
    }
    pub fn set_single(&mut self, entity: Entity) {
        self.items.clear();
        self.items.push(entity);
    }
    pub fn toggle(&mut self, entity: Entity) {
        if let Some(pos) = self.items.iter().position(|e| *e == entity) {
            self.items.remove(pos);
        } else {
            self.items.push(entity);
        }
    }
    pub fn add(&mut self, entity: Entity) {
        if !self.contains(entity) {
            self.items.push(entity);
        }
    }
    pub fn retain_existing(&mut self, alive: impl Fn(Entity) -> bool) {
        self.items.retain(|e| alive(*e));
    }
}

// ---------------------------------------------------------------------------
// Board metadata
// ---------------------------------------------------------------------------

#[derive(Resource, Debug)]
pub struct BoardMeta {
    pub folder: Option<PathBuf>,
    pub name: String,
    pub dirty: bool,
    pub edit_generation: u64,
    pub open_generation: u64,
    pub saving: bool,
    pub pending_exit_after_save: bool,
    pub next_z: i32,
}

impl Default for BoardMeta {
    fn default() -> Self {
        Self {
            folder: None,
            name: crate::constants::DEFAULT_BOARD_NAME.to_string(),
            dirty: false,
            edit_generation: 0,
            open_generation: 0,
            saving: false,
            pending_exit_after_save: false,
            next_z: 1,
        }
    }
}

impl BoardMeta {
    /// Mark the board modified and bump the edit generation so an in-flight
    /// save can tell whether edits landed while it was writing.
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.edit_generation = self.edit_generation.wrapping_add(1);
    }

    pub fn next_z(&mut self) -> i32 {
        let z = self.next_z;
        self.next_z += 1;
        z
    }
}

// ---------------------------------------------------------------------------
// Undo / redo
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct BoardSnapshot {
    pub items: Vec<ItemRecord>,
    pub groups: Vec<GroupRecord>,
    pub selection_ids: Vec<String>,
}

#[derive(Resource, Default)]
pub struct UndoStack {
    pub undo: VecDeque<BoardSnapshot>,
    pub redo: Vec<BoardSnapshot>,
    /// Set by undo/redo while restoring so systems don't record a snapshot of
    /// their own restore.
    pub restoring: bool,
}

impl UndoStack {
    pub fn record(&mut self, snapshot: BoardSnapshot) {
        if self.restoring {
            return;
        }
        self.undo.push_back(snapshot);
        while self.undo.len() > crate::constants::UNDO_CAP {
            self.undo.pop_front();
        }
        self.redo.clear();
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

// ---------------------------------------------------------------------------
// Mouse / pointer state machines
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GizmoStart {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation: f32,
    pub start_angle: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultiItemStart {
    pub entity: Entity,
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GizmoHandle {
    ScaleTl,
    ScaleTr,
    ScaleBr,
    ScaleBl,
    Rotate,
}

#[derive(Resource, Debug, Default)]
pub enum GizmoState {
    #[default]
    Idle,
    Single {
        handle: GizmoHandle,
        item: Entity,
        start: GizmoStart,
        start_mouse: Vec2,
        before: Option<BoardSnapshot>,
        changed: bool,
    },
    Multi {
        pivot: Vec2,
        initial_dist: f32,
        items: Vec<MultiItemStart>,
        before: Option<BoardSnapshot>,
        changed: bool,
    },
}

#[derive(Resource, Debug, Default)]
pub enum DragState {
    #[default]
    None,
    Pan {
        button: MouseButton,
        start_screen: Vec2,
        start_target: Vec2,
        moved: bool,
    },
    Items {
        start_positions: Vec<(Entity, Vec2)>,
        start_screen: Vec2,
        start_board: Vec2,
        moved: bool,
        pending_single: Option<Entity>,
        before: Option<BoardSnapshot>,
    },
    Marquee {
        start: Vec2,
        current: Vec2,
        additive: bool,
    },
}

// ---------------------------------------------------------------------------
// Action queue (egui -> ECS)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmKind {
    NewBoard,
    OpenBoard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArrangeMode {
    Grid,
    Row,
    Column,
}

#[derive(Debug, Clone)]
pub enum Action {
    NewBoard,
    OpenBoard,
    SaveBoard,
    SaveBoardAs,
    SaveToParent(String),
    AddMedia,
    AddText,
    AddTextAt(Vec2),
    AddUrl(String),
    FrameAll,
    Undo,
    Redo,
    SelectAll,
    ClearSelection,
    DeleteSelected,
    FlipH,
    FlipV,
    Group,
    Ungroup,
    BringToFront,
    SendToBack,
    Align(AlignMode),
    Arrange(ArrangeMode),
    Normalize(NormalizeDimension),
    EditText(Entity),
    RenameGroup(String, String),
    CommitText(Entity, String),
    CloseSave,
    CloseDiscard,
    CloseCancel,
    ConfirmNew,
    CancelNew,
    PasteClipboard,
}

#[derive(Resource, Default)]
pub struct ActionQueue(pub Vec<Action>);

impl ActionQueue {
    pub fn push(&mut self, action: Action) {
        self.0.push(action);
    }
}

// ---------------------------------------------------------------------------
// Deferred work queues / background channels
// ---------------------------------------------------------------------------

#[derive(Resource, Default)]
pub struct SpawnQueue(pub Vec<(ItemRecord, crate::items::ItemExtras)>);

#[derive(Resource, Default)]
pub struct ImportBatches {
    pub map: std::collections::HashMap<u64, Vec<Entity>>,
}

#[derive(Resource, Debug, Default)]
pub struct ClickTracker {
    pub last_press: f64,
    pub last_pos: Vec2,
    pub last_item: Option<Entity>,
}

pub struct SaveResult {
    pub folder: std::path::PathBuf,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    /// `BoardMeta::edit_generation` captured when the save started.
    pub generation: u64,
}

#[derive(Resource)]
pub struct SaveChannel {
    pub tx: crossbeam_channel::Sender<SaveResult>,
    pub rx: crossbeam_channel::Receiver<SaveResult>,
}

impl Default for SaveChannel {
    fn default() -> Self {
        let (tx, rx) = crossbeam_channel::unbounded();
        Self { tx, rx }
    }
}

// ---------------------------------------------------------------------------
// Dialogs + toasts (owned by the UI layer)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct TextEditorState {
    pub entity: Entity,
    pub text: String,
    pub just_opened: bool,
}

#[derive(Debug, Clone)]
pub struct GroupRenameState {
    pub group_id: String,
    pub title: String,
    pub screen_pos: Vec2,
    pub width: f32,
    pub just_opened: bool,
}

#[derive(Debug, Clone)]
pub struct ConfirmState {
    pub kind: ConfirmKind,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct SavePromptState {
    pub name: String,
    pub just_opened: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub id: u64,
    pub message: String,
    pub kind: ToastKind,
    pub progress: Option<(usize, usize)>,
    pub finished: bool,
    pub expires_at: f64,
    pub batch: Option<u64>,
}

#[derive(Resource, Default)]
pub struct UiState {
    pub shortcuts_open: bool,
    pub add_url_open: bool,
    pub add_url_text: String,
    pub text_editor: Option<TextEditorState>,
    pub group_rename: Option<GroupRenameState>,
    pub confirm: Option<ConfirmState>,
    pub save_prompt: Option<SavePromptState>,
    pub context_menu: Option<Vec2>,
    pub close_prompt: bool,
    pub canvas_top: f32,
    pub drop_hover: bool,
    pub toasts: Vec<Toast>,
    pub cancelled_batches: Vec<u64>,
    pub next_toast_id: u64,
    pub open_toast: Option<u64>,
    pub open_remaining: usize,
    pub add_url_focus: bool,
    pub style_applied: bool,
}

impl UiState {
    pub fn modal_open(&self) -> bool {
        self.text_editor.is_some()
            || self.group_rename.is_some()
            || self.confirm.is_some()
            || self.save_prompt.is_some()
            || self.close_prompt
            || self.add_url_open
    }

    pub fn keyboard_blocked(&self) -> bool {
        self.modal_open() || self.shortcuts_open
    }

    pub fn add_toast(
        &mut self,
        message: impl Into<String>,
        kind: ToastKind,
        now: f64,
        duration: f64,
    ) -> u64 {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            message: message.into(),
            kind,
            progress: None,
            finished: false,
            expires_at: now + duration,
            batch: None,
        });
        id
    }

    pub fn add_progress(&mut self, message: impl Into<String>, total: usize, now: f64) -> u64 {
        let id = self.next_toast_id;
        self.next_toast_id += 1;
        self.toasts.push(Toast {
            id,
            message: message.into(),
            kind: ToastKind::Info,
            progress: Some((0, total)),
            finished: false,
            expires_at: now + crate::constants::TOAST_STALL_SECS,
            batch: None,
        });
        id
    }

    pub fn toast_mut(&mut self, id: u64) -> Option<&mut Toast> {
        self.toasts.iter_mut().find(|t| t.id == id)
    }

    pub fn is_batch_cancelled(&self, batch: u64) -> bool {
        self.cancelled_batches.contains(&batch)
    }
}
