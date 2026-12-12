//! egui shell and board overlay.
//!
//! Everything painted here (selection, gizmo, marquee, hints) lives above the
//! Bevy scene, which fixes the legacy "gizmo hides behind items" bug.

use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPrimaryContextPass, egui};

use crate::constants::*;
use crate::items::Groups;
use crate::layout::{AlignMode, NormalizeDimension};
use crate::model::{BoardFile, Bounds, ItemRecord};
use crate::state::*;
use crate::viewport::Viewport;

pub struct BoardUiPlugin;

impl Plugin for BoardUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(EguiPrimaryContextPass, ui_pass);
    }
}

#[allow(clippy::too_many_arguments)]
fn ui_pass(
    mut contexts: EguiContexts,
    mut state: ResMut<UiState>,
    mut actions: ResMut<ActionQueue>,
    mut meta: ResMut<BoardMeta>,
    selection: Res<Selection>,
    viewport: Res<Viewport>,
    undo: Res<UndoStack>,
    drag: Res<DragState>,
    groups: Res<Groups>,
    items: Query<&ItemRecord>,
    time: Res<Time>,
) -> Result {
    let ctx = contexts.ctx_mut()?.clone();

    if !state.style_applied {
        apply_style(&ctx);
        state.style_applied = true;
    }

    let mut root = egui::Ui::new(
        ctx.clone(),
        "taboret_root".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );

    top_bar(
        &ctx,
        &mut root,
        &mut state,
        &mut actions,
        &mut meta,
        &undo,
        groups.as_ref(),
    );
    let single_is_text = selection.items.len() == 1
        && items
            .get(selection.items[0])
            .map(|rec| rec.is_text())
            .unwrap_or(false);
    context_bar(
        &ctx,
        &mut root,
        &mut state,
        &mut actions,
        &selection,
        &meta,
        single_is_text,
    );
    let canvas_top = state.canvas_top;

    paint_board_overlay(
        &ctx, canvas_top, &state, &selection, &viewport, &drag, &items,
    );

    context_menu(
        &ctx,
        &mut state,
        &mut actions,
        &selection,
        &items,
        &viewport,
    );
    modals(&ctx, &mut state, &mut actions, &mut meta, &viewport, &items);
    toasts(&ctx, &mut state, canvas_top, time.elapsed_secs_f64());

    Ok(())
}

fn apply_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = egui::Color32::from_rgb(20, 20, 23);
    visuals.window_fill = egui::Color32::from_rgb(28, 28, 32);
    visuals.extreme_bg_color = egui::Color32::from_rgb(14, 14, 16);
    visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(28, 28, 32);
    visuals.selection.bg_fill = egui::Color32::from_rgb(37, 99, 235);
    visuals.hyperlink_color = egui::Color32::from_rgb(96, 165, 250);
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(9.0, 4.0);
    });
}

fn col(c: Color) -> egui::Color32 {
    let s = c.to_srgba();
    egui::Color32::from_rgba_unmultiplied(
        (s.red * 255.0).round() as u8,
        (s.green * 255.0).round() as u8,
        (s.blue * 255.0).round() as u8,
        (s.alpha * 255.0).round() as u8,
    )
}

// ---------------------------------------------------------------------------
// Bars
// ---------------------------------------------------------------------------

fn top_bar(
    _ctx: &egui::Context,
    root: &mut egui::Ui,
    state: &mut UiState,
    actions: &mut ActionQueue,
    meta: &mut BoardMeta,
    undo: &UndoStack,
    groups: &Groups,
) {
    let response = egui::Panel::top("taboret_top_bar")
        .resizable(false)
        .show(root, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.label(egui::RichText::new("Taboret").strong().size(16.0));
                ui.separator();

                if ui.button("New").on_hover_text("Ctrl+N").clicked() {
                    actions.push(Action::NewBoard);
                }
                if ui.button("Open").on_hover_text("Ctrl+O").clicked() {
                    actions.push(Action::OpenBoard);
                }
                let save = ui
                    .add_enabled(!meta.saving, egui::Button::new("Save"))
                    .on_hover_text("Ctrl+S · Ctrl+Shift+S for Save As");
                if save.clicked() {
                    actions.push(Action::SaveBoard);
                }
                if ui
                    .button("Save as")
                    .on_hover_text("Save to a new board folder (Ctrl+Shift+S)")
                    .clicked()
                {
                    actions.push(Action::SaveBoardAs);
                }

                ui.separator();
                if ui
                    .button("+ Media")
                    .on_hover_text("Import local images (or drop them on the canvas)")
                    .clicked()
                {
                    actions.push(Action::AddMedia);
                }
                if ui
                    .button("+ Text")
                    .on_hover_text("Add a note (T)")
                    .clicked()
                {
                    actions.push(Action::AddText);
                }
                if ui
                    .button("From URL…")
                    .on_hover_text("Fetch an image URL or page preview")
                    .clicked()
                {
                    state.add_url_open = true;
                    state.add_url_focus = true;
                }

                ui.menu_button("Arrange", |ui| {
                    arrange_menu(ui, actions);
                });
                ui.menu_button("Align", |ui| {
                    align_menu(ui, actions);
                });

                if ui.button("Frame all").on_hover_text("F or Z").clicked() {
                    actions.push(Action::FrameAll);
                }
                if ui
                    .add_enabled(undo.can_undo(), egui::Button::new("Undo"))
                    .on_hover_text("Ctrl+Z")
                    .clicked()
                {
                    actions.push(Action::Undo);
                }
                if ui
                    .add_enabled(undo.can_redo(), egui::Button::new("Redo"))
                    .on_hover_text("Ctrl+Shift+Z")
                    .clicked()
                {
                    actions.push(Action::Redo);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("?").on_hover_text("Shortcuts").clicked() {
                        state.shortcuts_open = !state.shortcuts_open;
                    }
                    let dot = if meta.dirty {
                        egui::Color32::from_rgb(245, 158, 11)
                    } else {
                        egui::Color32::from_rgb(16, 185, 129)
                    };
                    ui.colored_label(dot, "●");
                    let label = if meta.dirty { "Unsaved" } else { "Saved" };
                    ui.label(egui::RichText::new(label).color(egui::Color32::from_gray(150)));
                });
            });

            ui.horizontal(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(&mut meta.name)
                        .desired_width(220.0)
                        .font(egui::TextStyle::Body)
                        .hint_text("Board name"),
                );
                if response.changed() {
                    meta.mark_dirty();
                }
                if let Some(folder) = &meta.folder {
                    ui.label(
                        egui::RichText::new(folder.display().to_string())
                            .size(11.0)
                            .color(egui::Color32::from_gray(110)),
                    );
                }
                let _ = groups;
            });
        });
    state.canvas_top = response.response.rect.max.y;
}

fn context_bar(
    _ctx: &egui::Context,
    root: &mut egui::Ui,
    state: &mut UiState,
    actions: &mut ActionQueue,
    selection: &Selection,
    meta: &BoardMeta,
    single_is_text: bool,
) {
    let n = selection.len();
    let response = egui::Panel::top("taboret_context_bar")
        .resizable(false)
        .show(root, |ui| {
            ui.horizontal(|ui| {
                if n == 0 {
                    ui.label(
                        egui::RichText::new(
                            "Click an item to select · drag empty canvas to marquee",
                        )
                        .color(egui::Color32::from_gray(120)),
                    );
                } else {
                    ui.label(
                        egui::RichText::new(format!("{n} selected"))
                            .strong()
                            .color(egui::Color32::from_rgb(96, 165, 250)),
                    );
                }
                ui.separator();
                let enabled = n > 0;
                if ui
                    .add_enabled(enabled, egui::Button::new("Flip H"))
                    .on_hover_text("H")
                    .clicked()
                {
                    actions.push(Action::FlipH);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Flip V"))
                    .on_hover_text("V")
                    .clicked()
                {
                    actions.push(Action::FlipV);
                }
                ui.separator();
                if ui
                    .add_enabled(n >= 2, egui::Button::new("Group"))
                    .on_hover_text("Ctrl+G")
                    .clicked()
                {
                    actions.push(Action::Group);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Ungroup"))
                    .on_hover_text("Ctrl+Shift+G")
                    .clicked()
                {
                    actions.push(Action::Ungroup);
                }
                ui.menu_button("Align", |ui| {
                    align_menu(ui, actions);
                });
                ui.menu_button("Arrange", |ui| {
                    arrange_menu(ui, actions);
                });
                ui.menu_button("Normalize", |ui| {
                    if ui
                        .add_enabled(n >= 2, egui::Button::new("Heights"))
                        .clicked()
                    {
                        actions.push(Action::Normalize(NormalizeDimension::Height));
                        ui.close();
                    }
                    if ui
                        .add_enabled(n >= 2, egui::Button::new("Widths"))
                        .clicked()
                    {
                        actions.push(Action::Normalize(NormalizeDimension::Width));
                        ui.close();
                    }
                });
                ui.separator();
                if ui
                    .add_enabled(enabled, egui::Button::new("Front"))
                    .on_hover_text("]")
                    .clicked()
                {
                    actions.push(Action::BringToFront);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Back"))
                    .on_hover_text("[")
                    .clicked()
                {
                    actions.push(Action::SendToBack);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Delete"))
                    .on_hover_text("Del / Backspace")
                    .clicked()
                {
                    actions.push(Action::DeleteSelected);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Deselect"))
                    .on_hover_text("Esc")
                    .clicked()
                {
                    actions.push(Action::ClearSelection);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if meta.saving {
                        ui.label(
                            egui::RichText::new("Saving…")
                                .color(egui::Color32::from_rgb(245, 158, 11)),
                        );
                    }
                    if single_is_text {
                        if let Some(entity) = selection.items.first() {
                            if ui.button("Edit note").clicked() {
                                actions.push(Action::EditText(*entity));
                            }
                        }
                    }
                });
            });
        });
    let bottom = response.response.rect.max.y;
    state.canvas_top = state.canvas_top.max(bottom);
}

fn align_menu(ui: &mut egui::Ui, actions: &mut ActionQueue) {
    let mut item = |ui: &mut egui::Ui, label: &str, mode: AlignMode| {
        if ui.button(label).clicked() {
            actions.push(Action::Align(mode));
            ui.close();
        }
    };
    item(ui, "Left", AlignMode::Left);
    item(ui, "Center horizontally", AlignMode::CenterH);
    item(ui, "Right", AlignMode::Right);
    ui.separator();
    item(ui, "Top", AlignMode::Top);
    item(ui, "Center vertically", AlignMode::CenterV);
    item(ui, "Bottom", AlignMode::Bottom);
    ui.separator();
    item(ui, "Distribute horizontally", AlignMode::DistributeH);
    item(ui, "Distribute vertically", AlignMode::DistributeV);
}

fn arrange_menu(ui: &mut egui::Ui, actions: &mut ActionQueue) {
    if ui.button("Grid").clicked() {
        actions.push(Action::Arrange(ArrangeMode::Grid));
        ui.close();
    }
    if ui.button("Row").clicked() {
        actions.push(Action::Arrange(ArrangeMode::Row));
        ui.close();
    }
    if ui.button("Column").clicked() {
        actions.push(Action::Arrange(ArrangeMode::Column));
        ui.close();
    }
}

// ---------------------------------------------------------------------------
// Context menu
// ---------------------------------------------------------------------------

fn context_menu(
    ctx: &egui::Context,
    state: &mut UiState,
    actions: &mut ActionQueue,
    selection: &Selection,
    items: &Query<&ItemRecord>,
    viewport: &Viewport,
) {
    let Some(pos) = state.context_menu else {
        return;
    };
    let mut close = false;
    let enabled = !selection.is_empty();
    let area = egui::Area::new(egui::Id::new("taboret_context_menu"))
        .fixed_pos(egui::pos2(pos.x, pos.y))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_min_width(190.0);
                if ui.button("Add note here").clicked() {
                    let board = viewport.screen_to_board(Vec2::new(pos.x, pos.y));
                    actions.push(Action::AddTextAt(board));
                    close = true;
                }
                if ui.button("Paste image / URL").clicked() {
                    actions.push(Action::PasteClipboard);
                    close = true;
                }
                if ui.button("Add media…").clicked() {
                    actions.push(Action::AddMedia);
                    close = true;
                }
                ui.separator();
                if ui
                    .add_enabled(enabled, egui::Button::new("Flip H"))
                    .clicked()
                {
                    actions.push(Action::FlipH);
                    close = true;
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Flip V"))
                    .clicked()
                {
                    actions.push(Action::FlipV);
                    close = true;
                }
                if ui
                    .add_enabled(selection.len() >= 2, egui::Button::new("Group"))
                    .clicked()
                {
                    actions.push(Action::Group);
                    close = true;
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Ungroup"))
                    .clicked()
                {
                    actions.push(Action::Ungroup);
                    close = true;
                }
                ui.separator();
                if ui
                    .add_enabled(enabled, egui::Button::new("Bring to front"))
                    .clicked()
                {
                    actions.push(Action::BringToFront);
                    close = true;
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Send to back"))
                    .clicked()
                {
                    actions.push(Action::SendToBack);
                    close = true;
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Delete"))
                    .clicked()
                {
                    actions.push(Action::DeleteSelected);
                    close = true;
                }
                ui.separator();
                if ui.button("Frame all").clicked() {
                    actions.push(Action::FrameAll);
                    close = true;
                }
                if ui.button("Select all").clicked() {
                    actions.push(Action::SelectAll);
                    close = true;
                }
                let _ = items;
            });
        });

    // A press outside the popup closes it. A press inside is handled by the
    // menu buttons above.
    let inside = area
        .response
        .rect
        .contains(ctx.input(|i| i.pointer.interact_pos().unwrap_or(egui::pos2(-1.0, -1.0))));
    if ctx.input(|i| i.pointer.any_pressed()) && !inside {
        close = true;
    }
    if close {
        state.context_menu = None;
    }
}

// ---------------------------------------------------------------------------
// Board overlay
// ---------------------------------------------------------------------------

fn paint_board_overlay(
    ctx: &egui::Context,
    canvas_top: f32,
    state: &UiState,
    selection: &Selection,
    viewport: &Viewport,
    drag: &DragState,
    items: &Query<&ItemRecord>,
) {
    let screen = ctx.content_rect();
    let clip = egui::Rect::from_min_max(
        egui::pos2(screen.min.x, canvas_top),
        egui::pos2(screen.max.x, screen.max.y),
    );
    let painter = ctx
        .layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::new("taboret_board_overlay"),
        ))
        .with_clip_rect(clip);

    let outline = col(SELECTION_OUTLINE_COLOR);
    let gizmo_color = col(GIZMO_COLOR);
    let handle_fill = col(GIZMO_HANDLE_FILL);
    let handle_stroke = col(GIZMO_HANDLE_STROKE);

    let mut selected_records: Vec<&ItemRecord> = Vec::new();
    let outline_pad = 2.0 / viewport.zoom.max(0.0001);
    for entity in &selection.items {
        if let Ok(rec) = items.get(*entity) {
            selected_records.push(rec);
            let corners = item_corners(rec, outline_pad).map(|p| screen_point(viewport, p));
            painter.add(egui::Shape::closed_line(
                corners.to_vec(),
                egui::Stroke::new(SELECTION_OUTLINE_WIDTH, outline),
            ));
        }
    }

    if selected_records.len() == 1 {
        let rec = selected_records[0];
        let corners = item_corners(rec, 0.0);
        let screen_corners = corners.map(|p| screen_point(viewport, p));
        painter.add(egui::Shape::closed_line(
            screen_corners.to_vec(),
            egui::Stroke::new(2.0, gizmo_color),
        ));
        for c in screen_corners {
            paint_handle(&painter, c, handle_fill, handle_stroke);
        }
        let top_mid = local_to_screen(
            viewport,
            rec,
            Vec2::new(0.0, -rec.height * rec.scale_y / 2.0),
        );
        let rotate_handle = local_to_screen(
            viewport,
            rec,
            Vec2::new(
                0.0,
                -rec.height * rec.scale_y / 2.0 - GIZMO_ROTATE_OFFSET / viewport.zoom,
            ),
        );
        painter.line_segment(
            [top_mid, rotate_handle],
            egui::Stroke::new(1.5, gizmo_color),
        );
        let rotate_radius = GIZMO_HANDLE_SIZE / 1.5;
        painter.circle_filled(rotate_handle, rotate_radius, handle_fill);
        painter.circle_stroke(
            rotate_handle,
            rotate_radius,
            egui::Stroke::new(1.5, handle_stroke),
        );
    } else if selected_records.len() > 1 {
        if let Some(bounds) = selection_bounds(&selected_records) {
            let min = screen_point(viewport, Vec2::new(bounds.x, bounds.y));
            let max = screen_point(viewport, Vec2::new(bounds.right(), bounds.bottom()));
            let rect = egui::Rect::from_two_pos(min, max);
            painter.rect_stroke(
                rect,
                0.0,
                egui::Stroke::new(1.5, gizmo_color.gamma_multiply(0.85)),
                egui::StrokeKind::Middle,
            );
            for c in [
                rect.left_top(),
                rect.right_top(),
                rect.right_bottom(),
                rect.left_bottom(),
            ] {
                paint_handle(&painter, c, handle_fill, handle_stroke);
            }
        }
    }

    if let DragState::Marquee { start, current, .. } = drag {
        let min = screen_point(viewport, *start);
        let max = screen_point(viewport, *current);
        let rect = egui::Rect::from_two_pos(min, max);
        painter.rect_filled(rect, 0.0, col(MARQUEE_FILL));
        painter.rect_stroke(
            rect,
            0.0,
            egui::Stroke::new(1.5, col(MARQUEE_STROKE)),
            egui::StrokeKind::Middle,
        );
    }

    if state.drop_hover {
        let rect = clip.shrink(6.0);
        painter.rect_stroke(
            rect,
            8.0,
            egui::Stroke::new(2.0, col(SELECTION_OUTLINE_COLOR)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            egui::pos2(rect.center().x, rect.min.y + 22.0),
            egui::Align2::CENTER_CENTER,
            "Drop to import",
            egui::FontId::proportional(14.0),
            col(SELECTION_OUTLINE_COLOR),
        );
    }

    // Empty board hint.
    if items.iter().next().is_none() && !state.modal_open() {
        let center = egui::pos2(screen.center().x, (canvas_top + screen.max.y) / 2.0);
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            "Drop images here\nRight-drag to pan · Wheel to zoom · ? for shortcuts",
            egui::FontId::proportional(17.0),
            egui::Color32::from_gray(105),
        );
    }

    // Zoom badge (bottom-right).
    let badge = egui::Rect::from_min_size(
        egui::pos2(screen.max.x - 82.0, screen.max.y - 34.0),
        egui::vec2(70.0, 24.0),
    );
    painter.rect_filled(badge, 6.0, egui::Color32::from_black_alpha(150));
    painter.text(
        badge.center(),
        egui::Align2::CENTER_CENTER,
        format!("{:.0}%", viewport.zoom * 100.0),
        egui::FontId::proportional(12.0),
        egui::Color32::from_gray(190),
    );
}

fn paint_handle(
    painter: &egui::Painter,
    center: egui::Pos2,
    fill: egui::Color32,
    stroke: egui::Color32,
) {
    let rect =
        egui::Rect::from_center_size(center, egui::vec2(GIZMO_HANDLE_SIZE, GIZMO_HANDLE_SIZE));
    painter.rect_filled(rect, 1.5, fill);
    painter.rect_stroke(
        rect,
        1.5,
        egui::Stroke::new(1.5, stroke),
        egui::StrokeKind::Middle,
    );
}

fn screen_point(viewport: &Viewport, board: Vec2) -> egui::Pos2 {
    let p = viewport.board_to_screen(board);
    egui::pos2(p.x, p.y)
}

fn item_corners(rec: &ItemRecord, pad: f32) -> [Vec2; 4] {
    let hw = rec.width * rec.scale_x / 2.0 + pad;
    let hh = rec.height * rec.scale_y / 2.0 + pad;
    let (sin, cos) = rec.rotation.sin_cos();
    let rotate =
        |lx: f32, ly: f32| Vec2::new(rec.x + lx * cos - ly * sin, rec.y + lx * sin + ly * cos);
    [
        rotate(-hw, -hh),
        rotate(hw, -hh),
        rotate(hw, hh),
        rotate(-hw, hh),
    ]
}

fn local_to_screen(viewport: &Viewport, rec: &ItemRecord, local: Vec2) -> egui::Pos2 {
    let (sin, cos) = rec.rotation.sin_cos();
    let rotated = Vec2::new(
        rec.x + local.x * cos - local.y * sin,
        rec.y + local.x * sin + local.y * cos,
    );
    screen_point(viewport, rotated)
}

fn selection_bounds(records: &[&ItemRecord]) -> Option<Bounds> {
    let mut iter = records.iter();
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
// Modals
// ---------------------------------------------------------------------------

fn modals(
    ctx: &egui::Context,
    state: &mut UiState,
    actions: &mut ActionQueue,
    meta: &mut BoardMeta,
    viewport: &Viewport,
    items: &Query<&ItemRecord>,
) {
    shortcuts_modal(ctx, state);
    add_url_modal(ctx, state, actions);
    save_prompt_modal(ctx, state, actions, meta);
    confirm_modals(ctx, state, actions);
    text_editor_modal(ctx, state, actions, viewport, items);
    group_rename_modal(ctx, state, actions);
}

fn shortcuts_modal(ctx: &egui::Context, state: &mut UiState) {
    if !state.shortcuts_open {
        return;
    }
    let mut open = true;
    egui::Window::new("Shortcuts")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_min_width(420.0);
            egui::Grid::new("shortcut_grid")
                .num_columns(2)
                .spacing([24.0, 6.0])
                .striped(true)
                .show(ui, |ui| {
                    let rows = [
                        ("Pan", "Right-drag / Middle-drag / Space+left-drag"),
                        ("Zoom", "Wheel (cursor-anchored)"),
                        ("Frame all", "F or Z"),
                        ("Delete", "Del / Backspace"),
                        ("Deselect", "Esc"),
                        ("Select all", "Ctrl+A"),
                        ("Group / Ungroup", "Ctrl+G / Ctrl+Shift+G"),
                        ("Flip horizontal / vertical", "H / V"),
                        ("Bring front / send back", "] / ["),
                        ("Add note", "T or double-click empty canvas"),
                        ("Edit note", "Double-click note"),
                        ("Rename group", "Double-click group tab"),
                        ("Save / Open / New", "Ctrl+S / Ctrl+O / Ctrl+N"),
                        ("Save as", "Ctrl+Shift+S"),
                        ("Undo / Redo", "Ctrl+Z / Ctrl+Shift+Z"),
                        ("Paste media", "Ctrl+V"),
                        ("Shortcuts", "?"),
                    ];
                    for (action, keys) in rows {
                        ui.label(egui::RichText::new(action).strong());
                        ui.label(keys);
                        ui.end_row();
                    }
                });
            ui.add_space(6.0);
            if ui.button("Close").clicked() {
                state.shortcuts_open = false;
            }
        });
    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.shortcuts_open = false;
    }
}

fn add_url_modal(ctx: &egui::Context, state: &mut UiState, actions: &mut ActionQueue) {
    if !state.add_url_open {
        return;
    }
    let mut open = true;
    let mut submit = false;
    egui::Window::new("Add reference from URL")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_min_width(420.0);
            ui.label("Paste a direct image URL or a page with an og:image:");
            let response = ui.add(
                egui::TextEdit::singleline(&mut state.add_url_text)
                    .hint_text("https://…")
                    .desired_width(f32::INFINITY),
            );
            if state.add_url_focus {
                response.request_focus();
                state.add_url_focus = false;
            }
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                submit = true;
            }
            ui.horizontal(|ui| {
                if ui.button("Add").clicked() {
                    submit = true;
                }
                if ui.button("Cancel").clicked() {
                    state.add_url_open = false;
                    state.add_url_text.clear();
                }
            });
        });
    if !open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.add_url_open = false;
        state.add_url_text.clear();
    }
    if submit {
        let url = state.add_url_text.trim().to_string();
        if !url.is_empty() {
            actions.push(Action::AddUrl(url));
        }
        state.add_url_open = false;
        state.add_url_text.clear();
    }
}

fn save_prompt_modal(
    ctx: &egui::Context,
    state: &mut UiState,
    actions: &mut ActionQueue,
    meta: &mut BoardMeta,
) {
    let Some(mut prompt) = state.save_prompt.take() else {
        return;
    };
    let mut confirm = false;
    let mut cancel = false;
    egui::Window::new("Save board")
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            ui.set_min_width(400.0);
            ui.label("Name this board:");
            let response = ui.add(
                egui::TextEdit::singleline(&mut prompt.name)
                    .hint_text("Board name")
                    .desired_width(f32::INFINITY),
            );
            if prompt.just_opened {
                response.request_focus();
                prompt.just_opened = false;
            }
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                confirm = true;
            }
            ui.label(
                egui::RichText::new(
                    "A new folder will be created for it in the location you choose.",
                )
                .size(11.0)
                .color(egui::Color32::from_gray(120)),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let can_save = !prompt.name.trim().is_empty();
                if ui
                    .add_enabled(can_save, egui::Button::new("Choose location & save"))
                    .clicked()
                {
                    confirm = true;
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
            });
        });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        cancel = true;
    }
    if confirm {
        let name = prompt.name.trim().to_string();
        if name.is_empty() {
            state.save_prompt = Some(prompt);
        } else {
            actions.push(Action::SaveToParent(name));
        }
    } else if cancel {
        meta.pending_exit_after_save = false;
    } else {
        state.save_prompt = Some(prompt);
    }
}

fn confirm_modals(ctx: &egui::Context, state: &mut UiState, actions: &mut ActionQueue) {
    if state.close_prompt {
        let mut cancel = false;
        egui::Window::new("Unsaved changes")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label("This board has unsaved changes. Save before closing?");
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        actions.push(Action::CloseSave);
                    }
                    if ui.button("Discard").clicked() {
                        actions.push(Action::CloseDiscard);
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if cancel || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            actions.push(Action::CloseCancel);
        }
    }

    if let Some(confirm) = state.confirm.clone() {
        let mut resolved = false;
        egui::Window::new("Unsaved changes")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.label(&confirm.message);
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Discard & continue").clicked() {
                        actions.push(Action::ConfirmNew);
                        resolved = true;
                    }
                    if ui.button("Cancel").clicked() {
                        actions.push(Action::CancelNew);
                        resolved = true;
                    }
                });
            });
        if !resolved && ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            actions.push(Action::CancelNew);
            state.confirm = None;
        } else if resolved {
            state.confirm = None;
        }
    }
}

fn text_editor_modal(
    ctx: &egui::Context,
    state: &mut UiState,
    actions: &mut ActionQueue,
    viewport: &Viewport,
    items: &Query<&ItemRecord>,
) {
    let Some(mut editor) = state.text_editor.take() else {
        return;
    };
    let rec = items.get(editor.entity).ok();
    let (mut width, mut height, anchor) = if let Some(rec) = rec {
        let z = viewport.zoom.max(0.15);
        (
            (rec.width * rec.scale_x * z).clamp(300.0, 760.0),
            (rec.height * rec.scale_y * z).clamp(170.0, 520.0),
            screen_point(viewport, Vec2::new(rec.x, rec.y)),
        )
    } else {
        (360.0, 200.0, ctx.content_rect().center())
    };
    width = width.max(300.0);
    height = height.max(170.0);
    let content = ctx.content_rect();
    let top_left = egui::pos2(
        (anchor.x - width / 2.0).clamp(
            content.min.x + 20.0,
            (content.max.x - width - 20.0).max(content.min.x + 20.0),
        ),
        (anchor.y - height / 2.0).clamp(
            content.min.y + 20.0,
            (content.max.y - height - 20.0).max(content.min.y + 20.0),
        ),
    );

    ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("note_editor_scrim"),
    ))
    .rect_filled(
        ctx.content_rect(),
        0.0,
        egui::Color32::from_black_alpha(120),
    );

    let mut commit = false;
    let mut cancel = false;
    let mut blurred = false;
    let area = egui::Area::new(egui::Id::new("note_editor"))
        .fixed_pos(top_left)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.set_width(width);
                ui.label(
                    egui::RichText::new("Edit note")
                        .strong()
                        .color(egui::Color32::from_gray(200)),
                );
                let response = ui.add_sized(
                    [width, height],
                    egui::TextEdit::multiline(&mut editor.text)
                        .desired_width(f32::INFINITY)
                        .font(egui::TextStyle::Monospace),
                );
                if editor.just_opened {
                    response.request_focus();
                    editor.just_opened = false;
                } else if response.lost_focus() {
                    blurred = true;
                }
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        commit = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                    ui.label(
                        egui::RichText::new("Esc or click outside to save · Enter adds a line")
                            .size(10.0)
                            .color(egui::Color32::from_gray(110)),
                    );
                });
            });
        });

    let outside_click = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .map(|pos| !area.response.rect.contains(pos))
                .unwrap_or(false)
    });
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        commit = true;
    }
    if cancel {
        // Discard.
    } else if commit || blurred || outside_click {
        actions.push(Action::CommitText(editor.entity, editor.text));
    } else {
        state.text_editor = Some(editor);
    }
}

fn group_rename_modal(ctx: &egui::Context, state: &mut UiState, actions: &mut ActionQueue) {
    let Some(mut rename) = state.group_rename.take() else {
        return;
    };
    let mut commit = false;
    let mut cancel = false;
    let mut blurred = false;
    let width = rename.width.clamp(120.0, 320.0);
    let area = egui::Area::new(egui::Id::new("group_rename"))
        .fixed_pos(egui::pos2(rename.screen_pos.x, rename.screen_pos.y))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::window(ui.style()).show(ui, |ui| {
                ui.set_width(width);
                ui.label(
                    egui::RichText::new("Group name")
                        .size(11.0)
                        .color(egui::Color32::from_gray(150)),
                );
                let response = ui.add_sized(
                    [width, 24.0],
                    egui::TextEdit::singleline(&mut rename.title).desired_width(f32::INFINITY),
                );
                if rename.just_opened {
                    response.request_focus();
                    rename.just_opened = false;
                } else if response.lost_focus() {
                    blurred = true;
                }
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        commit = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        });

    let outside_click = ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .map(|pos| !area.response.rect.contains(pos))
                .unwrap_or(false)
    });
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    if escape {
        cancel = true;
    }
    if cancel {
        // Discard.
    } else if commit || blurred || outside_click {
        actions.push(Action::RenameGroup(rename.group_id, rename.title));
    } else {
        state.group_rename = Some(rename);
    }
}

// ---------------------------------------------------------------------------
// Toasts
// ---------------------------------------------------------------------------

fn toasts(ctx: &egui::Context, state: &mut UiState, canvas_top: f32, _now: f64) {
    if state.toasts.is_empty() {
        return;
    }
    let mut remove: Vec<usize> = Vec::new();
    let mut cancel_batches: Vec<u64> = Vec::new();
    egui::Area::new(egui::Id::new("taboret_toasts"))
        .anchor(
            egui::Align2::RIGHT_TOP,
            egui::vec2(-16.0, canvas_top + 12.0),
        )
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            ui.set_max_width(360.0);
            ui.vertical(|ui| {
                for (index, toast) in state.toasts.iter().enumerate() {
                    let (accent, icon) = match toast.kind {
                        ToastKind::Info => (egui::Color32::from_rgb(96, 165, 250), "i"),
                        ToastKind::Success => (egui::Color32::from_rgb(34, 197, 94), "✓"),
                        ToastKind::Warning => (egui::Color32::from_rgb(245, 158, 11), "!"),
                        ToastKind::Error => (egui::Color32::from_rgb(239, 68, 68), "×"),
                    };
                    egui::Frame::window(ui.style())
                        .fill(egui::Color32::from_rgb(28, 28, 32))
                        .stroke(egui::Stroke::new(1.0, accent.gamma_multiply(0.6)))
                        .show(ui, |ui| {
                            ui.set_width(320.0);
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(icon).color(accent).strong());
                                ui.label(&toast.message);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if !toast.finished {
                                            if let Some(batch) = toast.batch {
                                                if batch != u64::MAX
                                                    && ui.small_button("Cancel").clicked()
                                                {
                                                    cancel_batches.push(batch);
                                                    remove.push(index);
                                                }
                                            }
                                        }
                                    },
                                );
                            });
                            if let Some((done, total)) = toast.progress {
                                let fraction = if total == 0 {
                                    0.0
                                } else {
                                    (done as f32 / total as f32).clamp(0.0, 1.0)
                                };
                                ui.add(
                                    egui::ProgressBar::new(fraction)
                                        .text(format!("{done}/{total}"))
                                        .desired_width(300.0),
                                );
                            }
                        });
                    ui.add_space(4.0);
                }
            });
        });
    for batch in cancel_batches {
        state.cancelled_batches.push(batch);
    }
    remove.sort_unstable();
    for index in remove.into_iter().rev() {
        if index < state.toasts.len() {
            state.toasts.remove(index);
        }
    }
}

// Keep the board-file type referenced so save-format changes show up here when
// the UI grows headers/fields later.
#[allow(dead_code)]
fn _format_probe(_board: &BoardFile, _groups: &Groups) {}
