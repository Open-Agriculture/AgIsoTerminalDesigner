//! Non-interactive painting of masks, soft keys and designators, shared by
//! the design canvas and the terminal comparison.

use super::{
    geometry::Surface,
    softkeys::{SlotContent, SoftKeys},
};
use crate::object_rendering::Colorable;
use ag_iso_stack::object_pool::object_attributes::Point;
use egui::{emath::TSTransform, Rect};

/// Rasterize text painted by `paint` for the scale it is finally shown at.
fn at_render_scale(ui: &mut egui::Ui, scale: f32, paint: impl FnOnce(&mut egui::Ui)) {
    let id = egui::Id::new("vt_render_scale");
    let previous = ui.ctx().data_mut(|data| {
        let previous = data.get_temp::<f32>(id);
        data.insert_temp(id, scale);
        previous
    });
    paint(ui);
    ui.ctx().data_mut(|data| match previous {
        Some(previous) => {
            data.insert_temp(id, previous);
        }
        None => data.remove::<f32>(id),
    });
}

/// Paint one object into `area` (terminal pixels), clipped to it and to the
/// screen-space `viewport`. Simulated VT interactions are disabled.
pub(super) fn paint_object(
    ui: &mut egui::Ui,
    surface: Surface,
    object_id: u16,
    area: Rect,
    viewport: Rect,
    transform: TSTransform,
    id_salt: impl egui::AsIdSalt,
) {
    let Some(object) = surface.object(object_id) else {
        return;
    };
    let clip = (transform.inverse() * viewport.intersect(ui.clip_rect())).intersect(area);
    if !clip.is_positive() {
        return;
    }
    let mut child = ui.new_child(egui::UiBuilder::new().id_salt(id_salt).max_rect(area));
    child.set_clip_rect(clip);
    child.disable();
    child.set_opacity(1.0);
    at_render_scale(&mut child, transform.scaling, |child| {
        child.with_visual_transform(transform, |child| {
            crate::render_object_with_settings(
                child,
                surface.pool,
                object,
                Point::default(),
                surface.version,
                surface.soft_key_size,
            );
        });
    });
}

/// Paint a mask with its page of soft keys.
pub(super) fn paint_mask(
    ui: &mut egui::Ui,
    surface: Surface,
    root: u16,
    viewport: Rect,
    transform: TSTransform,
    keys: &SoftKeys,
) {
    let painter = ui.painter().with_clip_rect(viewport);
    let border = ui.visuals().widgets.noninteractive.bg_stroke;
    let mask_rect = surface.mask_rect();
    let mask_screen = transform * mask_rect;
    painter.rect_filled(
        mask_screen.intersect(viewport),
        1.0,
        ui.visuals().extreme_bg_color,
    );
    painter.rect_stroke(mask_screen, 1.0, border, egui::StrokeKind::Inside);
    paint_object(
        ui,
        surface,
        root,
        mask_rect,
        viewport,
        transform,
        ("mask_objects", root),
    );
    if keys.rect.is_positive() {
        painter.rect_filled(
            transform * keys.rect,
            0.0,
            crate::effective_colour::colour(surface.pool, keys.background).convert(),
        );
    }
    for slot in &keys.slots {
        let rect = transform * slot.rect;
        painter.rect_stroke(rect, 0.0, border, egui::StrokeKind::Outside);
        match slot.content {
            SlotContent::Key { id, .. } => paint_object(
                ui,
                surface,
                id,
                slot.rect,
                viewport,
                transform,
                ("softkey", root, slot.index),
            ),
            SlotContent::Previous | SlotContent::Next => {
                painter.rect_filled(rect, 0.0, ui.visuals().widgets.inactive.bg_fill);
                let previous = matches!(slot.content, SlotContent::Previous);
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    if previous { "◀" } else { "▶" },
                    egui::FontId::proportional(18.0 * transform.scaling),
                    if keys.page_after(&slot.content).is_some() {
                        ui.visuals().text_color()
                    } else {
                        ui.visuals().weak_text_color()
                    },
                );
            }
            SlotContent::Invalid => {
                painter.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Invalid key",
                    egui::FontId::proportional(10.0 * transform.scaling),
                    crate::ui_style::palette(ui).error,
                );
            }
            SlotContent::Empty => {}
        }
    }
}
