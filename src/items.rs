//! Item and group views. `ItemRecord` is the model; sprites/text are the view.
//! This separation is the whole point of the rewrite.

use std::collections::HashMap;
use std::path::PathBuf;

use bevy::prelude::*;
use bevy::sprite::Anchor;
use bevy::text::{FontSize, FontSource, FontWeight, Justify, LineBreak, TextBounds};

use crate::constants::*;
use crate::model::Bounds;
use crate::model::GroupRecord;
use crate::model::{ItemRecord, group_color_u32};
use crate::viewport::Viewport;

#[derive(Component, Debug, Clone)]
pub struct ItemExtras {
    pub source_path: Option<PathBuf>,
}

#[derive(Component, Debug, Clone, Copy, Default)]
pub struct ItemChildren {
    pub bg: Option<Entity>,
    pub border: Option<Entity>,
}

#[derive(Component)]
pub struct ItemChild;

#[derive(Component, Debug, Clone)]
pub struct AnimatedGif {
    pub frames: Vec<Handle<Image>>,
    pub delays_ms: Vec<f32>,
    pub frame: usize,
    pub elapsed_ms: f32,
}

#[derive(Component, Debug, Clone)]
pub struct VideoPlaceholder;

#[derive(Resource, Default)]
pub struct TextureCache {
    pub entries: HashMap<String, TextureEntry>,
}

pub struct TextureEntry {
    pub image: Handle<Image>,
    pub frames: Vec<Handle<Image>>,
    pub delays_ms: Vec<f32>,
    pub source_path: Option<PathBuf>,
}

#[derive(Resource, Default)]
pub struct BoardRevision(pub u64);

#[derive(Resource, Default)]
pub struct Groups {
    pub map: HashMap<String, GroupRecord>,
    pub order: Vec<String>,
    pub revision: u64,
}

impl Groups {
    pub fn insert(&mut self, record: GroupRecord) {
        if !self.map.contains_key(&record.id) {
            self.order.push(record.id.clone());
        }
        self.map.insert(record.id.clone(), record);
        self.revision += 1;
    }

    pub fn remove(&mut self, id: &str) {
        self.map.remove(id);
        self.order.retain(|g| g != id);
        self.revision += 1;
    }

    pub fn records(&self) -> Vec<GroupRecord> {
        self.order
            .iter()
            .filter_map(|id| self.map.get(id).cloned())
            .collect()
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
        self.revision += 1;
    }

    pub fn replace(&mut self, records: Vec<GroupRecord>) {
        self.clear();
        for rec in records {
            self.insert(rec);
        }
    }
}

#[derive(Resource, Default)]
pub struct GroupVisuals {
    pub map: HashMap<String, GroupVisualEntities>,
}

pub struct GroupVisualEntities {
    pub card: Entity,
    pub borders: [Entity; 4],
    pub tab: Entity,
    pub label: Entity,
    pub title: String,
    pub color: u32,
}

pub fn ui_font() -> FontSource {
    FontSource::Families("Inter, Noto Sans, sans-serif".into())
}

pub fn item_transform(rec: &ItemRecord) -> Transform {
    let mut scale = Vec3::new(rec.scale_x, rec.scale_y, 1.0);
    if rec.is_text() {
        if rec.flip_h {
            scale.x = -scale.x;
        }
        if rec.flip_v {
            scale.y = -scale.y;
        }
    }
    Transform {
        translation: Vec3::new(rec.x, -rec.y, rec.z_index as f32),
        rotation: Quat::from_rotation_z(-rec.rotation),
        scale,
    }
}

pub fn spawn_item(
    commands: &mut Commands,
    cache: &TextureCache,
    placeholder: &Handle<Image>,
    rec: &ItemRecord,
    extras: ItemExtras,
) -> Entity {
    if rec.is_text() {
        let border = commands
            .spawn((
                Sprite::from_color(TEXT_BORDER, Vec2::new(rec.width + 3.0, rec.height + 3.0)),
                Transform::from_xyz(0.0, 0.0, -0.002),
                ItemChild,
            ))
            .id();
        let bg = commands
            .spawn((
                Sprite::from_color(
                    rec.bg_color_value().with_alpha(0.95),
                    Vec2::new(rec.width, rec.height),
                ),
                Transform::from_xyz(0.0, 0.0, -0.001),
                ItemChild,
            ))
            .id();
        return commands
            .spawn((
                rec.clone(),
                extras,
                item_transform(rec),
                Text2d::new(rec.text_content().to_string()),
                TextFont {
                    font: ui_font(),
                    font_size: FontSize::Px(rec.font_size()),
                    weight: FontWeight::NORMAL,
                    ..default()
                },
                TextColor(rec.text_color_value()),
                TextLayout::new(Justify::Left, LineBreak::WordBoundary),
                TextBounds::new_horizontal((rec.width - TEXT_PADDING * 2.0).max(40.0)),
                Anchor::CENTER,
                ItemChildren {
                    bg: Some(bg),
                    border: Some(border),
                },
            ))
            .add_children(&[border, bg])
            .id();
    }

    if rec.is_video() {
        let label = commands
            .spawn((
                Text2d::new("VIDEO\n(playback postponed)"),
                TextFont {
                    font: ui_font(),
                    font_size: FontSize::Px(16.0),
                    ..default()
                },
                TextColor(Color::srgb(0.7, 0.7, 0.75)),
                TextLayout::new(Justify::Center, LineBreak::WordBoundary),
                Anchor::CENTER,
                Transform::from_xyz(0.0, 0.0, 0.001),
                ItemChild,
                VideoPlaceholder,
            ))
            .id();
        return commands
            .spawn((
                rec.clone(),
                extras,
                item_transform(rec),
                Sprite::from_color(
                    Color::srgb(0.12, 0.12, 0.14),
                    Vec2::new(rec.width, rec.height),
                ),
                ItemChildren::default(),
            ))
            .add_children(&[label])
            .id();
    }

    let entry = cache.entries.get(&rec.id);
    let image = entry
        .map(|e| e.image.clone())
        .unwrap_or_else(|| placeholder.clone());
    let mut entity = commands.spawn((
        rec.clone(),
        extras,
        item_transform(rec),
        Sprite {
            image,
            custom_size: Some(Vec2::new(rec.width, rec.height)),
            flip_x: rec.flip_h,
            flip_y: rec.flip_v,
            ..default()
        },
        ItemChildren::default(),
    ));
    if let Some(entry) = entry {
        if entry.frames.len() > 1 {
            entity.insert(AnimatedGif {
                frames: entry.frames.clone(),
                delays_ms: entry.delays_ms.clone(),
                frame: 0,
                elapsed_ms: 0.0,
            });
        }
    }
    entity.id()
}

/// Apply model changes to root transforms/sprites/text and text children.
pub fn sync_item_visuals(
    mut root: Query<
        (
            &ItemRecord,
            &mut Transform,
            Option<&mut Sprite>,
            Option<&mut Text2d>,
            Option<&mut TextFont>,
            Option<&mut TextColor>,
            Option<&mut TextBounds>,
            &ItemChildren,
        ),
        (With<ItemRecord>, Changed<ItemRecord>),
    >,
    mut child_sprites: Query<&mut Sprite, (Without<ItemRecord>, With<ItemChild>)>,
    mut revision: ResMut<BoardRevision>,
) {
    let mut changed_any = false;
    for (rec, mut transform, sprite, text, font, color, bounds, children) in &mut root {
        changed_any = true;

        let mut scale = Vec3::new(rec.scale_x, rec.scale_y, 1.0);
        if rec.is_text() {
            if rec.flip_h {
                scale.x = -scale.x;
            }
            if rec.flip_v {
                scale.y = -scale.y;
            }
        }
        transform.translation = Vec3::new(rec.x, -rec.y, rec.z_index as f32);
        transform.rotation = Quat::from_rotation_z(-rec.rotation);
        transform.scale = scale;

        if let Some(mut sprite) = sprite {
            if rec.is_image() {
                sprite.custom_size = Some(Vec2::new(rec.width, rec.height));
                sprite.flip_x = rec.flip_h;
                sprite.flip_y = rec.flip_v;
            } else if rec.is_video() {
                sprite.custom_size = Some(Vec2::new(rec.width, rec.height));
            }
        }
        if let Some(mut text) = text {
            if text.0 != rec.text_content() {
                text.0 = rec.text_content().to_string();
            }
        }
        if let Some(mut font) = font {
            font.font_size = FontSize::Px(rec.font_size());
        }
        if let Some(mut color) = color {
            color.0 = rec.text_color_value();
        }
        if let Some(mut bounds) = bounds {
            bounds.width = Some((rec.width - TEXT_PADDING * 2.0).max(40.0));
        }
        if let Some(bg) = children.bg {
            if let Ok(mut sprite) = child_sprites.get_mut(bg) {
                sprite.custom_size = Some(Vec2::new(rec.width, rec.height));
                sprite.color = rec.bg_color_value().with_alpha(0.95);
            }
        }
        if let Some(border) = children.border {
            if let Ok(mut sprite) = child_sprites.get_mut(border) {
                sprite.custom_size = Some(Vec2::new(rec.width + 3.0, rec.height + 3.0));
            }
        }
    }
    if changed_any {
        revision.0 += 1;
    }
}

pub fn animate_gifs(time: Res<Time>, mut query: Query<(&mut AnimatedGif, &mut Sprite)>) {
    let dt_ms = time.delta_secs() * 1000.0;
    for (mut anim, mut sprite) in &mut query {
        if anim.frames.len() <= 1 {
            continue;
        }
        anim.elapsed_ms += dt_ms;
        let current_delay = anim
            .delays_ms
            .get(anim.frame)
            .copied()
            .unwrap_or(GIF_MIN_DELAY_MS)
            .max(1.0);
        if anim.elapsed_ms >= current_delay {
            anim.elapsed_ms %= current_delay;
            anim.frame = (anim.frame + 1) % anim.frames.len();
            sprite.image = anim.frames[anim.frame].clone();
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct GroupLayout {
    pub card: Bounds,
    pub tab: Bounds,
}

pub fn compute_group_layout<'a>(
    items: impl Iterator<Item = &'a ItemRecord>,
    group: &GroupRecord,
) -> Option<GroupLayout> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut any = false;
    for item in items {
        if item.group_id.as_deref() != Some(group.id.as_str()) {
            continue;
        }
        any = true;
        let b = item.bounds();
        min_x = min_x.min(b.x);
        min_y = min_y.min(b.y);
        max_x = max_x.max(b.right());
        max_y = max_y.max(b.bottom());
    }
    if !any {
        return None;
    }
    let gx = min_x - GROUP_PADDING;
    let gy = min_y - GROUP_PADDING;
    let gw = (max_x - min_x) + GROUP_PADDING * 2.0;
    let gh = (max_y - min_y) + GROUP_PADDING * 2.0;
    let title_len = group.title.chars().count() as f32;
    let tab_width = gw.min(GROUP_TAB_MIN_WIDTH.max(title_len * 7.0 + GROUP_TAB_PAD_H * 2.0));
    let tab = Bounds {
        x: gx,
        y: gy - GROUP_TAB_HEIGHT + 4.0,
        w: tab_width,
        h: GROUP_TAB_HEIGHT,
    };
    Some(GroupLayout {
        card: Bounds {
            x: gx,
            y: gy,
            w: gw,
            h: gh,
        },
        tab,
    })
}

/// Spawn/despawn group visual entities and update their geometry.
#[allow(clippy::too_many_arguments)]
pub fn sync_group_visuals(
    mut commands: Commands,
    groups: Res<Groups>,
    mut visuals: ResMut<GroupVisuals>,
    viewport: Option<Res<Viewport>>,
    revision: Res<BoardRevision>,
    items: Query<&ItemRecord>,
    mut sprites: Query<&mut Sprite>,
    mut transforms: Query<&mut Transform>,
    mut vis: Query<&mut Visibility>,
    mut labels: Query<(&mut Text2d, &mut TextFont)>,
    mut last: Local<(u64, u64, usize)>,
) {
    let _ = viewport;
    // Group geometry only changes when an item transform/size changed, an item
    // disappeared, or the group set/titles/colors changed. Skip the O(n×g)
    // recompute on the many frames where none of those happened.
    let signature = (revision.0, groups.revision, items.iter().count());
    if *last == signature {
        return;
    }
    *last = signature;

    // Remove visuals for groups that no longer exist.
    let stale: Vec<String> = visuals
        .map
        .keys()
        .filter(|gid| !groups.map.contains_key(*gid))
        .cloned()
        .collect();
    for gid in stale {
        if let Some(parts) = visuals.map.remove(&gid) {
            commands.entity(parts.card).despawn();
            for b in parts.borders {
                commands.entity(b).despawn();
            }
            commands.entity(parts.tab).despawn();
            commands.entity(parts.label).despawn();
        }
    }

    // Spawn missing visuals.
    let mut spawned_any = false;
    for gid in &groups.order {
        if visuals.map.contains_key(gid) {
            continue;
        }
        let Some(group) = groups.map.get(gid) else {
            continue;
        };
        let base = group_color_u32(group.color);
        let card = commands
            .spawn((
                Sprite::from_color(base.with_alpha(GROUP_FILL_ALPHA), Vec2::ONE),
                Transform::from_xyz(0.0, 0.0, -0.5),
            ))
            .id();
        let mut borders = [Entity::PLACEHOLDER; 4];
        for slot in &mut borders {
            *slot = commands
                .spawn((
                    Sprite::from_color(base.with_alpha(GROUP_STROKE_ALPHA), Vec2::ONE),
                    Transform::from_xyz(0.0, 0.0, -0.4),
                ))
                .id();
        }
        let tab = commands
            .spawn((
                Sprite::from_color(base.with_alpha(GROUP_TAB_ALPHA), Vec2::ONE),
                Transform::from_xyz(0.0, 0.0, 100_000.0),
            ))
            .id();
        let label = commands
            .spawn((
                Text2d::new(group.title.clone()),
                TextFont {
                    font: ui_font(),
                    font_size: FontSize::Px(12.0),
                    weight: FontWeight::BOLD,
                    ..default()
                },
                TextColor(Color::WHITE),
                Anchor::TOP_LEFT,
                Transform::from_xyz(0.0, 0.0, 100_001.0),
            ))
            .id();
        spawned_any = true;
        visuals.map.insert(
            gid.clone(),
            GroupVisualEntities {
                card,
                borders,
                tab,
                label,
                title: group.title.clone(),
                color: group.color,
            },
        );
    }

    if spawned_any {
        // The newly spawned entities are only visible to the queries above on
        // the next frame, so force one more geometry pass.
        *last = (u64::MAX, u64::MAX, usize::MAX);
    }

    // Update geometry.
    for gid in &groups.order {
        let Some(group) = groups.map.get(gid) else {
            continue;
        };
        let Some(parts) = visuals.map.get_mut(gid) else {
            continue;
        };
        let Some(layout) = compute_group_layout(items.iter(), group) else {
            for e in [parts.card, parts.tab, parts.label]
                .into_iter()
                .chain(parts.borders)
            {
                if let Ok(mut v) = vis.get_mut(e) {
                    *v = Visibility::Hidden;
                }
            }
            continue;
        };

        if parts.title != group.title || parts.color != group.color {
            parts.title = group.title.clone();
            parts.color = group.color;
            if let Ok(mut label) = labels.get_mut(parts.label) {
                label.0.0 = group.title.clone();
            }
            let base = group_color_u32(group.color);
            for e in [parts.card, parts.tab].into_iter().chain(parts.borders) {
                if let Ok(mut sprite) = sprites.get_mut(e) {
                    if e == parts.card {
                        sprite.color = base.with_alpha(GROUP_FILL_ALPHA);
                    } else if e == parts.tab {
                        sprite.color = base.with_alpha(GROUP_TAB_ALPHA);
                    } else {
                        sprite.color = base.with_alpha(GROUP_STROKE_ALPHA);
                    }
                }
            }
        }

        let card = layout.card;
        let tab = layout.tab;
        for e in [parts.card, parts.tab, parts.label]
            .into_iter()
            .chain(parts.borders)
        {
            if let Ok(mut v) = vis.get_mut(e) {
                *v = Visibility::Visible;
            }
        }

        if let Ok(mut sprite) = sprites.get_mut(parts.card) {
            sprite.custom_size = Some(Vec2::new(card.w, card.h));
        }
        if let Ok(mut t) = transforms.get_mut(parts.card) {
            t.translation = Vec3::new(card.x + card.w / 2.0, -(card.y + card.h / 2.0), -0.5);
        }

        let thickness = 1.5;
        let border_geo = [
            (
                Vec2::new(card.x + card.w / 2.0, card.y),
                Vec2::new(card.w, thickness),
            ),
            (
                Vec2::new(card.x + card.w / 2.0, card.y + card.h),
                Vec2::new(card.w, thickness),
            ),
            (
                Vec2::new(card.x, card.y + card.h / 2.0),
                Vec2::new(thickness, card.h),
            ),
            (
                Vec2::new(card.x + card.w, card.y + card.h / 2.0),
                Vec2::new(thickness, card.h),
            ),
        ];
        for (i, (center, size)) in border_geo.into_iter().enumerate() {
            if let Ok(mut sprite) = sprites.get_mut(parts.borders[i]) {
                sprite.custom_size = Some(size);
            }
            if let Ok(mut t) = transforms.get_mut(parts.borders[i]) {
                t.translation = Vec3::new(center.x, -center.y, -0.4);
            }
        }

        if let Ok(mut sprite) = sprites.get_mut(parts.tab) {
            sprite.custom_size = Some(Vec2::new(tab.w, tab.h));
        }
        if let Ok(mut t) = transforms.get_mut(parts.tab) {
            t.translation = Vec3::new(tab.x + tab.w / 2.0, -(tab.y + tab.h / 2.0), 100_000.0);
        }
        if let Ok(mut t) = transforms.get_mut(parts.label) {
            t.translation = Vec3::new(tab.x + GROUP_TAB_PAD_H, -(tab.y + 4.0), 100_001.0);
        }
    }
}

pub fn hit_group_tab(
    records: &[(Entity, ItemRecord)],
    groups: &Groups,
    pos: Vec2,
) -> Option<(String, GroupLayout)> {
    for gid in groups.order.iter().rev() {
        let Some(group) = groups.map.get(gid) else {
            continue;
        };
        let Some(layout) = compute_group_layout(records.iter().map(|(_, rec)| rec), group) else {
            continue;
        };
        let t = layout.tab;
        if pos.x >= t.x && pos.x <= t.right() && pos.y >= t.y && pos.y <= t.bottom() {
            return Some((gid.clone(), layout));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::ecs::entity::Entity;

    fn record(id: &str, x: f32, y: f32, group: &str) -> ItemRecord {
        let mut rec =
            ItemRecord::new_image(id.into(), format!("media/{id}.png"), x, y, 100.0, 80.0, 1);
        rec.group_id = Some(group.into());
        rec
    }

    fn groups() -> Groups {
        let mut groups = Groups::default();
        groups.insert(GroupRecord {
            id: "a".into(),
            title: "A".into(),
            color: 0x3b82f6,
        });
        groups.insert(GroupRecord {
            id: "b".into(),
            title: "B".into(),
            color: 0x10b981,
        });
        groups
    }

    #[test]
    fn hit_tests_every_group_tab_not_just_the_first() {
        let groups = groups();
        let records = vec![
            (Entity::PLACEHOLDER, record("one", 0.0, 0.0, "a")),
            (Entity::PLACEHOLDER, record("two", 500.0, 0.0, "b")),
        ];
        let layout_a =
            compute_group_layout(records.iter().map(|(_, r)| r), &groups.map["a"]).unwrap();
        let layout_b =
            compute_group_layout(records.iter().map(|(_, r)| r), &groups.map["b"]).unwrap();

        let hit_a = hit_group_tab(
            &records,
            &groups,
            Vec2::new(layout_a.tab.x + 2.0, layout_a.tab.y + 2.0),
        );
        assert_eq!(hit_a.map(|(id, _)| id).as_deref(), Some("a"));

        let hit_b = hit_group_tab(
            &records,
            &groups,
            Vec2::new(layout_b.tab.x + 2.0, layout_b.tab.y + 2.0),
        );
        assert_eq!(hit_b.map(|(id, _)| id).as_deref(), Some("b"));
    }
}
