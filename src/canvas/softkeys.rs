//! Terminal preview geometry and paging, following ISO 11783-6 §4.5.3 and B.5.
use crate::{EditorProject, ObjectIdFormat, SoftKeyArrangement, SoftKeyLayout};
use ag_iso_stack::object_pool::{object::Object, ObjectId, ObjectPool};
use egui::Rect;
use std::collections::HashSet;

pub(super) const PATH_PREFIX: usize = usize::MAX;

#[derive(Clone, Debug)]
pub(super) enum SlotContent {
    Key { id: u16, selection_id: u16 },
    Empty,
    Invalid,
    Previous,
    Next,
}
#[derive(Clone, Debug)]
pub(super) struct Slot {
    pub rect: Rect,
    pub index: usize,
    pub content: SlotContent,
}
pub(super) struct SoftKeys {
    pub mask_id: Option<u16>,
    pub background: u8,
    pub rect: Rect,
    pub slots: Vec<Slot>,
    pub page: usize,
    pub pages: usize,
    pub navigation: u8,
    pub error: Option<String>,
}

impl SoftKeys {
    /// The page a navigation slot leads to, or `None` when it has no further
    /// page. A single navigation key cycles through all pages.
    pub fn page_after(&self, slot: &SlotContent) -> Option<usize> {
        match slot {
            SlotContent::Previous => self.page.checked_sub(1),
            SlotContent::Next if self.navigation == 1 => Some((self.page + 1) % self.pages),
            SlotContent::Next => Some(self.page + 1).filter(|page| *page < self.pages),
            _ => None,
        }
    }
}

fn resolve(pool: &ObjectPool, id: u16) -> SlotContent {
    let selection_id = id;
    let mut current = id;
    let mut seen = HashSet::new();
    while seen.insert(current) {
        match ObjectId::new(current)
            .ok()
            .and_then(|id| pool.object_by_id(id))
        {
            Some(Object::Key(_)) => {
                return SlotContent::Key {
                    id: current,
                    selection_id,
                }
            }
            Some(Object::ObjectPointer(pointer)) => match pointer.value.0 {
                Some(id) => current = id.value(),
                None => return SlotContent::Empty,
            },
            Some(Object::ExternalObjectPointer(pointer)) => match pointer.default_object_id.0 {
                Some(id) => current = id.value(),
                None => return SlotContent::Empty,
            },
            _ => return SlotContent::Invalid,
        }
    }
    SlotContent::Invalid
}

pub(super) fn build(
    project: &EditorProject,
    pool: &ObjectPool,
    root: u16,
    page: usize,
) -> SoftKeys {
    build_with_settings(
        pool,
        root,
        page,
        project.mask_size,
        project.soft_key_size(),
        project.soft_key_layout(),
        project.object_id_format(),
    )
}

pub(super) fn build_with_settings(
    pool: &ObjectPool,
    root: u16,
    page: usize,
    mask_size: u16,
    soft_key_size: (u16, u16),
    layout: SoftKeyLayout,
    id_format: ObjectIdFormat,
) -> SoftKeys {
    let reference = match ObjectId::new(root)
        .ok()
        .and_then(|id| pool.object_by_id(id))
    {
        Some(Object::DataMask(mask)) => mask.soft_key_mask.0,
        Some(Object::AlarmMask(mask)) => mask.soft_key_mask.0,
        _ => None,
    };
    let mut result = SoftKeys {
        mask_id: reference.map(|id| id.value()),
        background: 0,
        rect: Rect::NOTHING,
        slots: vec![],
        page: 0,
        pages: 1,
        navigation: 0,
        error: None,
    };
    let Some(id) = reference else {
        return result;
    };
    let Some(Object::SoftKeyMask(mask)) = pool.object_by_id(id) else {
        result.error = Some(format!(
            "Missing or invalid softkey mask {}",
            id_format.format(id.value())
        ));
        return result;
    };
    result.background = mask.background_colour;
    let physical = usize::from(layout.physical_key_count);
    let per_line = usize::from(layout.keys_per_line);
    let mut contents: Vec<_> = mask
        .objects
        .iter()
        .map(|id| resolve(pool, id.value()))
        .collect();
    while matches!(contents.last(), Some(SlotContent::Empty)) {
        contents.pop();
    }
    result.navigation = if contents.len() > physical {
        layout.navigation_key_count
    } else {
        0
    };
    let capacity = physical - usize::from(result.navigation);
    result.pages = contents.len().div_ceil(capacity).max(1);
    result.page = page.min(result.pages - 1);
    let lines = physical.div_ceil(per_line);
    let (width, height) = soft_key_size;
    let (w, h) = (f32::from(width), f32::from(height));
    // Gaps are outside the designator content, including its separator stroke.
    let gap = 4.0;
    let mask_gap = 12.0;
    let (area_origin, area_size) = match layout.arrangement {
        SoftKeyArrangement::Right => (
            egui::pos2(f32::from(mask_size) + mask_gap, 0.0),
            egui::vec2(
                lines as f32 * (w + gap) - gap,
                per_line as f32 * (h + gap) - gap,
            ),
        ),
        SoftKeyArrangement::Bottom => (
            egui::pos2(0.0, f32::from(mask_size) + mask_gap),
            egui::vec2(
                per_line as f32 * (w + gap) - gap,
                lines as f32 * (h + gap) - gap,
            ),
        ),
    };
    result.rect = Rect::from_min_size(area_origin, area_size);
    for physical_index in 0..physical {
        let line = physical_index / per_line;
        let within = physical_index % per_line;
        let offset = match layout.arrangement {
            SoftKeyArrangement::Right => egui::vec2(
                (lines - 1 - line) as f32 * (w + gap),
                within as f32 * (h + gap),
            ),
            SoftKeyArrangement::Bottom => {
                egui::vec2(within as f32 * (w + gap), line as f32 * (h + gap))
            }
        };
        let index = result.page * capacity + physical_index;
        let content = if physical_index < capacity {
            contents.get(index).cloned().unwrap_or(SlotContent::Empty)
        } else if result.navigation == 2 && physical_index == capacity {
            SlotContent::Previous
        } else {
            SlotContent::Next
        };
        result.slots.push(Slot {
            rect: Rect::from_min_size(area_origin + offset, egui::vec2(w, h)),
            index,
            content,
        });
    }
    result
}

pub(super) fn area(path: &[usize]) -> &[usize] {
    if path.first() == Some(&PATH_PREFIX) {
        &path[..path.len().min(2)]
    } else {
        &[]
    }
}
