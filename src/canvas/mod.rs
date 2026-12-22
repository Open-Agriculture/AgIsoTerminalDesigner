//! Placement-aware layout editing for the active mask. Canvas state is transient;
//! only completed, validated commands enter project history.
pub mod edits;
mod geometry;
mod layout;
pub mod mask_view;
mod preview;
mod softkeys;
mod stage;
mod terminals;
mod ui;

pub use mask_view::MaskViewState;

/// Bounds of every visible object on a mask, in mask pixels, laid out as the
/// canvas draws them: pointers resolved, button content inset, hidden
/// containers and their contents left out, component instances' objects
/// included. The mask itself and soft keys are not included.
pub(crate) fn mask_object_bounds(project: &crate::EditorProject, mask: u16) -> Vec<egui::Rect> {
    match project.materialize_shared() {
        Ok(materialized) => geometry::mask_bounds(project, &materialized, mask),
        Err(_) => Vec::new(),
    }
}
pub use ui::{AddObjectRequest, CanvasState, GroupObjectsRequest, HierarchyOccurrence};
